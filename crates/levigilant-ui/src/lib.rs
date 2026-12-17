//! Cockpit temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).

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
use levigilant_control::{ControlCommand, ParameterPage, SurfaceFeedback};
use levigilant_engine::{
    AudioCommand, HotReloadCoordinator, ReloadEvent, TelemetryBlock, WasmNode, drain_trash,
};
use levigilant_kernel::KernelState;
use rtrb::{Consumer, Producer};

const SCOPE_HISTORY: usize = 1024;
const SCOPE_WINDOW: usize = 512;

/// État partagé fourni au cockpit UI au démarrage.
pub struct CockpitInit {
    pub cmd_tx: Producer<AudioCommand>,
    pub trash_rx: Consumer<Box<WasmNode>>,
    pub telem_rx: Consumer<TelemetryBlock>,
    pub watcher_rx: mpsc::Receiver<()>,
    pub coordinator: HotReloadCoordinator,
    pub audio_status: String,
    pub wasm_path_display: String,
    pub stop_flag: Arc<AtomicBool>,
}

pub struct LeVigilantApp {
    cmd_tx: Producer<AudioCommand>,
    trash_rx: Consumer<Box<WasmNode>>,
    telem_rx: Consumer<TelemetryBlock>,
    watcher_rx: mpsc::Receiver<()>,
    coordinator: HotReloadCoordinator,
    stop_flag: Arc<AtomicBool>,

    kernel: KernelState,
    page: ParameterPage,
    audio_status: String,
    wasm_path_display: String,

    scope_buf: VecDeque<f32>,
    last_telem: TelemetryBlock,
    logs: VecDeque<String>,
    build_rx: Option<mpsc::Receiver<String>>,
    building: bool,
}

impl LeVigilantApp {
    pub fn new(mut init: CockpitInit) -> Self {
        let mut logs = VecDeque::with_capacity(64);
        logs.push_back(format!("Audio : {}", init.audio_status));
        logs.push_back(format!("Module surveillé : {}", init.wasm_path_display));

        // Chargement initial du module WASM
        match init.coordinator.load_now(&mut init.cmd_tx) {
            ReloadEvent::Loaded {
                generation,
                bytes,
                path,
            } => {
                logs.push_back(format!(
                    "[OK] Module chargé (gen #{generation}, {bytes} B) : {path}"
                ));
            }
            ReloadEvent::Error(err) => {
                logs.push_back(format!("[WARN] Chargement initial : {err}"));
            }
        }

        let kernel = KernelState {
            playing: true,
            active_section: "PHASE-1 LIVE".to_string(),
            ..Default::default()
        };

        let mut scope_buf = VecDeque::with_capacity(SCOPE_HISTORY);
        scope_buf.resize(SCOPE_HISTORY, 0.0);

        Self {
            cmd_tx: init.cmd_tx,
            trash_rx: init.trash_rx,
            telem_rx: init.telem_rx,
            watcher_rx: init.watcher_rx,
            coordinator: init.coordinator,
            stop_flag: init.stop_flag,
            kernel,
            page: ParameterPage::default_phase1(),
            audio_status: init.audio_status,
            wasm_path_display: init.wasm_path_display,
            scope_buf,
            last_telem: TelemetryBlock::default(),
            logs,
            build_rx: None,
            building: false,
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= 40 {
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
                // Les macros sont aussi transmises aux slots 4..7 du module WASM pour expérimentation
                let param_idx = 4 + index as u32;
                self.coordinator.set_cached_param(param_idx, value);
                let _ = self.cmd_tx.push(AudioCommand::SetParam {
                    index: param_idx,
                    value,
                });
            }
            ControlCommand::SetNodeParam {
                node: _,
                param,
                value,
            } => {
                self.coordinator.set_cached_param(param, value);
                let _ = self.cmd_tx.push(AudioCommand::SetParam {
                    index: param,
                    value,
                });
            }
            ControlCommand::TriggerReloadModule { .. } => {
                self.trigger_reload();
            }
            ControlCommand::SelectPage(_) => {}
        }
    }

    fn trigger_reload(&mut self) {
        match self.coordinator.load_now(&mut self.cmd_tx) {
            ReloadEvent::Loaded {
                generation, bytes, ..
            } => {
                self.push_log(format!(
                    "[HOT-RELOAD] Swap sans clic -> gen #{generation} ({bytes} B)"
                ));
            }
            ReloadEvent::Error(err) => {
                self.push_log(format!("[ERREUR RELOAD] {err}"));
            }
        }
    }

