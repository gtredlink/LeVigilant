//! Cockpit temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Phase 2 :
//! - Rack DAG multi-nœuds (`clock-logic -> fm-voice -> svf-filter -> OUT`) avec hot-reload par nœud.
//! - Oscilloscope maître + Matrice de gates temps réel (4 pistes).
//! - Banque multi-pages 8-slots alignée sur le futur M-VAVE FM-1.

use std::collections::VecDeque;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;

use eframe::egui;
use egui::{Color32, Pos2, Rect, RichText, Stroke, Vec2};
use levigilant_abi::ABI_VERSION;
use levigilant_control::{ControlBank, ControlCommand, SurfaceFeedback};
use levigilant_engine::{
    AudioCommand, HotReloadCoordinator, NodeId, ReloadEvent, TelemetryBlock, WasmNode, drain_trash,
};
use levigilant_kernel::KernelState;
use rtrb::{Consumer, Producer};

const SCOPE_HISTORY: usize = 1024;
const SCOPE_WINDOW: usize = 512;
const GATE_HISTORY: usize = 96;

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

    scope_buf: VecDeque<f32>,
    gate_history: VecDeque<[f32; 4]>,
    gate_decim: usize,
    last_telem: TelemetryBlock,
    logs: VecDeque<String>,
    build_rx: Option<mpsc::Receiver<(Option<NodeId>, String)>>,
    building: bool,
}

