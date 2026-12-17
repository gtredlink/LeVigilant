//! Cockpit temps réel GPU épuré de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Architecture UI en 3 zones claires (zéro surcharge visuelle) :
//! 1. Top Bar minimaliste : Transport, BPM, Auto-Arrange / Section, 🎲 NEW SEED, Quant, Logs.
//! 2. Centre (2 colonnes aérées) :
//!    - Gauche : Visualiseur HD switchable (`AUDIO: SCOPE + SPECTRUM` / `LOGIC: GATES + LOUDNESS`) + `CTRL 16`.
//!    - Droite : Performance Deck (4 Macros Rotatives + Pads Sémantiques + Morph A ↔ B).
//! 3. Dock Bas : Chaîne de signal compacte (`N0 → N1 → N2 → N3 → N4`) + Inspecteur 4 encodeurs du nœud actif.

mod widgets;

use std::collections::VecDeque;
use std::process::Command;
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::thread;

use eframe::egui;
use egui::{Color32, Rect, RichText, Vec2};
use levigilant_control::{
    ControlBank, ControlCommand, LiveSnapshot, NodeSnapshot, ParamSnapshot, SurfaceFeedback,
};
use levigilant_engine::{
    AudioCommand, HotReloadCoordinator, NodeId, PatchCable, RealtimeCore, ReloadEvent,
    StereoRecBlock, TelemetryBlock, WasmNode, WavRecorder, drain_trash,
};
use levigilant_kernel::{KernelState, SemanticAction};
use rtrb::{Consumer, Producer};

use crate::widgets::{
    ALERT_RED, AMBER_GOLD, BORDER_SUBTLE, NEON_CYAN, NEON_MAGENTA, NEON_MINT, PANEL_DARK,
    ScopeView, TEXT_MUTED, apply_cyber_theme, compute_spectrum_32, draw_cable_connector,
    draw_gate_matrix, draw_loudness_curve, draw_phosphor_scope, draw_rotary_encoder,
    draw_spectrum_32, draw_step_counter_16,
};

const SCOPE_HISTORY: usize = 1024;
const SCOPE_WINDOW: usize = 512;
const GATE_HISTORY: usize = 96;
const LUFS_HISTORY: usize = 140;

#[derive(Copy, Clone, Eq, PartialEq)]
enum TelemetryTab {
    Audio, // Scope + Spectrum 32 bandes
    Logic, // Gate Matrix + Loudness Curve
    Patch, // Câbles DAG interactifs + Éditeur/Visualiseur code WASM
}

pub struct CockpitInit {
    pub cmd_tx: Producer<AudioCommand>,
    pub trash_rx: Consumer<Box<WasmNode>>,
    pub telem_rx: Consumer<TelemetryBlock>,
    pub rec_rx: Option<Consumer<StereoRecBlock>>,
    pub sample_rate: u32,
    pub watcher_rx: mpsc::Receiver<NodeId>,
    pub mcp_cmd_rx: mpsc::Receiver<ControlCommand>,
    pub mcp_snapshot: Arc<RwLock<LiveSnapshot>>,
    pub mcp_addr: String,
    pub mcp_requests: Arc<AtomicU64>,
    pub coordinator: HotReloadCoordinator,
    pub audio_status: String,
    pub stop_flag: Arc<AtomicBool>,
}

pub struct LeVigilantApp {
    cmd_tx: Producer<AudioCommand>,
    trash_rx: Consumer<Box<WasmNode>>,
    telem_rx: Consumer<TelemetryBlock>,
    rec_rx: Option<Consumer<StereoRecBlock>>,
    active_recorder: Option<WavRecorder>,
    sample_rate: u32,
    watcher_rx: mpsc::Receiver<NodeId>,
    mcp_cmd_rx: mpsc::Receiver<ControlCommand>,
    mcp_snapshot: Arc<RwLock<LiveSnapshot>>,
    mcp_addr: String,
    mcp_requests: Arc<AtomicU64>,
    coordinator: HotReloadCoordinator,
    stop_flag: Arc<AtomicBool>,

    kernel: KernelState,
    bank: ControlBank,
    audio_status: String,
    quantized_swap: bool,
    probe_node: Option<NodeId>,
    telem_tab: TelemetryTab,
    show_logs: bool,
    node_muted: [bool; 8],
    cables: Vec<PatchCable>,
    code_buffer: String,
    code_loaded_for: usize,

    scope_buf: VecDeque<f32>,
    gate_history: VecDeque<[f32; 4]>,
    lufs_history: VecDeque<f32>,
    spec_bands: [f32; 32],
    spec_peaks: [f32; 32],
    step_energy: [f32; 16],
    gate_decim: usize,
    last_telem: TelemetryBlock,
    logs: VecDeque<String>,
    intent_input: String,
    build_rx: Option<mpsc::Receiver<(Option<NodeId>, String)>>,
    building: bool,
}

