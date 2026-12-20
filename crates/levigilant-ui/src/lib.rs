//! Cockpit musical temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Conception « Musicien d'abord » :
//! - Mode normal (par défaut) : zéro code, zéro jargon technique.
//!   Transport, Presets 1-clic, Visualiseur (Audio / Mixer / Gates), Macros, Pads, 5 instruments.
//! - Mode `DEV` (bouton discret en haut à droite, OFF par défaut) :
//!   révèle Rebuild/Reload/Revert WASM, Probe, éditeur de code et logs.

mod presets;
mod sound_lab;
mod widgets;

use crate::presets::{
    DRUM_KITS, LEAD_ENGINES, PRESETS, PresetCategory, STYLE_NAMES, presets_in_category,
};
use crate::sound_lab::{
    MutateRng, SceneSnapshot, UserSound, euclidean_mask, load_user_sounds, save_user_sounds,
};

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
    midi::{
        MidiConnectionHandle, MidiEvent, auto_connect_midi, connect_midi_port, list_midi_inputs,
    },
};
use levigilant_engine::{
    AudioCommand, HotReloadCoordinator, MAX_SAMPLE_SLOTS, NodeId, PatchCable, RealtimeCore,
    ReloadEvent, SAMPLE_PACK_NAMES, StereoRecBlock, TelemetryBlock, WasmNode, WavRecorder,
    build_sample_pack, decode_wav_file, drain_trash,
};
use levigilant_kernel::{KernelState, SemanticAction};
use rtrb::{Consumer, Producer};

use crate::widgets::{
    ALERT_RED, AMBER_GOLD, BORDER_SUBTLE, NEON_CYAN, NEON_MAGENTA, NEON_MINT, PANEL_DARK,
    ScopeView, TEXT_MUTED, apply_cyber_theme, compute_spectrum_32, draw_cable_connector,
    draw_euclid_ring, draw_gate_matrix, draw_loudness_curve, draw_phosphor_scope,
    draw_rotary_encoder, draw_spectrum_32, draw_step_counter_16, draw_submarine_badge,
};

const SCOPE_HISTORY: usize = 1024;
const SCOPE_WINDOW: usize = 512;
const GATE_HISTORY: usize = 96;
const LUFS_HISTORY: usize = 140;

const HUMAN_NAMES: [&str; 5] = ["SEQUENCER", "LEAD / BASS", "CHORDS", "DRUMS", "FX SPACE"];
const DRONE_MODES: [&str; 4] = ["WARM SUB", "FIFTH", "SHIMMER", "DARK SUB"];
const ARP_MODES: [&str; 9] = [
    "ARP OFF",
    "UP",
    "DOWN",
    "UP-DOWN",
    "CONVERGE",
    "DIVERGE",
    "OCT JUMP",
    "EUCLIDEAN",
    "RND WALK",
];

