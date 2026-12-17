//! Serveur MCP (Model Context Protocol — Streamable HTTP JSON-RPC 2.0) intégré à LeVigilant.
//!
//! Écoute par défaut sur `127.0.0.1:7878` (`POST /mcp`, `GET /health`).
//! Fonctionne sur un thread dédié hors-RT :
//! - Lit l'état live via `Arc<RwLock<LiveSnapshot>>` (mis à jour par le thread UI/Coordinator).
//! - Envoie ses actions dans le canal unifié `mpsc::Sender<ControlCommand>` (même bus que UI & futur FM-1).
//! - Ne touche JAMAIS au thread audio temps réel.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::thread;
use std::time::Duration;

use levigilant_engine::{NodeId, PatchCable};
use levigilant_kernel::SemanticAction;
use serde::Serialize;
use serde_json::{Value, json};

use crate::ControlCommand;

pub const DEFAULT_MCP_ADDR: &str = "127.0.0.1:7878";

/// Instantané sérialisable de l'état courant du graphe et de la télémétrie pour les agents MCP.
#[derive(Clone, Debug, Default, Serialize)]
pub struct LiveSnapshot {
    pub playing: bool,
    pub bpm: f32,
    pub auto_arrange: bool,
    pub quantized_swap: bool,
    pub active_section: String,
    pub bar_index: u64,
    pub step_16: u8,
    pub macros: [f32; 4],
    pub ab_morph: f32,
    pub peak: f32,
    pub rms: f32,
    pub peak_db: f32,
    pub rms_db: f32,
    pub limiter_active: bool,
    pub gate_lanes: [f32; 4],
    /// 8 bandes spectrales agrégées (Sub, Bass, LowMid, Mid, HiMid, Presence, Brilliance, Air)
    pub spectrum_8: [f32; 8],
    pub nodes: Vec<NodeSnapshot>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeSnapshot {
    pub id: u32,
    pub title: String,
    pub package: String,
    pub generation: u64,
    pub peak: f32,
    pub params: Vec<ParamSnapshot>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ParamSnapshot {
    pub index: u32,
    pub label: String,
    pub value: f32,
}

/// Handle vers le serveur MCP en cours d'exécution.
pub struct McpServerHandle {
    pub addr: String,
    pub request_count: Arc<AtomicU64>,
}

/// Lance le serveur MCP Streamable HTTP sur un thread dédié.
pub fn spawn_mcp_server(
    addr: &str,
    snapshot: Arc<RwLock<LiveSnapshot>>,
    cmd_tx: mpsc::Sender<ControlCommand>,
    stop_flag: Arc<AtomicBool>,
) -> std::io::Result<McpServerHandle> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let bound_addr = listener.local_addr()?.to_string();
    let request_count = Arc::new(AtomicU64::new(0));
    let req_counter = request_count.clone();

    thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    handle_connection(stream, &snapshot, &cmd_tx, &req_counter);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });

    Ok(McpServerHandle {
        addr: bound_addr,
        request_count,
    })
}

