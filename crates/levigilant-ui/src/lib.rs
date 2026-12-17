//! Cockpit temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Edition Sentinel :
//! - Timeline de sections Kernel (`INTRO` -> `FILLING UP` -> `CARRY` -> `BREAK` -> `DROP`) + `AUTO-ARRANGE`.
//! - Compteur 16 pas live (`CTRL COUNTER`) + Rack DAG 5 nœuds avec câbles lumineux animés.
//! - Quad-télémétrie temps réel : Oscilloscope phosphore + Spectre 32 bandes + Matrice de gates + Courbe Loudness/RMS.
//! - Encodeurs rotatifs vectoriels 8-slots (alignés M-VAVE FM-1) + Pads sémantiques + Morph A ↔ B + Barre `INTENT >`.

mod widgets;

use std::collections::VecDeque;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;

use eframe::egui;
use egui::{Color32, Rect, RichText, Vec2};
use levigilant_abi::ABI_VERSION;
use levigilant_control::{ControlBank, ControlCommand, SurfaceFeedback};
use levigilant_engine::{
    AudioCommand, HotReloadCoordinator, NodeId, ReloadEvent, TelemetryBlock, WasmNode, drain_trash,
};
use levigilant_kernel::{ARRANGEMENT_SECTIONS, KernelState, SemanticAction};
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

/// État partagé fourni au cockpit UI au démarrage.
pub struct CockpitInit {
    pub cmd_tx: Producer<AudioCommand>,
    pub trash_rx: Consumer<Box<WasmNode>>,
    pub telem_rx: Consumer<TelemetryBlock>,
    pub watcher_rx: mpsc::Receiver<NodeId>,
    pub coordinator: HotReloadCoordinator,
    pub audio_status: String,
    pub stop_flag: Arc<AtomicBool>,
}

pub struct LeVigilantApp {
    cmd_tx: Producer<AudioCommand>,
    trash_rx: Consumer<Box<WasmNode>>,
    telem_rx: Consumer<TelemetryBlock>,
    watcher_rx: mpsc::Receiver<NodeId>,
    coordinator: HotReloadCoordinator,
    stop_flag: Arc<AtomicBool>,