impl LeVigilantApp {
    pub fn new(mut init: CockpitInit) -> Self {
        let mut logs = VecDeque::with_capacity(64);
        logs.push_back(format!("Audio : {}", init.audio_status));

        // Chargement initial de tous les nœuds du graphe DAG
        for ev in init.coordinator.load_all(&mut init.cmd_tx) {
            match ev {
                ReloadEvent::Loaded {
                    node,
                    generation,
                    bytes,
                    path,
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
            active_section: "DAG PHASE-2 LIVE".to_string(),
            ..Default::default()
        };

        let mut scope_buf = VecDeque::with_capacity(SCOPE_HISTORY);
        scope_buf.resize(SCOPE_HISTORY, 0.0);

        let mut gate_history = VecDeque::with_capacity(GATE_HISTORY);
        gate_history.resize(GATE_HISTORY, [0.0; 4]);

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
            scope_buf,
            gate_history,
            gate_decim: 0,
            last_telem: TelemetryBlock::default(),
            logs,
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
                self.push_log(format!(
                    "[HOT-RELOAD] N{} swap sans clic -> gen #{generation} ({bytes} B)",
                    node.0
                ));
            }
            ReloadEvent::Error { node, message } => {
                self.push_log(format!("[ERREUR RELOAD N{}] {message}", node.0));
            }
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
            // Décimation légère pour que la matrice de gates défile à une vitesse lisible
            self.gate_decim += 1;
            if self.gate_decim >= 6 {
                self.gate_decim = 0;
                if self.gate_history.len() >= GATE_HISTORY {
                    self.gate_history.pop_front();
                }
                self.gate_history.push_back(block.gate_lanes);
            }
            self.last_telem = block;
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

    fn draw_oscilloscope(&self, ui: &mut egui::Ui, width: f32) {
        let desired = Vec2::new(width, 155.0);
        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
        let painter = ui.painter_at(rect);

        painter.rect_filled(rect, 4.0, Color32::from_rgb(10, 14, 18));
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, Color32::from_rgb(38, 52, 66)),
            egui::StrokeKind::Inside,
        );

        let grid_color = Color32::from_rgb(24, 34, 44);
        for i in 1..4 {
            let y = rect.top() + rect.height() * (i as f32 / 4.0);
            painter.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0, grid_color),
            );
        }
        for i in 1..8 {
            let x = rect.left() + rect.width() * (i as f32 / 8.0);
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0, grid_color),
            );
        }

        let len = self.scope_buf.len();
        if len < SCOPE_WINDOW + 2 {
            return;
        }
        let search_limit = len - SCOPE_WINDOW;
        let mut start_idx = search_limit / 2;
        for i in 1..search_limit {
            if self.scope_buf[i - 1] <= 0.0 && self.scope_buf[i] > 0.0 {
                start_idx = i;
                break;
            }
        }

        let center_y = rect.center().y;
        let half_h = rect.height() * 0.44;
        let mut points = Vec::with_capacity(SCOPE_WINDOW);
        for i in 0..SCOPE_WINDOW {
            let s = self.scope_buf[start_idx + i].clamp(-1.0, 1.0);
            let x = rect.left() + (i as f32 / (SCOPE_WINDOW - 1) as f32) * rect.width();
            let y = center_y - s * half_h;
            points.push(Pos2::new(x, y));
        }

        painter.add(egui::Shape::line(
            points,
            Stroke::new(1.8, Color32::from_rgb(64, 235, 185)),
        ));
    }

    fn draw_gate_matrix(&self, ui: &mut egui::Ui, width: f32) {
        let desired = Vec2::new(width, 155.0);
        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
        let painter = ui.painter_at(rect);

        painter.rect_filled(rect, 4.0, Color32::from_rgb(10, 14, 18));
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, Color32::from_rgb(38, 52, 66)),
            egui::StrokeKind::Inside,
        );

        let lane_labels = ["GATE", "PITCH", "ACC", "XOR"];
        let lane_colors = [
            Color32::from_rgb(64, 235, 185),
            Color32::from_rgb(95, 175, 255),
            Color32::from_rgb(245, 195, 75),
            Color32::from_rgb(235, 95, 165),
        ];

        let label_w = 46.0;
        let plot_left = rect.left() + label_w;
        let plot_w = (rect.width() - label_w - 6.0).max(10.0);
        let lane_h = rect.height() / 4.0;
        let cols = self.gate_history.len().max(1);
        let cell_w = plot_w / cols as f32;

        for (lane, (&name, &base_col)) in lane_labels.iter().zip(lane_colors.iter()).enumerate() {
            let y0 = rect.top() + lane as f32 * lane_h;
            painter.text(
                Pos2::new(rect.left() + 6.0, y0 + lane_h * 0.5),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::monospace(10.5),
                base_col,
            );

            for (col, frame) in self.gate_history.iter().enumerate() {
                let v = frame[lane].clamp(0.0, 1.0);
                if v > 0.03 {
                    let bar_h = (lane_h - 8.0) * v;
                    let x = plot_left + col as f32 * cell_w;
                    let cell = Rect::from_min_size(
                        Pos2::new(x, y0 + lane_h - 4.0 - bar_h),
                        Vec2::new((cell_w - 0.8).max(1.2), bar_h),
                    );
                    let alpha = (70.0 + v * 185.0) as u8;
                    let col_rgba = Color32::from_rgba_unmultiplied(
                        base_col.r(),
                        base_col.g(),
                        base_col.b(),
                        alpha,
                    );
                    painter.rect_filled(cell, 1.0, col_rgba);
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

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("LE VIGILANT")
                        .strong()
                        .size(16.0)
                        .color(Color32::from_rgb(64, 235, 185)),
                );
                ui.label(
                    RichText::new(format!("ABI v{ABI_VERSION}  DAG"))
                        .monospace()
                        .color(Color32::from_rgb(130, 150, 170)),
                );
                ui.separator();

                let play_label = if self.kernel.playing { "STOP" } else { "PLAY" };
                if ui.button(play_label).clicked() {
                    self.dispatch_command(ControlCommand::SetPlaying(!self.kernel.playing));
                }

                ui.label("BPM");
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

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!self.building, egui::Button::new("Rebuild ALL WASM"))
                        .clicked()
                    {
                        self.trigger_cargo_rebuild(None);
                    }
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            // Section 1 : Rack DAG Multi-Nœuds
            ui.label(
                RichText::new(
                    "GRAPHE DAG  :  N0 CLOCK-LOGIC  -->  N1 FM-VOICE  -->  N2 SVF-FILTER  -->  OUT",
                )
                .strong()
                .monospace()
                .color(Color32::from_rgb(175, 205, 225)),
            );
            ui.add_space(4.0);

            let specs_snapshot: Vec<(NodeId, String)> = self
                .coordinator
                .specs()
                .iter()
                .map(|s| (s.node, s.package_name.clone()))
                .collect();

            let mut rebuild_req: Option<NodeId> = None;
            let mut reload_req: Option<NodeId> = None;
            let mut page_req: Option<usize> = None;

            ui.horizontal(|ui| {
                for (i, (node_id, pkg_name)) in specs_snapshot.iter().enumerate() {
                    let idx = node_id.0 as usize;
                    let gen_num = self.last_telem.node_generations[idx];
                    let swaps = self.last_telem.node_swaps[idx];
                    let selected = self.bank.active_page == i;

                    ui.group(|ui| {
                        ui.set_min_width(275.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                let title_col = if selected {
                                    Color32::from_rgb(64, 235, 185)
                                } else {
                                    Color32::from_rgb(220, 230, 240)
                                };
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(format!(
                                            "N{}  {}",
                                            idx,
                                            pkg_name.to_uppercase()
                                        ))
                                        .monospace()
                                        .strong()
                                        .color(title_col),
                                    )
                                    .clicked()
                                {
                                    page_req = Some(i);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("gen #{gen_num} ({swaps})"))
                                                .monospace()
                                                .size(11.0)
                                                .color(Color32::from_rgb(245, 195, 75)),
                                        );
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(!self.building, egui::Button::new("Rebuild"))
                                    .clicked()
                                {
                                    rebuild_req = Some(*node_id);
                                }
                                if ui.button("Reload").clicked() {
                                    reload_req = Some(*node_id);
                                }
                            });
                        });
                    });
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

            ui.add_space(8.0);

            // Section 2 : Oscilloscope + Matrice de Gates côte à côte
            let avail_w = ui.available_width();
            let left_w = (avail_w * 0.54).max(200.0);
            let right_w = (avail_w - left_w - 12.0).max(200.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("OSCILLOSCOPE MAÎTRE").strong().monospace());
                        let peak_db = if self.last_telem.peak > 1e-6 {
                            20.0 * self.last_telem.peak.log10()
                        } else {
                            -96.0
                        };
                        ui.label(
                            RichText::new(format!("  PEAK {peak_db:+.1} dB"))
                                .monospace()
                                .color(Color32::from_rgb(160, 210, 225)),
                        );
                    });
                    self.draw_oscilloscope(ui, left_w);
                });

                ui.add_space(8.0);

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("MATRICE GATES / CV (N0 CLOCK-LOGIC)")
                            .strong()
                            .monospace(),
                    );
                    self.draw_gate_matrix(ui, right_w);
                });
            });

            ui.add_space(8.0);

            // Section 3 : Banque Multi-Pages 8 Slots (prêt M-VAVE FM-1)
            let mut next_page = None;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("PAGE 8-SLOTS (FM-1 READY)")
                        .strong()
                        .monospace(),
                );
                ui.separator();
                for (i, p) in self.bank.pages.iter().enumerate() {
                    if ui
                        .selectable_label(
                            self.bank.active_page == i,
                            format!("[{}] {}", i + 1, p.title),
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
            egui::Grid::new("control_page_grid")
                .num_columns(4)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    let page = self.bank.current_mut();
                    for i in 0..8 {
                        let slot = &mut page.slots[i];
                        ui.group(|ui| {
                            ui.set_min_width(195.0);
                            ui.vertical(|ui| {
                                let slot_col = if i < 4 {
                                    Color32::from_rgb(150, 230, 210)
                                } else {
                                    Color32::from_rgb(245, 195, 75)
                                };
                                ui.label(
                                    RichText::new(format!("E{}  {}", i + 1, slot.label))
                                        .monospace()
                                        .strong()
                                        .color(slot_col),
                                );
                                let mut v = slot.value;
                                if ui.add(egui::Slider::new(&mut v, 0.0..=1.0)).changed() {
                                    slot.value = v;
                                    if let Some(cmd) = slot.command_for_value(v) {
                                        pending_cmds.push(cmd);
                                    }
                                }
                            });
                        });
                        if i == 3 {
                            ui.end_row();
                        }
                    }
                });

            for cmd in pending_cmds {
                self.dispatch_command(cmd);
            }

            ui.add_space(8.0);

            // Section 4 : Journal événements
            ui.label(
                RichText::new("JOURNAL SYSTÈME / HOT-RELOAD")
                    .strong()
                    .monospace(),
            );
            egui::ScrollArea::vertical()
                .max_height(95.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &self.logs {
                        ui.label(RichText::new(line).monospace().size(11.0));
                    }
                });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("AUDIO: {}", self.audio_status))
                        .monospace()
                        .size(11.0)
                        .color(Color32::from_rgb(140, 165, 185)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(
                            "DAG: clock-logic -> fm-voice -> svf-filter (hot-reload auto)",
                        )
                        .monospace()
                        .size(11.0)
                        .color(Color32::from_rgb(140, 165, 185)),
                    );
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
            .with_title("LeVigilant — Real-Time WASM Modular Cockpit (Phase 2 DAG)")
            .with_inner_size([920.0, 680.0]),
        ..Default::default()
    };

    eframe::run_native(
        "LeVigilant",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(LeVigilantApp::new(init)))
        }),
    )
}
