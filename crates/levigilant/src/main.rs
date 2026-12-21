use std::path::PathBuf;
use std::sync::{Arc, RwLock, atomic::AtomicBool, mpsc};

use anyhow::Result;
use levigilant_abi::MAX_PARAMS;
use levigilant_control::{ControlCommand, DEFAULT_MCP_ADDR, LiveSnapshot, spawn_mcp_server};
use levigilant_engine::{
    AudioCommand, EngineConfig, HotReloadCoordinator, NodeId, NodeWatchSpec, RealtimeCore,
    StereoRecBlock, TelemetryBlock, WasmNode, engine_banner, spawn_multi_wasm_watcher,
};
use levigilant_ui::{CockpitInit, run_cockpit};
use rtrb::RingBuffer;

fn default_dag_specs() -> Vec<NodeWatchSpec> {
    let base = PathBuf::from("target/wasm32-unknown-unknown/release");

    let mut p_clock = [0.0; MAX_PARAMS];
    p_clock[0] = 0.55; // DENSITY
    p_clock[1] = 0.14; // MUTATE
    p_clock[2] = 0.28; // SWING
    p_clock[3] = 0.37; // SEED
    p_clock[4] = 0.50;
    p_clock[5] = 0.50;
    p_clock[6] = 0.25;

    let mut p_fm = [0.0; MAX_PARAMS];
    p_fm[0] = 0.25; // VOICE (Acid / Pluck / Sub)
    p_fm[1] = 0.52; // FILTER
    p_fm[2] = 0.52; // DECAY
    p_fm[3] = 0.68; // GAIN
    p_fm[4] = 0.50;
    p_fm[5] = 0.50;
    p_fm[6] = 0.25;

    let mut p_pad = [0.0; MAX_PARAMS];
    p_pad[0] = 0.44; // LEVEL
    p_pad[1] = 0.50; // SPREAD
    p_pad[2] = 0.44; // FILTER
    p_pad[3] = 0.78; // SIDECHAIN
    p_pad[4] = 0.50;
    p_pad[5] = 0.50;
    p_pad[6] = 0.25;

    let mut p_perc = [0.0; MAX_PARAMS];
    p_perc[0] = 0.78; // KICK
    p_perc[1] = 0.56; // SNARE
    p_perc[2] = 0.45; // HATS
    p_perc[3] = 0.58; // PUNCH
    p_perc[4] = 0.50;
    p_perc[5] = 0.50;
    p_perc[6] = 0.25;

    let mut p_dub = [0.0; MAX_PARAMS];
    p_dub[0] = 0.78; // CUTOFF
    p_dub[1] = 0.28; // RESO
    p_dub[2] = 0.36; // DELAY
    p_dub[3] = 0.45; // REVERB
    p_dub[4] = 0.50;
    p_dub[5] = 0.50;
    p_dub[6] = 0.25;
    // Defaults du moteur Dual-Drone (Niagara / Sillon)
    p_dub[10] = 1.0 / 7.0; // INTERVAL: FIFTH
    p_dub[16] = 0.45; // WAVE (warm tri/saw blend)
    p_dub[17] = 0.28; // SUB
    p_dub[18] = 0.32; // DETUNE
    p_dub[19] = 0.42; // CUTOFF
    p_dub[20] = 0.22; // RESO
    p_dub[21] = 0.22; // LFO RATE
    p_dub[22] = 0.48; // LFO DEPTH
    p_dub[23] = 0.28; // DRIFT
    p_dub[24] = 0.08; // XMOD
    p_dub[25] = 0.08; // AIR NOISE
    p_dub[26] = 0.20; // SWELL DEPTH
    p_dub[27] = 0.22; // SWELL RATE
    p_dub[28] = 0.08; // DRIVE
    p_dub[29] = 0.22; // DELAY SEND
    p_dub[30] = 0.62; // REVERB SEND
    p_dub[31] = 0.35; // MORPH TIME

    vec![
        NodeWatchSpec {
            node: NodeId(0),
            package_name: "clock-logic".to_string(),
            wasm_path: base.join("clock_logic.wasm"),
            initial_params: p_clock,
        },
        NodeWatchSpec {
            node: NodeId(1),
            package_name: "fm-voice".to_string(),
            wasm_path: base.join("fm_voice.wasm"),
            initial_params: p_fm,
        },
        NodeWatchSpec {
            node: NodeId(2),
            package_name: "chord-pad".to_string(),
            wasm_path: base.join("chord_pad.wasm"),
            initial_params: p_pad,
        },
        NodeWatchSpec {
            node: NodeId(3),
            package_name: "perc-synth".to_string(),
            wasm_path: base.join("perc_synth.wasm"),
            initial_params: p_perc,
        },
        NodeWatchSpec {
            node: NodeId(4),
            package_name: "dub-space".to_string(),
            wasm_path: base.join("dub_space.wasm"),
            initial_params: p_dub,
        },
    ]
}