    kernel: KernelState,
    bank: ControlBank,
    audio_status: String,
    quantized_swap: bool,
    probe_node: Option<NodeId>,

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
        logs.push_back(
            "Protection active : Double DC-Blocker + Soft Limiter (-1 dBFS)".to_string(),
        );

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
            watcher_rx: init.watcher_rx,
            coordinator: init.coordinator,
            stop_flag: init.stop_flag,
            kernel,
            bank: ControlBank::default_phase2(),
            audio_status: init.audio_status,
            quantized_swap: false,
            probe_node: None,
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
                self.push_log(if q {
                    "[SYNC] Hot-reload quantifié au temps fort ACTIVÉ"
                } else {
                    "[SYNC] Hot-reload immédiat (crossfade 256 samples)"
                });
            }
            ControlCommand::SetAutoArrange(auto) => {
                self.kernel.auto_arrange = auto;
                self.push_log(if auto {
                    "[KERNEL] Auto-Arrangeur ACTIVÉ (INTRO -> FILLING UP -> CARRY -> BREAK -> DROP)"
                } else {
                    "[KERNEL] Auto-Arrangeur en mode MANUEL"
                });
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
                    "[KERNEL] {} -> section '{}' (manuel)",
                    action.label(),
                    self.kernel.active_section
                ));
            }
            ControlCommand::SelectPage(idx) => {
                self.bank.select_page(idx);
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
                let mode = if self.quantized_swap {
                    "armé sur prochain temps"
                } else {
                    "swap sans clic"
                };
                self.push_log(format!(
                    "[HOT-RELOAD] N{} ({mode}) -> gen #{generation} ({bytes} B)",
                    node.0
                ));
            }
            ReloadEvent::Error { node, message } => {
                self.push_log(format!("[ERREUR RELOAD N{}] {message}", node.0));
            }
        }
    }

    fn revert_node(&mut self, node: NodeId) {
        match self.coordinator.revert_node(node, &mut self.cmd_tx) {
            ReloadEvent::Loaded {
                node,
                generation,
                bytes,
                ..
            } => {
                self.push_log(format!(
                    "[REVERT] N{} retour génération précédente -> gen #{generation} ({bytes} B)",
                    node.0
                ));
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
        self.push_log(format!(
            "[SEED] Nouveau motif génératif généré (seed={seed_norm:.3})"
        ));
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
        } else if q.contains("build") || q.contains("monte") || q.contains("fill") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Build));
        } else if q.contains("break") || q.contains("calm") || q.contains("pose") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Break));
        } else if q.contains("dark") || q.contains("sombre") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Darker));
        } else if q.contains("sparse") || q.contains("aere") || q.contains("moins") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Sparser));
        } else if q.contains("energy") || q.contains("plus") || q.contains("drive") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::BoostEnergy));
        } else if q.contains("reset") {
            self.dispatch_command(ControlCommand::ApplySemantic(SemanticAction::Reset));
        } else if q.contains("acid") {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 1,
                value: 0.84,
            });
            self.bank.pages[4].slots[1].value = 0.84;
            self.push_log("[INTENT] DUB-SPACE en mode ACID (RESO 84%)");
        } else if q.contains("dub") || q.contains("space") || q.contains("reverb") {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 2,
                value: 0.62,
            });
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 3,
                value: 0.78,
            });
            self.bank.pages[4].slots[2].value = 0.62;
            self.bank.pages[4].slots[3].value = 0.78;
            self.push_log("[INTENT] DUB-SPACE grand large (DLY 62%, REVERB 78%)");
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
        } else {
            self.push_log(
                "[INTENT] Mots-clés : seed, auto, build, break, darker, sparser, energy, acid, dub, faster, slower, quant, revert, reset",
            );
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
        self.push_log(format!("[BUILD] wasm32 release : {}...", pkgs.join(", ")));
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
                    format!("[BUILD OK] {} recompilé(s).", pkgs.join(", "))
                }
                Ok(out) => format!(
                    "[BUILD ÉCHOUÉ] {}",
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("erreur")
                ),
                Err(e) => format!("[BUILD ÉCHOUÉ] {e}"),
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

        // 1. TOP COMMAND BAR
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(3.0);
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
                    RichText::new(format!("ABI v{ABI_VERSION}"))
                        .monospace()
                        .size(11.0)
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

                ui.label(RichText::new("BPM").monospace().color(TEXT_MUTED));
                let mut bpm = self.kernel.bpm;
                if ui
                    .add(
                        egui::DragValue::new(&mut bpm)
                            .range(30.0..=280.0)
                            .speed(0.5),
                    )
                    .changed()
                {
                    self.dispatch_command(ControlCommand::SetBpm(bpm));
                }

                ui.separator();
                let auto_lbl = if self.kernel.auto_arrange {
                    RichText::new("AUTO-ARRANGE: ON")
                        .monospace()
                        .strong()
                        .color(NEON_MINT)
                } else {
                    RichText::new("AUTO-ARRANGE: OFF")
                        .monospace()
                        .color(TEXT_MUTED)
                };
                if ui
                    .selectable_label(self.kernel.auto_arrange, auto_lbl)
                    .clicked()
                {
                    self.dispatch_command(ControlCommand::SetAutoArrange(
                        !self.kernel.auto_arrange,
                    ));
                }

                ui.label(
                    RichText::new(format!(
                        "BAR {:02} | {}",
                        self.last_telem.bar_index + 1,
                        self.kernel.active_section
                    ))
                    .monospace()
                    .strong()
                    .color(AMBER_GOLD),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!self.building, egui::Button::new("⚡ Rebuild ALL"))
                        .clicked()
                    {
                        self.trigger_cargo_rebuild(None);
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
                    let q_label = if self.quantized_swap {
                        RichText::new("QUANT: BEAT").monospace().color(NEON_MINT)
                    } else {
                        RichText::new("QUANT: INSTANT")
                            .monospace()
                            .color(TEXT_MUTED)
                    };
                    if ui.selectable_label(self.quantized_swap, q_label).clicked() {
                        self.dispatch_command(ControlCommand::SetQuantizedSwap(
                            !self.quantized_swap,
                        ));
                    }
                });
            });
            ui.add_space(3.0);
        });

        // 2. BOTTOM STATUS + INTENT BAR
        egui::TopBottomPanel::bottom("bottom_intent_bar").show(ctx, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("INTENT >")
                        .monospace()
                        .strong()
                        .color(NEON_MINT),
                );
                let resp = ui.add_sized(
                    Vec2::new(380.0, 22.0),
                    egui::TextEdit::singleline(&mut self.intent_input).hint_text(
                        "seed, auto, build, break, darker, acid, dub, faster, revert...",
                    ),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let cmd_str = std::mem::take(&mut self.intent_input);
                    self.execute_intent(&cmd_str);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("AUDIO: {}", self.audio_status))
                            .monospace()
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                });
            });
            ui.add_space(3.0);
        });

        // 3. CENTRAL COCKPIT
        egui::CentralPanel::default().show(ctx, |ui| {
            // --- A0. KERNEL SECTION TIMELINE + 16-STEP CTRL COUNTER ---
            ui.horizontal(|ui| {
                for (i, sec) in ARRANGEMENT_SECTIONS.iter().enumerate() {
                    let active = self.kernel.auto_arrange && self.kernel.section_index == i;
                    let col = if active { NEON_MINT } else { TEXT_MUTED };
                    let txt = if active {
                        format!(
                            "▶ {} ({}/{})",
                            sec.name,
                            self.kernel.bar_in_section + 1,
                            sec.bars
                        )
                    } else {
                        format!("{} ({}b)", sec.name, sec.bars)
                    };
                    egui::Frame::group(ui.style())
                        .fill(if active {
                            Color32::from_rgba_unmultiplied(59, 245, 192, 28)
                        } else {
                            PANEL_DARK
                        })
                        .stroke(egui::Stroke::new(
                            if active { 1.2 } else { 1.0 },
                            if active { NEON_MINT } else { BORDER_SUBTLE },
                        ))
                        .show(ui, |ui| {
                            ui.label(RichText::new(txt).monospace().size(10.5).color(col));
                        });
                }
            });
            ui.add_space(4.0);
            draw_step_counter_16(
                ui,
                ui.available_width(),
                self.last_telem.step_16,
                &self.step_energy,
            );
            ui.add_space(6.0);

            // --- A. VISUAL DAG PATCHBAY (5 NŒUDS) ---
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

            let mut rebuild_req: Option<NodeId> = None;
            let mut reload_req: Option<NodeId> = None;
            let mut revert_req: Option<NodeId> = None;
            let mut page_req: Option<usize> = None;
            let mut probe_req: Option<Option<NodeId>> = None;

            ui.horizontal(|ui| {
                let node_colors = [
                    NEON_CYAN,
                    NEON_MINT,
                    Color32::from_rgb(145, 130, 255),
                    NEON_MAGENTA,
                    AMBER_GOLD,
                ];
                for (i, (node_id, pkg_name, can_rev)) in specs_snapshot.iter().enumerate() {
                    let idx = node_id.0 as usize;
                    let gen_num = self.last_telem.node_generations[idx];
                    let pending = self.last_telem.node_pending_swap[idx];
                    let peak = self.last_telem.node_peaks[idx];
                    let selected = self.bank.active_page == i;
                    let probed = self.probe_node == Some(*node_id);
                    let accent = node_colors[i % node_colors.len()];

                    egui::Frame::group(ui.style())
                        .fill(if selected {
                            Color32::from_rgb(17, 26, 36)
                        } else {
                            PANEL_DARK
                        })
                        .stroke(egui::Stroke::new(
                            if selected { 1.4 } else { 1.0 },
                            if selected { accent } else { BORDER_SUBTLE },
                        ))
                        .show(ui, |ui| {
                            ui.set_min_width(184.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            selected,
                                            RichText::new(format!(
                                                "N{} {}",
                                                idx,
                                                pkg_name.to_uppercase()
                                            ))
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
                                            let gen_txt = if pending {
                                                format!("ARM->#{}", gen_num + 1)
                                            } else {
                                                format!("#{gen_num}")
                                            };
                                            ui.label(
                                                RichText::new(gen_txt)
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(if pending {
                                                        NEON_MAGENTA
                                                    } else {
                                                        AMBER_GOLD
                                                    }),
                                            );
                                        },
                                    );
                                });

                                let (vu_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(178.0, 4.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    vu_rect,
                                    2.0,
                                    Color32::from_rgb(10, 15, 21),
                                );
                                let fill = Rect::from_min_size(
                                    vu_rect.min,
                                    Vec2::new(vu_rect.width() * peak.clamp(0.0, 1.0), 4.0),
                                );
                                ui.painter().rect_filled(fill, 2.0, accent);

                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(!self.building, egui::Button::new("Build"))
                                        .clicked()
                                    {
                                        rebuild_req = Some(*node_id);
                                    }
                                    if ui.button("Load").clicked() {
                                        reload_req = Some(*node_id);
                                    }
                                    if ui
                                        .add_enabled(*can_rev, egui::Button::new("↺"))
                                        .on_hover_text("Revert génération précédente")
                                        .clicked()
                                    {
                                        revert_req = Some(*node_id);
                                    }
                                    if ui
                                        .selectable_label(probed, "PRB")
                                        .on_hover_text("Sonder ce nœud sur l'oscilloscope")
                                        .clicked()
                                    {
                                        probe_req =
                                            Some(if probed { None } else { Some(*node_id) });
                                    }
                                });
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
            if let Some(id) = rebuild_req {
                self.trigger_cargo_rebuild(Some(id));
            }
            if let Some(id) = reload_req {
                self.reload_node(id);
            }
            if let Some(id) = revert_req {
                self.dispatch_command(ControlCommand::RevertModule { node: id });
            }
            if let Some(opt) = probe_req {
                self.dispatch_command(ControlCommand::SetProbeNode(opt));
            }

            ui.add_space(6.0);

            // --- B. QUAD TELEMETRY STAGE : SCOPE + 32-BAND SPECTRUM + GATE MATRIX + LUFS ---
            let avail_w = ui.available_width();
            let unit_w = ((avail_w - 18.0) / 4.0).max(150.0);
            let probe_label = match self.probe_node {
                Some(id) => format!("PROBE N{}", id.0),
                None => "MASTER L/R".to_string(),
            };

            ui.horizontal(|ui| {
                draw_phosphor_scope(
                    ui,
                    ScopeView {
                        width: unit_w * 1.12,
                        scope_buf: &self.scope_buf,
                        scope_window: SCOPE_WINDOW,
                        probe_label: &probe_label,
                        peak: self.last_telem.peak,
                        rms: self.last_telem.rms,
                        limiter_active: self.last_telem.limiter_active,
                    },
                );
                ui.add_space(4.0);
                draw_spectrum_32(ui, unit_w * 1.08, &self.spec_bands, &self.spec_peaks);
                ui.add_space(4.0);
                draw_gate_matrix(ui, unit_w * 0.92, &self.gate_history);
                ui.add_space(4.0);
                draw_loudness_curve(ui, unit_w * 0.88, &self.lufs_history);
            });

            ui.add_space(8.0);

            // --- C. TACTILE PERFORMANCE DECK : 8-ENCODER MATRIX + SEMANTIC & A/B MORPH ---
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let mut next_page = None;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("8 ENCODEURS (FM-1)")
                                .monospace()
                                .strong()
                                .color(NEON_MINT),
                        );
                        ui.separator();
                        for (i, p) in self.bank.pages.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    self.bank.active_page == i,
                                    RichText::new(format!("[{}] {}", i + 1, p.title))
                                        .monospace()
                                        .size(10.5),
                                )
                                .clicked()
                            {
                                next_page = Some(i);
                            }
                        }
                    });
                    if let Some(p) = next_page {
                        self.dispatch_command(ControlCommand::SelectPage(p));
                    }
                    ui.add_space(4.0);

                    let mut pending_cmds = Vec::new();
                    egui::Grid::new("rotary_encoder_grid")
                        .num_columns(4)
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            let page = self.bank.current_mut();
                            for i in 0..8 {
                                let slot = &mut page.slots[i];
                                let accent = if i < 4 { NEON_MINT } else { AMBER_GOLD };
                                let mut v = slot.value;
                                if draw_rotary_encoder(
                                    ui,
                                    i + 1,
                                    &slot.label,
                                    &mut v,
                                    slot.default_value,
                                    accent,
                                ) {
                                    slot.value = v;
                                    if let Some(cmd) = slot.command_for_value(v) {
                                        pending_cmds.push(cmd);
                                    }
                                }
                                if i == 3 {
                                    ui.end_row();
                                }
                            }
                        });

                    for cmd in pending_cmds {
                        self.dispatch_command(cmd);
                    }
                });

                ui.add_space(12.0);

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("KERNEL // PADS SÉMANTIQUES")
                            .monospace()
                            .strong()
                            .color(AMBER_GOLD),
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
                    let mut triggered_action = None;
                    egui::Grid::new("semantic_pads")
                        .num_columns(3)
                        .spacing([6.0, 6.0])
                        .show(ui, |ui| {
                            for (i, &act) in actions.iter().enumerate() {
                                if ui
                                    .add_sized(
                                        Vec2::new(112.0, 26.0),
                                        egui::Button::new(
                                            RichText::new(act.label()).monospace().strong(),
                                        ),
                                    )
                                    .clicked()
                                {
                                    triggered_action = Some(act);
                                }
                                if i == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                    if let Some(act) = triggered_action {
                        self.dispatch_command(ControlCommand::ApplySemantic(act));
                    }

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("MORPH A ↔ B")
                                .monospace()
                                .strong()
                                .color(NEON_MAGENTA),
                        );
                        if ui.small_button("STORE A").clicked() {
                            self.bank.store_snapshot_a();
                            self.push_log("[SNAP] Snapshot A mémorisé");
                        }
                        if ui.small_button("STORE B").clicked() {
                            self.bank.store_snapshot_b();
                            self.push_log("[SNAP] Snapshot B mémorisé");
                        }
                    });
                    let mut morph_t = self.bank.ab_morph;
                    if ui
                        .add_sized(
                            Vec2::new(348.0, 20.0),
                            egui::Slider::new(&mut morph_t, 0.0..=1.0).show_value(true),
                        )
                        .changed()
                    {
                        let cmds = self.bank.apply_ab_morph(morph_t);
                        for cmd in cmds {
                            self.dispatch_command(cmd);
                        }
                    }

                    ui.add_space(4.0);
                    egui::Frame::group(ui.style())
                        .fill(Color32::from_rgb(7, 11, 15))
                        .show(ui, |ui| {
                            ui.set_min_width(340.0);
                            egui::ScrollArea::vertical()
                                .max_height(66.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for line in &self.logs {
                                        ui.label(
                                            RichText::new(line)
                                                .monospace()
                                                .size(10.0)
                                                .color(Color32::from_rgb(170, 195, 215)),
                                        );
                                    }
                                });
                        });
                });
            });
        });
    }
}

/// Lance la fenêtre cockpit `eframe` sur backend GPU `wgpu`.
pub fn run_cockpit(init: CockpitInit) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("LeVigilant — Cyber-Modular Stereo WASM Cockpit (Sentinel Edition)")
            .with_inner_size([1180.0, 740.0]),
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