fn handle_connection(
    mut stream: TcpStream,
    snapshot: &Arc<RwLock<LiveSnapshot>>,
    cmd_tx: &mpsc::Sender<ControlCommand>,
    req_counter: &Arc<AtomicU64>,
) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" || line.is_empty()
        {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:")
            && let Ok(len) = rest.trim().parse::<usize>()
        {
            content_length = len.min(2 * 1024 * 1024); // plafond 2 Mo
        }
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    if method == "GET" && path == "/health" {
        let body = json!({
            "status": "ok",
            "server": "levigilant-mcp",
            "protocol": "2025-03-26",
            "requests": req_counter.load(Ordering::Relaxed),
        })
        .to_string();
        write_http_response(&mut stream, "200 OK", "application/json", &body);
        return;
    }

    if method == "OPTIONS" {
        write_http_response(&mut stream, "204 No Content", "text/plain", "");
        return;
    }

    if method != "POST" || (path != "/mcp" && path != "/") {
        write_http_response(
            &mut stream,
            "404 Not Found",
            "application/json",
            r#"{"error":"use POST /mcp or GET /health"}"#,
        );
        return;
    }

    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body_bytes).is_err() {
        write_http_response(
            &mut stream,
            "400 Bad Request",
            "application/json",
            r#"{"error":"incomplete body"}"#,
        );
        return;
    }

    let Ok(req_json) = serde_json::from_slice::<Value>(&body_bytes) else {
        write_http_response(
            &mut stream,
            "400 Bad Request",
            "application/json",
            r#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error"},"id":null}"#,
        );
        return;
    };

    req_counter.fetch_add(1, Ordering::Relaxed);
    match handle_jsonrpc(&req_json, snapshot, cmd_tx) {
        Some(resp) => {
            write_http_response(&mut stream, "200 OK", "application/json", &resp.to_string());
        }
        None => {
            // Notification JSON-RPC (pas d'id) -> 202 Accepted
            write_http_response(&mut stream, "202 Accepted", "application/json", "");
        }
    }
}

fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: POST, GET, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Accept, Mcp-Session-Id\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Traite une requête JSON-RPC 2.0 MCP (testable directement hors réseau).
pub fn handle_jsonrpc(
    req: &Value,
    snapshot: &Arc<RwLock<LiveSnapshot>>,
    cmd_tx: &mpsc::Sender<ControlCommand>,
) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned();

    // Notifications (pas d'id) : aucune réponse JSON-RPC attendue
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap_or(Value::Null);

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {
                "tools": { "listChanged": false }
            },
            "serverInfo": {
                "name": "levigilant",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": mcp_tools_schema() })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            execute_tool(name, &args, snapshot, cmd_tx)
        }
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": msg }
        }),
    })
}

fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "graph_inspect",
            "description": "Inspect the live LeVigilant 5-node stereo DAG: nodes, WASM packages, active generations, parameter values, macros, BPM and section.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "telemetry_read",
            "description": "Read real-time audio & logic telemetry: peak/RMS dBFS, limiter status, bar/step_16, 4 gate lanes, per-node peaks and 8-band frequency spectrum.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "param_set",
            "description": "Set a normalized [0.0..1.0] parameter on a DAG node (node 0..4, param 0..3) OR a global Kernel macro (macro_index 0=ENERGY, 1=DENSITY, 2=TENSION, 3=MORPH).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node": { "type": "integer", "minimum": 0, "maximum": 4 },
                    "param": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "macro_index": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "value": { "type": "number", "minimum": 0.0, "maximum": 1.0 }
                },
                "required": ["value"]
            }
        },
        {
            "name": "transport_control",
            "description": "Control transport, BPM, auto-arrange, quantized swap, new seed, A/B morph, or trigger a Kernel semantic action (boost_energy, darker, sparser, build, break, reset).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playing": { "type": "boolean" },
                    "bpm": { "type": "number", "minimum": 30.0, "maximum": 280.0 },
                    "auto_arrange": { "type": "boolean" },
                    "quantized_swap": { "type": "boolean" },
                    "new_seed": { "type": "boolean" },
                    "ab_morph": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "semantic": { "type": "string", "enum": ["boost_energy", "darker", "sparser", "build", "break", "reset"] }
                }
            }
        },
        {
            "name": "module_build_reload",
            "description": "Compile a WASM module crate (clock-logic, fm-voice, chord-pad, perc-synth, dub-space) to wasm32-unknown-unknown release and hot-reload it without audio glitches.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "package": { "type": "string" }
                },
                "required": ["package"]
            }
        },
        {
            "name": "module_write_and_reload",
            "description": "Write new no_std Rust DSP source into modules/<package>/src/lib.rs, optionally update the node title & 4 encoder labels in the UI/FM-1, compile to WASM release, and hot-reload it live.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "package": { "type": "string" },
                    "rust_source": { "type": "string" },
                    "title": { "type": "string" },
                    "param_labels": { "type": "array", "items": { "type": "string" }, "minItems": 4, "maxItems": 4 }
                },
                "required": ["package", "rust_source"]
            }
        },
        {
            "name": "module_revert",
            "description": "Instantly roll back a DAG node (0..4) to its previous working WASM generation with click-free crossfade.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node": { "type": "integer", "minimum": 0, "maximum": 4 }
                },
                "required": ["node"]
            }
        },
        {
            "name": "graph_connect",
            "description": "Dynamically update or create a live DAG patch cable between two nodes (from_node < to_node). Set gain=0.0 to mute a cable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from_node": { "type": "integer", "minimum": 0, "maximum": 4 },
                    "from_ch": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "to_node": { "type": "integer", "minimum": 1, "maximum": 4 },
                    "to_ch": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "gain": { "type": "number", "minimum": 0.0, "maximum": 2.0 }
                },
                "required": ["from_node", "from_ch", "to_node", "to_ch", "gain"]
            }
        }
    ])
}