fn main() -> Result<()> {
    let cfg = EngineConfig::default();
    println!("{}", engine_banner(cfg));

    let specs = default_dag_specs();

    let (cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(2048);
    let (trash_tx, trash_rx) = RingBuffer::<Box<WasmNode>>::new(64);
    let (telem_tx, telem_rx) = RingBuffer::<TelemetryBlock>::new(64);
    let (rec_tx, rec_rx) = RingBuffer::<StereoRecBlock>::new(512);

    let mut rt_core = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, cfg.crossfade_samples);
    rt_core.attach_recorder_tx(rec_tx);

    #[cfg(feature = "audio")]
    let (_audio_guard, sample_rate, audio_status) = {
        match levigilant_engine::audio_cpal::AudioOutput::start(rt_core) {
            Ok(out) => {
                let sr = out.sample_rate;
                let status = format!("{} ({} Hz, {} ch)", out.device_name, sr, out.channels);
                (Some(out), sr as f32, status)
            }
            Err(e) => {
                eprintln!("[WARN] Audio indisponible : {e:#}");
                (None, cfg.sample_rate as f32, format!("Hors-ligne ({e})"))
            }
        }
    };

    #[cfg(not(feature = "audio"))]
    let (sample_rate, audio_status) = {
        let _ = rt_core;
        (
            cfg.sample_rate as f32,
            "Mode sans-audio (--no-default-features)".to_string(),
        )
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let (watcher_rx, _watcher_handle) = spawn_multi_wasm_watcher(specs.clone(), stop_flag.clone())?;
    let coordinator = HotReloadCoordinator::new(specs, sample_rate, cfg.block_size)?;

    // Serveur MCP Streamable HTTP live (Phase 3)
    let mcp_snapshot = Arc::new(RwLock::new(LiveSnapshot::default()));
    let (mcp_cmd_tx, mcp_cmd_rx) = mpsc::channel::<ControlCommand>();
    let mcp_addr_cfg =
        std::env::var("LEVIGILANT_MCP_ADDR").unwrap_or_else(|_| DEFAULT_MCP_ADDR.to_string());
    let (mcp_addr, mcp_requests) = match spawn_mcp_server(
        &mcp_addr_cfg,
        mcp_snapshot.clone(),
        mcp_cmd_tx,
        stop_flag.clone(),
    ) {
        Ok(h) => {
            println!("LeVigilant MCP Server listening on http://{}/mcp", h.addr);
            (h.addr, h.request_count)
        }
        Err(e) => {
            eprintln!("[WARN] MCP server non démarré ({mcp_addr_cfg}) : {e}");
            (
                "OFF".to_string(),
                Arc::new(std::sync::atomic::AtomicU64::new(0)),
            )
        }
    };

    let init = CockpitInit {
        cmd_tx,
        trash_rx,
        telem_rx,
        rec_rx: Some(rec_rx),
        sample_rate: sample_rate as u32,
        watcher_rx,
        mcp_cmd_rx,
        mcp_snapshot,
        mcp_addr,
        mcp_requests,
        coordinator,
        audio_status,
        stop_flag,
    };

    run_cockpit(init).map_err(|e| anyhow::anyhow!("erreur eframe/wgpu : {e}"))?;
    Ok(())
}