    fn trigger_cargo_rebuild(&mut self) {
        if self.building {
            return;
        }
        self.building = true;
        self.push_log(
            "[BUILD] cargo build -p osc-sine --target wasm32-unknown-unknown --release...",
        );
        let (tx, rx) = mpsc::channel();
        self.build_rx = Some(rx);

        thread::spawn(move || {
            let output = Command::new("cargo")
                .args([
                    "build",
                    "-p",
                    "osc-sine",
                    "--target",
                    "wasm32-unknown-unknown",
                    "--release",
                ])
                .output();
            let msg = match output {
                Ok(out) if out.status.success() => {
                    "[BUILD OK] osc_sine.wasm recompilé.".to_string()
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
            let _ = tx.send(msg);
        });
    }

    fn poll_runtime(&mut self) {
        // 1. Libérer les anciennes instances WASM hors thread audio
        let _ = drain_trash(&mut self.trash_rx);

        // 2. Drainer la télémétrie audio vers l'oscilloscope
        while let Ok(block) = self.telem_rx.pop() {
            for &s in &block.samples[..block.valid_len] {
                if self.scope_buf.len() >= SCOPE_HISTORY {
                    self.scope_buf.pop_front();
                }
                self.scope_buf.push_back(s);
            }
            self.last_telem = block;
        }

        // 3. Réagir aux notifications du file watcher WASM
        let mut should_reload = false;
        while self.watcher_rx.try_recv().is_ok() {
            should_reload = true;
        }
        if should_reload {
            self.trigger_reload();
        }

        // 4. Retour du build asynchrone déclenché par bouton
        if let Some(rx) = self.build_rx.as_ref()
            && let Ok(msg) = rx.try_recv()
        {
            self.building = false;
            self.build_rx = None;
            self.push_log(msg);
            self.trigger_reload();
        }
    }

    fn draw_oscilloscope(&self, ui: &mut egui::Ui) {
        let desired = Vec2::new(ui.available_width(), 190.0);
        let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
        let painter = ui.painter_at(rect);

        // Fond + bordure
        painter.rect_filled(rect, 4.0, Color32::from_rgb(10, 14, 18));
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, Color32::from_rgb(38, 52, 66)),
            egui::StrokeKind::Inside,
        );

        // Grille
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

        // Trigger montant sur passage à zéro pour stabiliser la forme d'onde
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

        let _feedback = SurfaceFeedback::from_page(
            &self.page,
            &self.kernel,
            self.last_telem.peak,
            self.last_telem.active_generation,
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
                    RichText::new(format!("ABI v{ABI_VERSION}"))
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
                            .range(20.0..=300.0)
                            .speed(0.5),
                    )
                    .changed()
                {
                    self.dispatch_command(ControlCommand::SetBpm(bpm));
                }

                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "WASM GEN #{}  |  SWAPS: {}",
                        self.last_telem.active_generation, self.last_telem.swap_count
                    ))
                    .monospace()
                    .color(Color32::from_rgb(245, 195, 75)),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!self.building, egui::Button::new("Rebuild & Hot-Reload"))
                        .clicked()
                    {
                        self.trigger_cargo_rebuild();
                    }
                    if ui.button("Reload .wasm").clicked() {
                        self.trigger_reload();
                    }
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            // Section 1 : Oscilloscope + Niveaux
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("OSCILLOSCOPE TEMPS RÉEL")
                        .strong()
                        .monospace(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                    ui.label(
                        RichText::new(format!("PEAK {peak_db:+.1} dB  |  RMS {rms_db:+.1} dB"))
                            .monospace()
                            .color(Color32::from_rgb(160, 210, 225)),
                    );
                });
            });

            self.draw_oscilloscope(ui);

            // Barre VU compacte
            let meter_rect =
                Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 8.0));
            let (_, _) = ui.allocate_exact_size(meter_rect.size(), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(meter_rect, 2.0, Color32::from_rgb(20, 26, 32));
            let fill_w = meter_rect.width() * self.last_telem.peak.clamp(0.0, 1.0);
            let fill_rect = Rect::from_min_size(meter_rect.min, Vec2::new(fill_w, 8.0));
            let meter_col = if self.last_telem.peak > 0.9 {
                Color32::from_rgb(235, 70, 70)
            } else {
                Color32::from_rgb(64, 235, 185)
            };
            painter.rect_filled(fill_rect, 2.0, meter_col);

            ui.add_space(10.0);

            // Section 2 : Banque 8 slots (alignée sur futur M-VAVE FM-1)
            ui.label(
                RichText::new(format!("PAGE CONTRÔLE [8 SLOTS] — {}", self.page.title))
                    .strong()
                    .monospace(),
            );
            ui.add_space(4.0);

            let mut pending_cmds = Vec::new();
            egui::Grid::new("control_page_grid")
                .num_columns(4)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    for i in 0..8 {
                        let slot = &mut self.page.slots[i];
                        ui.group(|ui| {
                            ui.set_min_width(175.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("E{}  {}", i + 1, slot.label))
                                        .monospace()
                                        .strong(),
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

            ui.add_space(10.0);

            // Section 3 : Journal événements Hot-Reload & Audio
            ui.label(
                RichText::new("JOURNAL SYSTÈME / HOT-RELOAD")
                    .strong()
                    .monospace(),
            );
            egui::ScrollArea::vertical()
                .max_height(110.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &self.logs {
                        ui.label(RichText::new(line).monospace().size(11.5));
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
                        RichText::new(format!("WASM: {}", self.wasm_path_display))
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
            .with_title("LeVigilant — Real-Time WASM Modular Cockpit")
            .with_inner_size([840.0, 560.0]),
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