fn package_to_node(pkg: &str) -> Option<NodeId> {
    match pkg {
        "clock-logic" => Some(NodeId(0)),
        "fm-voice" => Some(NodeId(1)),
        "chord-pad" => Some(NodeId(2)),
        "perc-synth" => Some(NodeId(3)),
        "dub-space" => Some(NodeId(4)),
        _ => None,
    }
}

fn tool_ok(text: String) -> Result<Value, (i32, String)> {
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    }))
}

fn tool_err(text: String) -> Result<Value, (i32, String)> {
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "isError": true
    }))
}

fn execute_tool(
    name: &str,
    args: &Value,
    snapshot: &Arc<RwLock<LiveSnapshot>>,
    cmd_tx: &mpsc::Sender<ControlCommand>,
) -> Result<Value, (i32, String)> {
    match name {
        "graph_inspect" => {
            let snap = snapshot.read().map_err(|_| (-32603, "lock error".into()))?;
            let text = serde_json::to_string_pretty(&*snap).unwrap_or_default();
            tool_ok(text)
        }
        "telemetry_read" => {
            let snap = snapshot.read().map_err(|_| (-32603, "lock error".into()))?;
            let telem = json!({
                "playing": snap.playing,
                "bpm": snap.bpm,
                "section": snap.active_section,
                "bar": snap.bar_index + 1,
                "step_16": snap.step_16,
                "peak_db": snap.peak_db,
                "rms_db": snap.rms_db,
                "limiter_active": snap.limiter_active,
                "gate_lanes": snap.gate_lanes,
                "spectrum_8": {
                    "sub": snap.spectrum_8[0],
                    "bass": snap.spectrum_8[1],
                    "low_mid": snap.spectrum_8[2],
                    "mid": snap.spectrum_8[3],
                    "hi_mid": snap.spectrum_8[4],
                    "presence": snap.spectrum_8[5],
                    "brilliance": snap.spectrum_8[6],
                    "air": snap.spectrum_8[7],
                },
                "node_peaks": snap.nodes.iter().map(|n| (n.title.clone(), n.peak)).collect::<Vec<_>>(),
            });
            tool_ok(serde_json::to_string_pretty(&telem).unwrap_or_default())
        }
        "param_set" => {
            let value = args
                .get("value")
                .and_then(Value::as_f64)
                .ok_or((-32602, "missing 'value'".into()))? as f32;
            let v = value.clamp(0.0, 1.0);

            if let Some(m_idx) = args.get("macro_index").and_then(Value::as_u64) {
                let _ = cmd_tx.send(ControlCommand::SetMacro {
                    index: m_idx as u8,
                    value: v,
                });
                return tool_ok(format!("Set Kernel macro {m_idx} = {v:.3}"));
            }

            let node = args.get("node").and_then(Value::as_u64).ok_or((
                -32602,
                "provide 'macro_index' or both 'node' and 'param'".into(),
            ))?;
            let param = args
                .get("param")
                .and_then(Value::as_u64)
                .ok_or((-32602, "missing 'param'".into()))?;

            let _ = cmd_tx.send(ControlCommand::SetNodeParam {
                node: NodeId(node as u32),
                param: param as u32,
                value: v,
            });
            tool_ok(format!("Set N{node} param {param} = {v:.3}"))
        }
        "transport_control" => {
            let mut applied = Vec::new();
            if let Some(p) = args.get("playing").and_then(Value::as_bool) {
                let _ = cmd_tx.send(ControlCommand::SetPlaying(p));
                applied.push(format!("playing={p}"));
            }
            if let Some(b) = args.get("bpm").and_then(Value::as_f64) {
                let _ = cmd_tx.send(ControlCommand::SetBpm(b as f32));
                applied.push(format!("bpm={b:.1}"));
            }
            if let Some(a) = args.get("auto_arrange").and_then(Value::as_bool) {
                let _ = cmd_tx.send(ControlCommand::SetAutoArrange(a));
                applied.push(format!("auto_arrange={a}"));
            }
            if let Some(q) = args.get("quantized_swap").and_then(Value::as_bool) {
                let _ = cmd_tx.send(ControlCommand::SetQuantizedSwap(q));
                applied.push(format!("quantized_swap={q}"));
            }
            if args.get("new_seed").and_then(Value::as_bool) == Some(true) {
                let _ = cmd_tx.send(ControlCommand::RollNewSeed);
                applied.push("new_seed".to_string());
            }
            if let Some(m) = args.get("ab_morph").and_then(Value::as_f64) {
                let _ = cmd_tx.send(ControlCommand::SetAbMorph(m as f32));
                applied.push(format!("ab_morph={m:.2}"));
            }
            if let Some(sem) = args.get("semantic").and_then(Value::as_str) {
                let action = match sem {
                    "boost_energy" => Some(SemanticAction::BoostEnergy),
                    "darker" => Some(SemanticAction::Darker),
                    "sparser" => Some(SemanticAction::Sparser),
                    "build" => Some(SemanticAction::Build),
                    "break" => Some(SemanticAction::Break),
                    "reset" => Some(SemanticAction::Reset),
                    _ => None,
                };
                if let Some(act) = action {
                    let _ = cmd_tx.send(ControlCommand::ApplySemantic(act));
                    applied.push(format!("semantic={sem}"));
                }
            }
            tool_ok(format!("Applied: {}", applied.join(", ")))
        }
        "module_build_reload" => {
            let pkg = args
                .get("package")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'package'".into()))?;
            let Some(node) = package_to_node(pkg) else {
                return tool_err(format!("Unknown module package '{pkg}'"));
            };
            compile_and_reload(pkg, node, cmd_tx)
        }
        "module_write_and_reload" => {
            let pkg = args
                .get("package")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'package'".into()))?;
            let source = args
                .get("rust_source")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'rust_source'".into()))?;
            let Some(node) = package_to_node(pkg) else {
                return tool_err(format!("Unknown module package '{pkg}'"));
            };

            let target_file = PathBuf::from("modules").join(pkg).join("src/lib.rs");
            if let Err(e) = std::fs::write(&target_file, source) {
                return tool_err(format!("Failed to write '{}': {e}", target_file.display()));
            }
            let title = args.get("title").and_then(Value::as_str).map(String::from);
            let param_labels = args
                .get("param_labels")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 4)
                .map(|a| core::array::from_fn(|i| a[i].as_str().unwrap_or("PARAM").to_string()));
            if title.is_some() || param_labels.is_some() {
                let _ = cmd_tx.send(ControlCommand::SetNodeLabels {
                    node,
                    title,
                    param_labels,
                });
            }
            compile_and_reload(pkg, node, cmd_tx)
        }
        "module_revert" => {
            let node = args
                .get("node")
                .and_then(Value::as_u64)
                .ok_or((-32602, "missing 'node'".into()))?;
            let _ = cmd_tx.send(ControlCommand::RevertModule {
                node: NodeId(node as u32),
            });
            tool_ok(format!("Triggered click-free revert on N{node}"))
        }
        "graph_connect" => {
            let from_node =
                args.get("from_node")
                    .and_then(Value::as_u64)
                    .ok_or((-32602, "missing 'from_node'".into()))? as usize;
            let from_ch = args
                .get("from_ch")
                .and_then(Value::as_u64)
                .ok_or((-32602, "missing 'from_ch'".into()))? as usize;
            let to_node = args
                .get("to_node")
                .and_then(Value::as_u64)
                .ok_or((-32602, "missing 'to_node'".into()))? as usize;
            let to_ch = args
                .get("to_ch")
                .and_then(Value::as_u64)
                .ok_or((-32602, "missing 'to_ch'".into()))? as usize;
            let gain = args
                .get("gain")
                .and_then(Value::as_f64)
                .ok_or((-32602, "missing 'gain'".into()))? as f32;
            if from_node >= to_node {
                return tool_err("DAG invariant: from_node must be < to_node".to_string());
            }
            let cable = PatchCable {
                from_node,
                from_ch,
                to_node,
                to_ch,
                gain: gain.clamp(0.0, 2.0),
            };
            let _ = cmd_tx.send(ControlCommand::SetCable(cable));
            tool_ok(format!(
                "Patched N{from_node}:ch{from_ch} -> N{to_node}:ch{to_ch} (gain={:.2})",
                cable.gain
            ))
        }
        other => Err((-32602, format!("Unknown tool: {other}"))),
    }
}