impl LeVigilantApp {
    pub fn new(mut init: CockpitInit) -> Self {
        let mut logs = VecDeque::with_capacity(64);
        logs.push_back(format!("Audio : {}", init.audio_status));
        logs.push_back(format!("MCP Live : http://{}/mcp", init.mcp_addr));

        for ev in init.coordinator.load_all(&mut init.cmd_tx) {
            match ev {
                ReloadEvent::Loaded {
                    node,
                    generation,
                    bytes,
                    path,
                    ..
                } => logs.push_back(format!(
                    "[OK] N{} chargé (gen #{generation}, {bytes} B) : {path}",
                    node.0
                )),
                ReloadEvent::Error { node, message } => {
                    logs.push_back(format!("[WARN] N{} : {message}", node.0));
                }
            }
        }

        let kernel = KernelState {
            playing: true,
            auto_arrange: true,
            ..Default::default()
        };

        let mut scope_buf = VecDeque::with_capacity(SCOPE_HISTORY);
        scope_buf.resize(SCOPE_HISTORY, 0.0);

        let mut gate_history = VecDeque::with_capacity(GATE_HISTORY);
        gate_history.resize(GATE_HISTORY, [0.0; 4]);

        let mut lufs_history = VecDeque::with_capacity(LUFS_HISTORY);
        lufs_history.resize(LUFS_HISTORY, -48.0);

        Self {
            cmd_tx: init.cmd_tx,
            trash_rx: init.trash_rx,
            telem_rx: init.telem_rx,
            rec_rx: init.rec_rx,
            active_recorder: None,
            sample_rate: init.sample_rate,
            watcher_rx: init.watcher_rx,
            mcp_cmd_rx: init.mcp_cmd_rx,
            mcp_snapshot: init.mcp_snapshot,
            mcp_addr: init.mcp_addr,
            mcp_requests: init.mcp_requests,
            coordinator: init.coordinator,
            stop_flag: init.stop_flag,
            kernel,
            bank: ControlBank::default_phase2(),
            audio_status: init.audio_status,
            quantized_swap: false,
            probe_node: None,
            telem_tab: TelemetryTab::Audio,
            show_logs: false,
            node_muted: [false; 8],
            cables: RealtimeCore::default_cables(),
            code_buffer: String::new(),
            code_loaded_for: usize::MAX,
            scope_buf,
            gate_history,
            lufs_history,
            spec_bands: [0.0; 32],
            spec_peaks: [0.0; 32],
            step_energy: [0.0; 16],
            gate_decim: 0,
            last_telem: TelemetryBlock::default(),
            logs,
            intent_input: String::new(),
            build_rx: None,
            building: false,
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= 48 {
            self.logs.pop_front();
        }
        self.logs.push_back(msg.into());
    }

    fn dispatch_command(&mut self, cmd: ControlCommand) {
        match cmd {
            ControlCommand::SetPlaying(p) => {
                self.kernel.playing = p;
                let _ = self.cmd_tx.push(AudioCommand::SetPlaying(p));
            }
            ControlCommand::SetBpm(b) => {
                self.kernel.bpm = b;
                let _ = self.cmd_tx.push(AudioCommand::SetBpm(b));
            }
            ControlCommand::SetMacro { index, value } => {
                match index {
                    0 => self.kernel.macros.energy = value,
                    1 => self.kernel.macros.density = value,
                    2 => self.kernel.macros.tension = value,
                    3 => self.kernel.macros.morph = value,
                    _ => {}
                }
                self.bank.sync_macro(index, value);
                self.coordinator.set_cached_macro(index, value);
                let _ = self.cmd_tx.push(AudioCommand::SetMacro { index, value });
            }
            ControlCommand::SetNodeParam { node, param, value } => {
                let p_idx = node.0 as usize;
                let s_idx = param as usize;
                if p_idx < self.bank.pages.len() && s_idx < 4 {
                    self.bank.pages[p_idx].slots[s_idx].value = value.clamp(0.0, 1.0);
                }
                self.coordinator.set_cached_param(node, param, value);
                let _ = self.cmd_tx.push(AudioCommand::SetNodeParam {
                    node,
                    index: param,
                    value,
                });
            }
            ControlCommand::TriggerReloadModule { node } => {
                self.reload_node(node);
            }
            ControlCommand::RevertModule { node } => {
                self.revert_node(node);
            }
            ControlCommand::SetQuantizedSwap(q) => {
                self.quantized_swap = q;
                let _ = self.cmd_tx.push(AudioCommand::SetQuantizedSwap(q));
            }
            ControlCommand::SetAutoArrange(auto) => {
                self.kernel.auto_arrange = auto;
            }
            ControlCommand::SetProbeNode(opt) => {
                self.probe_node = opt;
                let _ = self.cmd_tx.push(AudioCommand::SetProbeNode(opt));
            }
            ControlCommand::ApplySemantic(action) => {
                self.kernel.auto_arrange = false;
                let vals = self.kernel.apply_semantic(action);
                for (i, v) in vals.into_iter().enumerate() {
                    self.dispatch_command(ControlCommand::SetMacro {
                        index: i as u8,
                        value: v,
                    });
                }
                self.push_log(format!(
                    "[KERNEL] {} -> {}",
                    action.label(),
                    self.kernel.active_section
                ));
            }
            ControlCommand::RollNewSeed => {
                self.roll_new_seed();
            }
            ControlCommand::SetAbMorph(t) => {
                for sub_cmd in self.bank.apply_ab_morph(t) {
                    self.dispatch_command(sub_cmd);
                }
            }
            ControlCommand::SetCable(cable) => {
                let mut found = false;
                for c in &mut self.cables {
                    if c.from_node == cable.from_node
                        && c.from_ch == cable.from_ch
                        && c.to_node == cable.to_node
                        && c.to_ch == cable.to_ch
                    {
                        c.gain = cable.gain;
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.cables.push(cable);
                }
                let _ = self.cmd_tx.push(AudioCommand::SetCable(cable));
            }
            ControlCommand::SetNodeMuted { node, muted } => {
                let idx = node.0 as usize;
                if idx < self.node_muted.len() {
                    self.node_muted[idx] = muted;
                }
                let _ = self.cmd_tx.push(AudioCommand::SetNodeMuted { node, muted });
            }
            ControlCommand::SetNodeLabels {
                node,
                title,
                param_labels,
            } => {
                let idx = node.0 as usize;
                if idx < self.bank.pages.len() {
                    if let Some(t) = title {
                        self.bank.pages[idx].title = t;
                    }
                    if let Some(labels) = param_labels {
                        for (i, lbl) in labels.into_iter().enumerate() {
                            self.bank.pages[idx].slots[i].label = lbl;
                        }
                    }
                }
            }
            ControlCommand::ToggleRecording => {
                if let Some(rec) = self.active_recorder.take() {
                    let _ = self.cmd_tx.push(AudioCommand::SetRecording(false));
                    let (path, frames) = rec.stop();
                    let secs = frames as f32 / self.sample_rate.max(1) as f32;
                    self.push_log(format!("[REC SAVED] {} ({secs:.1}s)", path.display()));
                } else if let Some(rx) = self.rec_rx.take() {
                    match WavRecorder::start(
                        rx,
                        self.sample_rate,
                        std::path::Path::new("recordings"),
                    ) {
                        Ok(rec) => {
                            self.push_log(format!("[REC START] {}", rec.path.display()));
                            self.active_recorder = Some(rec);
                            let _ = self.cmd_tx.push(AudioCommand::SetRecording(true));
                        }
                        Err(e) => self.push_log(format!("[REC ERR] {e:#}")),
                    }
                } else {
                    self.push_log(
                        "[REC] Un seul enregistrement par session (redémarre pour un nouveau WAV)",
                    );
                }
            }
            ControlCommand::SelectPage(idx) => {
                self.bank.select_page(idx);
            }
        }
    }

    fn reload_code_buffer(&mut self, page_idx: usize) {
        if let Some(spec) = self.coordinator.specs().get(page_idx) {
            let path = std::path::PathBuf::from("modules")
                .join(&spec.package_name)
                .join("src/lib.rs");
            self.code_buffer = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| format!("// Impossible de lire {} : {e}", path.display()));
            self.code_loaded_for = page_idx;
        }
    }

    fn save_code_and_rebuild(&mut self, page_idx: usize) {
        if let Some(spec) = self.coordinator.specs().get(page_idx).cloned() {
            let path = std::path::PathBuf::from("modules")
                .join(&spec.package_name)
                .join("src/lib.rs");
            match std::fs::write(&path, &self.code_buffer) {
                Ok(()) => {
                    self.push_log(format!("[EDIT] Sauvegardé : {}", path.display()));
                    self.trigger_cargo_rebuild(Some(spec.node));
                }
                Err(e) => self.push_log(format!("[ERR SAVE] {e}")),
            }
        }
    }

    fn reload_node(&mut self, node: NodeId) {
        match self.coordinator.load_node(node, &mut self.cmd_tx) {
            ReloadEvent::Loaded {
                node,
                generation,
                bytes,
                ..
            } => {
                self.push_log(format!(
                    "[HOT-RELOAD] N{} -> gen #{generation} ({bytes} B)",
                    node.0
                ));
            }
            ReloadEvent::Error { node, message } => {
                self.push_log(format!("[ERR N{}] {message}", node.0));
            }
        }
    }

    fn revert_node(&mut self, node: NodeId) {
        match self.coordinator.revert_node(node, &mut self.cmd_tx) {
            ReloadEvent::Loaded {
                node, generation, ..
            } => {
                self.push_log(format!("[REVERT] N{} -> gen #{generation}", node.0));
            }
            ReloadEvent::Error { node, message } => {
                self.push_log(format!("[REVERT N{}] {message}", node.0));
            }
        }
    }

    fn roll_new_seed(&mut self) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1337, |d| d.subsec_nanos());
        let seed_norm = ((nanos % 997) as f32) / 997.0;
        self.bank.pages[0].slots[3].value = seed_norm;
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 3,
            value: seed_norm,
        });
        self.push_log(format!("[SEED] Nouveau riff (seed={seed_norm:.3})"));
    }

    fn execute_intent(&mut self, raw: &str) {
        let q = raw.trim().to_lowercase();
        if q.is_empty() {
            return;
        }
        self.push_log(format!("[INTENT] > {raw}"));

        if q.contains("seed") || q.contains("random") || q.contains("new") {
            self.roll_new_seed();
        } else if q.contains("auto") {
            self.dispatch_command(ControlCommand::SetAutoArrange(!self.kernel.auto_arrange));
        } else if q.contains("build") || q.contains("monte") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Build));
        } else if q.contains("break") || q.contains("calm") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Break));
        } else if q.contains("dark") || q.contains("sombre") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Darker));
        } else if q.contains("sparse") || q.contains("moins") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Sparser));
        } else if q.contains("energy") || q.contains("drive") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::BoostEnergy));
        } else if q.contains("reset") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Reset));
        } else if q.contains("acid") {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(1),
                param: 0,
                value: 0.05,
            });
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 1,
                value: 0.78,
            });
            self.bank.pages[1].slots[0].value = 0.05;
            self.bank.pages[4].slots[1].value = 0.78;
        } else if q.contains("dub") || q.contains("space") || q.contains("reverb") {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 2,
                value: 0.60,
            });
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 3,
                value: 0.74,
            });
            self.bank.pages[4].slots[2].value = 0.60;
            self.bank.pages[4].slots[3].value = 0.74;
        } else if q.contains("fast") || q.contains("vite") {
            let next = (self.kernel.bpm + 10.0).min(240.0);
            self.dispatch_command(ControlCommand::SetBpm(next));
        } else if q.contains("slow") || q.contains("lent") {
            let next = (self.kernel.bpm - 10.0).max(50.0);
            self.dispatch_command(ControlCommand::SetBpm(next));
        } else if q.contains("quant") {
            self.dispatch_command(ControlCommand::SetQuantizedSwap(!self.quantized_swap));
        } else if q.contains("revert") {
            let active_node = NodeId(self.bank.active_page as u32);
            self.dispatch_command(ControlCommand::RevertModule { node: active_node });
        }
    }

    fn trigger_cargo_rebuild(&mut self, target_node: Option<NodeId>) {
        if self.building {
            return;
        }
        let pkgs: Vec<String> = match target_node {
            Some(id) => self
                .coordinator
                .specs()
                .iter()
                .find(|s| s.node == id)
                .map(|s| vec![s.package_name.clone()])
                .unwrap_or_default(),
            None => self
                .coordinator
                .specs()
                .iter()
                .map(|s| s.package_name.clone())
                .collect(),
        };
        if pkgs.is_empty() {
            return;
        }

        self.building = true;
        self.push_log(format!("[BUILD] {}...", pkgs.join(", ")));
        let (tx, rx) = mpsc::channel();
        self.build_rx = Some(rx);

        thread::spawn(move || {
            let mut args = vec!["build".to_string()];
            for p in &pkgs {
                args.push("-p".to_string());
                args.push(p.clone());
            }
            args.push("--target".to_string());
            args.push("wasm32-unknown-unknown".to_string());
            args.push("--release".to_string());

            let output = Command::new("cargo").args(&args).output();
            let msg = match output {
                Ok(out) if out.status.success() => {
                    format!("[BUILD OK] {}", pkgs.join(", "))
                }
                Ok(out) => format!(
                    "[BUILD ERR] {}",
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("erreur")
                ),
                Err(e) => format!("[BUILD ERR] {e}"),
            };
            let _ = tx.send((target_node, msg));
        });
    }

    fn poll_runtime(&mut self) {
        let _ = drain_trash(&mut self.trash_rx);

        while let Ok(block) = self.telem_rx.pop() {
            for &s in &block.samples[..block.valid_len] {
                if self.scope_buf.len() >= SCOPE_HISTORY {
                    self.scope_buf.pop_front();
                }
                self.scope_buf.push_back(s);
            }
            self.gate_decim += 1;
            if self.gate_decim >= 6 {
                self.gate_decim = 0;
                if self.gate_history.len() >= GATE_HISTORY {
                    self.gate_history.pop_front();
                }
                self.gate_history.push_back(block.gate_lanes);

                let rms_db = if block.rms > 1e-5 {
                    (20.0 * block.rms.log10()).clamp(-54.0, 0.0)
                } else {
                    -54.0
                };
                if self.lufs_history.len() >= LUFS_HISTORY {
                    self.lufs_history.pop_front();
                }
                self.lufs_history.push_back(rms_db);
            }
            let st = (block.step_16 as usize) & 15;
            self.step_energy[st] = self.step_energy[st].max(block.gate_lanes[0]);
            self.last_telem = block;
        }

        compute_spectrum_32(&self.scope_buf, 48_000.0, &mut self.spec_bands);
        for (p, &b) in self.spec_peaks.iter_mut().zip(self.spec_bands.iter()) {
            *p = if b > *p { b } else { (*p - 0.008).max(0.0) };
        }
        for e in &mut self.step_energy {
            *e *= 0.992;
        }

        if let Some(vals) = self.kernel.tick_auto_arrange(self.last_telem.bar_index) {
            for (i, v) in vals.into_iter().enumerate() {
                self.bank.sync_macro(i as u8, v);
                self.coordinator.set_cached_macro(i as u8, v);
                let _ = self.cmd_tx.push(AudioCommand::SetMacro {
                    index: i as u8,
                    value: v,
                });
            }
        }

        while let Ok(node_id) = self.watcher_rx.try_recv() {
            self.reload_node(node_id);
        }

        // Drainer les commandes arrivant des agents IA via MCP (même bus unifié)
        let mut mcp_cmds = Vec::new();
        while let Ok(cmd) = self.mcp_cmd_rx.try_recv() {
            mcp_cmds.push(cmd);
        }
        for cmd in mcp_cmds {
            self.push_log(format!("[MCP] {:?}", cmd));
            self.dispatch_command(cmd);
        }

        // Publier le LiveSnapshot pour les lectures MCP (`graph_inspect` / `telemetry_read`)
        if let Ok(mut snap) = self.mcp_snapshot.try_write() {
            let peak_db = if self.last_telem.peak > 1e-6 {
                20.0 * self.last_telem.peak.log10()
            } else {
                -96.0
            };
            let rms_db = if self.last_telem.rms > 1e-6 {
                20.0 * self.last_telem.rms.log10()
            } else {
                -96.0
            };
            let mut spec8 = [0.0f32; 8];
            for (i, out) in spec8.iter_mut().enumerate() {
                *out = 0.25
                    * (self.spec_bands[i * 4]
                        + self.spec_bands[i * 4 + 1]
                        + self.spec_bands[i * 4 + 2]
                        + self.spec_bands[i * 4 + 3]);
            }
            let nodes = self
                .coordinator
                .specs()
                .iter()
                .enumerate()
                .map(|(i, spec)| {
                    let idx = spec.node.0 as usize;
                    let page = &self.bank.pages[i];
                    NodeSnapshot {
                        id: spec.node.0,
                        title: page.title.clone(),
                        package: spec.package_name.clone(),
                        generation: self.last_telem.node_generations[idx],
                        peak: self.last_telem.node_peaks[idx],
                        params: (0..4)
                            .map(|p| ParamSnapshot {
                                index: p as u32,
                                label: page.slots[p].label.clone(),
                                value: page.slots[p].value,
                            })
                            .collect(),
                    }
                })
                .collect();

            *snap = LiveSnapshot {
                playing: self.kernel.playing,
                bpm: self.kernel.bpm,
                auto_arrange: self.kernel.auto_arrange,
                quantized_swap: self.quantized_swap,
                active_section: self.kernel.active_section.clone(),
                bar_index: self.last_telem.bar_index,
                step_16: self.last_telem.step_16,
                macros: [
                    self.kernel.macros.energy,
                    self.kernel.macros.density,
                    self.kernel.macros.tension,
                    self.kernel.macros.morph,
                ],
                ab_morph: self.bank.ab_morph,
                peak: self.last_telem.peak,
                rms: self.last_telem.rms,
                peak_db,
                rms_db,
                limiter_active: self.last_telem.limiter_active,
                gate_lanes: self.last_telem.gate_lanes,
                spectrum_8: spec8,
                nodes,
            };
        }

        if let Some(rx) = self.build_rx.as_ref()
            && let Ok((target_node, msg)) = rx.try_recv()
        {
            self.building = false;
            self.build_rx = None;
            self.push_log(msg);
            match target_node {
                Some(id) => self.reload_node(id),
                None => {
                    let ids: Vec<NodeId> =
                        self.coordinator.specs().iter().map(|s| s.node).collect();
                    for id in ids {
                        self.reload_node(id);
                    }
                }
            }
        }
    }
}