#[derive(Copy, Clone, Eq, PartialEq)]
enum MainViewTab {
    Visuals,  // Scope + Spectrum 32 bandes
    PlayPads, // Clavier / 16 Pads Maschine + MIDI (FM-1) + Rec Mélodie quantifié
    Drums,    // Step Sequencer 16/14 pas cliquable + Sélecteur de Moteurs
    SoundLab, // Création, édition, audition & sauvegarde de sons utilisateur (JSON)
    Presets,  // Navigateur de Presets (15 catégories / 52 presets)
    Mixer,    // Vrai Mixer musical (Lead, Chords, Drums)
    Strudel,  // Miroir Strudel.cc temps réel + édition bidirectionnelle
    Gates,    // Matrice de Gates + Courbe Loudness
    DevCode,  // Visible uniquement en mode DEV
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
    view_tab: MainViewTab,
    dev_mode: bool,
    selected_category: PresetCategory,
    active_preset_idx: Option<usize>,
    // État du séquenceur percussions 16/14 pas + moteurs sonores actifs
    kick_mask: u16,
    snare_mask: u16,
    hat_mask: u16,
    meter_7_8: bool,
    lead_engine: usize,
    drum_kit: usize,
    style_mode: usize,
    arp_mode: usize,
    pattern_line: String,
    // Mutation élastique bornée par Anchor (façon Sillon) + Barre TARGET multi-pistes
    mutate_amount: f32,
    target_tracks: [bool; 5],
    anchor: Option<SceneSnapshot>,
    scenes: [Option<SceneSnapshot>; 8],
    active_scene: usize,
    undo_stack: Vec<SceneSnapshot>,
    user_sounds: Vec<UserSound>,
    lab_name: String,
    lab_category: String,
    // Drone de fond stéréo optionnel (façon Sillon)
    drone_enabled: bool,
    drone_level: f32,
    drone_mode: usize,
    // Rack FX étendu : [Drive, Chorus, Crush, Pump] + Stutter live
    fx_rack: [f32; 4],
    stutter_held: f32,
    // Moteur Live Percutant : Auto-Mutate + Auto Breakdown->Drop + Scene Follow Actions + DJ Filter / Tape Stop
    auto_mutate_bars: u64, // 0=OFF, 4, 8, 16
    scene_chain_bars: u64, // 0=OFF, 4, 8, 16 (Follow Actions Ableton-style)
    last_handled_bar: u64,
    last_sample_step: u8,
    last_riff_archetype: usize,
    auto_drop_enabled: bool,
    // (start_bar, saved_snapshot, drop_impact_fired)
    breakdown_cycle: Option<(u64, SceneSnapshot, bool)>,
    dj_filter: f32,
    tape_stop_held: bool,
    sample_masks: [u16; MAX_SAMPLE_SLOTS],
    last_rt_sampler_state: ([u16; MAX_SAMPLE_SLOTS], u8, bool, bool, bool),
    // Mode Euclidien façon JIANT FM par piste : [0=KICK, 1=SNARE, 2=HATS, 3=LEAD, 4..7=SMPL1..4]
    euclid_open: bool,
    euclid_selected: usize,
    euclid_steps: [u8; 8],
    euclid_hits: [u8; 8],
    euclid_rot: [u8; 8],
    euclid_prob: [u8; 8],
    // Transition douce quantifiée au temps 1 pour NEW RIFF et GEN TRACK
    pending_riff: Option<([u8; 16], &'static str, f32)>,
    pending_gen_track: Option<(f32, f32)>, // (saved_master_cutoff, saved_master_reverb)
    gen_same_category: bool,               // Si true, GEN TRACK reste dans la catégorie active
    // MIDI USB / Virtual (FM-1 ready) + Clavier Live + Enregistrement mélodique quantifié
    midi_rx: mpsc::Receiver<MidiEvent>,
    midi_tx_clone: mpsc::Sender<MidiEvent>,
    _midi_conn: Option<MidiConnectionHandle>,
    midi_status: String,
    midi_ports: Vec<String>,
    rec_melody: bool,
    scale_lock: bool,
    play_octave: i8,
    key_transpose: i8, // Transposition harmonique globale (-5..=+6 demi-tons)
    held_midi: Option<u8>,
    user_melody_ui: [u8; 16],
    // Sampler WAV 4 slots (drag & drop .wav + 6 packs natifs + navigateur local samples/)
    sampler_gain: f32,
    sampler_muted: bool,
    sampler_names: [String; MAX_SAMPLE_SLOTS],
    next_sample_slot: usize,
    active_sample_pack: usize,
    local_sample_packs: Vec<(String, std::path::PathBuf)>,
    local_wav_library: Vec<(String, std::path::PathBuf)>,
    node_muted: [bool; 8],
    solo_node: Option<usize>,
    // Niveaux de mixage des 3 pistes sonores (N1 Lead/Bass, N2 Chords, N3 Drums)
    track_levels: [f32; 3],
    cables: Vec<PatchCable>,
    code_buffer: String,
    code_loaded_for: usize,
    strudel_code: String,
    strudel_live_sync: bool,
    strudel_copied_timer: f32,

    scope_buf: VecDeque<f32>,
    gate_history: VecDeque<[f32; 4]>,
    lufs_history: VecDeque<f32>,
    spec_bands: [f32; 32],
    spec_peaks: [f32; 32],
    step_energy: [f32; 16],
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
        logs.push_back(format!("MCP : http://{}/mcp", init.mcp_addr));

        for ev in init.coordinator.load_all(&mut init.cmd_tx) {
            match ev {
                ReloadEvent::Loaded {
                    node,
                    generation,
                    bytes,
                    path,
                    ..
                } => logs.push_back(format!(
                    "[OK] N{} gen #{generation} ({bytes} B) : {path}",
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

        let (midi_tx, midi_rx) = mpsc::channel();
        let (midi_conn, midi_status) = auto_connect_midi(midi_tx.clone());
        let midi_ports = list_midi_inputs();
        logs.push_back(format!("MIDI : {midi_status}"));

        let mut app = Self {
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
            view_tab: MainViewTab::Visuals,
            dev_mode: false,
            selected_category: PresetCategory::DrumAndBass,
            active_preset_idx: Some(0),
            kick_mask: (1 << 0) | (1 << 10),
            snare_mask: (1 << 4) | (1 << 12),
            hat_mask: 0xFFFF,
            meter_7_8: false,
            lead_engine: 1,
            drum_kit: 1,
            style_mode: 0,
            arp_mode: 0,
            pattern_line: "k: x.........x..... | s: ....x.......x... | h: xxxxxxxxxxxxxxxx"
                .to_string(),
            mutate_amount: 0.35,
            target_tracks: [true; 5],
            anchor: None,
            scenes: core::array::from_fn(|_| None),
            active_scene: 0,
            undo_stack: Vec::new(),
            user_sounds: load_user_sounds(),
            lab_name: "My Custom Sound".to_string(),
            lab_category: "USER LAB".to_string(),
            drone_enabled: false,
            drone_level: 0.42,
            drone_mode: 1,
            fx_rack: [0.0; 4],
            stutter_held: 0.0,
            auto_mutate_bars: 0,
            scene_chain_bars: 0,
            last_handled_bar: 0,
            last_sample_step: 255,
            last_riff_archetype: 99,
            auto_drop_enabled: false,
            breakdown_cycle: None,
            dj_filter: 0.0,
            tape_stop_held: false,
            sample_masks: [0; MAX_SAMPLE_SLOTS],
            last_rt_sampler_state: ([0; MAX_SAMPLE_SLOTS], 0, false, false, false),
            euclid_open: false,
            euclid_selected: 0,
            euclid_steps: [16, 16, 16, 12, 16, 12, 8, 7],
            euclid_hits: [4, 2, 8, 5, 3, 2, 3, 3],
            euclid_rot: [0, 4, 2, 0, 0, 3, 1, 0],
            euclid_prob: [100, 100, 100, 100, 100, 100, 100, 100],
            pending_riff: None,
            pending_gen_track: None,
            gen_same_category: false,
            midi_rx,
            midi_tx_clone: midi_tx,
            _midi_conn: midi_conn,
            midi_status,
            midi_ports,
            rec_melody: false,
            scale_lock: true,
            play_octave: 0,
            key_transpose: 0,
            held_midi: None,
            user_melody_ui: [0; 16],
            sampler_gain: 0.85,
            sampler_muted: false,
            sampler_names: [
                "S1 (Drop .wav)".to_string(),
                "S2 (Drop .wav)".to_string(),
                "S3 (Drop .wav)".to_string(),
                "S4 (Drop .wav)".to_string(),
            ],
            next_sample_slot: 0,
            active_sample_pack: 0,
            local_sample_packs: Vec::new(),
            local_wav_library: Vec::new(),
            node_muted: [false; 8],
            solo_node: None,
            track_levels: [0.52, 0.55, 0.78], // N1 Lead, N2 Chords, N3 Drums
            cables: RealtimeCore::default_cables(),
            code_buffer: String::new(),
            code_loaded_for: usize::MAX,
            strudel_code: String::new(),
            strudel_live_sync: true,
            strudel_copied_timer: 0.0,
            scope_buf,
            gate_history,
            lufs_history,
            spec_bands: [0.0; 32],
            spec_peaks: [0.0; 32],
            step_energy: [0.0; 16],
            gate_decim: 0,
            last_telem: TelemetryBlock::default(),
            logs,
            build_rx: None,
            building: false,
        };
        // Charge le pack de 4 samples studio par défaut et génère un morceau frais à chaque ouverture !
        app.load_sample_pack(0);
        app.scan_local_sample_packs();
        app.generate_fresh_track();
        app.strudel_code = app.generate_strudel_code();
        app
    }

    fn apply_euclid_track(&mut self, track_idx: usize) {
        let bar_len = if self.meter_7_8 { 14u8 } else { 16u8 };
        let steps_t = self.euclid_steps[track_idx].clamp(2, 16);
        let hits = self.euclid_hits[track_idx].min(steps_t);
        let rot = self.euclid_rot[track_idx] % steps_t;
        let base_mask = euclidean_mask(hits, steps_t, rot);
        let prob = self.euclid_prob[track_idx].clamp(25, 100);
        let mut rng =
            MutateRng::from_clock(self.last_telem.bar_index + (track_idx as u64 + 1) * 53);

        // Tuilage polymétrique (façon JIANT FM : ex. E(5,7) ou E(5,12) bouclé sur les 16/14 pas) + Probabilité !
        let mut mask = 0u16;
        for s in 0..(bar_len as usize) {
            let src_bit = 1u16 << (s % steps_t as usize);
            if (base_mask & src_bit) != 0 {
                let fire = prob >= 100 || ((rng.next_u64() % 100) as u8) < prob;
                if fire {
                    mask |= 1u16 << s;
                }
            }
        }

        match track_idx {
            0 => {
                self.kick_mask = mask;
                self.sync_sequencer_and_engines();
            }
            1 => {
                self.snare_mask = mask;
                self.sync_sequencer_and_engines();
            }
            2 => {
                self.hat_mask = mask;
                self.sync_sequencer_and_engines();
            }
            3 => {
                let scale = self.scale_notes_12();
                self.clear_user_melody();
                const DEGS: [usize; 8] = [0, 2, 4, 7, 5, 4, 2, 0];
                let mut note_i = 0usize;
                for s in 0..(bar_len as usize) {
                    if (mask & (1u16 << s)) != 0 {
                        let midi = scale[DEGS[note_i % DEGS.len()]];
                        note_i += 1;
                        self.user_melody_ui[s] = midi;
                        let packed = (s * 128 + midi as usize) as f32 / 2048.0;
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(0),
                            param: 14,
                            value: packed.clamp(0.001, 0.998),
                        });
                    }
                }
            }
            4..=7 => {
                let slot = track_idx - 4;
                if slot < MAX_SAMPLE_SLOTS {
                    self.sample_masks[slot] = mask;
                }
            }
            _ => {}
        }
    }

    fn euclid_track_targeted(&self, track_idx: usize) -> bool {
        if self.target_tracks.iter().all(|&t| t) {
            return true;
        }
        match track_idx {
            0..=2 => self.target_tracks[3], // DRUM
            3 => self.target_tracks[1],     // LEAD
            4..=7 => self.target_tracks[0], // SEQ (Sampler)
            _ => false,
        }
    }

    fn apply_euclid_all(&mut self) {
        self.push_undo();
        for t in 0..8 {
            if self.euclid_track_targeted(t) {
                self.apply_euclid_track(t);
            }
        }
    }

    fn rotate_euclid_all(&mut self) {
        self.push_undo();
        let len = if self.meter_7_8 { 14u8 } else { 16u8 };
        for t in 0..8 {
            if self.euclid_track_targeted(t) {
                self.euclid_rot[t] = (self.euclid_rot[t] + 1) % len;
                self.apply_euclid_track(t);
            }
        }
    }

    fn randomize_euclid_poly(&mut self) {
        self.push_undo();
        let len = if self.meter_7_8 { 14u8 } else { 16u8 };
        let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 173);
        // Plages musicales cohérentes par piste (évite la bouillie rythmique tout en créant de vrais polyrythmes)
        let ranges: [(u8, u8, u8); 8] = [
            (3, 5, 0),  // KICK : ancrage 3..5 coups, rot 0 ou 2
            (2, 4, 4),  // SNARE : contretemps 2..4 coups, décalé
            (6, 12, 2), // HATS : subdivision riche 6..12 coups
            (5, 9, 0),  // LEAD : phrase euclidienne 5..9 notes
            (2, 4, 1),  // SMPL1 : accent parcimonieux
            (2, 3, 5),  // SMPL2 : contre-accent
            (3, 5, 3),  // SMPL3 : texture polyrythmique
            (1, 3, 7),  // SMPL4 : ponctuation rare
        ];
        for (t, &(min_h, max_h, base_rot)) in ranges.iter().enumerate() {
            if self.euclid_track_targeted(t) {
                let span = (max_h - min_h + 1) as u64;
                let hits = (min_h + (rng.next_u64() % span) as u8).min(len);
                let rot_jit = if t == 0 {
                    0
                } else {
                    (rng.next_u64() % 4) as u8
                };
                self.euclid_hits[t] = hits;
                self.euclid_rot[t] = (base_rot + rot_jit) % len;
                self.apply_euclid_track(t);
            }
        }
        self.push_log("[EUCLID] Generated coherent polyrhythm across targeted tracks");
    }

    fn load_sample_pack(&mut self, pack_idx: usize) {
        let idx = pack_idx % SAMPLE_PACK_NAMES.len();
        self.active_sample_pack = idx;
        let pack = build_sample_pack(idx, self.sample_rate);
        for (slot, (name, buf)) in pack.into_iter().enumerate() {
            self.sampler_names[slot] = name.to_string();
            let _ = self.cmd_tx.push(AudioCommand::LoadSample {
                slot,
                buffer: Box::new(buf),
            });
        }
        self.push_log(format!(
            "[SAMPLER] Loaded built-in pack '{}'",
            SAMPLE_PACK_NAMES[idx]
        ));
    }

    fn scan_local_sample_packs(&mut self) {
        self.local_sample_packs.clear();
        self.local_wav_library.clear();
        let root = std::path::Path::new("samples");
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir()
                    && let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && !name.starts_with('.')
                {
                    self.local_sample_packs
                        .push((name.to_string(), path.clone()));
                    if let Ok(files) = std::fs::read_dir(&path) {
                        for f in files.flatten() {
                            let fp = f.path();
                            if fp
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
                            {
                                let stem = fp.file_stem().and_then(|s| s.to_str()).unwrap_or("WAV");
                                self.local_wav_library
                                    .push((format!("{name} / {stem}"), fp));
                            }
                        }
                    }
                }
            }
        }
        self.local_sample_packs.sort_by(|a, b| a.0.cmp(&b.0));
        self.local_wav_library.sort_by(|a, b| a.0.cmp(&b.0));
    }

    fn load_single_wav_to_slot(&mut self, slot: usize, path: &std::path::Path) {
        if slot >= MAX_SAMPLE_SLOTS {
            return;
        }
        if let Ok(buf) = decode_wav_file(path) {
            let name: String = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("WAV")
                .chars()
                .take(15)
                .collect();
            self.sampler_names[slot] = name.clone();
            let _ = self.cmd_tx.push(AudioCommand::LoadSample {
                slot,
                buffer: Box::new(buf),
            });
            let _ = self
                .cmd_tx
                .push(AudioCommand::TriggerSample { slot, gain: 0.90 });
            self.push_log(format!("[SAMPLER] S{} <- {name}", slot + 1));
        }
    }

    fn load_local_wav_pack(&mut self, dir: &std::path::Path, label: &str) {
        let mut wavs: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
                {
                    wavs.push(p);
                }
            }
        }
        wavs.sort();
        let mut loaded = 0usize;
        for (slot, path) in wavs.into_iter().take(MAX_SAMPLE_SLOTS).enumerate() {
            if let Ok(buf) = decode_wav_file(&path) {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("WAV")
                    .chars()
                    .take(16)
                    .collect();
                self.sampler_names[slot] = name;
                let _ = self.cmd_tx.push(AudioCommand::LoadSample {
                    slot,
                    buffer: Box::new(buf),
                });
                loaded += 1;
            }
        }
        self.push_log(format!(
            "[SAMPLER] Loaded {loaded} WAV(s) from local pack 'samples/{label}'"
        ));
        // Si aucun slot S1..S4 n'était séquencé, active un motif musical par défaut pour entendre immédiatement les vrais WAV !
        if loaded > 0 && self.sample_masks.iter().all(|&m| m == 0) {
            self.sample_masks = [
                (1 << 0) | (1 << 8),
                (1 << 4) | (1 << 12),
                (1 << 2) | (1 << 10),
                (1 << 6) | (1 << 14),
            ];
        }
    }

    fn generate_fresh_track(&mut self) {
        let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 777);
        let cur_idx = self.active_preset_idx;
        let locked_cat = if self.gen_same_category {
            cur_idx.and_then(|i| PRESETS.get(i)).map(|p| p.category)
        } else {
            None
        };
        let mut pool: Vec<usize> = PRESETS
            .iter()
            .enumerate()
            .filter(|(_, p)| match locked_cat {
                Some(cat) => p.category == cat,
                None => !matches!(p.category, PresetCategory::MetalCore),
            })
            .map(|(i, _)| i)
            .collect();
        // Évite de retomber sur exactement le même preset si la catégorie en contient plusieurs
        if pool.len() > 1
            && let Some(ci) = cur_idx
        {
            pool.retain(|&i| i != ci);
        }
        if !pool.is_empty() {
            let pick = pool[(rng.next_u64() as usize) % pool.len()];
            self.apply_preset(pick);

            // 1. Nouvelle tonalité harmonique (transposition coordonnée clock-logic + Chords + Lead + Drone !)
            let semi = ((rng.next_u64() as usize) % 12) as i8;
            self.key_transpose = if semi >= 7 { semi - 12 } else { semi };

            // 1b. Micro-variation musicale du BPM (±4 BPM) et du Swing (0.05..0.55)
            let bpm_jitter = (rng.next_f32() * 2.0 - 1.0) * 4.0;
            let new_bpm = (self.kernel.bpm + bpm_jitter).clamp(68.0, 196.0).round();
            self.dispatch_command(ControlCommand::SetBpm(new_bpm));

            let swing = 0.06 + rng.next_f32() * 0.48;
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(0),
                param: 1,
                value: swing,
            });

            let picked_cat = PRESETS[pick].category;
            let is_metal = matches!(picked_cat, PresetCategory::MetalCore);
            let is_medieval = matches!(picked_cat, PresetCategory::MedievalFolk);
            let is_lofi = matches!(picked_cat, PresetCategory::LoFiBoomBap);

            // 2. Arpégiateur musical occasionnel (25%, jamais sur Metal!) sinon nouveau riff parmi les 8 archétypes
            if !is_metal && rng.next_f32() < 0.25 {
                const MUSICAL_ARPS: [usize; 5] = [1, 3, 4, 6, 7];
                self.arp_mode = MUSICAL_ARPS[(rng.next_u64() as usize) % MUSICAL_ARPS.len()];
                self.sync_sequencer_and_engines();
            } else {
                self.arp_mode = 0;
                self.sync_sequencer_and_engines();
                if !is_metal {
                    self.roll_new_seed();
                }
            }

            // 3. Nuances créatives respectant la catégorie active (Metal sec, Médiéval drone modal, Lo-Fi 12-bit)
            if is_metal {
                self.drone_enabled = false;
                self.fx_rack = [0.22, 0.0, 0.0, 0.0];
            } else {
                if is_medieval {
                    self.drone_enabled = true;
                    self.drone_mode = 1; // Fifth Drone modal
                    self.drone_level = 0.30 + rng.next_f32() * 0.14;
                } else {
                    self.drone_enabled = rng.next_f32() < 0.35;
                    self.drone_level = 0.24 + rng.next_f32() * 0.20;
                    self.drone_mode = (rng.next_u64() as usize) % DRONE_MODES.len();
                }
                self.fx_rack[0] = if rng.next_f32() < 0.45 {
                    0.10 + rng.next_f32() * 0.25
                } else {
                    0.0
                }; // Tape Drive subtil
                self.fx_rack[1] = if rng.next_f32() < 0.50 {
                    0.15 + rng.next_f32() * 0.30
                } else {
                    0.0
                }; // Stereo Chorus
                self.fx_rack[2] = if is_lofi { 0.22 } else { 0.0 }; // Grain 12-bit préservé en Lo-Fi
                self.fx_rack[3] = if rng.next_f32() < 0.45 {
                    0.18 + rng.next_f32() * 0.32
                } else {
                    0.0
                }; // Club Sidechain Pump
            }
            self.sync_drone();
            self.sync_fx_rack();

            // 4. Auto-Mutate doux aléatoire (OFF, 8B ou 16B) pour une évolution vivante
            self.mutate_amount = 0.22 + rng.next_f32() * 0.22;
            self.auto_mutate_bars = match (rng.next_u64() as usize) % 3 {
                0 => 8,
                1 => 16,
                _ => 0,
            };

            self.anchor = Some(self.capture_snapshot());
            self.push_log(format!(
                "[GEN TRACK] {:.0} BPM · Swing {:.0}% · Arp {} · AutoMut {}B",
                new_bpm,
                swing * 100.0,
                ARP_MODES[self.arp_mode],
                self.auto_mutate_bars
            ));
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= 48 {
            self.logs.pop_front();
        }
        self.logs.push_back(msg.into());
    }

    fn set_track_mix_level(&mut self, track_idx: usize, level: f32) {
        let lvl = level.clamp(0.0, 1.4);
        self.track_levels[track_idx] = lvl;
        let from_node = track_idx + 1; // 1=Lead (stéréo), 2=Chords (stéréo), 3=Drums (stéréo)
        self.dispatch_command(ControlCommand::SetCable(PatchCable {
            from_node,
            from_ch: 0,
            to_node: 4,
            to_ch: 0,
            gain: lvl,
        }));
        self.dispatch_command(ControlCommand::SetCable(PatchCable {
            from_node,
            from_ch: 1,
            to_node: 4,
            to_ch: 1,
            gain: lvl,
        }));
    }

    fn sync_rt_sampler_sequencer(&mut self, muted_override: bool) {
        let swing_q = (self.bank.pages[0].slots[1].value * 100.0).round() as u8;
        let metal_mode = self.style_mode == 6;
        let state_key = (
            self.sample_masks,
            swing_q,
            self.meter_7_8,
            muted_override,
            metal_mode,
        );
        if state_key != self.last_rt_sampler_state {
            self.last_rt_sampler_state = state_key;
            let _ = self.cmd_tx.push(AudioCommand::SetSamplerSequencer {
                masks: self.sample_masks,
                swing: self.bank.pages[0].slots[1].value,
                meter_7_8: self.meter_7_8,
                muted: muted_override,
                metal_mode,
            });
        }
    }

    fn toggle_solo(&mut self, node_idx: usize) {
        if self.solo_node == Some(node_idx) {
            self.solo_node = None;
            for n in 1..=3 {
                self.dispatch_command(ControlCommand::SetNodeMuted {
                    node: NodeId(n as u32),
                    muted: false,
                });
            }
        } else {
            self.solo_node = Some(node_idx);
            for n in 1..=3 {
                self.dispatch_command(ControlCommand::SetNodeMuted {
                    node: NodeId(n as u32),
                    muted: n != node_idx,
                });
            }
        }
        self.sync_drone();
    }

    fn sync_kit_wav_masks_if_acoustic(&mut self) {
        let is_acoustic_kit = self
            .active_preset_idx
            .and_then(|i| PRESETS.get(i))
            .is_some_and(|p| {
                matches!(
                    p.category,
                    PresetCategory::MetalCore | PresetCategory::RockPostPunk
                )
            });
        if is_acoustic_kit {
            self.sample_masks[0] = self.kick_mask;
            self.sample_masks[1] = self.snare_mask;
            self.sample_masks[2] = self.hat_mask;
        }
    }

    fn sync_sequencer_and_engines(&mut self) {
        let semi = self.key_transpose.rem_euclid(12) as f32;
        let p12 = if self.meter_7_8 {
            1.0 - (semi / 24.0)
        } else {
            semi / 24.0
        };
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 8,
            value: self.kick_mask as f32 / 65535.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 9,
            value: self.snare_mask as f32 / 65535.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 10,
            value: self.hat_mask as f32 / 65535.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 11,
            value: self.style_mode as f32 / 6.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 12,
            value: p12,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 15,
            value: self.arp_mode as f32 / 8.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(1),
            param: 8,
            value: self.lead_engine as f32 / 7.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 8,
            value: self.style_mode as f32 / 6.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 9,
            value: semi / 11.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(3),
            param: 8,
            value: self.drum_kit as f32 / 7.0,
        });
        self.sync_drone();
        self.refresh_pattern_line();
    }

    fn scale_notes_12(&self) -> [u8; 12] {
        let (root, intervals): (i32, [i32; 7]) = match self.style_mode {
            2 => (40, [0, 2, 3, 5, 7, 8, 10]),     // E minor (Rock)
            4 => (41, [0, 2, 4, 6, 7, 9, 11]),     // F Lydian (Dystopic Sci-Fi)
            5 => (38, [0, 2, 3, 5, 7, 9, 10]),     // D Dorian (House)
            1 | 6 => (36, [0, 1, 3, 5, 7, 8, 10]), // C Phrygian (Dark Techno / Metal)
            _ => (36, [0, 2, 3, 5, 7, 8, 10]),     // C minor (DnB / Dub)
        };
        let shift = (self.play_octave as i32) * 12 + (self.key_transpose as i32);
        let mut out = [36u8; 12];
        for (i, slot) in out.iter_mut().enumerate() {
            let deg = i % 7;
            let oct = (i / 7) as i32 * 12;
            *slot = (root + shift + intervals[deg] + oct).clamp(24, 96) as u8;
        }
        out
    }

    fn snap_midi_to_scale(&self, raw_midi: u8) -> u8 {
        if !self.scale_lock {
            return raw_midi.clamp(24, 96);
        }
        let scale = self.scale_notes_12();
        let mut best = scale[0];
        let mut best_dist = 128i32;
        for &n in &scale {
            let d = (n as i32 - raw_midi as i32).abs();
            if d < best_dist {
                best_dist = d;
                best = n;
            }
        }
        best
    }

    fn trigger_live_note(&mut self, midi: u8, record_if_armed: bool) {
        let m = midi.clamp(24, 96);
        self.held_midi = Some(m);
        let norm = ((m as f32) - 24.0) / 72.0;
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 13,
            value: norm.clamp(0.01, 1.0),
        });
        if record_if_armed && self.rec_melody {
            let step_count = if self.meter_7_8 { 14 } else { 16 };
            let step = (self.last_telem.step_16 as usize) % step_count;
            self.user_melody_ui[step] = m;
            let packed = (step * 128 + m as usize) as f32 / 2048.0;
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(0),
                param: 14,
                value: packed.clamp(0.001, 0.998),
            });
        }
    }

    fn release_live_note(&mut self, midi: Option<u8>) {
        if midi.is_none() || self.held_midi == midi {
            self.held_midi = None;
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(0),
                param: 13,
                value: 0.0,
            });
        }
    }

    fn clear_user_melody(&mut self) {
        self.user_melody_ui = [0; 16];
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 14,
            value: 1.0,
        });
        self.push_log("[MELODY] Cleared recorded melody (back to generative sequencer)");
    }

    fn midi_note_name(midi: u8) -> String {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let oct = (midi as i32 / 12) - 1;
        format!("{}{}", NAMES[(midi % 12) as usize], oct)
    }

    /// Retourne les 4 knobs Shift (`SEL + K1..K4` = `K5..K8`) spécifiques à chaque piste (prêt M-VAVE FM-1).
    fn shift_knob_specs(&self, page: usize) -> [(&'static str, f32, f32); 4] {
        let key_norm = ((self.key_transpose + 5) as f32 / 11.0).clamp(0.0, 1.0);
        let bpm_norm = ((self.kernel.bpm - 68.0) / 128.0).clamp(0.0, 1.0);
        match page {
            // N0 SEQUENCER
            0 => [
                ("ARP", self.arp_mode as f32 / 8.0, 0.0),
                ("STYLE", self.style_mode as f32 / 6.0, 0.0),
                ("MUT %", self.mutate_amount.clamp(0.05, 1.0), 0.35),
                ("BPM", bpm_norm, (124.0 - 68.0) / 128.0),
            ],
            // N1 LEAD / BASS
            1 => [
                ("ENGINE", self.lead_engine as f32 / 7.0, 0.0),
                ("KEY", key_norm, 5.0 / 11.0),
                ("ARP", self.arp_mode as f32 / 8.0, 0.0),
                ("ENERGY", self.kernel.macros.energy, 0.55),
            ],
            // N2 CHORDS
            2 => [
                ("KEY", key_norm, 5.0 / 11.0),
                ("PROG", self.style_mode as f32 / 6.0, 0.0),
                (
                    "DRONE",
                    if self.drone_enabled {
                        self.drone_level
                    } else {
                        0.0
                    },
                    0.0,
                ),
                ("MORPH", self.kernel.macros.morph, 0.0),
            ],
            // N3 DRUMS
            3 => [
                ("KIT", self.drum_kit as f32 / 7.0, 0.0),
                ("SWING", self.bank.pages[0].slots[1].value, 0.15),
                ("SMPL VOL", self.sampler_gain, 0.85),
                ("PUMP", self.fx_rack[3], 0.0),
            ],
            // N4 FX SPACE
            _ => [
                ("DRIVE", self.fx_rack[0], 0.0),
                ("CHORUS", self.fx_rack[1], 0.0),
                ("CRUSH", self.fx_rack[2], 0.0),
                ("PUMP", self.fx_rack[3], 0.0),
            ],
        }
    }

    /// Applique un changement sur l'un des 4 knobs Shift (`SEL + K1..K4` = `K5..K8`) de la piste active.
    fn apply_shift_knob(&mut self, page: usize, slot_idx: usize, v: f32) {
        let v = v.clamp(0.0, 1.0);
        match (page, slot_idx) {
            // N0 SEQUENCER : ARP, STYLE, MUT %, BPM
            (0, 0) | (1, 2) => {
                let m = ((v * 8.0).round() as usize).min(8);
                if m != self.arp_mode {
                    self.arp_mode = m;
                    self.sync_sequencer_and_engines();
                }
            }
            (0, 1) | (2, 1) => {
                let s = ((v * 6.0).round() as usize).min(6);
                if s != self.style_mode {
                    self.style_mode = s;
                    self.sync_sequencer_and_engines();
                    self.sync_drone();
                }
            }
            (0, 2) => {
                self.mutate_amount = v.clamp(0.05, 1.0);
            }
            (0, 3) => {
                let bpm = (68.0 + v * 128.0).round().clamp(68.0, 196.0);
                self.dispatch_command(ControlCommand::SetBpm(bpm));
            }
            // N1 LEAD / BASS : ENGINE, KEY, ARP, ENERGY
            (1, 0) => {
                let eng = ((v * 7.0).round() as usize).min(7);
                if eng != self.lead_engine {
                    self.lead_engine = eng;
                    self.sync_sequencer_and_engines();
                }
            }
            (1, 1) | (2, 0) => {
                let semi = ((v * 11.0).round() as i8) - 5; // -5..=+6
                if semi != self.key_transpose {
                    let delta = semi - self.key_transpose;
                    self.key_transpose = semi;
                    if self.user_melody_ui.iter().any(|&m| m >= 24) {
                        for step in 0..16 {
                            let m = self.user_melody_ui[step];
                            if m >= 24 {
                                let shifted = (m as i16 + delta as i16).clamp(24, 96) as u8;
                                self.user_melody_ui[step] = shifted;
                                let packed = (step * 128 + shifted as usize) as f32 / 2048.0;
                                self.dispatch_command(ControlCommand::SetNodeParam {
                                    node: NodeId(0),
                                    param: 14,
                                    value: packed.clamp(0.001, 0.998),
                                });
                            }
                        }
                    }
                    self.sync_sequencer_and_engines();
                }
            }
            (1, 3) => {
                self.dispatch_command(ControlCommand::SetMacro { index: 0, value: v });
            }
            // N2 CHORDS : KEY, PROG, DRONE, MORPH
            (2, 2) => {
                self.drone_level = v;
                self.drone_enabled = v > 0.02;
                self.sync_drone();
            }
            (2, 3) => {
                self.dispatch_command(ControlCommand::SetMacro { index: 3, value: v });
            }
            // N3 DRUMS : KIT, SWING, SMPL VOL, PUMP
            (3, 0) => {
                let k = ((v * 7.0).round() as usize).min(7);
                if k != self.drum_kit {
                    self.drum_kit = k;
                    self.sync_sequencer_and_engines();
                }
            }
            (3, 1) => {
                self.bank.pages[0].slots[1].value = v;
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(0),
                    param: 1,
                    value: v,
                });
            }
            (3, 2) => {
                self.sampler_gain = v;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(v));
            }
            (3, 3) | (4, 3) => {
                self.fx_rack[3] = v;
                self.sync_fx_rack();
            }
            // N4 FX SPACE : DRIVE, CHORUS, CRUSH, PUMP
            (4, 0) => {
                self.fx_rack[0] = v;
                self.sync_fx_rack();
            }
            (4, 1) => {
                self.fx_rack[1] = v;
                self.sync_fx_rack();
            }
            (4, 2) => {
                self.fx_rack[2] = v;
                self.sync_fx_rack();
            }
            _ => {}
        }
    }

    fn sync_drone(&mut self) {
        // Synchronise automatiquement la fondamentale du drone sur les 12 demi-tons chromatiques
        // en incluant la transposition globale `key_transpose` (zéro fausse note !)
        let base_semi: i32 = match self.style_mode {
            2 => 4, // E
            4 => 5, // F
            5 => 2, // D
            _ => 0, // C
        };
        let root_semi = (base_semi + self.key_transpose as i32).rem_euclid(12) as usize;
        let eff_lvl = if self.drone_enabled && self.solo_node.is_none() {
            self.drone_level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(4),
            param: 8,
            value: eff_lvl,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(4),
            param: 9,
            value: root_semi as f32 / 11.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(4),
            param: 10,
            value: self.drone_mode as f32 / 3.0,
        });
    }

    fn trigger_breakdown_drop(&mut self) {
        if self.breakdown_cycle.is_some() {
            return;
        }
        let snap = self.capture_snapshot();
        let start_bar = self.last_telem.bar_index;
        self.breakdown_cycle = Some((start_bar, snap, false));
        // Phase 1 (BREAK) : coupe TOUTES les percussions (perc-synth + Sampler), ouvre le High-Pass DJ (vide le bas) + Reverb/Chorus
        self.dispatch_command(ControlCommand::SetNodeMuted {
            node: NodeId(3),
            muted: true,
        });
        self.dj_filter = -0.34;
        let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(4),
            param: 0,
            value: 0.44,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(4),
            param: 3,
            value: 0.78,
        });
        self.fx_rack[1] = (self.fx_rack[1] + 0.35).min(0.80);
        self.sync_fx_rack();
        self.push_log("[LIVE ENGINE] BREAK (drums cut + HPF) -> BUILD -> DROP IMPACT (4+4 bars)");
    }

    fn update_live_automation(&mut self) {
        if !self.kernel.playing {
            return;
        }
        let cur_bar = self.last_telem.bar_index;
        let mut mute_sampler_for_break = false;
        let mut drop_boom_gain: Option<f32> = None;

        if let Some((start_bar, saved_snap, drop_fired)) = self.breakdown_cycle.clone() {
            let elapsed_bars = cur_bar.saturating_sub(start_bar);
            let step = self.last_telem.step_16;
            match elapsed_bars {
                0 | 1 => {
                    // PHASE 1 — BREAK : percussions coupées, HPF DJ monte doucement (-0.34 -> -0.48), espace aérien
                    mute_sampler_for_break = true;
                    let progress = ((elapsed_bars as f32) * 16.0 + step as f32) / 32.0;
                    self.dj_filter = -(0.34 + progress * 0.14);
                    let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 0,
                        value: 0.42 + progress * 0.20,
                    });
                }
                2 | 3 => {
                    // PHASE 2 — BUILD : HPF DJ monte jusqu'à -0.62, filtre & tension grimpent, stutter 1/8 -> 1/16, puis respiration sur le pas 15
                    mute_sampler_for_break = true;
                    let progress = (((elapsed_bars - 2) as f32) * 16.0 + step as f32) / 32.0;
                    self.dj_filter = -(0.48 + progress * 0.14);
                    let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 0,
                        value: 0.60 + progress * 0.34,
                    });
                    self.dispatch_command(ControlCommand::SetMacro {
                        index: 2,
                        value: (0.45 + progress * 0.50).clamp(0.0, 0.96),
                    });
                    let stut = if elapsed_bars == 3 && step >= 14 {
                        0.0
                    } else if elapsed_bars == 3 && step >= 12 {
                        0.9
                    } else if elapsed_bars == 3 && step >= 8 {
                        0.5
                    } else {
                        0.0
                    };
                    if (stut - self.stutter_held).abs() > 0.01 {
                        self.stutter_held = stut;
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(4),
                            param: 15,
                            value: stut,
                        });
                    }
                    // Vide d'air dramatique sur les 2 derniers pas (pas 14-15) : coupe la basse/lead pendant que la reverb flotte !
                    if elapsed_bars == 3 && step >= 14 && !self.node_muted[1] {
                        self.dispatch_command(ControlCommand::SetNodeMuted {
                            node: NodeId(1),
                            muted: true,
                        });
                    }
                }
                4 | 5 => {
                    // PHASE 3 — DROP IMPACT (2 mesures) : plusieurs gros booms Sub-Kick renforcés sur les temps forts !
                    if !drop_fired {
                        self.breakdown_cycle = Some((start_bar, saved_snap.clone(), true));
                        self.stutter_held = 0.0;
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(4),
                            param: 15,
                            value: 0.0,
                        });
                        self.dj_filter = 0.0;
                        let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(0.0));
                        self.restore_snapshot(&saved_snap);
                        self.dispatch_command(ControlCommand::SetNodeMuted {
                            node: NodeId(1),
                            muted: false,
                        });
                        self.dispatch_command(ControlCommand::SetNodeMuted {
                            node: NodeId(3),
                            muted: false,
                        });
                        if self.active_sample_pack == 0 {
                            let _ = self.cmd_tx.push(AudioCommand::TriggerSample {
                                slot: 3,
                                gain: 0.55,
                            });
                        }
                        // Boost réel des bus de mixage (câbles DAG) : Drums à 100 % et Lead/Basse +16 % !
                        self.set_track_mix_level(0, (saved_snap.track_levels[0] + 0.16).min(0.98));
                        self.set_track_mix_level(2, 1.0);
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(3),
                            param: 0,
                            value: 1.0,
                        });
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(3),
                            param: 3,
                            value: 1.0,
                        });
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(1),
                            param: 1,
                            value: (saved_snap.node_params[1][1] + 0.14).min(0.94),
                        });
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(1),
                            param: 3,
                            value: (saved_snap.node_params[1][3] + 0.12).min(0.95),
                        });
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(4),
                            param: 0,
                            value: 0.94,
                        });
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(4),
                            param: 3,
                            value: (saved_snap.node_params[4][3] - 0.14).max(0.16),
                        });
                        self.dispatch_command(ControlCommand::SetMacro {
                            index: 0,
                            value: 0.94,
                        });
                        self.fx_rack[0] = (saved_snap.fx_rack[0] + 0.14).min(0.68);
                        self.fx_rack[3] = saved_snap.fx_rack[3].max(0.44);
                        self.sync_fx_rack();
                        self.push_log(
                            "[LIVE ENGINE] DROP IMPACT! (2-bar multi-boom + 2-bar smooth return)",
                        );
                    }
                    // Plusieurs gros booms Sub (S1) calés sur les temps forts des 2 mesures de Drop :
                    // Mesure 1 du Drop : pas 0, 4, 8, 12 (4 gros coups) ; Mesure 2 : pas 0, 8 (2 coups de relance)
                    if elapsed_bars == 4 && step.is_multiple_of(4) {
                        drop_boom_gain = Some(if step == 0 { 1.0 } else { 0.86 });
                    } else if elapsed_bars == 5 && (step == 0 || step == 8) {
                        drop_boom_gain = Some(0.76);
                    }
                }
                6 | 7 => {
                    // PHASE 4 — FONDU PROGRESSIF (2 mesures) : redescend doucement tous les boosts vers le réglage normal !
                    let t =
                        ((((elapsed_bars - 6) as f32) * 16.0 + step as f32) / 31.0).clamp(0.0, 1.0);
                    let lerp = |a: f32, b: f32| a + (b - a) * t;

                    let boost_lead_mix = (saved_snap.track_levels[0] + 0.16).min(0.98);
                    self.set_track_mix_level(0, lerp(boost_lead_mix, saved_snap.track_levels[0]));
                    self.set_track_mix_level(2, lerp(1.0, saved_snap.track_levels[2]));

                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(3),
                        param: 0,
                        value: lerp(1.0, saved_snap.node_params[3][0]),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(3),
                        param: 3,
                        value: lerp(1.0, saved_snap.node_params[3][3]),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(1),
                        param: 1,
                        value: lerp(
                            (saved_snap.node_params[1][1] + 0.14).min(0.94),
                            saved_snap.node_params[1][1],
                        ),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(1),
                        param: 3,
                        value: lerp(
                            (saved_snap.node_params[1][3] + 0.12).min(0.95),
                            saved_snap.node_params[1][3],
                        ),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 0,
                        value: lerp(0.94, saved_snap.node_params[4][0]),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 3,
                        value: lerp(
                            (saved_snap.node_params[4][3] - 0.14).max(0.16),
                            saved_snap.node_params[4][3],
                        ),
                    });
                    self.dispatch_command(ControlCommand::SetMacro {
                        index: 0,
                        value: lerp(0.94, saved_snap.macros[0]),
                    });
                    self.fx_rack[0] = lerp(
                        (saved_snap.fx_rack[0] + 0.14).min(0.68),
                        saved_snap.fx_rack[0],
                    );
                    self.fx_rack[3] = lerp(saved_snap.fx_rack[3].max(0.44), saved_snap.fx_rack[3]);
                    self.sync_fx_rack();
                }
                _ => {
                    // PHASE 4 — SETTLE : retour tout en douceur au mix d'origine après les 4 mesures d'impact
                    self.breakdown_cycle = None;
                    self.dj_filter = 0.0;
                    let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(0.0));
                    self.restore_snapshot(&saved_snap);
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(1),
                        muted: false,
                    });
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: false,
                    });
                    self.push_log("[LIVE ENGINE] DROP boost settled cleanly to original mix");
                }
            }
        }

        // 0. Synchronisation du séquenceur Sampler WAV RT-accurate (zéro jitter 60 Hz !) + Impact Drop
        let solo_mutes_sampler = self.solo_node.is_some() && self.solo_node != Some(3);
        self.sync_rt_sampler_sequencer(
            mute_sampler_for_break || self.sampler_muted || solo_mutes_sampler,
        );
        let cur_step = self.last_telem.step_16;
        let step_count = if self.meter_7_8 { 14u8 } else { 16u8 };
        if cur_step != self.last_sample_step {
            self.last_sample_step = cur_step;
            if let Some(boom_g) = drop_boom_gain {
                let _ = self.cmd_tx.push(AudioCommand::TriggerSample {
                    slot: 0,
                    gain: boom_g,
                });
            }
            // Transition rapide du bouton NEW RIFF : cale sur le prochain temps (tous les 4 pas = ~0.2-0.4s max !)
            if self.pending_riff.is_some() {
                let next_beat_is_now = cur_step.is_multiple_of(4);
                if next_beat_is_now {
                    if let Some((notes, arch_name, saved_flt)) = self.pending_riff.take() {
                        let _ = self.cmd_tx.push(AudioCommand::TransitionDip {
                            out_ms: 25.0,
                            in_ms: 65.0,
                        });
                        self.commit_riff_notes(notes, arch_name);
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(1),
                            param: 1,
                            value: saved_flt,
                        });
                    }
                } else if (cur_step % 4) == 3
                    && let Some((_, _, saved_flt)) = self.pending_riff
                {
                    let dip = (saved_flt * 0.85).clamp(0.20, 0.92);
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(1),
                        param: 1,
                        value: dip,
                    });
                }
            }

            // Transition rapide du bouton GEN TRACK : cale sur la prochaine demi-mesure (pas 0 ou 8 = ~0.5-0.8s max !)
            if let Some((saved_cut, saved_rev)) = self.pending_gen_track {
                let half = step_count / 2; // 8 en 4/4, 7 en 7/8
                let on_boundary = cur_step == 0 || cur_step == half;
                let pre_boundary =
                    cur_step == step_count.saturating_sub(1) || cur_step == half.saturating_sub(1);
                if on_boundary {
                    self.pending_gen_track = None;
                    self.pending_riff = None;
                    self.generate_fresh_track();
                    let _ = self.cmd_tx.push(AudioCommand::FadeTo {
                        target: 1.0,
                        ms: 110.0,
                    });
                } else if pre_boundary {
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 0,
                        value: (saved_cut * 0.45).clamp(0.24, 0.90),
                    });
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: 3,
                        value: (saved_rev + 0.18).min(0.82),
                    });
                    let _ = self.cmd_tx.push(AudioCommand::FadeTo {
                        target: 0.0,
                        ms: 95.0,
                    });
                }
            }
        }

        if cur_bar > self.last_handled_bar {
            self.last_handled_bar = cur_bar;

            // Probabilité Euclidienne vivante (façon JIANT FM) : ré-évalue chaque mesure les pistes avec PROB < 100%
            if self.euclid_open {
                for t in 0..8 {
                    if self.euclid_prob[t] < 100 {
                        self.apply_euclid_track(t);
                    }
                }
            }

            // Follow Actions Ableton-style sur les Scènes A-H
            if self.scene_chain_bars > 0
                && cur_bar.is_multiple_of(self.scene_chain_bars)
                && self.breakdown_cycle.is_none()
            {
                let saved: Vec<usize> = self
                    .scenes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| s.as_ref().map(|_| i))
                    .collect();
                if saved.len() >= 2 {
                    let pos = saved
                        .iter()
                        .position(|&i| i == self.active_scene)
                        .unwrap_or(0);
                    let next_idx = saved[(pos + 1) % saved.len()];
                    if let Some(snap) = self.scenes[next_idx].clone() {
                        self.active_scene = next_idx;
                        self.restore_snapshot(&snap);
                        self.push_log(format!(
                            "[FOLLOW] Auto-switched to Scene {}",
                            (b'A' + next_idx as u8) as char
                        ));
                    }
                }
            }

            if self.auto_mutate_bars > 0
                && cur_bar.is_multiple_of(self.auto_mutate_bars)
                && self.breakdown_cycle.is_none()
            {
                self.mutate_targeted();
            }

            if self.auto_drop_enabled
                && cur_bar > 0
                && cur_bar.is_multiple_of(16)
                && self.breakdown_cycle.is_none()
            {
                self.trigger_breakdown_drop();
            }
        }
    }

    fn sync_fx_rack(&mut self) {
        let rack = self.fx_rack;
        for (i, v) in rack.into_iter().enumerate() {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: 11 + i as u32,
                value: v.clamp(0.0, 1.0),
            });
        }
    }

    fn refresh_pattern_line(&mut self) {
        let len = if self.meter_7_8 { 14 } else { 16 };
        let fmt_mask = |m: u16| -> String {
            (0..len)
                .map(|i| if (m & (1u16 << i)) != 0 { 'x' } else { '.' })
                .collect()
        };
        self.pattern_line = format!(
            "k: {} | s: {} | h: {}",
            fmt_mask(self.kick_mask),
            fmt_mask(self.snare_mask),
            fmt_mask(self.hat_mask)
        );
    }

    fn parse_note_token(tok: &str) -> Option<u8> {
        let t = tok.trim().to_ascii_lowercase();
        if t.is_empty() || t == "." || t == "~" || t == "-" {
            return None;
        }
        let bytes = t.as_bytes();
        let base: i32 = match bytes[0] {
            b'c' => 0,
            b'd' => 2,
            b'e' => 4,
            b'f' => 5,
            b'g' => 7,
            b'a' => 9,
            b'b' => 11,
            _ => return None,
        };
        let mut idx = 1usize;
        let mut acc = 0i32;
        if idx < bytes.len() {
            if bytes[idx] == b'#' || bytes[idx] == b's' {
                acc = 1;
                idx += 1;
            } else if bytes[idx] == b'b' {
                acc = -1;
                idx += 1;
            }
        }
        let oct: i32 = t[idx..].parse().unwrap_or(2);
        let midi = (oct + 1) * 12 + base + acc;
        Some(midi.clamp(24, 96) as u8)
    }

    fn load_wav_into_slot(&mut self, slot: usize, path: &std::path::Path) {
        let s = slot % MAX_SAMPLE_SLOTS;
        match decode_wav_file(path) {
            Ok(buf) => {
                let name = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("sample")
                    .chars()
                    .take(16)
                    .collect::<String>();
                self.sampler_names[s] = name.clone();
                let _ = self.cmd_tx.push(AudioCommand::LoadSample {
                    slot: s,
                    buffer: Box::new(buf),
                });
                let _ = self.cmd_tx.push(AudioCommand::TriggerSample {
                    slot: s,
                    gain: 0.95,
                });
                self.push_log(format!("[SAMPLER] Loaded '{name}' into S{}", s + 1));
            }
            Err(e) => {
                self.push_log(format!("[SAMPLER ERR] {}: {e}", path.display()));
            }
        }
    }

    fn apply_pattern_line(&mut self) {
        let parse_mask = |s: &str| -> u16 {
            let mut m = 0u16;
            for (i, ch) in s
                .chars()
                .filter(|c| matches!(c, 'x' | 'X' | '1' | '.' | '~' | '-' | '0'))
                .take(16)
                .enumerate()
            {
                if matches!(ch, 'x' | 'X' | '1') {
                    m |= 1u16 << i;
                }
            }
            m
        };
        let line = self.pattern_line.clone();
        for part in line.split('|') {
            let trimmed = part.trim();
            if let Some(rest) = trimmed.strip_prefix("k:") {
                self.kick_mask = parse_mask(rest);
            } else if let Some(rest) = trimmed.strip_prefix("s:") {
                self.snare_mask = parse_mask(rest);
            } else if let Some(rest) = trimmed.strip_prefix("h:") {
                self.hat_mask = parse_mask(rest);
            } else if let Some(rest) = trimmed.strip_prefix("m:") {
                self.clear_user_melody();
                for (step, tok) in rest.split_whitespace().take(16).enumerate() {
                    if let Some(midi) = Self::parse_note_token(tok) {
                        self.user_melody_ui[step] = midi;
                        let packed = (step * 128 + midi as usize) as f32 / 2048.0;
                        self.dispatch_command(ControlCommand::SetNodeParam {
                            node: NodeId(0),
                            param: 14,
                            value: packed.clamp(0.001, 0.998),
                        });
                    }
                }
            }
        }
        self.sync_sequencer_and_engines();
    }

    fn strudel_note_name(midi: u8) -> String {
        const NAMES: [&str; 12] = [
            "c", "c#", "d", "eb", "e", "f", "f#", "g", "ab", "a", "bb", "b",
        ];
        let oct = (midi as i32 / 12) - 1;
        format!("{}{}", NAMES[(midi % 12) as usize], oct)
    }

    fn mask_to_strudel_struct(mask: u16, steps: usize) -> String {
        (0..steps.min(16))
            .map(|i| if (mask & (1u16 << i)) != 0 { "x" } else { "~" })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn generate_strudel_code(&self) -> String {
        let steps = if self.meter_7_8 { 14 } else { 16 };
        let bpm = self.kernel.bpm.round() as i32;
        let preset_name = self
            .active_preset_idx
            .and_then(|i| PRESETS.get(i))
            .map(|p| format!("{} [{}]", p.name, p.category.label()))
            .unwrap_or_else(|| "Custom Patch".to_string());
        let style_label = STYLE_NAMES
            .get(self.style_mode)
            .copied()
            .unwrap_or("DnB Cm9");
        let engine_label = LEAD_ENGINES
            .get(self.lead_engine)
            .copied()
            .unwrap_or("REESE BASS");
        let kit_label = DRUM_KITS
            .get(self.drum_kit)
            .copied()
            .unwrap_or("909 TECHNO");
        let meter_str = if self.meter_7_8 { "7/8" } else { "4/4" };
        let cps_expr = if self.meter_7_8 {
            format!("{bpm}/60/3.5")
        } else {
            format!("{bpm}/60/4")
        };

        let mut out = String::with_capacity(1400);
        out.push_str(&format!(
            "// LeVigilant -> Strudel.cc Live Mirror\n\
             // Track : {preset_name} | {bpm} BPM ({meter_str}) | Key {:+} st | {style_label}\n\
             // Voice : {engine_label} | Kit: {kit_label}\n\
             setcps({cps_expr})\n\n\
             stack(\n",
            self.key_transpose
        ));

        // 1. DRUMS (bd / sd / hh + classic machine bank + swing)
        let bank = match self.drum_kit {
            0 | 5 => "RolandTR909",
            1 | 6 => "AkaiMPC60",
            2 => "LinnDrum",
            3 | 4 => "RolandTR808",
            _ => "RolandTR707",
        };
        let drum_bus = self.track_levels[2].clamp(0.0, 1.0);
        let k_gain = (0.35 + self.bank.pages[3].slots[0].value * 0.65) * drum_bus;
        let s_gain = (0.30 + self.bank.pages[3].slots[1].value * 0.60) * drum_bus;
        let h_gain = (0.18 + self.bank.pages[3].slots[2].value * 0.42) * drum_bus;
        let swing = self.bank.pages[0].slots[1].value;
        let swing_str = if swing > 0.05 {
            format!(".swingBy({:.2}, 4)", (swing * 0.34).clamp(0.02, 0.34))
        } else {
            String::new()
        };
        let drum_mute = if self.node_muted[3] {
            ".gain(0) // MUTED"
        } else {
            ""
        };
        out.push_str(&format!(
            "  // === DRUMS ({kit_label}) ===\n\
             \x20 stack(\n\
             \x20   s(\"bd\").struct(\"{}\").gain({:.2}),\n\
             \x20   s(\"sd\").struct(\"{}\").gain({:.2}),\n\
             \x20   s(\"hh\").struct(\"{}\").gain({:.2})\n\
             \x20 ).bank(\"{bank}\"){swing_str}{drum_mute},\n\n",
            Self::mask_to_strudel_struct(self.kick_mask, steps),
            k_gain,
            Self::mask_to_strudel_struct(self.snare_mask, steps),
            s_gain,
            Self::mask_to_strudel_struct(self.hat_mask, steps),
            h_gain,
        ));

        // 2. SAMPLER WAV TRACKS (S1..S4 when active)
        let mut any_sample = false;
        for slot in 0..MAX_SAMPLE_SLOTS {
            let mask = self.sample_masks[slot];
            if mask == 0 {
                continue;
            }
            if !any_sample {
                out.push_str("  // === SAMPLER WAV LAYERS ===\n");
                any_sample = true;
            }
            let lower = self.sampler_names[slot].to_ascii_lowercase();
            let s_tok = if lower.contains("kick") || lower.contains("bd") || lower.contains("sub") {
                "bd"
            } else if lower.contains("snare") || lower.contains("sd") {
                "sd"
            } else if lower.contains("clap") || lower.contains("cp") {
                "cp"
            } else if lower.contains("hat") || lower.contains("hh") || lower.contains("cym") {
                "oh"
            } else if lower.contains("rim") {
                "rim"
            } else {
                "perc"
            };
            let smpl_gain = (self.sampler_gain * 0.78).clamp(0.05, 1.0);
            out.push_str(&format!(
                "  s(\"{s_tok}\").bank(\"{bank}\").struct(\"{}\").gain({smpl_gain:.2}), // S{}: {}\n",
                Self::mask_to_strudel_struct(mask, steps),
                slot + 1,
                self.sampler_names[slot]
            ));
        }
        if any_sample {
            out.push('\n');
        }

        // 3. LEAD / BASS MELODY
        let has_user_mel = self.user_melody_ui.iter().any(|&n| n >= 24);
        let tr = self.key_transpose as i32;
        let lead_tokens: Vec<String> = if has_user_mel {
            (0..steps)
                .map(|i| {
                    let m = self.user_melody_ui[i];
                    if m >= 24 {
                        Self::strudel_note_name(m)
                    } else {
                        "~".to_string()
                    }
                })
                .collect()
        } else {
            // Derive a faithful 16/14-step riff matching the active clock-logic style + transpose
            let base_pat: [Option<i32>; 16] = match self.style_mode {
                1 => [
                    Some(36),
                    None,
                    Some(36),
                    Some(37),
                    None,
                    Some(36),
                    Some(43),
                    None,
                    Some(36),
                    None,
                    Some(39),
                    None,
                    Some(37),
                    None,
                    Some(36),
                    None,
                ],
                2 => [
                    Some(40),
                    None,
                    Some(40),
                    None,
                    Some(47),
                    None,
                    Some(40),
                    Some(43),
                    Some(45),
                    None,
                    Some(43),
                    None,
                    Some(42),
                    None,
                    Some(40),
                    None,
                ],
                3 => [
                    Some(36),
                    None,
                    None,
                    Some(39),
                    None,
                    None,
                    Some(43),
                    None,
                    None,
                    Some(41),
                    None,
                    None,
                    Some(39),
                    None,
                    Some(34),
                    None,
                ],
                4 => [
                    Some(41),
                    None,
                    None,
                    None,
                    Some(48),
                    None,
                    None,
                    Some(52),
                    Some(50),
                    None,
                    None,
                    None,
                    Some(47),
                    None,
                    None,
                    None,
                ],
                5 => [
                    Some(38),
                    None,
                    None,
                    Some(41),
                    None,
                    Some(45),
                    None,
                    None,
                    Some(38),
                    None,
                    Some(48),
                    None,
                    Some(45),
                    None,
                    Some(41),
                    None,
                ],
                6 => {
                    // Metal Drop-C: lock chugs directly to active kick_mask just like clock-logic
                    let mut p = [None; 16];
                    for (i, slot) in p.iter_mut().enumerate() {
                        if (self.kick_mask & (1u16 << i)) != 0 {
                            *slot = Some(match i {
                                6 | 7 => 37,   // Db2 Phrygian crunch
                                12 | 13 => 39, // Eb2 tension
                                14 | 15 => 37,
                                _ => 36, // C2 Drop-C palm mute chug
                            });
                        }
                    }
                    p
                }
                _ => [
                    Some(36),
                    None,
                    None,
                    Some(39),
                    None,
                    None,
                    Some(43),
                    None,
                    None,
                    None,
                    Some(46),
                    None,
                    Some(43),
                    None,
                    Some(39),
                    None,
                ],
            };
            (0..steps)
                .map(|i| match base_pat[i] {
                    Some(m) => Self::strudel_note_name((m + tr).clamp(24, 96) as u8),
                    None => "~".to_string(),
                })
                .collect()
        };
        let lead_flt =
            (180.0 + self.bank.pages[1].slots[1].value.powf(2.0) * 5800.0).round() as i32;
        let lead_dec = 0.12 + self.bank.pages[1].slots[2].value * 0.45;
        let lead_gain = (self.track_levels[0] * (0.45 + self.bank.pages[1].slots[3].value * 0.55))
            .clamp(0.05, 1.0);
        let voice_chain = match self.lead_engine {
            0 => format!(".s(\"sawtooth\").lpf({lead_flt}).lpq(8).lpenv(3).decay({lead_dec:.2})"),
            1 => format!(".s(\"supersaw\").detune(0.35).lpf({lead_flt}).decay({lead_dec:.2})"),
            2 => format!(
                ".s(\"sawtooth\").lpf({lead_flt}).distort(0.75).decay({:.2})",
                lead_dec.min(0.24)
            ),
            3 => format!(".s(\"supersaw\").attack(0.08).release(0.45).lpf({lead_flt})"),
            4 => format!(".s(\"triangle\").fm(3.5).fmh(2).lpf({lead_flt}).decay({lead_dec:.2})"),
            5 => format!(".s(\"sawtooth\").lpf(sine.range(180,{lead_flt}).fast(2)).lpq(5)"),
            6 => format!(".s(\"sawtooth\").lpf({lead_flt}).lpq(6).lpenv(2.5).decay({lead_dec:.2})"),
            _ => format!(".s(\"sine\").fm(4.2).fmh(3).lpf({lead_flt}).decay({lead_dec:.2})"),
        };
        let arp_chain = if self.arp_mode > 0 {
            let arp_lbl = ARP_MODES.get(self.arp_mode).copied().unwrap_or("ARP");
            format!(".off(1/16, x => x.add(7)) /* ARP: {arp_lbl} */")
        } else {
            String::new()
        };
        let lead_mute = if self.node_muted[1] {
            ".gain(0) // MUTED"
        } else {
            ""
        };
        out.push_str(&format!(
            "  // === LEAD / BASS ({engine_label}) ===\n\
             \x20 note(\"{}\")\n\
             \x20   {voice_chain}{arp_chain}.gain({lead_gain:.2}){lead_mute},\n\n",
            lead_tokens.join(" ")
        ));

        // 4. CHORDS PAD (exact 4-bar voicings matching chord-pad + key_transpose)
        let chord_midis: [[i32; 4]; 4] = match self.style_mode {
            1 => [
                [48, 49, 55, 60],
                [48, 51, 55, 61],
                [49, 55, 56, 60],
                [48, 51, 55, 58],
            ],
            2 => [
                [52, 59, 64, 71],
                [48, 55, 60, 67],
                [55, 62, 67, 59],
                [50, 57, 62, 69],
            ],
            3 => [
                [48, 51, 55, 58],
                [46, 50, 53, 58],
                [44, 48, 51, 56],
                [43, 46, 50, 55],
            ],
            4 => [
                [53, 57, 59, 64],
                [55, 59, 62, 67],
                [57, 60, 64, 67],
                [53, 57, 60, 64],
            ],
            5 => [
                [50, 53, 57, 64],
                [55, 58, 62, 65],
                [58, 62, 65, 69],
                [57, 61, 64, 67],
            ],
            6 => [
                [48, 55, 60, 67],
                [49, 56, 61, 68],
                [46, 53, 58, 65],
                [44, 51, 56, 63],
            ],
            _ => [
                [48, 51, 55, 62],
                [53, 56, 60, 67],
                [56, 60, 63, 67],
                [55, 58, 62, 65],
            ],
        };
        let chord_seq = chord_midis
            .iter()
            .map(|c| {
                let notes = c
                    .iter()
                    .map(|&m| Self::strudel_note_name((m + tr).clamp(36, 84) as u8))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("[{notes}]")
            })
            .collect::<Vec<_>>()
            .join(" ");
        let ch_flt = (320.0 + self.bank.pages[2].slots[2].value.powf(2.0) * 4200.0).round() as i32;
        let ch_gain =
            (self.track_levels[1] * self.bank.pages[2].slots[0].value * 0.72).clamp(0.05, 0.85);
        let ch_mute = if self.node_muted[2] {
            ".gain(0) // MUTED"
        } else {
            ""
        };
        let ch_comma = if self.drone_enabled { "," } else { "" };
        out.push_str(&format!(
            "  // === CHORDS PAD ({style_label}) ===\n\
             \x20 note(\"<{chord_seq}>\").slow(4)\n\
             \x20   .s(\"supersaw\").lpf({ch_flt}).attack(0.18).release(0.65).gain({ch_gain:.2}){ch_mute}{ch_comma}\n"
        ));

        // 5. BACKGROUND DRONE (optional, Sillon-inspired)
        if self.drone_enabled {
            let root = (36 + tr).clamp(24, 60) as u8;
            let fifth = (root as i32 + 7).clamp(24, 72) as u8;
            let dr_gain = (self.drone_level * 0.45).clamp(0.05, 0.55);
            out.push_str(&format!(
                "\n  // === BACKGROUND DRONE ===\n\
                 \x20 note(\"[{},{}]\").s(\"sine\").lpf(420).gain({dr_gain:.2}).room(0.65)\n",
                Self::strudel_note_name(root),
                Self::strudel_note_name(fifth),
            ));
        }

        // 6. MASTER FX CHAIN (dub-space + FX Rack)
        out.push(')');
        let m_cut = self.bank.pages[4].slots[0].value;
        let m_del = self.bank.pages[4].slots[2].value;
        let m_fb = (0.25 + m_del * 0.45).clamp(0.20, 0.72);
        let m_rev = self.bank.pages[4].slots[3].value;
        if m_cut < 0.90 {
            let hz = (260.0 + m_cut.powf(2.2) * 14000.0).round() as i32;
            out.push_str(&format!("\n  .lpf({hz})"));
        }
        if m_del > 0.04 {
            out.push_str(&format!(
                "\n  .delay({:.2}).delayfeedback({:.2})",
                (m_del * 0.55).clamp(0.05, 0.65),
                m_fb
            ));
        }
        if m_rev > 0.04 {
            out.push_str(&format!(
                "\n  .room({:.2})",
                (m_rev * 0.75).clamp(0.05, 0.85)
            ));
        }
        if self.fx_rack[0] > 0.05 {
            out.push_str(&format!(
                "\n  .distort({:.2})",
                (self.fx_rack[0] * 0.75).clamp(0.05, 0.85)
            ));
        }
        if self.fx_rack[2] > 0.05 {
            let bits = (14.0 - self.fx_rack[2] * 10.0).round().clamp(4.0, 14.0) as i32;
            out.push_str(&format!("\n  .crush({bits})"));
        }
        out.push('\n');
        out
    }

    fn apply_strudel_code(&mut self) {
        let code = self.strudel_code.clone();
        let parse_struct_mask = |s: &str| -> u16 {
            let mut m = 0u16;
            for (i, tok) in s.split_whitespace().take(16).enumerate() {
                if matches!(tok, "x" | "X" | "1" | "t" | "true") {
                    m |= 1u16 << i;
                }
            }
            m
        };
        let extract_quoted = |line: &str, key: &str| -> Option<String> {
            let pos = line.find(key)?;
            let rest = &line[pos + key.len()..];
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        };

        let mut applied = 0usize;
        for raw_line in code.lines() {
            let line = raw_line.trim();
            if line.starts_with("//") || line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("setcps(")
                && let Some(inner) = rest.split(')').next()
                && let Some(bpm_str) = inner.split('/').next()
                && let Ok(bpm) = bpm_str.trim().parse::<f32>()
            {
                self.dispatch_command(ControlCommand::SetBpm(bpm.clamp(60.0, 200.0)));
                applied += 1;
            } else if let Some(rest) = line.strip_prefix("setcpm(")
                && let Some(inner) = rest.split(')').next()
                && let Ok(bpm) = inner.trim().parse::<f32>()
            {
                self.dispatch_command(ControlCommand::SetBpm(bpm.clamp(60.0, 200.0)));
                applied += 1;
            }

            if line.contains("s(\"bd\")") && !line.contains("// S") {
                if let Some(st) = extract_quoted(line, ".struct(\"") {
                    self.kick_mask = parse_struct_mask(&st);
                    applied += 1;
                }
            } else if line.contains("s(\"sd\")") && !line.contains("// S") {
                if let Some(st) = extract_quoted(line, ".struct(\"") {
                    self.snare_mask = parse_struct_mask(&st);
                    applied += 1;
                }
            } else if line.contains("s(\"hh\")") && !line.contains("// S") {
                if let Some(st) = extract_quoted(line, ".struct(\"") {
                    self.hat_mask = parse_struct_mask(&st);
                    applied += 1;
                }
            } else if let Some(notes_str) = extract_quoted(line, "note(\"") {
                // Only apply single-voice Lead/Bass lines (skip chord progressions `<[...]>`, drone `[c2,g2]`)
                if !notes_str.contains('<') && !notes_str.contains('[') {
                    self.clear_user_melody();
                    for (step, tok) in notes_str.split_whitespace().take(16).enumerate() {
                        if let Some(midi) = Self::parse_note_token(tok) {
                            self.user_melody_ui[step] = midi;
                            let packed = (step * 128 + midi as usize) as f32 / 2048.0;
                            self.dispatch_command(ControlCommand::SetNodeParam {
                                node: NodeId(0),
                                param: 14,
                                value: packed.clamp(0.001, 0.998),
                            });
                        }
                    }
                    applied += 1;
                }
            }
        }

        if applied > 0 {
            self.sync_kit_wav_masks_if_acoustic();
            self.sync_sequencer_and_engines();
            self.sync_rt_sampler_sequencer(self.sampler_muted);
            self.push_log(format!(
                "[STRUDEL] Applied {applied} pattern layer(s) to LeVigilant engine"
            ));
        } else {
            self.push_log("[STRUDEL] No recognized setcps / bd / sd / hh / note() lines found");
        }
    }

    fn apply_preset(&mut self, idx: usize) {
        let Some(p) = PRESETS.get(idx) else {
            return;
        };
        if self.kernel.playing {
            let _ = self.cmd_tx.push(AudioCommand::TransitionDip {
                out_ms: 30.0,
                in_ms: 75.0,
            });
        }
        self.selected_category = p.category;
        self.active_preset_idx = Some(idx);
        self.kick_mask = p.kick_mask;
        self.snare_mask = p.snare_mask;
        self.hat_mask = p.hat_mask;
        self.meter_7_8 = p.meter_7_8;
        self.lead_engine = p.lead_engine;
        self.drum_kit = p.drum_kit;
        self.style_mode = p.style_mode;
        self.arp_mode = 0;
        self.key_transpose = 0;
        self.clear_user_melody();
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 9,
            value: 0.0,
        });
        // Chaque preset reçoit un seed et un swing dédiés pour une mélodie & un groove vraiment propres !
        let preset_seed = ((idx * 37 + 13) % 97) as f32 / 97.0;
        let preset_swing = match p.category {
            PresetCategory::BassHouse | PresetCategory::HouseGroove => 0.34,
            PresetCategory::DubAndBass | PresetCategory::DrumAndBass => 0.24,
            PresetCategory::Techno | PresetCategory::AcidRave => 0.12,
            _ => 0.08,
        };
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 1,
            value: preset_swing,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(0),
            param: 3,
            value: preset_seed,
        });
        self.sync_sequencer_and_engines();

        self.solo_node = None;
        self.sampler_muted = false;
        for n in 1..=3 {
            let muted = n == 3 && p.mute_drums;
            self.dispatch_command(ControlCommand::SetNodeMuted {
                node: NodeId(n as u32),
                muted,
            });
        }

        self.dispatch_command(ControlCommand::SetBpm(p.bpm));
        self.dispatch_command(ControlCommand::SetAutoArrange(p.auto_arrange));
        for (t_idx, &lvl) in p.mix.iter().enumerate() {
            self.set_track_mix_level(t_idx, lvl);
        }
        for (i, &v) in p.macros.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetMacro {
                index: i as u8,
                value: v,
            });
        }
        for (i, &v) in p.lead_params.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(1),
                param: i as u32,
                value: v,
            });
        }
        for (i, &v) in p.chord_params.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(2),
                param: i as u32,
                value: v,
            });
        }
        for (i, &v) in p.fx_params.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(4),
                param: i as u32,
                value: v,
            });
        }
        // Auto-appairage cohérent par catégorie : charge les vrais WAV locaux (`samples/...`) s'ils existent,
        // sinon le Pack natif correspondant, + nuances FX signature de chaque style !
        self.sample_masks = [0; MAX_SAMPLE_SLOTS];
        self.fx_rack = [0.0; 4];
        let local_auto: Option<(&str, [u16; 4])> = match p.category {
            PresetCategory::MetalCore => {
                let crash_mask = if p.name.contains("Breakdown") || p.name.contains("Djent") {
                    (1 << 0) | (1 << 8) // Breakdown Crash/China sur temps 1 & 3 (jamais spammé!)
                } else {
                    1 << 0 // Impact Crash propre sur le temps 1 uniquement
                };
                Some((
                    "AVL-Metal",
                    [
                        p.kick_mask,  // S1: Studio Pearl 22" Kick (RT sample-accurate!)
                        p.snare_mask, // S2: Studio PorkPie Snare (RT sample-accurate!)
                        p.hat_mask,   // S3: Sabian Rock Semi-Open Hat
                        crash_mask,   // S4: Sabian AA 16" Crash dosé
                    ],
                ))
            }
            PresetCategory::RockPostPunk => Some((
                "AVL-Rock",
                [
                    p.kick_mask,  // S1: Studio Ludwig 26" Kick
                    p.snare_mask, // S2: Studio Pearl Snare
                    p.hat_mask,   // S3: Sabian Rock Closed Hat
                    1 << 0,       // S4: Zildjian A 20" Crash on beat 1
                ],
            )),
            PresetCategory::AnalogFm1 => {
                if p.name.contains("Italo") {
                    Some((
                        "LinnDrum",
                        [
                            0,
                            (1 << 4) | (1 << 12), // S2: Iconic LinnDrum Snare
                            (1 << 4) | (1 << 12), // S3: LinnDrum Clap
                            (1 << 2) | (1 << 6) | (1 << 10) | (1 << 14),
                        ],
                    ))
                } else if p.name.contains("808")
                    || p.name.contains("P-Funk")
                    || p.name.contains("G-Funk")
                {
                    Some((
                        "TR-808",
                        [
                            0,
                            0,
                            (1 << 4) | (1 << 12), // S3: Crisp TR-808 Clap
                            (1 << 2) | (1 << 6) | (1 << 10) | (1 << 14),
                        ],
                    ))
                } else {
                    None
                }
            }
            PresetCategory::MedievalFolk => Some((
                "VCSL-Medieval",
                [
                    (1 << 0) | (1 << 8),                         // S1: Frame Drum
                    (1 << 3) | (1 << 6) | (1 << 11) | (1 << 14), // S2: Darbuka
                    (1 << 0) | (1 << 10),                        // S3: Folk Harp Low
                    (1 << 4) | (1 << 12),                        // S4: Folk Harp High
                ],
            )),
            PresetCategory::LoFiBoomBap => Some((
                "AkaiMPC60",
                [
                    (1 << 0) | (1 << 7) | (1 << 10), // S1: MPC60 Kick 12-bit
                    (1 << 4) | (1 << 12),            // S2: MPC60 Snare 12-bit
                    (1 << 2) | (1 << 6) | (1 << 14), // S3: MPC60 Closed Hat
                    1 << 15,                         // S4: MPC60 Open Hat
                ],
            )),
            PresetCategory::Techno | PresetCategory::EdmFestival => Some((
                "TR-909",
                [
                    0,
                    0,
                    (1 << 4) | (1 << 12),                        // S3: 909 Clap
                    (1 << 2) | (1 << 6) | (1 << 10) | (1 << 14), // S4: 909 Open Hat
                ],
            )),
            _ => None,
        };

        let mut loaded_local = false;
        if let Some((folder, masks)) = local_auto {
            let dir = std::path::Path::new("samples").join(folder);
            if dir.is_dir() {
                self.load_local_wav_pack(&dir, folder);
                self.sample_masks = masks;
                loaded_local = true;
            }
        }
        if !loaded_local {
            let target_pack = p.category.default_sample_pack();
            if target_pack != self.active_sample_pack {
                self.load_sample_pack(target_pack);
            }
            if let Some((_, masks)) = local_auto {
                self.sample_masks = masks;
            }
        }

        let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.0));
        match p.category {
            PresetCategory::MetalCore => {
                self.fx_rack[0] = 0.22; // Chaleur bus console
                self.sampler_gain = 1.12;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.12));
                // Compresseur parallèle Studio Drum Bus API/SSL sur AVL-Metal = claque & impact Metalcore/Slipknot !
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.92));
                // Coupe le pad synthé (zéro boue!) et garde le layer trigger-kick/snare serré (mix[2] = 0.56)
                // en renfort de la vraie batterie acoustique AVL-Metal !
                self.dispatch_command(ControlCommand::SetNodeMuted {
                    node: NodeId(2),
                    muted: true,
                });
                self.dispatch_command(ControlCommand::SetNodeMuted {
                    node: NodeId(3),
                    muted: false,
                });
            }
            PresetCategory::RockPostPunk => {
                self.fx_rack[0] = 0.20; // Drive analogique rock
                self.sampler_gain = 1.05;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.05));
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.76));
                if loaded_local {
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: true,
                    });
                }
            }
            PresetCategory::AnalogFm1 => {
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.42));
                self.sampler_gain = 0.90;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.90));
                if p.name.contains("P-Funk") || p.name.contains("G-Funk") {
                    self.bank.pages[0].slots[1].value = 0.34; // Swing funk naturel
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 1,
                        value: 0.34,
                    });
                }
                if p.name.contains("Italo") || p.name.contains("Berlin") {
                    // Active l'arpégiateur Octave Jump sur Italo Disco / Up sur Berlin School!
                    self.arp_mode = if p.name.contains("Italo") { 6 } else { 1 };
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                }
            }
            PresetCategory::LoFiBoomBap => {
                self.fx_rack[2] = 0.22; // Grain 12-bit subtil
                self.sampler_gain = 0.98;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.98));
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.62));
                // Swing MPC façon J Dilla / Nujabes
                self.bank.pages[0].slots[1].value = 0.48;
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(0),
                    param: 1,
                    value: 0.48,
                });
            }
            PresetCategory::BassHouse => {
                self.fx_rack[0] = 0.22; // Chaleur basse club
                self.fx_rack[3] = 0.46; // Club Pump tendu
            }
            PresetCategory::MedievalFolk => {
                self.drone_enabled = true;
                self.drone_level = 0.34;
                self.drone_mode = 1; // Fifth Drone modal
                self.sync_drone();
                self.sampler_gain = 1.0;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.0));
            }
            PresetCategory::HardtekTribe => {
                self.fx_rack[0] = 0.45; // Drive Tribe saturé
                self.fx_rack[3] = 0.50; // Club Pump fort
            }
            PresetCategory::EdmFestival => {
                self.fx_rack[1] = 0.28; // Stereo Chorus large
                self.fx_rack[3] = 0.56; // Sidechain Pump festival
            }
            PresetCategory::IdmGlitch => {
                self.fx_rack[2] = 0.16; // Micro-grain glitch
                self.fx_rack[1] = 0.24; // Chorus spatial
            }
            _ => {}
        }
        self.sync_fx_rack();
        self.sync_rt_sampler_sequencer(false);

        self.push_log(format!("[PRESET] {} / {}", p.category.label(), p.name));
        self.anchor = Some(self.capture_snapshot());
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
                if cable.to_node == 4 && cable.from_ch == 0 && (1..=3).contains(&cable.from_node) {
                    self.track_levels[cable.from_node - 1] = cable.gain;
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
                    self.push_log("[REC] Un seul enregistrement par session");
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
                .unwrap_or_else(|e| format!("// Cannot read {}: {e}", path.display()));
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
                    self.push_log(format!("[EDIT] Saved: {}", path.display()));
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

    fn capture_snapshot(&self) -> SceneSnapshot {
        let mut node_params = [[0.5; 4]; 5];
        for (n, row) in node_params.iter_mut().enumerate() {
            if let Some(page) = self.bank.pages.get(n) {
                for (p, val) in row.iter_mut().enumerate() {
                    *val = page.slots[p].value;
                }
            }
        }
        SceneSnapshot {
            bpm: self.kernel.bpm,
            auto_arrange: self.kernel.auto_arrange,
            kick_mask: self.kick_mask,
            snare_mask: self.snare_mask,
            hat_mask: self.hat_mask,
            meter_7_8: self.meter_7_8,
            lead_engine: self.lead_engine,
            drum_kit: self.drum_kit,
            style_mode: self.style_mode,
            track_levels: self.track_levels,
            node_muted: [
                self.node_muted[0],
                self.node_muted[1],
                self.node_muted[2],
                self.node_muted[3],
                self.node_muted[4],
            ],
            node_params,
            macros: [
                self.kernel.macros.energy,
                self.kernel.macros.density,
                self.kernel.macros.tension,
                self.kernel.macros.morph,
            ],
            drone_enabled: self.drone_enabled,
            drone_level: self.drone_level,
            drone_mode: self.drone_mode,
            arp_mode: self.arp_mode,
            fx_rack: self.fx_rack,
            key_transpose: self.key_transpose,
            user_melody: self.user_melody_ui,
            sample_masks: self.sample_masks,
        }
    }

    fn restore_snapshot(&mut self, snap: &SceneSnapshot) {
        self.kick_mask = snap.kick_mask;
        self.snare_mask = snap.snare_mask;
        self.hat_mask = snap.hat_mask;
        self.meter_7_8 = snap.meter_7_8;
        self.lead_engine = snap.lead_engine.min(LEAD_ENGINES.len() - 1);
        self.drum_kit = snap.drum_kit.min(DRUM_KITS.len() - 1);
        self.style_mode = snap.style_mode.min(STYLE_NAMES.len() - 1);
        self.drone_enabled = snap.drone_enabled;
        self.drone_level = snap.drone_level;
        self.drone_mode = snap.drone_mode.min(DRONE_MODES.len() - 1);
        self.arp_mode = snap.arp_mode.min(ARP_MODES.len() - 1);
        self.fx_rack = snap.fx_rack;
        self.key_transpose = snap.key_transpose.clamp(-5, 6);
        self.sample_masks = snap.sample_masks;
        if snap.user_melody.iter().any(|&m| m >= 24) {
            self.commit_riff_notes(snap.user_melody, "Restored");
        } else {
            self.clear_user_melody();
        }
        self.sync_sequencer_and_engines();
        self.sync_rt_sampler_sequencer(self.sampler_muted);
        self.sync_fx_rack();

        self.dispatch_command(ControlCommand::SetBpm(snap.bpm));
        self.dispatch_command(ControlCommand::SetAutoArrange(snap.auto_arrange));
        self.solo_node = None;
        for (n, &muted) in snap.node_muted.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetNodeMuted {
                node: NodeId(n as u32),
                muted,
            });
        }
        for (t_idx, &lvl) in snap.track_levels.iter().enumerate() {
            self.set_track_mix_level(t_idx, lvl);
        }
        for (i, &v) in snap.macros.iter().enumerate() {
            self.dispatch_command(ControlCommand::SetMacro {
                index: i as u8,
                value: v,
            });
        }
        for (n, params) in snap.node_params.iter().enumerate() {
            for (p, &v) in params.iter().enumerate() {
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(n as u32),
                    param: p as u32,
                    value: v,
                });
            }
        }
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 16 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.capture_snapshot());
    }

    fn undo_last(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.restore_snapshot(&prev);
            self.push_log("[UNDO] Restored previous state");
        }
    }

    fn mutate_melody_notes(&mut self, amount: f32) {
        let amt = amount.clamp(0.05, 1.0);
        if amt >= 0.92 || self.user_melody_ui.iter().all(|&m| m < 24) {
            self.roll_new_seed();
            return;
        }
        let scale = self.scale_notes_12();
        let step_count = if self.meter_7_8 { 14 } else { 16 };
        let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 313 + (amt * 100.0) as u64);
        let edits = ((step_count as f32) * amt)
            .round()
            .clamp(1.0, step_count as f32) as usize;
        let mut notes = self.user_melody_ui;
        const STRONG_DEGS: [usize; 8] = [0, 0, 2, 3, 4, 5, 7, 9];
        const BEAT1_DEGS: [usize; 4] = [0, 0, 2, 4];

        for _ in 0..edits {
            let s = (rng.next_u64() as usize) % step_count;
            let cur = notes[s];
            if s == 0 {
                // Temps 1 : reste ancré sur tonique / tierce / quinte
                let deg = BEAT1_DEGS[(rng.next_u64() as usize) % BEAT1_DEGS.len()];
                notes[0] = scale[deg];
            } else if cur >= 24 && (s % 2 == 1) && rng.next_f32() < 0.25 {
                // Respiration rythmique : silence occasionnel sur un pas faible
                notes[s] = 0;
            } else if cur >= 24 && amt < 0.55 {
                // Mutation douce : décalage de ±1 ou ±2 degrés dans la gamme active
                let cur_idx = scale
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, m)| m.abs_diff(cur))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                let step_delta: i32 = match (rng.next_u64() % 4) as usize {
                    0 => -2,
                    1 => -1,
                    2 => 1,
                    _ => 2,
                };
                let next_idx = (cur_idx as i32 + step_delta).clamp(0, 11) as usize;
                notes[s] = scale[next_idx];
            } else {
                // Mutation expressive : nouveau degré musical de la gamme
                let deg = STRONG_DEGS[(rng.next_u64() as usize) % STRONG_DEGS.len()];
                notes[s] = scale[deg];
            }
        }
        self.commit_riff_notes(notes, "Mutated Notes");
    }

    fn mutate_single_track(&mut self, node_idx: usize, amount: f32) {
        let amt = amount.clamp(0.05, 1.0);
        let anchor = self
            .anchor
            .clone()
            .unwrap_or_else(|| self.capture_snapshot());
        let mut rng = MutateRng::from_clock(node_idx as u64 + 17 + self.last_telem.bar_index);
        let step_count = if self.meter_7_8 { 14 } else { 16 };
        // Respiration élastique AUTOUR DE L'ANCHOR (uniquement si CHRD ou FX est ciblé explicitement)
        let elastic = |rng: &mut MutateRng, base: f32, lo: f32, hi: f32, span: f32| -> f32 {
            let delta = (rng.next_f32() * 2.0 - 1.0) * amt * span;
            (base + delta).clamp(lo, hi)
        };

        match node_idx {
            0 | 1 => {
                // SEQ ou LEAD : mute les NOTES de la mélodie proportionnellement au % !
                self.mutate_melody_notes(amt);
                // Si des slots Sampler (S1..S4) sont actifs et que SEQ est ciblé, mute aussi 1..3 pas
                if node_idx == 0 {
                    let s_edits = ((amt * 4.0).round() as usize).clamp(1, 3);
                    for slot in 0..MAX_SAMPLE_SLOTS {
                        if self.sample_masks[slot] != 0 {
                            let mut m = self.sample_masks[slot];
                            for _ in 0..s_edits {
                                let bit = 1u16 << ((rng.next_u64() as usize) % step_count);
                                m ^= bit;
                            }
                            self.sample_masks[slot] = m;
                        }
                    }
                }
            }
            3 => {
                // DRUMS : mute les PERCUSSIONS (Kick, Snare, Hats) autour de l'Anchor selon le % !
                let mut k = anchor.kick_mask;
                let mut s = anchor.snare_mask;
                let mut h = anchor.hat_mask;

                if self.meter_7_8 {
                    let k_flips = ((amt * 3.0).round() as usize).clamp(1, 3);
                    const K7: [u8; 5] = [2, 4, 6, 9, 11];
                    for _ in 0..k_flips {
                        k ^= 1u16 << K7[(rng.next_u64() as usize) % K7.len()];
                    }
                    k |= 1;
                    let h_flips = ((amt * 6.0).round() as usize).clamp(1, 6);
                    for _ in 0..h_flips {
                        h ^= 1u16 << ((rng.next_u64() as usize) % 14);
                    }
                } else {
                    // Kick : garde le temps 1 solide, ajoute/retire des syncopes proportionnelles au %
                    const KICK_SYNC: [u8; 6] = [2, 3, 6, 10, 11, 14];
                    let k_flips = ((amt * 3.2).round() as usize).clamp(1, 3);
                    for _ in 0..k_flips {
                        let pick = KICK_SYNC[(rng.next_u64() as usize) % KICK_SYNC.len()];
                        k ^= 1u16 << pick;
                    }
                    k |= 1;

                    // Snare : ghost notes sur les faibles à bas %, syncopes breakbeat à haut %
                    const SNARE_GHOSTS: [u8; 6] = [7, 9, 11, 15, 6, 14];
                    let s_flips = ((amt * 3.0).round() as usize).clamp(1, 3);
                    for _ in 0..s_flips {
                        let pool = if amt < 0.55 { 4 } else { 6 };
                        let pick = SNARE_GHOSTS[(rng.next_u64() as usize) % pool];
                        s ^= 1u16 << pick;
                    }

                    // Hi-Hats : variations de pas proportionnelles au %
                    let h_flips = ((amt * 8.0).round() as usize).clamp(1, 8);
                    for _ in 0..h_flips {
                        let step = (rng.next_u64() as usize) % 16;
                        h ^= 1u16 << step;
                    }
                }
                self.kick_mask = k;
                self.snare_mask = s;
                self.hat_mask = h;
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_sequencer_and_engines();
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
            2 => {
                // CHORDS : variation harmonique (uniquement si CHRD est ciblé individuellement)
                let bounds = [(0.30, 0.76), (0.35, 0.78), (0.32, 0.76), (0.28, 0.78)];
                for (p, &(lo, hi)) in bounds.iter().enumerate() {
                    let nv = elastic(&mut rng, anchor.node_params[2][p], lo, hi, 0.28);
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(2),
                        param: p as u32,
                        value: nv,
                    });
                }
            }
            4 => {
                // FX SPACE : uniquement si FX est ciblé explicitement par l'utilisateur !
                let bounds = [(0.70, 0.95), (0.12, 0.44), (0.10, 0.54), (0.16, 0.58)];
                for (p, &(lo, hi)) in bounds.iter().enumerate() {
                    let nv = elastic(&mut rng, anchor.node_params[4][p], lo, hi, 0.25);
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(4),
                        param: p as u32,
                        value: nv,
                    });
                }
            }
            _ => {}
        }
        self.push_log(format!(
            "[MUTATE {:.0}%] {}",
            amt * 100.0,
            HUMAN_NAMES.get(node_idx).copied().unwrap_or("TRACK")
        ));
    }

    fn mutate_targeted(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.capture_snapshot());
        }
        self.push_undo();
        let amt = self.mutate_amount;
        // En mode TARGET = ALL : on mute uniquement NOTES (mélodie) + PERCUSSIONS (drums) sans toucher aux FX !
        // Les FX / Chords ne sont mutés que si l'utilisateur cible explicitement FX ou CHRD.
        if self.target_tracks.iter().all(|&t| t) {
            self.mutate_single_track(0, amt);
            self.mutate_single_track(3, amt);
        } else {
            let mut mutated_melody = false;
            for n in 0..5 {
                if self.target_tracks[n] {
                    if (n == 0 || n == 1) && mutated_melody {
                        continue;
                    }
                    if n == 0 || n == 1 {
                        mutated_melody = true;
                    }
                    self.mutate_single_track(n, amt);
                }
            }
        }
    }

    fn build_new_riff(&mut self) -> ([u8; 16], &'static str) {
        let scale = self.scale_notes_12();
        let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 42);
        let step_count = if self.meter_7_8 { 14 } else { 16 };

        // Choisit un archétype mélodique différent du précédent (8 styles musicaux variés !)
        let mut archetype = (rng.next_u64() as usize) % 8;
        if archetype == self.last_riff_archetype {
            archetype = (archetype + 1) % 8;
        }
        self.last_riff_archetype = archetype;

        // Transposition octaviale aléatoire subtile (+0 ou +12 sur les styles mélodiques)
        let oct_shift: u8 = if self.style_mode != 0 && rng.next_f32() < 0.30 {
            12
        } else {
            0
        };
        let motif_root = (rng.next_u64() as usize) % 3; // Départ sur tonique, 2e ou 3e degré

        // Génère les 16 (ou 14) pas selon l'archétype choisi
        const ARCH_NAMES: [&str; 8] = [
            "Call & Response",
            "Club Syncopation",
            "Broken Chord Arp",
            "3-Step Polymetric",
            "Melancholic Descent",
            "Fifth/Octave Bounce",
            "Pentatonic Hook",
            "Acid Offbeat Line",
        ];

        let mut notes = [0u8; 16];
        for (s, slot) in notes.iter_mut().enumerate().take(step_count) {
            let deg_opt: Option<usize> = match archetype {
                // 0: Question / Réponse (motif 0..7, réponse qui résout 8..15)
                0 => {
                    const MASK: [i8; 16] = [0, -1, 2, -1, 4, -1, 3, 2, 0, -1, 4, -1, 7, -1, 5, 4];
                    let d = MASK[s];
                    if d >= 0 {
                        Some(((d as usize) + motif_root) % 12)
                    } else {
                        None
                    }
                }
                // 1: Basse / Lead Syncopée Club / UKG (appuis 0, 3, 6, 8, 11, 14)
                1 => {
                    if matches!(s, 0 | 3 | 6 | 8 | 11 | 14) {
                        const DEGS: [usize; 6] = [0, 4, 2, 0, 7, 5];
                        let pick = DEGS[(s + (rng.next_u64() as usize % 2)) % DEGS.len()];
                        Some(pick)
                    } else {
                        None
                    }
                }
                // 2: Arpège Brisé (tierces & quintes)
                2 => {
                    if s % 2 == 0 || rng.next_f32() < 0.35 {
                        const ARP: [usize; 8] = [0, 2, 4, 7, 9, 7, 4, 2];
                        Some((ARP[(s + motif_root) % 8]) % 12)
                    } else {
                        None
                    }
                }
                // 3: Ostinato Polymétrique 3-pas sur 16 (arme secrète Techno / Minimal !)
                3 => {
                    let p3 = [motif_root, (motif_root + 2) % 12, (motif_root + 4) % 12];
                    if s % 3 == 0 || s % 4 == 0 {
                        Some(p3[s % 3])
                    } else {
                        None
                    }
                }
                // 4: Descente Cinématique / Mélancolique
                4 => {
                    const DESC: [i8; 16] = [7, -1, -1, 6, 5, -1, 4, -1, 3, -1, 2, -1, 4, -1, 0, -1];
                    let d = DESC[s];
                    if d >= 0 {
                        Some(((d as usize) + (motif_root % 2)) % 12)
                    } else {
                        None
                    }
                }
                // 5: Sauts de Quinte & Octave (Synthwave / Electro)
                5 => {
                    if s % 2 == 0 {
                        const BOUNCE: [usize; 8] = [0, 7, 4, 7, 2, 9, 5, 7];
                        Some(BOUNCE[(s / 2) % 8])
                    } else {
                        None
                    }
                }
                // 6: Hook Pentatonique accrocheur (respirant & chantant)
                6 => {
                    const PENTA: [usize; 5] = [0, 2, 3, 4, 6];
                    if matches!(s, 0 | 2 | 5 | 8 | 10 | 12 | 14) {
                        let idx = (rng.next_u64() as usize) % PENTA.len();
                        let oct = if s >= 10 && rng.next_f32() < 0.45 {
                            7
                        } else {
                            0
                        };
                        Some((PENTA[idx] + oct).min(11))
                    } else {
                        None
                    }
                }
                // 7: Ligne Acid 303 à contretemps & sauts d'octave
                _ => {
                    if s == 0 || matches!(s, 2 | 3 | 6 | 7 | 10 | 11 | 14 | 15) {
                        let deg = if s % 4 == 0 {
                            0
                        } else if s % 4 == 3 {
                            7 + (rng.next_u64() as usize % 3)
                        } else {
                            [0, 1, 2, 4, 5][(rng.next_u64() as usize) % 5]
                        };
                        Some(deg.min(11))
                    } else {
                        None
                    }
                }
            };

            if let Some(deg) = deg_opt {
                *slot = (scale[deg] + oct_shift).clamp(24, 96);
            }
        }
        (notes, ARCH_NAMES[archetype])
    }

    fn commit_riff_notes(&mut self, notes: [u8; 16], arch_name: &str) {
        let step_count = if self.meter_7_8 { 14 } else { 16 };
        self.clear_user_melody();
        for (s, &midi) in notes.iter().enumerate().take(step_count) {
            if midi > 0 {
                self.user_melody_ui[s] = midi;
                let packed = (s * 128 + midi as usize) as f32 / 2048.0;
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(0),
                    param: 14,
                    value: packed.clamp(0.001, 0.998),
                });
            }
        }
        self.push_log(format!("[NEW RIFF] {arch_name} ({step_count} steps)"));
    }

    fn roll_new_seed(&mut self) {
        self.push_undo();
        self.pending_riff = None;
        let (notes, arch_name) = self.build_new_riff();
        self.commit_riff_notes(notes, arch_name);
    }

    fn queue_gen_track(&mut self) {
        if !self.kernel.playing || self.pending_gen_track.take().is_some() {
            self.pending_riff = None;
            self.generate_fresh_track();
            if self.kernel.playing {
                let _ = self.cmd_tx.push(AudioCommand::TransitionDip {
                    out_ms: 30.0,
                    in_ms: 85.0,
                });
            }
            return;
        }
        let saved_cut = self.bank.pages[4].slots[0].value;
        let saved_rev = self.bank.pages[4].slots[3].value;
        self.pending_gen_track = Some((saved_cut, saved_rev));
        self.push_log("[GEN TRACK] Armed fast fade -> next half-bar");
    }

    fn queue_new_riff(&mut self) {
        // Si un riff est déjà armé ou si le moteur est à l'arrêt : déclenche immédiatement !
        if !self.kernel.playing {
            self.roll_new_seed();
            return;
        }
        if let Some((notes, arch_name, saved_flt)) = self.pending_riff.take() {
            let _ = self.cmd_tx.push(AudioCommand::TransitionDip {
                out_ms: 25.0,
                in_ms: 65.0,
            });
            self.commit_riff_notes(notes, arch_name);
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(1),
                param: 1,
                value: saved_flt,
            });
            return;
        }
        self.push_undo();
        let (notes, arch_name) = self.build_new_riff();
        let saved_flt = self.bank.pages[1].slots[1].value;
        self.pending_riff = Some((notes, arch_name, saved_flt));
        self.push_log(format!("[NEW RIFF] Armed '{arch_name}' -> next beat"));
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
                Ok(out) if out.status.success() => format!("[BUILD OK] {}", pkgs.join(", ")),
                Ok(out) => format!(
                    "[BUILD ERR] {}",
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("error")
                ),
                Err(e) => format!("[BUILD ERR] {e}"),
            };
            let _ = tx.send((target_node, msg));
        });
    }

    fn poll_runtime(&mut self) {
        let _ = drain_trash(&mut self.trash_rx);

        // Draine les événements MIDI USB / Virtuels (M-VAVE FM-1 / clavier externe)
        let mut midi_events = Vec::new();
        while let Ok(ev) = self.midi_rx.try_recv() {
            midi_events.push(ev);
        }
        for ev in midi_events {
            match ev {
                MidiEvent::NoteOn { note, .. } => {
                    let snapped = self.snap_midi_to_scale(note);
                    self.trigger_live_note(snapped, true);
                }
                MidiEvent::NoteOff { note } => {
                    let snapped = self.snap_midi_to_scale(note);
                    self.release_live_note(Some(snapped));
                }
                MidiEvent::ControlChange { cc, value } => {
                    let slot_opt = if (1..=8).contains(&cc) {
                        Some((cc - 1) as usize)
                    } else if (16..=23).contains(&cc) {
                        Some((cc - 16) as usize)
                    } else if (70..=77).contains(&cc) {
                        Some((cc - 70) as usize)
                    } else {
                        None
                    };
                    if let Some(s_idx) = slot_opt {
                        let cmd_opt = {
                            let page = self.bank.current_mut();
                            page.slots[s_idx].value = value.clamp(0.0, 1.0);
                            page.slots[s_idx].command_for_value(value)
                        };
                        if let Some(cmd) = cmd_opt {
                            self.dispatch_command(cmd);
                        }
                    }
                }
            }
        }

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

        let mut mcp_cmds = Vec::new();
        while let Ok(cmd) = self.mcp_cmd_rx.try_recv() {
            mcp_cmds.push(cmd);
        }
        for cmd in mcp_cmds {
            self.push_log(format!("[MCP] {:?}", cmd));
            self.dispatch_command(cmd);
        }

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
        self.update_live_automation();
        ctx.request_repaint();

        // Raccourci global Play / Stop sur la touche Espace (hors saisie texte, consommé pour éviter un double-clic sur le bouton focalisé)
        if !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
        {
            self.dispatch_command(ControlCommand::SetPlaying(!self.kernel.playing));
        }

        // Glisser-déposer natif de fichiers .wav n'importe où sur la fenêtre -> Sampler WAV !
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
            {
                let slot = self.next_sample_slot;
                self.next_sample_slot = (self.next_sample_slot + 1) % MAX_SAMPLE_SLOTS;
                self.load_wav_into_slot(slot, &path);
            }
        }

        let _feedback = SurfaceFeedback::from_bank(
            &self.bank,
            &self.kernel,
            self.last_telem.peak,
            self.last_telem.gate_lanes,
        );

        // ============================================================
        // ZONE 1 : TOP BAR MUSICALE ÉPURÉE
        // ============================================================
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                draw_submarine_badge(ui, self.last_telem.beat_phase, self.kernel.playing);
                ui.add_space(6.0);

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
                    RichText::new("STOP").strong().color(ALERT_RED)
                } else {
                    RichText::new("PLAY").strong().color(NEON_MINT)
                };
                if ui.button(play_text).clicked() {
                    self.dispatch_command(ControlCommand::SetPlaying(!self.kernel.playing));
                }

                let is_rec = self.active_recorder.is_some();
                let rec_txt = if is_rec {
                    RichText::new("REC").strong().color(ALERT_RED)
                } else {
                    RichText::new("REC").color(TEXT_MUTED)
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
                    "{}  ·  BAR {:02}",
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
                    .on_hover_text("Auto-Arrangeur : clic pour activer/désactiver")
                    .clicked()
                {
                    self.dispatch_command(ControlCommand::SetAutoArrange(
                        !self.kernel.auto_arrange,
                    ));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .selectable_label(
                            self.dev_mode,
                            RichText::new("DEV").monospace().size(10.5),
                        )
                        .on_hover_text("Afficher les outils développeur (Code WASM, Rebuild, Logs)")
                        .clicked()
                    {
                        self.dev_mode = !self.dev_mode;
                        if !self.dev_mode && self.view_tab == MainViewTab::DevCode {
                            self.view_tab = MainViewTab::Visuals;
                        }
                    }

                    let riff_armed = self.pending_riff.is_some();
                    if ui
                        .button(
                            RichText::new(if riff_armed { "RIFF..." } else { "NEW RIFF" })
                                .monospace()
                                .strong()
                                .color(if riff_armed { AMBER_GOLD } else { NEON_MAGENTA }),
                        )
                        .on_hover_text(
                            "Nouveau riff en fondu rapide calé sur le prochain temps (2e clic = immédiat)",
                        )
                        .clicked()
                    {
                        self.queue_new_riff();
                    }
                    let same_style_col = if self.gen_same_category {
                        NEON_CYAN
                    } else {
                        TEXT_MUTED
                    };
                    ui.checkbox(
                        &mut self.gen_same_category,
                        RichText::new("SAME STYLE")
                            .monospace()
                            .size(9.5)
                            .color(same_style_col),
                    )
                    .on_hover_text(
                        "Si coché, GEN TRACK reste dans la même catégorie/style que le preset actif",
                    );
                    let gen_armed = self.pending_gen_track.is_some();
                    if ui
                        .button(
                            RichText::new(if gen_armed { "GEN..." } else { "GEN TRACK" })
                                .monospace()
                                .strong()
                                .color(if gen_armed { AMBER_GOLD } else { NEON_CYAN }),
                        )
                        .on_hover_text(
                            "Nouveau morceau en fondu rapide calé sur la demi-mesure (2e clic = immédiat)",
                        )
                        .clicked()
                    {
                        self.queue_gen_track();
                    }
                });
            });
            ui.add_space(5.0);
        });

        // ============================================================
        // BARRE BASSE : SÉLECTEUR DE PRESETS (CATÉGORIE + SOUS-PRESET)
        // ============================================================
        egui::TopBottomPanel::bottom("bottom_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            let mut apply_idx: Option<usize> = None;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("PRESET")
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(NEON_CYAN),
                );
                egui::ComboBox::from_id_salt("preset_cat_combo")
                    .width(126.0)
                    .selected_text(
                        RichText::new(self.selected_category.label())
                            .monospace()
                            .size(10.5),
                    )
                    .show_ui(ui, |ui| {
                        for cat in PresetCategory::ALL {
                            if ui
                                .selectable_value(
                                    &mut self.selected_category,
                                    cat,
                                    RichText::new(cat.label()).monospace().size(10.5),
                                )
                                .clicked()
                                && let Some((first_idx, _)) = presets_in_category(cat).next()
                            {
                                apply_idx = Some(first_idx);
                            }
                        }
                    });

                let cur_name = self
                    .active_preset_idx
                    .and_then(|i| PRESETS.get(i))
                    .map(|p| format!("{} ({:.0})", p.name, p.bpm))
                    .unwrap_or_else(|| "Select preset...".to_string());

                egui::ComboBox::from_id_salt("preset_sub_combo")
                    .width(208.0)
                    .truncate()
                    .selected_text(RichText::new(cur_name).monospace().size(10.5))
                    .show_ui(ui, |ui| {
                        for (idx, preset) in presets_in_category(self.selected_category) {
                            let selected = self.active_preset_idx == Some(idx);
                            if ui
                                .selectable_label(
                                    selected,
                                    RichText::new(format!(
                                        "{}  ({:.0} BPM)",
                                        preset.name, preset.bpm
                                    ))
                                    .monospace()
                                    .size(10.5),
                                )
                                .clicked()
                            {
                                apply_idx = Some(idx);
                            }
                        }
                    });

                if ui
                    .small_button("<")
                    .on_hover_text("Preset précédent")
                    .clicked()
                {
                    let prev = match self.active_preset_idx {
                        Some(0) | None => PRESETS.len().saturating_sub(1),
                        Some(i) => i - 1,
                    };
                    apply_idx = Some(prev);
                }
                if ui
                    .small_button(">")
                    .on_hover_text("Preset suivant")
                    .clicked()
                {
                    let next = match self.active_preset_idx {
                        Some(i) => (i + 1) % PRESETS.len(),
                        None => 0,
                    };
                    apply_idx = Some(next);
                }

                ui.separator();
                let mut drone_dirty = false;
                if ui
                    .selectable_label(
                        self.drone_enabled,
                        RichText::new("DRONE")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(if self.drone_enabled {
                                Color32::from_rgb(160, 140, 255)
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text(
                        "Nappe Drone de fond stéréo accordée sur la gamme (façon Sillon)",
                    )
                    .clicked()
                {
                    self.drone_enabled = !self.drone_enabled;
                    drone_dirty = true;
                }
                if self.drone_enabled {
                    if ui
                        .add_sized(
                            Vec2::new(68.0, 15.0),
                            egui::Slider::new(&mut self.drone_level, 0.05..=1.0).show_value(false),
                        )
                        .changed()
                    {
                        drone_dirty = true;
                    }
                    egui::ComboBox::from_id_salt("drone_mode_cb")
                        .width(86.0)
                        .selected_text(
                            RichText::new(DRONE_MODES[self.drone_mode])
                                .monospace()
                                .size(9.5),
                        )
                        .show_ui(ui, |ui| {
                            for (idx, name) in DRONE_MODES.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut self.drone_mode, idx, *name)
                                    .clicked()
                                {
                                    drone_dirty = true;
                                }
                            }
                        });
                }
                if drone_dirty {
                    self.sync_drone();
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reqs = self.mcp_requests.load(Ordering::Relaxed);
                    ui.label(
                        RichText::new(format!("{}  ·  MCP ({reqs})", self.audio_status))
                            .monospace()
                            .size(10.0)
                            .color(if reqs > 0 { NEON_CYAN } else { TEXT_MUTED }),
                    )
                    .on_hover_text(format!("Serveur MCP actif : http://{}/mcp", self.mcp_addr));
                });
            });
            if let Some(idx) = apply_idx {
                self.apply_preset(idx);
            }
            ui.add_space(4.0);
        });

        // ============================================================
        // ZONE 2 & 3 : COCKPIT MUSICAL AÉRÉ
        // ============================================================
        egui::CentralPanel::default().show(ctx, |ui| {
            let avail_w = ui.available_width();
            let left_w = (avail_w * 0.56).max(360.0);
            let right_w = (avail_w - left_w - 18.0).max(320.0);

            ui.horizontal_top(|ui| {
                // COLONNE GAUCHE : VISUALISEUR / MIXER MUSICAL / GATES
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Visuals,
                                RichText::new("VISUALS").monospace().strong().size(10.5),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Visuals;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::PlayPads,
                                RichText::new("PLAY/PADS")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::PlayPads {
                                        NEON_CYAN
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::PlayPads;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Drums,
                                RichText::new("DRUMS/SEQ")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Drums {
                                        NEON_MAGENTA
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Drums;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::SoundLab,
                                RichText::new("SOUND LAB")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::SoundLab {
                                        AMBER_GOLD
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::SoundLab;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Presets,
                                RichText::new(format!("PRESETS ({})", PRESETS.len()))
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Presets {
                                        NEON_MINT
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Presets;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Mixer,
                                RichText::new("MIXER").monospace().strong().size(10.5),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Mixer;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Strudel,
                                RichText::new("STRUDEL")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Strudel {
                                        NEON_MINT
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Strudel;
                            if self.strudel_live_sync || self.strudel_code.is_empty() {
                                self.strudel_code = self.generate_strudel_code();
                            }
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Gates,
                                RichText::new("GATES").monospace().strong().size(10.5),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Gates;
                        }
                        if self.dev_mode
                            && ui
                                .selectable_label(
                                    self.view_tab == MainViewTab::DevCode,
                                    RichText::new("DEV CODE")
                                        .monospace()
                                        .size(10.5)
                                        .color(AMBER_GOLD),
                                )
                                .clicked()
                        {
                            self.view_tab = MainViewTab::DevCode;
                            self.reload_code_buffer(self.bank.active_page);
                        }
                    });
                    ui.add_space(6.0);

                    let probe_label = match self.probe_node {
                        Some(id) => format!(
                            "SONAR PROBE {}",
                            HUMAN_NAMES.get(id.0 as usize).copied().unwrap_or("NODE")
                        ),
                        None => "SONAR // MASTER L/R".to_string(),
                    };

                    match self.view_tab {
                        MainViewTab::Visuals => {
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
                        MainViewTab::PlayPads => {
                            // Support jeu au clavier PC (touches A Z E R T Y U I / Q S D F)
                            let scale = self.scale_notes_12();
                            let pc_keys = [
                                egui::Key::A,
                                egui::Key::Z,
                                egui::Key::E,
                                egui::Key::R,
                                egui::Key::T,
                                egui::Key::Y,
                                egui::Key::U,
                                egui::Key::I,
                                egui::Key::Q,
                                egui::Key::S,
                                egui::Key::D,
                                egui::Key::F,
                            ];
                            let mut pc_pressed: Option<u8> = None;
                            let mut pc_released: Option<u8> = None;
                            if !ctx.wants_keyboard_input() {
                                ctx.input(|i| {
                                    for (idx, &k) in pc_keys.iter().enumerate() {
                                        if i.key_pressed(k) {
                                            pc_pressed = Some(scale[idx]);
                                        } else if i.key_released(k) {
                                            pc_released = Some(scale[idx]);
                                        }
                                    }
                                });
                            }
                            if let Some(m) = pc_pressed {
                                self.trigger_live_note(m, true);
                            } else if let Some(m) = pc_released {
                                self.release_live_note(Some(m));
                            }

                            let mut connect_idx: Option<usize> = None;
                            let mut do_rescan = false;
                            let mut do_clear_mel = false;
                            let mut pad_down: Option<u8> = None;
                            let mut pad_up = false;

                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    // Barre MIDI (FM-1) + REC OVERDUB + SCALE LOCK + OCTAVE
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("MIDI")
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_CYAN),
                                        );
                                        egui::ComboBox::from_id_salt("midi_port_cb")
                                            .width(136.0)
                                            .selected_text(
                                                RichText::new(&self.midi_status)
                                                    .monospace()
                                                    .size(9.5),
                                            )
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in
                                                    self.midi_ports.iter().enumerate()
                                                {
                                                    if ui.selectable_label(false, name).clicked() {
                                                        connect_idx = Some(idx);
                                                    }
                                                }
                                            });
                                        if ui.small_button("SCAN").on_hover_text("Rescan MIDI / FM-1").clicked() {
                                            do_rescan = true;
                                        }
                                        if ui
                                            .selectable_label(
                                                self.rec_melody,
                                                RichText::new(if self.rec_melody {
                                                    "REC ON"
                                                } else {
                                                    "REC"
                                                })
                                                .monospace()
                                                .strong()
                                                .size(10.0)
                                                .color(if self.rec_melody {
                                                    ALERT_RED
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                            )
                                            .on_hover_text("Enregistrer tes notes en rythme sur la boucle 16 pas")
                                            .clicked()
                                        {
                                            self.rec_melody = !self.rec_melody;
                                        }
                                        if ui.small_button("CLR").on_hover_text("Effacer la mélodie enregistrée").clicked() {
                                            do_clear_mel = true;
                                        }
                                        if ui
                                            .selectable_label(
                                                self.scale_lock,
                                                RichText::new("SCALE LOCK")
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(if self.scale_lock {
                                                        NEON_MINT
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .clicked()
                                        {
                                            self.scale_lock = !self.scale_lock;
                                        }
                                        if ui.small_button("OCT-").clicked() {
                                            self.play_octave = (self.play_octave - 1).max(-1);
                                        }
                                        if ui.small_button("OCT+").clicked() {
                                            self.play_octave = (self.play_octave + 1).min(2);
                                        }
                                    });

                                    ui.add_space(8.0);
                                    // Grille 4x3 = 12 Pads Mélodiques (façon Maschine) + touches clavier PC
                                    let pad_w = ((left_w - 42.0) / 4.0).clamp(58.0, 120.0);
                                    let key_hints = ["A", "Z", "E", "R", "T", "Y", "U", "I", "Q", "S", "D", "F"];
                                    egui::Grid::new("maschine_pads_grid")
                                        .num_columns(4)
                                        .spacing([6.0, 6.0])
                                        .show(ui, |ui| {
                                            for idx in 0..12 {
                                                let midi = scale[idx];
                                                let is_held = self.held_midi == Some(midi);
                                                let is_root = idx == 0 || idx == 7;
                                                let fill = if is_held {
                                                    NEON_CYAN
                                                } else if is_root {
                                                    Color32::from_rgb(24, 48, 60)
                                                } else {
                                                    Color32::from_rgb(16, 24, 34)
                                                };
                                                let label = format!(
                                                    "{}\n[{}]",
                                                    Self::midi_note_name(midi),
                                                    key_hints[idx]
                                                );
                                                let resp = ui.add(
                                                    egui::Button::new(
                                                        RichText::new(label)
                                                            .monospace()
                                                            .strong()
                                                            .size(10.5)
                                                            .color(if is_held {
                                                                Color32::BLACK
                                                            } else if is_root {
                                                                NEON_MINT
                                                            } else {
                                                                Color32::WHITE
                                                            }),
                                                    )
                                                    .fill(fill)
                                                    .min_size(Vec2::new(pad_w, 46.0)),
                                                );
                                                if resp.is_pointer_button_down_on() {
                                                    pad_down = Some(midi);
                                                } else if resp.clicked_elsewhere()
                                                    || (is_held && !ui.input(|i| i.pointer.any_down()) && pc_pressed.is_none())
                                                {
                                                    pad_up = true;
                                                }
                                                if idx % 4 == 3 {
                                                    ui.end_row();
                                                }
                                            }
                                        });

                                    ui.add_space(8.0);
                                    // Aperçu des 16 pas de la mélodie enregistrée
                                    let step_count = if self.meter_7_8 { 14 } else { 16 };
                                    let cur_s = (self.last_telem.step_16 as usize) % step_count;
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("REC")
                                                .monospace()
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                        );
                                        for s in 0..step_count {
                                            let m = self.user_melody_ui[s];
                                            let txt = if m >= 24 {
                                                Self::midi_note_name(m)
                                            } else {
                                                "·".to_string()
                                            };
                                            let col = if s == cur_s {
                                                AMBER_GOLD
                                            } else if m >= 24 {
                                                NEON_MINT
                                            } else {
                                                TEXT_MUTED
                                            };
                                            ui.label(
                                                RichText::new(format!("{txt:<3}"))
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(col),
                                            );
                                        }
                                    });
                                });

                            if let Some(m) = pad_down {
                                if self.held_midi != Some(m) {
                                    self.trigger_live_note(m, true);
                                }
                            } else if pad_up && self.held_midi.is_some() {
                                self.release_live_note(None);
                            }
                            if do_clear_mel {
                                self.clear_user_melody();
                            }
                            if do_rescan {
                                self.midi_ports = list_midi_inputs();
                                self.push_log(format!("[MIDI] Found {} port(s)", self.midi_ports.len()));
                            }
                            if let Some(idx) = connect_idx {
                                match connect_midi_port(idx, self.midi_tx_clone.clone()) {
                                    Ok(handle) => {
                                        self.midi_status = handle.port_name.clone();
                                        self._midi_conn = Some(handle);
                                        self.push_log(format!("[MIDI] Connected: {}", self.midi_status));
                                    }
                                    Err(e) => self.push_log(format!("[MIDI ERR] {e}")),
                                }
                            }
                        }
                        MainViewTab::Drums => {
                            let mut changed = false;
                            let mut apply_pattern_str = false;
                            let step_count = if self.meter_7_8 { 14 } else { 16 };
                            let cur_step = (self.last_telem.step_16 as usize) % step_count;

                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    // Sélecteurs de Moteurs Sonores + Signature Rythmique
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("ENGINE")
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_MINT),
                                        );
                                        egui::ComboBox::from_id_salt("lead_eng_cb")
                                            .width(124.0)
                                            .selected_text(LEAD_ENGINES[self.lead_engine])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in LEAD_ENGINES.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.lead_engine,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });

                                        ui.label(
                                            RichText::new("KIT")
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_MAGENTA),
                                        );
                                        egui::ComboBox::from_id_salt("drum_kit_cb")
                                            .width(104.0)
                                            .selected_text(DRUM_KITS[self.drum_kit])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in DRUM_KITS.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.drum_kit,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });

                                        ui.label(
                                            RichText::new("SCALE")
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_CYAN),
                                        );
                                        egui::ComboBox::from_id_salt("style_cb")
                                            .width(114.0)
                                            .selected_text(STYLE_NAMES[self.style_mode])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in STYLE_NAMES.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.style_mode,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });

                                        if ui
                                            .selectable_label(
                                                self.meter_7_8,
                                                RichText::new(if self.meter_7_8 {
                                                    "7/8 (14)"
                                                } else {
                                                    "4/4 (16)"
                                                })
                                                .monospace()
                                                .strong()
                                                .size(10.5)
                                                .color(if self.meter_7_8 {
                                                    AMBER_GOLD
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                            )
                                            .on_hover_text(
                                                "Basculer entre 4/4 (16 pas) et 7/8 (14 pas)",
                                            )
                                            .clicked()
                                        {
                                            self.meter_7_8 = !self.meter_7_8;
                                            changed = true;
                                        }

                                        egui::ComboBox::from_id_salt("arp_mode_cb")
                                            .width(96.0)
                                            .selected_text(
                                                RichText::new(ARP_MODES[self.arp_mode])
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(if self.arp_mode > 0 {
                                                        NEON_MINT
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in ARP_MODES.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.arp_mode,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });

                                        // Sélecteur QOL unifié des Packs de Sons (6 Natifs + tous les WAV locaux `samples/`) directement dans DRUMS / SEQ !
                                        let mut quick_builtin: Option<usize> = None;
                                        let mut quick_local: Option<(String, std::path::PathBuf)> =
                                            None;
                                        ui.label(
                                            RichText::new("PACK")
                                                .monospace()
                                                .size(9.5)
                                                .color(AMBER_GOLD),
                                        );
                                        egui::ComboBox::from_id_salt("seq_quick_pack_cb")
                                            .width(108.0)
                                            .selected_text(
                                                RichText::new(
                                                    SAMPLE_PACK_NAMES[self.active_sample_pack
                                                        % SAMPLE_PACK_NAMES.len()],
                                                )
                                                .monospace()
                                                .size(9.0)
                                                .color(NEON_MINT),
                                            )
                                            .show_ui(ui, |ui| {
                                                ui.label(
                                                    RichText::new("-- STUDIO WAV (samples/) --")
                                                        .monospace()
                                                        .size(8.5)
                                                        .color(NEON_MINT),
                                                );
                                                for (lname, lpath) in &self.local_sample_packs {
                                                    if ui
                                                        .selectable_label(
                                                            false,
                                                            format!("[WAV] {lname}"),
                                                        )
                                                        .clicked()
                                                    {
                                                        quick_local =
                                                            Some((lname.clone(), lpath.clone()));
                                                    }
                                                }
                                                ui.separator();
                                                ui.label(
                                                    RichText::new("-- PACKS NATIFS (SYN) --")
                                                        .monospace()
                                                        .size(8.5)
                                                        .color(AMBER_GOLD),
                                                );
                                                for (pi, pname) in
                                                    SAMPLE_PACK_NAMES.iter().enumerate()
                                                {
                                                    if ui
                                                        .selectable_label(
                                                            self.active_sample_pack == pi,
                                                            format!("[SYN] {pname}"),
                                                        )
                                                        .clicked()
                                                    {
                                                        quick_builtin = Some(pi);
                                                    }
                                                }
                                            });
                                        if let Some(pi) = quick_builtin {
                                            self.load_sample_pack(pi);
                                        }
                                        if let Some((lname, lpath)) = quick_local {
                                            self.load_local_wav_pack(&lpath, &lname);
                                        }

                                        let syn_drums_on = !self.node_muted[3];
                                        if ui
                                            .selectable_label(
                                                syn_drums_on,
                                                RichText::new(if syn_drums_on {
                                                    "SYN:ON"
                                                } else {
                                                    "WAV ONLY"
                                                })
                                                .monospace()
                                                .size(9.0)
                                                .color(if syn_drums_on {
                                                    NEON_CYAN
                                                } else {
                                                    NEON_MINT
                                                }),
                                            )
                                            .on_hover_text(
                                                "Basculer entre Hybride (Synth + WAV) et 100% WAV (coupe perc-synth)",
                                            )
                                            .clicked()
                                        {
                                            self.dispatch_command(ControlCommand::SetNodeMuted {
                                                node: NodeId(3),
                                                muted: syn_drums_on,
                                            });
                                        }

                                        if ui
                                            .selectable_label(
                                                self.euclid_open,
                                                RichText::new("EUCLID")
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(if self.euclid_open {
                                                        NEON_CYAN
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .on_hover_text(
                                                "Générateur de polyrythmes Euclidiens par piste (Hits & Rotation)",
                                            )
                                            .clicked()
                                        {
                                            self.euclid_open = !self.euclid_open;
                                        }
                                    });

                                    ui.add_space(10.0);

                                    // Grille Step Sequencer 7 pistes alignées au PIXEL PRÈS via egui::Grid !
                                    let pad_w = ((left_w - 178.0) / step_count as f32 - 3.0)
                                        .clamp(13.0, 28.0);
                                    let smpl_colors = [
                                        Color32::from_rgb(180, 140, 255),
                                        NEON_MINT,
                                        Color32::from_rgb(110, 210, 255),
                                        AMBER_GOLD,
                                    ];
                                    let mut wav_pick_req: Option<(usize, std::path::PathBuf)> =
                                        None;
                                    let mut smpl_audition: Option<usize> = None;

                                    egui::Grid::new("drum_seq_7track_grid")
                                        .num_columns(2)
                                        .spacing([8.0, 4.0])
                                        .show(ui, |ui| {
                                            let rows: [(&str, Color32, &mut u16); 3] = [
                                                ("SYN KICK", NEON_MAGENTA, &mut self.kick_mask),
                                                ("SYN SNARE", AMBER_GOLD, &mut self.snare_mask),
                                                ("SYN HATS", NEON_CYAN, &mut self.hat_mask),
                                            ];
                                            for (label, col, mask) in rows {
                                                ui.allocate_ui_with_layout(
                                                    Vec2::new(152.0, 20.0),
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(label)
                                                                .monospace()
                                                                .strong()
                                                                .size(9.5)
                                                                .color(col),
                                                        );
                                                    },
                                                );
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.0;
                                                    for s in 0..step_count {
                                                        let bit = 1u16 << s;
                                                        let active = (*mask & bit) != 0;
                                                        let is_playhead = s == cur_step;
                                                        let fill = if active && is_playhead {
                                                            Color32::WHITE
                                                        } else if active {
                                                            col
                                                        } else if is_playhead {
                                                            Color32::from_rgb(38, 52, 68)
                                                        } else if s % 4 == 0 {
                                                            Color32::from_rgb(20, 29, 39)
                                                        } else {
                                                            Color32::from_rgb(14, 20, 28)
                                                        };
                                                        let btn = egui::Button::new("")
                                                            .fill(fill)
                                                            .min_size(Vec2::new(pad_w, 20.0));
                                                        if ui.add(btn).clicked() {
                                                            *mask ^= bit;
                                                            changed = true;
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            }

                                            for slot in 0..MAX_SAMPLE_SLOTS {
                                                let col = smpl_colors[slot % smpl_colors.len()];
                                                let short_name: String = self.sampler_names[slot]
                                                    .chars()
                                                    .take(12)
                                                    .collect();
                                                ui.allocate_ui_with_layout(
                                                    Vec2::new(152.0, 20.0),
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        if ui
                                                            .small_button(
                                                                RichText::new(">")
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(9.0)
                                                                    .color(col),
                                                            )
                                                            .on_hover_text("Écouter ce sample")
                                                            .clicked()
                                                        {
                                                            smpl_audition = Some(slot);
                                                        }
                                                        egui::ComboBox::from_id_salt(format!(
                                                            "seq_smpl_pick_{slot}"
                                                        ))
                                                        .width(122.0)
                                                        .truncate()
                                                        .selected_text(
                                                            RichText::new(format!(
                                                                "S{}:{short_name}",
                                                                slot + 1
                                                            ))
                                                            .monospace()
                                                            .size(8.5)
                                                            .color(col),
                                                        )
                                                        .show_ui(ui, |ui| {
                                                            if self.local_wav_library.is_empty() {
                                                                ui.label(
                                                                    "Aucun WAV dans samples/",
                                                                );
                                                            } else {
                                                                for (label, path) in
                                                                    &self.local_wav_library
                                                                {
                                                                    if ui
                                                                        .selectable_label(
                                                                            false, label,
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        wav_pick_req = Some((
                                                                            slot,
                                                                            path.clone(),
                                                                        ));
                                                                    }
                                                                }
                                                            }
                                                        });
                                                    },
                                                );
                                                let mask = &mut self.sample_masks[slot];
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.0;
                                                    for s in 0..step_count {
                                                        let bit = 1u16 << s;
                                                        let active = (*mask & bit) != 0;
                                                        let is_playhead = s == cur_step;
                                                        let fill = if active && is_playhead {
                                                            Color32::WHITE
                                                        } else if active {
                                                            col
                                                        } else if is_playhead {
                                                            Color32::from_rgb(38, 52, 68)
                                                        } else if s % 4 == 0 {
                                                            Color32::from_rgb(20, 29, 39)
                                                        } else {
                                                            Color32::from_rgb(14, 20, 28)
                                                        };
                                                        let btn = egui::Button::new("")
                                                            .fill(fill)
                                                            .min_size(Vec2::new(pad_w, 20.0));
                                                        if ui.add(btn).clicked() {
                                                            *mask ^= bit;
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                        });
                                    if let Some(slot) = smpl_audition {
                                        let _ = self.cmd_tx.push(AudioCommand::TriggerSample {
                                            slot,
                                            gain: 0.95,
                                        });
                                    }
                                    if let Some((slot, path)) = wav_pick_req {
                                        self.load_single_wav_to_slot(slot, &path);
                                    }

                                    ui.add_space(8.0);
                                    // Boutons de patterns rythmiques rapides
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.small_button("DnB").clicked() {
                                            self.meter_7_8 = false;
                                            self.kick_mask = (1 << 0) | (1 << 10);
                                            self.snare_mask = (1 << 4) | (1 << 12);
                                            self.hat_mask = 0xFFFF;
                                            changed = true;
                                        }
                                        if ui.small_button("Metalcore").clicked() {
                                            self.meter_7_8 = false;
                                            self.kick_mask = (1 << 0)
                                                | (1 << 1)
                                                | (1 << 2)
                                                | (1 << 6)
                                                | (1 << 7)
                                                | (1 << 10)
                                                | (1 << 11)
                                                | (1 << 14);
                                            self.snare_mask = 1 << 8;
                                            self.hat_mask =
                                                (1 << 0) | (1 << 4) | (1 << 8) | (1 << 12);
                                            changed = true;
                                        }
                                        if ui.small_button("7/8 Groove").clicked() {
                                            self.meter_7_8 = true;
                                            self.kick_mask = (1 << 0)
                                                | (1 << 2)
                                                | (1 << 6)
                                                | (1 << 8)
                                                | (1 << 10);
                                            self.snare_mask = (1 << 4) | (1 << 12);
                                            self.hat_mask = 0x1555;
                                            changed = true;
                                        }
                                        if ui.small_button("Rock").clicked() {
                                            self.meter_7_8 = false;
                                            self.kick_mask = (1 << 0) | (1 << 6) | (1 << 8);
                                            self.snare_mask = (1 << 4) | (1 << 12);
                                            self.hat_mask = 0x5555;
                                            changed = true;
                                        }
                                        if ui.small_button("4/4 Techno").clicked() {
                                            self.meter_7_8 = false;
                                            self.kick_mask = 0x1111;
                                            self.snare_mask = (1 << 4) | (1 << 12);
                                            self.hat_mask = 0x4444;
                                            changed = true;
                                        }
                                        if ui.small_button("Clear").clicked() {
                                            self.kick_mask = 0;
                                            self.snare_mask = 0;
                                            self.hat_mask = 0;
                                            changed = true;
                                        }
                                    });

                                    let mut euclid_apply: Option<usize> = None;
                                    let mut euclid_do_all = false;
                                    let mut euclid_do_rot = false;
                                    let mut euclid_do_rnd = false;
                                    if self.euclid_open {
                                        ui.add_space(6.0);
                                        let all_targeted = self.target_tracks.iter().all(|&t| t);
                                        let smpl_col = Color32::from_rgb(160, 140, 255);
                                        let e_tracks = [
                                            (0usize, "KICK ", NEON_MAGENTA),
                                            (1, "SNARE", AMBER_GOLD),
                                            (2, "HATS ", NEON_CYAN),
                                            (3, "LEAD ", NEON_MINT),
                                            (4, "SMPL1", smpl_col),
                                            (5, "SMPL2", smpl_col),
                                            (6, "SMPL3", smpl_col),
                                            (7, "SMPL4", smpl_col),
                                        ];
                                        egui::Frame::NONE
                                            .fill(Color32::from_rgb(10, 16, 23))
                                            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                                            .corner_radius(3.0)
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                // Barre supérieure : Commandes globales + Presets Euclidiens classiques (façon JIANT FM)
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        RichText::new("EUCLID STUDIO // JIANT MODE")
                                                            .monospace()
                                                            .strong()
                                                            .size(9.5)
                                                            .color(AMBER_GOLD),
                                                    );
                                                    ui.add_space(6.0);
                                                    if ui
                                                        .small_button(
                                                            RichText::new(if all_targeted {
                                                                "SET ALL"
                                                            } else {
                                                                "SET TGT"
                                                            })
                                                            .monospace()
                                                            .strong()
                                                            .size(9.0)
                                                            .color(NEON_MINT),
                                                        )
                                                        .clicked()
                                                    {
                                                        euclid_do_all = true;
                                                    }
                                                    if ui
                                                        .small_button(
                                                            RichText::new("ROT ALL")
                                                                .monospace()
                                                                .strong()
                                                                .size(9.0)
                                                                .color(NEON_CYAN),
                                                        )
                                                        .clicked()
                                                    {
                                                        euclid_do_rot = true;
                                                    }
                                                    if ui
                                                        .small_button(
                                                            RichText::new("POLY RND")
                                                                .monospace()
                                                                .strong()
                                                                .size(9.0)
                                                                .color(NEON_MAGENTA),
                                                        )
                                                        .clicked()
                                                    {
                                                        euclid_do_rnd = true;
                                                    }
                                                    ui.separator();
                                                    let sel = self.euclid_selected.min(7);
                                                    for (plbl, ps, ph, pr) in [
                                                        ("3/8 TRES", 8u8, 3u8, 0u8),
                                                        ("5/8 CINQ", 8, 5, 0),
                                                        ("5/16 BOSS", 16, 5, 0),
                                                        ("7/12 AFRO", 12, 7, 0),
                                                        ("4/16 TECH", 16, 4, 0),
                                                        ("5/7 POLY", 7, 5, 0),
                                                    ] {
                                                        if ui
                                                            .small_button(
                                                                RichText::new(plbl)
                                                                    .monospace()
                                                                    .size(8.5)
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .on_hover_text(
                                                                "Applique ce polyrythme classique sur la piste sélectionnée",
                                                            )
                                                            .clicked()
                                                        {
                                                            self.euclid_steps[sel] = ps;
                                                            self.euclid_hits[sel] = ph;
                                                            self.euclid_rot[sel] = pr;
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }
                                                });
                                                ui.add_space(5.0);

                                                ui.horizontal(|ui| {
                                                    // Colonne gauche : Anneau Sonar Euclidien circulaire live
                                                    let sel = self.euclid_selected.min(7);
                                                    let (_, sel_name, sel_col) = e_tracks[sel];
                                                    let s_len = self.euclid_steps[sel].clamp(2, 16);
                                                    let s_hits = self.euclid_hits[sel].min(s_len);
                                                    let s_rot = self.euclid_rot[sel] % s_len;
                                                    let s_mask =
                                                        euclidean_mask(s_hits, s_len, s_rot);
                                                    ui.vertical(|ui| {
                                                        draw_euclid_ring(
                                                            ui,
                                                            sel_name.trim(),
                                                            s_len,
                                                            s_mask,
                                                            cur_step,
                                                            sel_col,
                                                        );
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "E({s_hits},{s_len}) +{s_rot} {}%",
                                                                self.euclid_prob[sel]
                                                            ))
                                                            .monospace()
                                                            .size(8.5)
                                                            .color(sel_col),
                                                        );
                                                    });
                                                    ui.add_space(8.0);

                                                    // Colonne droite : 8 pistes avec STEPS (S-/S+), PULSES (H-/H+), ROTATE (R-/R+) et PROB (P%)
                                                    ui.vertical(|ui| {
                                                        for &(t_idx, name, col) in &e_tracks {
                                                            let is_sel =
                                                                self.euclid_selected == t_idx;
                                                            let targeted =
                                                                self.euclid_track_targeted(t_idx);
                                                            let row_col = if targeted {
                                                                col
                                                            } else {
                                                                TEXT_MUTED
                                                            };
                                                            let st_len = self.euclid_steps[t_idx]
                                                                .clamp(2, 16);
                                                            let h =
                                                                self.euclid_hits[t_idx].min(st_len);
                                                            let r =
                                                                self.euclid_rot[t_idx] % st_len;
                                                            let p = self.euclid_prob[t_idx];
                                                            ui.horizontal(|ui| {
                                                                if ui
                                                                    .selectable_label(
                                                                        is_sel,
                                                                        RichText::new(name)
                                                                            .monospace()
                                                                            .strong()
                                                                            .size(9.0)
                                                                            .color(row_col),
                                                                    )
                                                                    .on_hover_text(
                                                                        "Sélectionner sur l'anneau Sonar",
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    self.euclid_selected = t_idx;
                                                                }
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "E({h:>2},{st_len:<2})+{r:<2}"
                                                                    ))
                                                                    .monospace()
                                                                    .size(8.5)
                                                                    .color(if targeted {
                                                                        Color32::WHITE
                                                                    } else {
                                                                        TEXT_MUTED
                                                                    }),
                                                                );
                                                                if ui.small_button("S-").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_steps[t_idx] =
                                                                        st_len
                                                                            .saturating_sub(1)
                                                                            .max(2);
                                                                    self.euclid_hits[t_idx] = self
                                                                        .euclid_hits[t_idx]
                                                                        .min(
                                                                            self.euclid_steps
                                                                                [t_idx],
                                                                        );
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui.small_button("S+").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_steps[t_idx] =
                                                                        (st_len + 1).min(16);
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui.small_button("H-").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_hits[t_idx] =
                                                                        h.saturating_sub(1);
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui.small_button("H+").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_hits[t_idx] =
                                                                        (h + 1).min(st_len);
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui.small_button("R-").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_rot[t_idx] =
                                                                        (r + st_len - 1) % st_len;
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui.small_button("R+").clicked() {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_rot[t_idx] =
                                                                        (r + 1) % st_len;
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui
                                                                    .small_button(
                                                                        RichText::new(format!(
                                                                            "{p:>3}%"
                                                                        ))
                                                                        .monospace()
                                                                        .size(8.5)
                                                                        .color(if p < 100 {
                                                                            AMBER_GOLD
                                                                        } else {
                                                                            TEXT_MUTED
                                                                        }),
                                                                    )
                                                                    .on_hover_text(
                                                                        "Probabilité de déclenchement par mesure (100/75/50/25%)",
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    self.euclid_selected = t_idx;
                                                                    self.euclid_prob[t_idx] =
                                                                        match p {
                                                                            100 => 75,
                                                                            75 => 50,
                                                                            50 => 25,
                                                                            _ => 100,
                                                                        };
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                                if ui
                                                                    .small_button(
                                                                        RichText::new("SET")
                                                                            .monospace()
                                                                            .size(8.5)
                                                                            .color(row_col),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    self.euclid_selected = t_idx;
                                                                    euclid_apply = Some(t_idx);
                                                                }
                                                            });
                                                        }
                                                    });
                                                });
                                            });
                                    }
                                    if let Some(t_idx) = euclid_apply {
                                        self.apply_euclid_track(t_idx);
                                    }
                                    if euclid_do_all {
                                        self.apply_euclid_all();
                                    }
                                    if euclid_do_rot {
                                        self.rotate_euclid_all();
                                    }
                                    if euclid_do_rnd {
                                        self.randomize_euclid_poly();
                                    }

                                    ui.add_space(8.0);
                                    // Mini-console Live Pattern (style Strudel)
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("PATTERN")
                                                .monospace()
                                                .size(10.0)
                                                .color(NEON_MINT),
                                        );
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.pattern_line)
                                                .font(egui::TextStyle::Monospace)
                                                .desired_width(left_w - 140.0),
                                        );
                                        if resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            apply_pattern_str = true;
                                        }
                                        if ui.small_button("APPLY").clicked() {
                                            apply_pattern_str = true;
                                        }
                                    });
                                });

                            if apply_pattern_str {
                                self.apply_pattern_line();
                            } else if changed {
                                self.sync_sequencer_and_engines();
                            }
                        }
                        MainViewTab::SoundLab => {
                            let mut eng_changed = false;
                            let mut param_updates: Vec<(u32, u32, f32)> = Vec::new();
                            let mut do_save_lab = false;
                            let mut load_user_idx: Option<usize> = None;
                            let mut del_user_idx: Option<usize> = None;

                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("SOUND LAB")
                                                .monospace()
                                                .strong()
                                                .color(AMBER_GOLD),
                                        );
                                        egui::ComboBox::from_id_salt("lab_eng_cb")
                                            .width(118.0)
                                            .selected_text(LEAD_ENGINES[self.lead_engine])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in LEAD_ENGINES.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.lead_engine,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        eng_changed = true;
                                                    }
                                                }
                                            });
                                        egui::ComboBox::from_id_salt("lab_kit_cb")
                                            .width(102.0)
                                            .selected_text(DRUM_KITS[self.drum_kit])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in DRUM_KITS.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.drum_kit,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        eng_changed = true;
                                                    }
                                                }
                                            });
                                        egui::ComboBox::from_id_salt("lab_style_cb")
                                            .width(110.0)
                                            .selected_text(STYLE_NAMES[self.style_mode])
                                            .show_ui(ui, |ui| {
                                                for (idx, name) in STYLE_NAMES.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.style_mode,
                                                            idx,
                                                            *name,
                                                        )
                                                        .clicked()
                                                    {
                                                        eng_changed = true;
                                                    }
                                                }
                                            });
                                    });

                                    // Barre d'Audition instantanée Sound Lab (Solo + 6 notes + Test Riff)
                                    let lab_scale = self.scale_notes_12();
                                    let is_solo_lead = self.solo_node == Some(1);
                                    let mut lab_solo_toggle = false;
                                    let mut lab_note_down: Option<u8> = None;
                                    let mut lab_test_riff = false;
                                    ui.horizontal(|ui| {
                                        if ui
                                            .selectable_label(
                                                is_solo_lead,
                                                RichText::new("SOLO LEAD")
                                                    .monospace()
                                                    .strong()
                                                    .size(9.5)
                                                    .color(if is_solo_lead {
                                                        AMBER_GOLD
                                                    } else {
                                                        NEON_CYAN
                                                    }),
                                            )
                                            .on_hover_text("Isoler le son Lead/Bass pendant que tu le sculptes")
                                            .clicked()
                                        {
                                            lab_solo_toggle = true;
                                        }
                                        for &m in lab_scale.iter().take(6) {
                                            let resp = ui.small_button(
                                                RichText::new(Self::midi_note_name(m))
                                                    .monospace()
                                                    .size(9.5),
                                            );
                                            if resp.is_pointer_button_down_on() {
                                                lab_note_down = Some(m);
                                            }
                                        }
                                        if ui
                                            .small_button(
                                                RichText::new("TEST RIFF")
                                                    .monospace()
                                                    .color(NEON_MAGENTA),
                                            )
                                            .on_hover_text("Lancer un nouveau riff pour auditionner le son")
                                            .clicked()
                                        {
                                            lab_test_riff = true;
                                        }
                                    });
                                    if lab_solo_toggle {
                                        self.toggle_solo(1);
                                    }
                                    if let Some(m) = lab_note_down {
                                        if self.held_midi != Some(m) {
                                            self.trigger_live_note(m, false);
                                        }
                                    } else if self.held_midi.is_some()
                                        && !ui.input(|i| i.pointer.any_down())
                                    {
                                        self.release_live_note(None);
                                    }
                                    if lab_test_riff {
                                        if !self.kernel.playing {
                                            self.dispatch_command(ControlCommand::SetPlaying(true));
                                        }
                                        if self.node_muted[1] {
                                            self.dispatch_command(ControlCommand::SetNodeMuted {
                                                node: NodeId(1),
                                                muted: false,
                                            });
                                        }
                                        if self.arp_mode != 0 {
                                            self.arp_mode = 0;
                                            self.sync_sequencer_and_engines();
                                        }
                                        if self.track_levels[0] < 0.72 {
                                            self.set_track_mix_level(0, 0.85);
                                        }
                                        self.roll_new_seed();
                                    }

                                    ui.add_space(6.0);
                                    // Sliders rapides de Sound Design (Lead + FX)
                                    egui::Grid::new("sound_lab_grid")
                                        .num_columns(2)
                                        .spacing([12.0, 4.0])
                                        .show(ui, |ui| {
                                            let specs = [
                                                (1u32, 0u32, "LEAD COLOR/DRV", NEON_MINT),
                                                (4u32, 0u32, "FX CUTOFF     ", NEON_CYAN),
                                                (1u32, 1u32, "LEAD FILTER   ", NEON_MINT),
                                                (4u32, 2u32, "FX DELAY      ", NEON_CYAN),
                                                (1u32, 2u32, "LEAD DECAY    ", NEON_MINT),
                                                (4u32, 3u32, "FX REVERB     ", NEON_CYAN),
                                                (2u32, 2u32, "CHORDS FILTER ", Color32::from_rgb(145, 130, 255)),
                                                (3u32, 3u32, "DRUMS PUNCH   ", NEON_MAGENTA),
                                            ];
                                            for (idx, (node, p, lbl, col)) in specs.into_iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(lbl)
                                                            .monospace()
                                                            .size(9.5)
                                                            .color(col),
                                                    );
                                                    let mut v = self.bank.pages[node as usize].slots[p as usize].value;
                                                    if ui
                                                        .add_sized(
                                                            Vec2::new(112.0, 16.0),
                                                            egui::Slider::new(&mut v, 0.0..=1.0)
                                                                .show_value(false),
                                                        )
                                                        .changed()
                                                    {
                                                        param_updates.push((node, p, v));
                                                    }
                                                });
                                                if idx % 2 == 1 {
                                                    ui.end_row();
                                                }
                                            }
                                        });

                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(6.0);

                                    // Barre de sauvegarde User Sound (JSON persistant)
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("NAME")
                                                .monospace()
                                                .size(10.0)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.lab_name)
                                                .desired_width(170.0),
                                        );
                                        if ui
                                            .button(
                                                RichText::new("SAVE TO LAB")
                                                    .monospace()
                                                    .strong()
                                                    .color(NEON_MINT),
                                            )
                                            .clicked()
                                        {
                                            do_save_lab = true;
                                        }
                                    });

                                    ui.add_space(6.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("user_sounds_scroll")
                                        .max_height(88.0)
                                        .show(ui, |ui| {
                                            if self.user_sounds.is_empty() {
                                                ui.label(
                                                    RichText::new(
                                                        "Aucun son sauvegardé - sculpte ton son et clique SAVE TO LAB.",
                                                    )
                                                    .size(10.5)
                                                    .color(TEXT_MUTED),
                                                );
                                            } else {
                                                for (idx, us) in self.user_sounds.iter().enumerate() {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{} ({:.0} BPM · {})",
                                                                us.name,
                                                                us.snapshot.bpm,
                                                                LEAD_ENGINES[us.snapshot.lead_engine.min(LEAD_ENGINES.len() - 1)]
                                                            ))
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(Color32::WHITE),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(egui::Align::Center),
                                                            |ui| {
                                                                if ui.small_button("DEL").clicked() {
                                                                    del_user_idx = Some(idx);
                                                                }
                                                                if ui
                                                                    .small_button(
                                                                        RichText::new("LOAD")
                                                                            .monospace()
                                                                            .color(NEON_CYAN),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    load_user_idx = Some(idx);
                                                                }
                                                            },
                                                        );
                                                    });
                                                }
                                            }
                                        });
                                });

                            if eng_changed {
                                self.sync_sequencer_and_engines();
                            }
                            for (node, p, v) in param_updates {
                                self.dispatch_command(ControlCommand::SetNodeParam {
                                    node: NodeId(node),
                                    param: p,
                                    value: v,
                                });
                            }
                            if do_save_lab {
                                let name = self.lab_name.trim();
                                let clean_name = if name.is_empty() {
                                    format!("Custom #{}", self.user_sounds.len() + 1)
                                } else {
                                    name.to_string()
                                };
                                let entry = UserSound {
                                    name: clean_name.clone(),
                                    category: self.lab_category.clone(),
                                    snapshot: self.capture_snapshot(),
                                };
                                if let Some(existing) = self
                                    .user_sounds
                                    .iter_mut()
                                    .find(|u| u.name.eq_ignore_ascii_case(&clean_name))
                                {
                                    *existing = entry;
                                } else {
                                    self.user_sounds.push(entry);
                                }
                                match save_user_sounds(&self.user_sounds) {
                                    Ok(()) => self.push_log(format!(
                                        "[SOUND LAB] Saved '{clean_name}' to user_presets.json"
                                    )),
                                    Err(e) => self.push_log(format!("[SOUND LAB ERR] {e}")),
                                }
                            }
                            if let Some(idx) = load_user_idx
                                && let Some(us) = self.user_sounds.get(idx).cloned()
                            {
                                self.push_undo();
                                self.restore_snapshot(&us.snapshot);
                                self.lab_name = us.name.clone();
                                self.push_log(format!("[SOUND LAB] Loaded '{}'", us.name));
                            }
                            if let Some(idx) = del_user_idx
                                && idx < self.user_sounds.len()
                            {
                                let removed = self.user_sounds.remove(idx);
                                let _ = save_user_sounds(&self.user_sounds);
                                self.push_log(format!("[SOUND LAB] Deleted '{}'", removed.name));
                            }
                        }
                        MainViewTab::Presets => {
                            let mut chosen_preset: Option<usize> = None;
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for cat in PresetCategory::ALL {
                                            let active = self.selected_category == cat;
                                            let col = if active { NEON_CYAN } else { TEXT_MUTED };
                                            if ui
                                                .selectable_label(
                                                    active,
                                                    RichText::new(cat.label())
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(col),
                                                )
                                                .clicked()
                                            {
                                                self.selected_category = cat;
                                            }
                                        }
                                    });
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(8.0);

                                    egui::ScrollArea::vertical()
                                        .id_salt("presets_list_scroll")
                                        .max_height(290.0)
                                        .show(ui, |ui| {
                                            for (idx, preset) in
                                                presets_in_category(self.selected_category)
                                            {
                                                let is_active = self.active_preset_idx == Some(idx);
                                                let stroke = if is_active {
                                                    egui::Stroke::new(1.5, NEON_MINT)
                                                } else {
                                                    egui::Stroke::new(1.0, BORDER_SUBTLE)
                                                };
                                                let fill = if is_active {
                                                    Color32::from_rgb(14, 28, 34)
                                                } else {
                                                    Color32::from_rgb(13, 19, 27)
                                                };
                                                egui::Frame::NONE
                                                    .fill(fill)
                                                    .stroke(stroke)
                                                    .corner_radius(4.0)
                                                    .inner_margin(egui::Margin::symmetric(10, 7))
                                                    .show(ui, |ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.vertical(|ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(
                                                                        RichText::new(preset.name)
                                                                            .monospace()
                                                                            .strong()
                                                                            .size(12.0)
                                                                            .color(if is_active {
                                                                                NEON_MINT
                                                                            } else {
                                                                                Color32::WHITE
                                                                            }),
                                                                    );
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "{:.0} BPM",
                                                                            preset.bpm
                                                                        ))
                                                                        .monospace()
                                                                        .size(10.0)
                                                                        .color(AMBER_GOLD),
                                                                    );
                                                                    if preset.mute_drums {
                                                                        ui.label(
                                                                            RichText::new("NO DRUMS")
                                                                                .monospace()
                                                                                .size(9.5)
                                                                                .color(TEXT_MUTED),
                                                                        );
                                                                    }
                                                                });
                                                                ui.label(
                                                                    RichText::new(preset.subtitle)
                                                                        .size(10.5)
                                                                        .color(TEXT_MUTED),
                                                                );
                                                            });
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    let btn_label = if is_active {
                                                                        "ACTIVE"
                                                                    } else {
                                                                        "LOAD"
                                                                    };
                                                                    if ui
                                                                        .button(
                                                                            RichText::new(btn_label)
                                                                                .monospace()
                                                                                .strong()
                                                                                .size(10.5)
                                                                                .color(if is_active {
                                                                                    NEON_MINT
                                                                                } else {
                                                                                    NEON_CYAN
                                                                                }),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        chosen_preset = Some(idx);
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                ui.add_space(5.0);
                                            }
                                        });
                                });
                            if let Some(idx) = chosen_preset {
                                self.apply_preset(idx);
                            }
                        }
                        MainViewTab::Mixer => {
                            let tracks = [
                                (0usize, 1usize, "LEAD / BASS", NEON_MINT),
                                (1usize, 2usize, "CHORDS", Color32::from_rgb(145, 130, 255)),
                                (2usize, 3usize, "DRUMS", NEON_MAGENTA),
                            ];
                            let mut level_updates = Vec::new();
                            let mut mute_toggle = None;
                            let mut solo_toggle = None;

                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    ui.label(
                                        RichText::new("CONSOLE DE MIXAGE")
                                            .monospace()
                                            .strong()
                                            .color(NEON_CYAN),
                                    );
                                    ui.add_space(10.0);

                                    for (t_idx, node_idx, name, col) in tracks {
                                        let is_muted = self.node_muted[node_idx];
                                        let is_solo = self.solo_node == Some(node_idx);
                                        let peak = self.last_telem.node_peaks[node_idx];

                                        ui.group(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("{name:<12}"))
                                                        .monospace()
                                                        .strong()
                                                        .color(if is_muted {
                                                            ALERT_RED
                                                        } else {
                                                            col
                                                        }),
                                                );
                                                let mut lvl = self.track_levels[t_idx];
                                                if ui
                                                    .add_sized(
                                                        Vec2::new(220.0, 20.0),
                                                        egui::Slider::new(&mut lvl, 0.0..=1.3)
                                                            .fixed_decimals(2),
                                                    )
                                                    .changed()
                                                {
                                                    level_updates.push((t_idx, lvl));
                                                }
                                                if ui
                                                    .selectable_label(
                                                        is_muted,
                                                        RichText::new("MUTE")
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(if is_muted {
                                                                ALERT_RED
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .clicked()
                                                {
                                                    mute_toggle = Some((node_idx, !is_muted));
                                                }
                                                if ui
                                                    .selectable_label(
                                                        is_solo,
                                                        RichText::new("SOLO")
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(if is_solo {
                                                                AMBER_GOLD
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .clicked()
                                                {
                                                    solo_toggle = Some(node_idx);
                                                }
                                            });
                                            // Barre VU large de la piste
                                            let (vu_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(ui.available_width() - 8.0, 5.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                vu_rect,
                                                2.0,
                                                Color32::from_rgb(7, 11, 15),
                                            );
                                            let fill = Rect::from_min_size(
                                                vu_rect.min,
                                                Vec2::new(
                                                    vu_rect.width() * peak.clamp(0.0, 1.0),
                                                    5.0,
                                                ),
                                            );
                                            ui.painter().rect_filled(fill, 2.0, col);
                                        });
                                        ui.add_space(6.0);
                                    }
                                    // Tranche 4 : DRONE DE FOND (façon Sillon) dans le Mixer !
                                    let mut mixer_drone_dirty = false;
                                    ui.group(|ui| {
                                        let drone_col = Color32::from_rgb(160, 140, 255);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("DRONE       ")
                                                    .monospace()
                                                    .strong()
                                                    .color(if self.drone_enabled {
                                                        drone_col
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            );
                                            if ui
                                                .add_sized(
                                                    Vec2::new(150.0, 20.0),
                                                    egui::Slider::new(
                                                        &mut self.drone_level,
                                                        0.0..=1.0,
                                                    )
                                                    .fixed_decimals(2),
                                                )
                                                .changed()
                                            {
                                                self.drone_enabled = self.drone_level > 0.01;
                                                mixer_drone_dirty = true;
                                            }
                                            if ui
                                                .selectable_label(
                                                    self.drone_enabled,
                                                    RichText::new(if self.drone_enabled {
                                                        "ON"
                                                    } else {
                                                        "MUTE"
                                                    })
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(if self.drone_enabled {
                                                        NEON_MINT
                                                    } else {
                                                        ALERT_RED
                                                    }),
                                                )
                                                .clicked()
                                            {
                                                self.drone_enabled = !self.drone_enabled;
                                                mixer_drone_dirty = true;
                                            }
                                            egui::ComboBox::from_id_salt("mixer_drone_mode")
                                                .width(88.0)
                                                .selected_text(
                                                    RichText::new(DRONE_MODES[self.drone_mode])
                                                        .monospace()
                                                        .size(9.5),
                                                )
                                                .show_ui(ui, |ui| {
                                                    for (idx, name) in
                                                        DRONE_MODES.iter().enumerate()
                                                    {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.drone_mode,
                                                                idx,
                                                                *name,
                                                            )
                                                            .clicked()
                                                        {
                                                            mixer_drone_dirty = true;
                                                        }
                                                    }
                                                });
                                        });
                                        let (vu_rect, _) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width() - 8.0, 5.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            vu_rect,
                                            2.0,
                                            Color32::from_rgb(7, 11, 15),
                                        );
                                        let d_lvl = if self.drone_enabled {
                                            self.drone_level
                                        } else {
                                            0.0
                                        };
                                        let fill = Rect::from_min_size(
                                            vu_rect.min,
                                            Vec2::new(vu_rect.width() * d_lvl.clamp(0.0, 1.0), 5.0),
                                        );
                                        ui.painter().rect_filled(fill, 2.0, drone_col);
                                    });
                                    if mixer_drone_dirty {
                                        self.sync_drone();
                                    }

                                    ui.add_space(6.0);
                                    // Tranche 5 : SAMPLER WAV (4 slots + Drag & Drop .wav)
                                    let mut trig_sample: Option<usize> = None;
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("SAMPLER WAV ")
                                                    .monospace()
                                                    .strong()
                                                    .color(AMBER_GOLD),
                                            );
                                            if ui
                                                .add_sized(
                                                    Vec2::new(120.0, 20.0),
                                                    egui::Slider::new(
                                                        &mut self.sampler_gain,
                                                        0.0..=1.3,
                                                    )
                                                    .fixed_decimals(2),
                                                )
                                                .changed()
                                            {
                                                let _ = self.cmd_tx.push(
                                                    AudioCommand::SetSamplerGain(self.sampler_gain),
                                                );
                                            }
                                            for s in 0..MAX_SAMPLE_SLOTS {
                                                if ui
                                                    .small_button(
                                                        RichText::new(format!("S{}", s + 1))
                                                            .monospace()
                                                            .color(AMBER_GOLD),
                                                    )
                                                    .on_hover_text(format!(
                                                        "{} - Clic = audition · Glisse un .wav sur la fenêtre pour remplacer",
                                                        self.sampler_names[s]
                                                    ))
                                                    .clicked()
                                                {
                                                    trig_sample = Some(s);
                                                }
                                            }
                                            if ui
                                                .selectable_label(
                                                    self.sampler_muted,
                                                    RichText::new(if self.sampler_muted {
                                                        "MUTED"
                                                    } else {
                                                        "MUTE"
                                                    })
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(if self.sampler_muted {
                                                        ALERT_RED
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                                )
                                                .on_hover_text("Couper / réactiver le séquenceur WAV S1..S4")
                                                .clicked()
                                            {
                                                self.sampler_muted = !self.sampler_muted;
                                                self.sync_rt_sampler_sequencer(self.sampler_muted);
                                            }
                                            if ui
                                                .small_button(
                                                    RichText::new("PACK")
                                                        .monospace()
                                                        .size(9.5)
                                                        .color(NEON_CYAN),
                                                )
                                                .on_hover_text("Recharger le pack 4 samples intégrés")
                                                .clicked()
                                            {
                                                self.load_sample_pack(self.active_sample_pack);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("SEQ S1-S4")
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(TEXT_MUTED),
                                            );
                                            for s in 0..MAX_SAMPLE_SLOTS {
                                                let active = self.sample_masks[s] != 0;
                                                let lbl = format!(
                                                    "S{}:{}",
                                                    s + 1,
                                                    if active { "ON" } else { "--" }
                                                );
                                                if ui
                                                    .selectable_label(
                                                        active,
                                                        RichText::new(lbl)
                                                            .monospace()
                                                            .size(9.0)
                                                            .color(if active {
                                                                NEON_MINT
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .on_hover_text(
                                                        "Activer/désactiver ce sample en boucle sur la mesure",
                                                    )
                                                    .clicked()
                                                {
                                                    self.sample_masks[s] = if active {
                                                        0
                                                    } else {
                                                        match s {
                                                            0 => 1 << 0,
                                                            1 => (1 << 4) | (1 << 12),
                                                            2 => (1 << 2) | (1 << 10),
                                                            _ => 1 << 0,
                                                        }
                                                    };
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        // Sélecteur 1-clic des 6 Packs natifs (100% GPLv3)
                                        let mut pack_req: Option<usize> = None;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("PACKS:")
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(AMBER_GOLD),
                                            );
                                            for (pi, pname) in SAMPLE_PACK_NAMES.iter().enumerate() {
                                                let active = self.active_sample_pack == pi;
                                                if ui
                                                    .selectable_label(
                                                        active,
                                                        RichText::new(*pname)
                                                            .monospace()
                                                            .size(9.0)
                                                            .color(if active {
                                                                NEON_CYAN
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .clicked()
                                                {
                                                    pack_req = Some(pi);
                                                }
                                            }
                                        });
                                        if let Some(pi) = pack_req {
                                            self.load_sample_pack(pi);
                                        }

                                        // Navigateur de dossiers locaux `./samples/<pack>/*.wav` (CC0 / packs perso)
                                        let mut local_req: Option<(String, std::path::PathBuf)> =
                                            None;
                                        let mut rescan_req = false;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("LOCAL samples/:")
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(TEXT_MUTED),
                                            );
                                            if self.local_sample_packs.is_empty() {
                                                ui.label(
                                                    RichText::new(
                                                        "(vide - lance scripts/fetch_cc0_packs.sh ou depose des .wav)",
                                                    )
                                                    .monospace()
                                                    .size(8.5)
                                                    .color(TEXT_MUTED),
                                                );
                                            } else {
                                                for (lname, lpath) in &self.local_sample_packs {
                                                    if ui
                                                        .small_button(
                                                            RichText::new(lname)
                                                                .monospace()
                                                                .size(9.0)
                                                                .color(NEON_MINT),
                                                        )
                                                        .clicked()
                                                    {
                                                        local_req =
                                                            Some((lname.clone(), lpath.clone()));
                                                    }
                                                }
                                            }
                                            if ui
                                                .small_button(
                                                    RichText::new("RESCAN")
                                                        .monospace()
                                                        .size(8.5)
                                                        .color(AMBER_GOLD),
                                                )
                                                .clicked()
                                            {
                                                rescan_req = true;
                                            }
                                        });
                                        if rescan_req {
                                            self.scan_local_sample_packs();
                                        }
                                        if let Some((lname, lpath)) = local_req {
                                            self.load_local_wav_pack(&lpath, &lname);
                                        }
                                    });
                                    if let Some(s) = trig_sample {
                                        let _ = self.cmd_tx.push(AudioCommand::TriggerSample {
                                            slot: s,
                                            gain: 0.95,
                                        });
                                    }
                                });

                            for (t_idx, lvl) in level_updates {
                                self.set_track_mix_level(t_idx, lvl);
                            }
                            if let Some((n, m)) = mute_toggle {
                                self.solo_node = None;
                                self.dispatch_command(ControlCommand::SetNodeMuted {
                                    node: NodeId(n as u32),
                                    muted: m,
                                });
                            }
                            if let Some(n) = solo_toggle {
                                self.toggle_solo(n);
                            }
                        }
                        MainViewTab::Strudel => {
                            if self.strudel_copied_timer > 0.0 {
                                self.strudel_copied_timer =
                                    (self.strudel_copied_timer - ctx.input(|i| i.stable_dt)).max(0.0);
                            }
                            if self.strudel_live_sync {
                                self.strudel_code = self.generate_strudel_code();
                            }
                            let mut do_apply = false;
                            let mut do_refresh = false;
                            let mut do_copy = false;
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(7, 11, 15))
                                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(28, 60, 74)))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("STRUDEL.CC // LIVE MIRROR")
                                                .monospace()
                                                .strong()
                                                .size(11.0)
                                                .color(NEON_MINT),
                                        );
                                        ui.separator();
                                        let sync_col = if self.strudel_live_sync {
                                            NEON_MINT
                                        } else {
                                            AMBER_GOLD
                                        };
                                        let sync_lbl = if self.strudel_live_sync {
                                            "LIVE SYNC: ON"
                                        } else {
                                            "LIVE SYNC: EDIT"
                                        };
                                        if ui
                                            .selectable_label(
                                                self.strudel_live_sync,
                                                RichText::new(sync_lbl)
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(sync_col),
                                            )
                                            .on_hover_text(
                                                "ON: suit automatiquement chaque preset, mutation, euclid ou knob.\nEDIT: fige le code pour le modifier et l'injecter via APPLY TO ENGINE.",
                                            )
                                            .clicked()
                                        {
                                            self.strudel_live_sync = !self.strudel_live_sync;
                                            if self.strudel_live_sync {
                                                do_refresh = true;
                                            }
                                        }
                                        let copy_lbl = if self.strudel_copied_timer > 0.0 {
                                            "COPIED!"
                                        } else {
                                            "COPY STRUDEL"
                                        };
                                        if ui
                                            .button(
                                                RichText::new(copy_lbl)
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(if self.strudel_copied_timer > 0.0 {
                                                        NEON_MINT
                                                    } else {
                                                        NEON_CYAN
                                                    }),
                                            )
                                            .on_hover_text(
                                                "Copie le code Strudel pret a coller directement sur https://strudel.cc",
                                            )
                                            .clicked()
                                        {
                                            do_copy = true;
                                        }
                                        if ui
                                            .button(
                                                RichText::new("APPLY TO ENGINE")
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(AMBER_GOLD),
                                            )
                                            .on_hover_text(
                                                "Applique setcps(...), bd/sd/hh struct(...) et note(...) edites dans le moteur LeVigilant",
                                            )
                                            .clicked()
                                        {
                                            do_apply = true;
                                        }
                                        if ui
                                            .small_button(
                                                RichText::new("REFRESH")
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(TEXT_MUTED),
                                            )
                                            .clicked()
                                        {
                                            do_refresh = true;
                                        }
                                    });
                                    ui.label(
                                        RichText::new(
                                            "Copie directe vers strudel.cc | Modifiez bd/sd/hh .struct() ou note() puis cliquez APPLY TO ENGINE",
                                        )
                                        .monospace()
                                        .size(9.0)
                                        .color(TEXT_MUTED),
                                    );
                                    ui.add_space(4.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("strudel_live_code_scroll")
                                        .max_height(330.0)
                                        .show(ui, |ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::multiline(&mut self.strudel_code)
                                                    .code_editor()
                                                    .font(egui::TextStyle::Monospace)
                                                    .desired_width(f32::INFINITY)
                                                    .desired_rows(20),
                                            );
                                            if resp.changed() {
                                                self.strudel_live_sync = false;
                                            }
                                        });
                                });
                            if do_copy {
                                ctx.copy_text(self.strudel_code.clone());
                                self.strudel_copied_timer = 1.6;
                                self.push_log(
                                    "[STRUDEL] Code copied to clipboard (ready for strudel.cc)",
                                );
                            }
                            if do_apply {
                                self.apply_strudel_code();
                            }
                            if do_refresh {
                                self.strudel_code = self.generate_strudel_code();
                            }
                        }
                        MainViewTab::Gates => {
                            draw_gate_matrix(ui, left_w, &self.gate_history);
                            ui.add_space(8.0);
                            draw_loudness_curve(ui, left_w, &self.lufs_history);
                        }
                        MainViewTab::DevCode => {
                            if self.code_loaded_for != self.bank.active_page {
                                self.reload_code_buffer(self.bank.active_page);
                            }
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
                                                        egui::Button::new("Save & Hot-Reload"),
                                                    )
                                                    .clicked()
                                                {
                                                    do_save = true;
                                                }
                                                if ui.small_button("Disk").clicked() {
                                                    do_reload_disk = true;
                                                }
                                            },
                                        );
                                    });
                                    egui::ScrollArea::vertical()
                                        .id_salt("code_scroll")
                                        .max_height(242.0)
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
                        RichText::new("PERFORMANCE // MACROS")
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

                    ui.add_space(10.0);
                    // SCÈNES LIVE A-H (façon Maschine)
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("SCENES A-H")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(NEON_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button(
                                    RichText::new("SAVE")
                                        .monospace()
                                        .color(NEON_MINT),
                                )
                                .on_hover_text("Sauvegarder l'état actuel dans la scène sélectionnée")
                                .clicked()
                            {
                                self.scenes[self.active_scene] = Some(self.capture_snapshot());
                                self.push_log(format!(
                                    "[SCENE] Saved slot {}",
                                    (b'A' + self.active_scene as u8) as char
                                ));
                            }
                            let chain_lbl = if self.scene_chain_bars == 0 {
                                "CHAIN: OFF".to_string()
                            } else {
                                format!("CHAIN: {}B", self.scene_chain_bars)
                            };
                            if ui
                                .selectable_label(
                                    self.scene_chain_bars > 0,
                                    RichText::new(chain_lbl)
                                        .monospace()
                                        .size(9.5)
                                        .color(if self.scene_chain_bars > 0 {
                                            AMBER_GOLD
                                        } else {
                                            TEXT_MUTED
                                        }),
                                )
                                .on_hover_text("Follow Actions : enchaîne automatiquement les scènes sauvegardées")
                                .clicked()
                            {
                                self.scene_chain_bars = match self.scene_chain_bars {
                                    0 => 4,
                                    4 => 8,
                                    8 => 16,
                                    _ => 0,
                                };
                            }
                        });
                    });
                    ui.add_space(3.0);
                    let mut load_scene: Option<usize> = None;
                    ui.horizontal(|ui| {
                        let sc_w = ((right_w - 28.0) / 8.0).clamp(24.0, 42.0);
                        for idx in 0..8 {
                            let letter = (b'A' + idx as u8) as char;
                            let has_data = self.scenes[idx].is_some();
                            let is_active = self.active_scene == idx;
                            let fill = if is_active {
                                Color32::from_rgb(24, 58, 72)
                            } else if has_data {
                                Color32::from_rgb(18, 34, 44)
                            } else {
                                Color32::from_rgb(12, 17, 24)
                            };
                            let col = if is_active {
                                NEON_MINT
                            } else if has_data {
                                NEON_CYAN
                            } else {
                                TEXT_MUTED
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(letter.to_string())
                                            .monospace()
                                            .strong()
                                            .color(col),
                                    )
                                    .fill(fill)
                                    .min_size(Vec2::new(sc_w, 22.0)),
                                )
                                .clicked()
                            {
                                self.active_scene = idx;
                                if has_data {
                                    load_scene = Some(idx);
                                }
                            }
                        }
                    });
                    if let Some(idx) = load_scene
                        && let Some(snap) = self.scenes[idx].clone()
                    {
                        self.push_undo();
                        self.restore_snapshot(&snap);
                        self.push_log(format!("[SCENE] Loaded {}", (b'A' + idx as u8) as char));
                    }

                    ui.add_space(10.0);
                    // BARRE TARGET MULTI-PISTES + ELASTIC ANCHOR MUTATE (façon Sillon + Elektron)
                    let all_selected = self.target_tracks.iter().all(|&t| t);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TARGET")
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(TEXT_MUTED),
                        );
                        if ui
                            .selectable_label(
                                all_selected,
                                RichText::new("ALL")
                                    .monospace()
                                    .strong()
                                    .size(9.5)
                                    .color(if all_selected { NEON_CYAN } else { TEXT_MUTED }),
                            )
                            .on_hover_text("Cibler toutes les pistes")
                            .clicked()
                        {
                            self.target_tracks = [true; 5];
                        }
                        let short_tracks = ["SEQ", "LEAD", "CHRD", "DRUM", "FX"];
                        for (idx, lbl) in short_tracks.iter().enumerate() {
                            let active = self.target_tracks[idx];
                            if ui
                                .selectable_label(
                                    active && !all_selected,
                                    RichText::new(*lbl)
                                        .monospace()
                                        .strong()
                                        .size(9.5)
                                        .color(if active { NEON_MINT } else { TEXT_MUTED }),
                                )
                                .on_hover_text("Clic : isoler cette piste ou multi-sélectionner")
                                .clicked()
                            {
                                if all_selected {
                                    self.target_tracks = [false; 5];
                                    self.target_tracks[idx] = true;
                                } else {
                                    self.target_tracks[idx] = !self.target_tracks[idx];
                                    if !self.target_tracks.iter().any(|&t| t) {
                                        self.target_tracks = [true; 5];
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("MUT {:.0}%", self.mutate_amount * 100.0))
                                .monospace()
                                .strong()
                                .size(10.0)
                                .color(NEON_MAGENTA),
                        );
                        ui.add_sized(
                            Vec2::new((right_w - 260.0).max(54.0), 16.0),
                            egui::Slider::new(&mut self.mutate_amount, 0.05..=1.0)
                                .show_value(false),
                        );
                        if ui
                            .small_button(
                                RichText::new("MUTATE")
                                    .monospace()
                                    .strong()
                                    .color(NEON_MAGENTA),
                            )
                            .on_hover_text("Mutation élastique autour de l'Anchor sur les pistes TARGET")
                            .clicked()
                        {
                            self.mutate_targeted();
                        }
                        if ui
                            .small_button(RichText::new("ANC SET").monospace().size(9.5).color(AMBER_GOLD))
                            .on_hover_text("Sauvegarder l'état actuel comme Anchor (point de repère)")
                            .clicked()
                        {
                            self.anchor = Some(self.capture_snapshot());
                            self.push_log("[ANCHOR] Saved current groove as Anchor");
                        }
                        if ui
                            .add_enabled(
                                self.anchor.is_some(),
                                egui::Button::new(
                                    RichText::new("ANC RST").monospace().size(9.5).color(NEON_CYAN),
                                )
                                .small(),
                            )
                            .on_hover_text("Revenir instantanément à l'Anchor sauvegardé")
                            .clicked()
                            && let Some(anc) = self.anchor.clone()
                        {
                            self.push_undo();
                            self.restore_snapshot(&anc);
                            self.push_log("[ANCHOR] Restored Anchor groove");
                        }
                        if ui
                            .add_enabled(
                                !self.undo_stack.is_empty(),
                                egui::Button::new(RichText::new("UNDO").monospace()).small(),
                            )
                            .on_hover_text("Annuler")
                            .clicked()
                        {
                            self.undo_last();
                        }
                    });
                    // Minuterie d'Auto-Mutation directement sous MUTATE (OFF / 2B / 4B / 8B / 16B + compte à rebours)
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("AUTO-MUT")
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(if self.auto_mutate_bars > 0 {
                                    NEON_MINT
                                } else {
                                    TEXT_MUTED
                                }),
                        );
                        for (bars, lbl) in
                            [(0u64, "OFF"), (2, "2B"), (4, "4B"), (8, "8B"), (16, "16B")]
                        {
                            let active = self.auto_mutate_bars == bars;
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(lbl).monospace().size(9.0).color(if active {
                                        if bars == 0 { TEXT_MUTED } else { NEON_MINT }
                                    } else {
                                        TEXT_MUTED
                                    }),
                                )
                                .on_hover_text(if bars == 0 {
                                    "Désactive l'auto-mutation"
                                } else {
                                    "Mute automatiquement les pistes ciblées à cet intervalle de mesures"
                                })
                                .clicked()
                            {
                                self.auto_mutate_bars = bars;
                            }
                        }
                        if self.auto_mutate_bars > 0 {
                            let rem = self.auto_mutate_bars
                                - (self.last_telem.bar_index % self.auto_mutate_bars);
                            ui.label(
                                RichText::new(format!("NEXT:{rem}B"))
                                    .monospace()
                                    .size(9.0)
                                    .color(AMBER_GOLD),
                            );
                        }
                    });

                    ui.add_space(10.0);
                    // RACK FX CRÉATIF & PERFORM FX (Drive, Chorus, Crush, Pump, Stutter 1/8 & 1/16)
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("FX RACK // PERFORM")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(NEON_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let s16 = ui.add(
                                egui::Button::new(
                                    RichText::new("STUT 1/16")
                                        .monospace()
                                        .strong()
                                        .size(9.5)
                                        .color(if self.stutter_held > 0.7 {
                                            Color32::BLACK
                                        } else {
                                            NEON_MAGENTA
                                        }),
                                )
                                .fill(if self.stutter_held > 0.7 {
                                    NEON_MAGENTA
                                } else {
                                    Color32::from_rgb(20, 26, 36)
                                })
                                .small(),
                            );
                            let s8 = ui.add(
                                egui::Button::new(
                                    RichText::new("STUT 1/8")
                                        .monospace()
                                        .strong()
                                        .size(9.5)
                                        .color(if self.stutter_held > 0.25 && self.stutter_held <= 0.7 {
                                            Color32::BLACK
                                        } else {
                                            AMBER_GOLD
                                        }),
                                )
                                .fill(if self.stutter_held > 0.25 && self.stutter_held <= 0.7 {
                                    AMBER_GOLD
                                } else {
                                    Color32::from_rgb(20, 26, 36)
                                })
                                .small(),
                            );
                            let want_stut = if s16.is_pointer_button_down_on() {
                                0.9
                            } else if s8.is_pointer_button_down_on() {
                                0.5
                            } else {
                                0.0
                            };
                            if (want_stut - self.stutter_held).abs() > 0.01 {
                                self.stutter_held = want_stut;
                                self.dispatch_command(ControlCommand::SetNodeParam {
                                    node: NodeId(4),
                                    param: 15,
                                    value: want_stut,
                                });
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let mut fx_dirty = false;
                    let fx_names = ["DRIVE ", "CHORUS", "CRUSH ", "PUMP  "];
                    egui::Grid::new("fx_rack_grid")
                        .num_columns(2)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            for (i, lbl) in fx_names.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(*lbl)
                                            .monospace()
                                            .size(9.5)
                                            .color(if self.fx_rack[i] > 0.02 {
                                                NEON_MINT
                                            } else {
                                                TEXT_MUTED
                                            }),
                                    );
                                    if ui
                                        .add_sized(
                                            Vec2::new(((right_w - 130.0) / 2.0).max(58.0), 15.0),
                                            egui::Slider::new(&mut self.fx_rack[i], 0.0..=1.0)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        fx_dirty = true;
                                    }
                                });
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                    if fx_dirty {
                        self.sync_fx_rack();
                    }

                    ui.add_space(5.0);
                    // DJ FILTER bipolaire (HPF <-> LPF) + VINYL TAPE STOP (façon RMX-1000)
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DJ FLT")
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(if self.dj_filter.abs() > 0.02 {
                                    AMBER_GOLD
                                } else {
                                    TEXT_MUTED
                                }),
                        );
                        if ui
                            .add_sized(
                                Vec2::new((right_w - 195.0).max(80.0), 15.0),
                                egui::Slider::new(&mut self.dj_filter, -1.0..=1.0)
                                    .show_value(false),
                            )
                            .on_hover_text("Gauche = High-Pass Sweep · Centre = Clean · Droite = Low-Pass Sweep")
                            .changed()
                        {
                            let _ = self
                                .cmd_tx
                                .push(AudioCommand::SetDjFilter(self.dj_filter));
                        }
                        if self.dj_filter.abs() > 0.02
                            && ui.small_button("0").on_hover_text("Reset DJ Filter").clicked()
                        {
                            self.dj_filter = 0.0;
                            let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(0.0));
                        }
                        let ts_btn = ui.add(
                            egui::Button::new(
                                RichText::new("TAPE STOP")
                                    .monospace()
                                    .strong()
                                    .size(9.5)
                                    .color(if self.tape_stop_held {
                                        Color32::BLACK
                                    } else {
                                        ALERT_RED
                                    }),
                            )
                            .fill(if self.tape_stop_held {
                                ALERT_RED
                            } else {
                                Color32::from_rgb(28, 16, 20)
                            })
                            .small(),
                        );
                        let want_ts = ts_btn.is_pointer_button_down_on();
                        if want_ts != self.tape_stop_held {
                            self.tape_stop_held = want_ts;
                            let _ = self.cmd_tx.push(AudioCommand::SetTapeStop(want_ts));
                        }
                    });

                    ui.add_space(10.0);
                    // MOTEUR LIVE PERCUTANT : AUTO-MUTATE + AUTO BREAKDOWN -> DROP
                    ui.horizontal_wrapped(|ui| {
                        let (brk_lbl, brk_fill, brk_txt) = match self.breakdown_cycle {
                            Some((sb, _, true)) => {
                                let _ = sb;
                                ("DROP BOOST!", NEON_MAGENTA, Color32::WHITE)
                            }
                            Some((sb, _, false)) => {
                                let eb = self.last_telem.bar_index.saturating_sub(sb);
                                if eb < 2 {
                                    ("BREAK (HPF)", AMBER_GOLD, Color32::BLACK)
                                } else {
                                    ("BUILD...", AMBER_GOLD, Color32::BLACK)
                                }
                            }
                            None => ("BREAK > DROP", Color32::from_rgb(28, 22, 14), AMBER_GOLD),
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(brk_lbl)
                                        .monospace()
                                        .strong()
                                        .size(10.0)
                                        .color(brk_txt),
                                )
                                .fill(brk_fill)
                                .small(),
                            )
                            .on_hover_text(
                                "Cycle club : Break sans percussions + High-Pass (2m) -> Build + Stutter (2m) -> DROP avec boost Kick/Basse (4m) -> retour doux",
                            )
                            .clicked()
                        {
                            self.trigger_breakdown_drop();
                        }

                        if ui
                            .selectable_label(
                                self.auto_drop_enabled,
                                RichText::new("AUTO DROP")
                                    .monospace()
                                    .size(9.5)
                                    .color(if self.auto_drop_enabled {
                                        NEON_MAGENTA
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .on_hover_text("Déclenche un Breakdown -> Drop automatique toutes les 16 mesures")
                            .clicked()
                        {
                            self.auto_drop_enabled = !self.auto_drop_enabled;
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("GESTES LIVE")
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
                            RichText::new("MORPH A - B")
                                .monospace()
                                .strong()
                                .color(NEON_MAGENTA),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("SAVE B").clicked() {
                                self.bank.store_snapshot_b();
                            }
                            if ui.small_button("SAVE A").clicked() {
                                self.bank.store_snapshot_a();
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

            // --- ZONE 3 : 5 INSTRUMENTS COMPACTS + 4 ENCODEURS DE L'INSTRUMENT SÉLECTIONNÉ ---
            let specs_count = self.coordinator.specs().len();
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
                for i in 0..specs_count {
                    let node_id = NodeId(i as u32);
                    let selected = self.bank.active_page == i;
                    let is_muted = self.node_muted[i];
                    let peak = self.last_telem.node_peaks[i];
                    let accent = if is_muted {
                        ALERT_RED
                    } else {
                        node_colors[i % node_colors.len()]
                    };
                    let label = HUMAN_NAMES.get(i).copied().unwrap_or("MODULE");

                    let card_resp = egui::Frame::group(ui.style())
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
                            let card_w = ((avail_w - 170.0) / 5.0).clamp(132.0, 195.0);
                            ui.set_width(card_w);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            selected,
                                            RichText::new(label)
                                                .monospace()
                                                .strong()
                                                .size(11.0)
                                                .color(accent),
                                        )
                                        .clicked()
                                    {
                                        page_req = Some(i);
                                    }
                                    if (1..=3).contains(&i) {
                                        let m_txt = RichText::new("M")
                                            .monospace()
                                            .strong()
                                            .size(10.0)
                                            .color(if is_muted { ALERT_RED } else { TEXT_MUTED });
                                        if ui
                                            .selectable_label(is_muted, m_txt)
                                            .on_hover_text("Mute / Unmute")
                                            .clicked()
                                        {
                                            mute_req = Some((node_id, !is_muted));
                                        }
                                    }
                                });
                                let (vu_rect, vu_resp) = ui.allocate_exact_size(
                                    Vec2::new((card_w - 6.0).max(90.0), 5.0),
                                    egui::Sense::click(),
                                );
                                if vu_resp.clicked() {
                                    page_req = Some(i);
                                }
                                ui.painter().rect_filled(
                                    vu_rect,
                                    2.0,
                                    Color32::from_rgb(10, 15, 21),
                                );
                                let fill = Rect::from_min_size(
                                    vu_rect.min,
                                    Vec2::new(vu_rect.width() * peak.clamp(0.0, 1.0), 5.0),
                                );
                                ui.painter().rect_filled(fill, 2.0, accent);
                            });
                        });
                    if card_resp.response.interact(egui::Sense::click()).clicked()
                        && mute_req.is_none()
                    {
                        page_req = Some(i);
                    }

                    if i + 1 < specs_count {
                        draw_cable_connector(ui, peak, accent);
                    }
                }
            });
            if let Some(p) = page_req {
                self.dispatch_command(ControlCommand::SelectPage(p));
            }
            if let Some((node, muted)) = mute_req {
                self.solo_node = None;
                self.dispatch_command(ControlCommand::SetNodeMuted { node, muted });
            }

            ui.add_space(10.0);

            // 4 ENCODEURS DE L'INSTRUMENT SÉLECTIONNÉ (+ outils DEV uniquement si dev_mode ON)
            let active_idx = self.bank.active_page;
            let active_node = NodeId(active_idx as u32);
            let active_accent = node_colors[active_idx % node_colors.len()];
            let can_rev = self.coordinator.can_revert(active_node);
            let probed = self.probe_node == Some(active_node);

            let mut node_cmds = Vec::new();
            let mut shift_changes: Vec<(usize, f32)> = Vec::new();
            let mut do_rebuild = false;
            let mut do_revert = false;
            let mut do_probe = None;

            let active_track_name = HUMAN_NAMES.get(active_idx).copied().unwrap_or("TRACK");
            let shift_specs = self.shift_knob_specs(active_idx);
            egui::Frame::group(ui.style())
                .fill(PANEL_DARK)
                .stroke(egui::Stroke::new(1.0, active_accent))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("K1-K4 // {active_track_name}"))
                                .monospace()
                                .strong()
                                .size(10.0)
                                .color(active_accent),
                        );
                        ui.add_space(195.0);
                        ui.label(
                            RichText::new("SEL + K1-K4 // SHIFT BANK (K5-K8)")
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(AMBER_GOLD),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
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

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        for (j, &(lbl, cur_v, def_v)) in shift_specs.iter().enumerate() {
                            let mut v = cur_v;
                            if draw_rotary_encoder(ui, j + 5, lbl, &mut v, def_v, AMBER_GOLD) {
                                shift_changes.push((j, v));
                            }
                        }

                        if self.dev_mode {
                            ui.add_space(14.0);
                            ui.separator();
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("DEV // WASM HOT-RELOAD")
                                        .monospace()
                                        .size(10.5)
                                        .color(AMBER_GOLD),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(!self.building, egui::Button::new("Rebuild"))
                                        .clicked()
                                    {
                                        do_rebuild = true;
                                    }
                                    if ui
                                        .add_enabled(can_rev, egui::Button::new("Revert"))
                                        .clicked()
                                    {
                                        do_revert = true;
                                    }
                                    if ui.selectable_label(probed, "Probe").clicked() {
                                        do_probe =
                                            Some(if probed { None } else { Some(active_node) });
                                    }
                                });
                            });
                        }
                    });
                });

            for cmd in node_cmds {
                self.dispatch_command(cmd);
            }
            for (slot_idx, val) in shift_changes {
                self.apply_shift_knob(active_idx, slot_idx, val);
            }
            if do_rebuild {
                self.trigger_cargo_rebuild(Some(active_node));
            }
            if do_revert {
                self.dispatch_command(ControlCommand::RevertModule { node: active_node });
            }
            if let Some(opt) = do_probe {
                self.dispatch_command(ControlCommand::SetProbeNode(opt));
            }

            if self.dev_mode {
                ui.add_space(6.0);
                egui::Frame::group(ui.style())
                    .fill(Color32::from_rgb(7, 11, 15))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(64.0)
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
            }
        });
    }
}

/// Lance la fenêtre cockpit `eframe` sur backend GPU `wgpu`.
pub fn run_cockpit(init: CockpitInit) -> eframe::Result<()> {
    let icon_rgba = include_bytes!("../../../assets/icon_64.rgba").to_vec();
    let icon = egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("LeVigilant")
            .with_inner_size([1260.0, 880.0])
            .with_min_inner_size([1080.0, 720.0])
            .with_icon(Arc::new(icon)),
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