fn compile_and_reload(
    pkg: &str,
    node: NodeId,
    cmd_tx: &mpsc::Sender<ControlCommand>,
) -> Result<Value, (i32, String)> {
    let output = Command::new("cargo")
        .args([
            "build",
            "-p",
            pkg,
            "--target",
            "wasm32-unknown-unknown",
            "--release",
        ])
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let _ = cmd_tx.send(ControlCommand::TriggerReloadModule { node });
            tool_ok(format!(
                "Compiled '{pkg}' to wasm32 release and triggered hot-reload on N{}",
                node.0
            ))
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tool_err(format!(
                "Compilation failed for '{pkg}' (audio untouched):\n{stderr}"
            ))
        }
        Err(e) => tool_err(format!("Failed to invoke cargo: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_list_and_param_set_roundtrip() {
        let snap = Arc::new(RwLock::new(LiveSnapshot {
            playing: true,
            bpm: 124.0,
            active_section: "CARRY".to_string(),
            ..Default::default()
        }));
        let (tx, rx) = mpsc::channel();

        // 1. initialize
        let init_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let init_resp = handle_jsonrpc(&init_req, &snap, &tx).unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "levigilant");

        // 2. tools/list
        let list_req = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let list_resp = handle_jsonrpc(&list_req, &snap, &tx).unwrap();
        assert_eq!(list_resp["result"]["tools"].as_array().unwrap().len(), 8);

        // 3. tools/call -> param_set
        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "param_set",
                "arguments": { "node": 1, "param": 0, "value": 0.77 }
            }
        });
        let call_resp = handle_jsonrpc(&call_req, &snap, &tx).unwrap();
        assert_eq!(call_resp["result"]["isError"], false);

        match rx.try_recv().unwrap() {
            ControlCommand::SetNodeParam { node, param, value } => {
                assert_eq!(node, NodeId(1));
                assert_eq!(param, 0);
                assert!((value - 0.77).abs() < 1e-4);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