impl Drop for LeVigilantApp {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl eframe::App for LeVigilantApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_runtime();
        ctx.request_repaint();

        let _feedback = SurfaceFeedback::from_bank(
            &self.bank,
            &self.kernel,
            self.last_telem.peak,
            self.last_telem.gate_lanes,
        );

        // ============================================================
        // ZONE 1 : TOP BAR ÉPURÉE
        // ============================================================
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let (led_rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                let pulse = (1.0 - self.last_telem.beat_phase).powf(2.5);
                let led_col = if self.kernel.playing {
                    Color32::from_rgba_unmultiplied(
                        NEON_MINT.r(),
                        NEON_MINT.g(),
                        NEON_MINT.b(),
                        (80.0 + pulse * 175.0) as u8,
                    )
                } else {
                    Color32::from_rgb(55, 68, 82)
                };
                ui.painter().circle_filled(led_rect.center(), 5.0, led_col);

                ui.label(
                    RichText::new("LE VIGILANT")
                        .strong()
                        .size(16.0)
                        .color(NEON_MINT),
                );
                ui.label(
                    RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .monospace()
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                ui.separator();

                let play_text = if self.kernel.playing {
                    RichText::new("■ STOP").strong().color(ALERT_RED)
                } else {
                    RichText::new("▶ PLAY").strong().color(NEON_MINT)
                };
                if ui.button(play_text).clicked() {
                    self.dispatch_command(ControlCommand::SetPlaying(!self.kernel.playing));
                }

                let is_rec = self.active_recorder.is_some();
                let rec_txt = if is_rec {
                    RichText::new("● REC").strong().color(ALERT_RED)
                } else {
                    RichText::new("● REC").color(TEXT_MUTED)
                };
                if ui.selectable_label(is_rec, rec_txt).clicked() {
                    self.dispatch_command(ControlCommand::ToggleRecording);
                }

                let mut bpm = self.kernel.bpm;
                if ui
                    .add(
                        egui::DragValue::new(&mut bpm)
                            .range(30.0..=280.0)
                            .speed(0.5)
                            .suffix(" BPM"),
                    )
                    .changed()
                {
                    self.dispatch_command(ControlCommand::SetBpm(bpm));
                }

                ui.separator();
                let sec_txt = format!(
                    "{}  BAR {:02}",
                    self.kernel.active_section,
                    self.last_telem.bar_index + 1
                );
                let auto_col = if self.kernel.auto_arrange {
                    NEON_MINT
                } else {
                    AMBER_GOLD
                };
                if ui
                    .selectable_label(
                        self.kernel.auto_arrange,
                        RichText::new(sec_txt).monospace().strong().color(auto_col),
                    )
                    .on_hover_text("Cliquer pour activer/désactiver l'Auto-Arrangeur")
                    .clicked()
                {
                    self.dispatch_command(ControlCommand::SetAutoArrange(
                        !self.kernel.auto_arrange,
                    ));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reqs = self.mcp_requests.load(Ordering::Relaxed);
                    let mcp_txt = format!("MCP {} ({reqs})", self.mcp_addr);
                    ui.label(
                        RichText::new(mcp_txt)
                            .monospace()
                            .size(10.5)
                            .color(if reqs > 0 { NEON_CYAN } else { TEXT_MUTED }),
                    )
                    .on_hover_text(format!(
                        "Serveur MCP actif sur http://{}/mcp",
                        self.mcp_addr
                    ));
                    if ui.selectable_label(self.show_logs, "LOGS").clicked() {
                        self.show_logs = !self.show_logs;
                    }
                    let q_txt = if self.quantized_swap {
                        "QUANT: BEAT"
                    } else {
                        "QUANT: OFF"
                    };
                    if ui
                        .selectable_label(
                            self.quantized_swap,
                            RichText::new(q_txt).monospace().size(10.5),
                        )
                        .clicked()
                    {
                        self.dispatch_command(ControlCommand::SetQuantizedSwap(
                            !self.quantized_swap,
                        ));
                    }
                    if ui
                        .button(
                            RichText::new("🎲 NEW SEED")
                                .monospace()
                                .strong()
                                .color(NEON_MAGENTA),
                        )
                        .clicked()
                    {
                        self.roll_new_seed();
                    }
                });
            });
            ui.add_space(5.0);
        });

        // ============================================================
        // BARRE BASSE DISCRÈTE : INTENT + STATUT AUDIO
        // ============================================================
        egui::TopBottomPanel::bottom("bottom_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("INTENT >")
                        .monospace()
                        .strong()
                        .color(NEON_MINT),
                );
                let resp = ui.add_sized(
                    Vec2::new(360.0, 22.0),
                    egui::TextEdit::singleline(&mut self.intent_input)
                        .hint_text("seed, acid, dub, build, break, darker, faster, auto..."),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let cmd_str = std::mem::take(&mut self.intent_input);
                    self.execute_intent(&cmd_str);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(&self.audio_status)
                            .monospace()
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                });
            });
            ui.add_space(4.0);
        });

        // ============================================================
        // ZONE 2 & 3 : COCKPIT CENTRAL AÉRÉ
        // ============================================================
        egui::CentralPanel::default().show(ctx, |ui| {
            let avail_w = ui.available_width();
            let left_w = (avail_w * 0.56).max(360.0);
            let right_w = (avail_w - left_w - 18.0).max(320.0);

            // --- ZONE 2 : 2 COLONNES RESPIRANTES ---
            ui.horizontal_top(|ui| {
                // COLONNE GAUCHE : VISUALISEUR HD (2 instruments propres) + CTRL 16
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                self.telem_tab == TelemetryTab::Audio,
                                RichText::new("AUDIO // SCOPE + SPECTRUM")
                                    .monospace()
                                    .size(11.0),
                            )
                            .clicked()
                        {
                            self.telem_tab = TelemetryTab::Audio;
                        }
                        if ui
                            .selectable_label(
                                self.telem_tab == TelemetryTab::Logic,
                                RichText::new("LOGIC // GATES + LOUDNESS")
                                    .monospace()
                                    .size(11.0),
                            )
                            .clicked()
                        {
                            self.telem_tab = TelemetryTab::Logic;
                        }
                        if ui
                            .selectable_label(
                                self.telem_tab == TelemetryTab::Patch,
                                RichText::new("PATCH // CABLES & CODE")
                                    .monospace()
                                    .size(11.0),
                            )
                            .clicked()
                        {
                            self.telem_tab = TelemetryTab::Patch;
                            self.reload_code_buffer(self.bank.active_page);
                        }
                    });
                    ui.add_space(6.0);

                    let probe_label = match self.probe_node {
                        Some(id) => format!("PROBE N{}", id.0),
                        None => "MASTER L/R".to_string(),
                    };

                    match self.telem_tab {
                        TelemetryTab::Audio => {
                            draw_phosphor_scope(
                                ui,
                                ScopeView {
                                    width: left_w,
                                    scope_buf: &self.scope_buf,
                                    scope_window: SCOPE_WINDOW,
                                    probe_label: &probe_label,
                                    peak: self.last_telem.peak,
                                    rms: self.last_telem.rms,
                                    limiter_active: self.last_telem.limiter_active,
                                },
                            );
                            ui.add_space(8.0);
                            draw_spectrum_32(ui, left_w, &self.spec_bands, &self.spec_peaks);
                        }
                        TelemetryTab::Logic => {
                            draw_gate_matrix(ui, left_w, &self.gate_history);
                            ui.add_space(8.0);
                            draw_loudness_curve(ui, left_w, &self.lufs_history);
                        }
                        TelemetryTab::Patch => {
                            if self.code_loaded_for != self.bank.active_page {
                                self.reload_code_buffer(self.bank.active_page);
                            }
                            let mut cable_updates = Vec::new();
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(7, 11, 15))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("ACTIVE DAG CABLES (AUDIO / CV / GATE)")
                                            .monospace()
                                            .size(10.0)
                                            .color(NEON_CYAN),
                                    );
                                    egui::ScrollArea::vertical()
                                        .id_salt("cables_scroll")
                                        .max_height(96.0)
                                        .show(ui, |ui| {
                                            for c in &self.cables {
                                                let mut g = c.gain;
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "N{}:ch{}  ──►  N{}:ch{}",
                                                            c.from_node,
                                                            c.from_ch,
                                                            c.to_node,
                                                            c.to_ch
                                                        ))
                                                        .monospace()
                                                        .size(10.5),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(&mut g, 0.0..=1.5)
                                                                .fixed_decimals(2),
                                                        )
                                                        .changed()
                                                    {
                                                        let mut updated = *c;
                                                        updated.gain = g;
                                                        cable_updates.push(updated);
                                                    }
                                                });
                                            }
                                        });
                                });
                            for c in cable_updates {
                                self.dispatch_command(ControlCommand::SetCable(c));
                            }

                            ui.add_space(6.0);

                            let active_p = self.bank.active_page;
                            let pkg_label = self
                                .coordinator
                                .specs()
                                .get(active_p)
                                .map(|s| format!("modules/{}/src/lib.rs", s.package_name))
                                .unwrap_or_default();

                            let mut do_save = false;
                            let mut do_reload_disk = false;
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(7, 11, 15))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(pkg_label)
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_MINT),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add_enabled(
                                                        !self.building,
                                                        egui::Button::new("💾 Save & Hot-Reload"),
                                                    )
                                                    .clicked()
                                                {
                                                    do_save = true;
                                                }
                                                if ui.small_button("↻ Disk").clicked() {
                                                    do_reload_disk = true;
                                                }
                                            },
                                        );
                                    });
                                    egui::ScrollArea::vertical()
                                        .id_salt("code_scroll")
                                        .max_height(132.0)
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(&mut self.code_buffer)
                                                    .font(egui::TextStyle::Monospace)
                                                    .desired_width(f32::INFINITY)
                                                    .code_editor(),
                                            );
                                        });
                                });
                            if do_save {
                                self.save_code_and_rebuild(active_p);
                            }
                            if do_reload_disk {
                                self.reload_code_buffer(active_p);
                            }
                        }
                    }

                    ui.add_space(8.0);
                    draw_step_counter_16(ui, left_w, self.last_telem.step_16, &self.step_energy);
                });

                ui.add_space(16.0);

                // COLONNE DROITE : PERFORMANCE DECK (4 MACROS + PADS + MORPH A/B)
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.label(
                        RichText::new("KERNEL // MACROS PERFORMANCE")
                            .monospace()
                            .strong()
                            .color(AMBER_GOLD),
                    );
                    ui.add_space(6.0);

                    let mut macro_cmds = Vec::new();
                    ui.horizontal(|ui| {
                        let page = self.bank.current_mut();
                        for i in 4..8 {
                            let slot = &mut page.slots[i];
                            let mut v = slot.value;
                            if draw_rotary_encoder(
                                ui,
                                i + 1,
                                &slot.label,
                                &mut v,
                                slot.default_value,
                                AMBER_GOLD,
                            ) {
                                slot.value = v;
                                if let Some(cmd) = slot.command_for_value(v) {
                                    macro_cmds.push(cmd);
                                }
                            }
                        }
                    });
                    for cmd in macro_cmds {
                        self.dispatch_command(cmd);
                    }

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("GESTES SÉMANTIQUES")
                            .monospace()
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);

                    let actions = [
                        SemanticAction::BoostEnergy,
                        SemanticAction::Darker,
                        SemanticAction::Sparser,
                        SemanticAction::Build,
                        SemanticAction::Break,
                        SemanticAction::Reset,
                    ];
                    let mut triggered = None;
                    egui::Grid::new("semantic_pads_clean")
                        .num_columns(3)
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            let pad_w = ((right_w - 24.0) / 3.0).max(96.0);
                            for (i, &act) in actions.iter().enumerate() {
                                if ui
                                    .add_sized(
                                        Vec2::new(pad_w, 30.0),
                                        egui::Button::new(
                                            RichText::new(act.label()).monospace().strong(),
                                        ),
                                    )
                                    .clicked()
                                {
                                    triggered = Some(act);
                                }
                                if i == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                    if let Some(act) = triggered {
                        self.dispatch_command(ControlCommand::ApplySemantic(act));
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("MORPH A ↔ B")
                                .monospace()
                                .strong()
                                .color(NEON_MAGENTA),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("STORE B").clicked() {
                                self.bank.store_snapshot_b();
                                self.push_log("[SNAP] B mémorisé");
                            }
                            if ui.small_button("STORE A").clicked() {
                                self.bank.store_snapshot_a();
                                self.push_log("[SNAP] A mémorisé");
                            }
                        });
                    });
                    let mut morph_t = self.bank.ab_morph;
                    if ui
                        .add_sized(
                            Vec2::new(right_w - 8.0, 22.0),
                            egui::Slider::new(&mut morph_t, 0.0..=1.0).show_value(true),
                        )
                        .changed()
                    {
                        for cmd in self.bank.apply_ab_morph(morph_t) {
                            self.dispatch_command(cmd);
                        }
                    }
                });
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);

            // --- ZONE 3 : CHAÎNE DE SIGNAL COMPACTE + INSPECTEUR DU NŒUD ACTIF ---
            let specs_snapshot: Vec<(NodeId, String, bool)> = self
                .coordinator
                .specs()
                .iter()
                .map(|s| {
                    (
                        s.node,
                        s.package_name.clone(),
                        self.coordinator.can_revert(s.node),
                    )
                })
                .collect();

            let mut page_req = None;
            let mut mute_req: Option<(NodeId, bool)> = None;
            let node_colors = [
                NEON_CYAN,
                NEON_MINT,
                Color32::from_rgb(145, 130, 255),
                NEON_MAGENTA,
                AMBER_GOLD,
            ];

            ui.horizontal(|ui| {
                for (i, (node_id, _pkg, _)) in specs_snapshot.iter().enumerate() {
                    let idx = node_id.0 as usize;
                    let selected = self.bank.active_page == i;
                    let is_muted = self.node_muted[idx];
                    let peak = self.last_telem.node_peaks[idx];
                    let gen_num = self.last_telem.node_generations[idx];
                    let accent = if is_muted {
                        ALERT_RED
                    } else {
                        node_colors[i % node_colors.len()]
                    };
                    let title = &self.bank.pages[i].title;

                    egui::Frame::group(ui.style())
                        .fill(if selected {
                            Color32::from_rgb(20, 31, 43)
                        } else {
                            PANEL_DARK
                        })
                        .stroke(egui::Stroke::new(
                            if selected { 1.5 } else { 1.0 },
                            if selected { accent } else { BORDER_SUBTLE },
                        ))
                        .show(ui, |ui| {
                            ui.set_min_width(146.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            selected,
                                            RichText::new(title)
                                                .monospace()
                                                .strong()
                                                .size(11.0)
                                                .color(accent),
                                        )
                                        .clicked()
                                    {
                                        page_req = Some(i);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let m_txt = RichText::new("M")
                                                .monospace()
                                                .strong()
                                                .size(10.0)
                                                .color(if is_muted {
                                                    ALERT_RED
                                                } else {
                                                    TEXT_MUTED
                                                });
                                            if ui
                                                .selectable_label(is_muted, m_txt)
                                                .on_hover_text("Mute / Unmute node")
                                                .clicked()
                                            {
                                                mute_req = Some((*node_id, !is_muted));
                                            }
                                            ui.label(
                                                RichText::new(format!("#{gen_num}"))
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                let (vu_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(136.0, 3.5),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    vu_rect,
                                    2.0,
                                    Color32::from_rgb(10, 15, 21),
                                );
                                let fill = Rect::from_min_size(
                                    vu_rect.min,
                                    Vec2::new(vu_rect.width() * peak.clamp(0.0, 1.0), 3.5),
                                );
                                ui.painter().rect_filled(fill, 2.0, accent);
                            });
                        });

                    if i + 1 < specs_snapshot.len() {
                        draw_cable_connector(ui, peak, accent);
                    }
                }
            });
            if let Some(p) = page_req {
                self.dispatch_command(ControlCommand::SelectPage(p));
            }
            if let Some((node, muted)) = mute_req {
                self.dispatch_command(ControlCommand::SetNodeMuted { node, muted });
            }

            ui.add_space(10.0);

            // INSPECTEUR DU NŒUD SÉLECTIONNÉ : 4 ENCODEURS + ACTIONS WASM
            let active_idx = self.bank.active_page;
            let active_node = NodeId(active_idx as u32);
            let active_accent = node_colors[active_idx % node_colors.len()];
            let can_rev = self.coordinator.can_revert(active_node);
            let probed = self.probe_node == Some(active_node);

            let mut node_cmds = Vec::new();
            let mut do_rebuild = false;
            let mut do_reload = false;
            let mut do_revert = false;
            let mut do_probe = None;

            egui::Frame::group(ui.style())
                .fill(PANEL_DARK)
                .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // 4 Encodeurs rotatifs du module actif
                        let page = self.bank.current_mut();
                        for i in 0..4 {
                            let slot = &mut page.slots[i];
                            let mut v = slot.value;
                            if draw_rotary_encoder(
                                ui,
                                i + 1,
                                &slot.label,
                                &mut v,
                                slot.default_value,
                                active_accent,
                            ) {
                                slot.value = v;
                                if let Some(cmd) = slot.command_for_value(v) {
                                    node_cmds.push(cmd);
                                }
                            }
                        }

                        ui.add_space(16.0);
                        ui.separator();
                        ui.add_space(12.0);

                        // Actions WASM du nœud sélectionné
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("MODULE WASM // {}", page.title))
                                    .monospace()
                                    .strong()
                                    .color(active_accent),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.building,
                                        egui::Button::new("⚡ Rebuild & Swap"),
                                    )
                                    .clicked()
                                {
                                    do_rebuild = true;
                                }
                                if ui.button("Reload .wasm").clicked() {
                                    do_reload = true;
                                }
                                if ui
                                    .add_enabled(can_rev, egui::Button::new("↺ Revert"))
                                    .clicked()
                                {
                                    do_revert = true;
                                }
                                if ui.selectable_label(probed, "PROBE SCOPE").clicked() {
                                    do_probe = Some(if probed { None } else { Some(active_node) });
                                }
                            });
                        });
                    });
                });

            for cmd in node_cmds {
                self.dispatch_command(cmd);
            }
            if do_rebuild {
                self.trigger_cargo_rebuild(Some(active_node));
            }
            if do_reload {
                self.reload_node(active_node);
            }
            if do_revert {
                self.dispatch_command(ControlCommand::RevertModule { node: active_node });
            }
            if let Some(opt) = do_probe {
                self.dispatch_command(ControlCommand::SetProbeNode(opt));
            }

            // Tiroir LOGS optionnel (replié par défaut)
            if self.show_logs {
                ui.add_space(8.0);
                egui::Frame::group(ui.style())
                    .fill(Color32::from_rgb(7, 11, 15))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(80.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for line in &self.logs {
                                    ui.label(
                                        RichText::new(line)
                                            .monospace()
                                            .size(10.5)
                                            .color(Color32::from_rgb(170, 195, 215)),
                                    );
                                }
                            });
                    });
            }
        });
    }
}

/// Lance la fenêtre cockpit `eframe` sur backend GPU `wgpu`.
pub fn run_cockpit(init: CockpitInit) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("LeVigilant — Modular WASM Instrument")
            .with_inner_size([1060.0, 670.0]),
        ..Default::default()
    };

    eframe::run_native(
        "LeVigilant",
        options,
        Box::new(move |cc| {
            apply_cyber_theme(&cc.egui_ctx);
            Ok(Box::new(LeVigilantApp::new(init)))
        }),
    )
}
