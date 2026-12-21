//! Cockpit musical temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Conception « Musicien d'abord » :
//! - Mode normal (par défaut) : zéro code, zéro jargon technique.
//!   Transport, Presets 1-clic, Visualiseur (Audio / Mixer / Gates), Macros, Pads, 5 instruments.
//! - Mode `DEV` (bouton discret en haut à droite, OFF par défaut) :
//!   révèle Rebuild/Reload/Revert WASM, Probe, éditeur de code et logs.

mod drone;
mod midi_export;
mod presets;
mod session;
mod sound_lab;
mod widgets;

use crate::drone::{
    DRONE_EVOLVE_TARGETS, DRONE_GESTURE_NAMES, DRONE_INTERVALS, DRONE_KEY_NAMES, DRONE_MOODS,
    DroneAutoState, DroneParams, random_musical_drone,
};
use crate::midi_export::{MidiExportSpec, export_midi_file};
use crate::presets::{
    DRUM_KITS, LEAD_ENGINES, PRESETS, PresetCategory, STYLE_NAMES, preset_default_drone,
    preset_default_melody_div, presets_in_category,
};
use crate::session::{
    MidiLearnMap, MidiLearnTarget, SessionData, load_favorites, save_favorites, save_session,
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
    ReloadEvent, SAMPLE_PACK_NAMES, StereoRecBlock, TelemetryBlock, TrackFxParams, WasmNode,
    WavRecorder, build_sample_pack, decode_wav_file, drain_trash,
};
use levigilant_kernel::{DirectorStyle, KernelState, SemanticAction};
use rtrb::{Consumer, Producer};

use crate::widgets::{
    ALERT_RED, AMBER_GOLD, BORDER_SUBTLE, DroneVisState, EuclidLayer, NEON_CYAN, NEON_MAGENTA,
    NEON_MINT, OrbitalView, PANEL_DARK, PulsarView, RgbWaveView, ScopeView, TEXT_MUTED, VectorView,
    XyPadSpec, apply_cyber_theme, compute_spectrum_32, draw_abyss_3d_terrain,
    draw_bus_probe_meters, draw_cable_connector, draw_drone_visualizer, draw_euclid_knob,
    draw_euclid_stack_radar, draw_orbital_mandala, draw_phosphor_scope, draw_phosphor_xy_pad,
    draw_pulsar_tunnel, draw_rgb_waveform_and_stems, draw_rotary_encoder_learn,
    draw_sonar_phase_scope, draw_sonar_waterfall, draw_spectrum_32, draw_step_counter_16,
    draw_stereo_vectorscope, draw_submarine_badge,
};

const SCOPE_HISTORY: usize = 1024;
const SCOPE_WINDOW: usize = 512;

const HUMAN_NAMES: [&str; 5] = ["SEQUENCER", "LEAD / BASS", "CHORDS", "DRUMS", "FX SPACE"];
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
    NotesArp, // Piano Roll interactif 8x16/14 + Arpeggiator Pro + Locks Auto/Manual
    Drums,    // Step Sequencer 16/14 pas cliquable + Sélecteur de Moteurs
    Euclid,   // Radar circulaire Euclidien (ALL stack + par piste + matrice live)
    Drones,   // Synthétiseur Dual-Drone dédié (façon Niagara Drift / Sillon) + FX + Automations
    Fx,       // Studio FX avancé par piste (LEAD, CHORDS, DRUMS, SAMPLER, MASTER) + Multi-Apply
    SoundLab, // Création organique XY, Mutation/Breed & bibliothèque JSON
    Presets,  // Navigateur de Presets (12 catégories / 61 presets)
    Mixer,    // Vrai Mixer musical (Lead, Chords, Drums, Drone, Sampler lié)
    Strudel,  // Miroir Strudel.cc temps réel + édition bidirectionnelle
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

fn bar_var_hash(seed: u64, track_idx: usize, bar_idx: usize, step_salt: u64) -> u64 {
    let mut z = seed
        ^ (track_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (bar_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ step_salt.wrapping_mul(0x94D0_49BB_1331_11EB);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn vary_bar_mask(
    base: u16,
    track_idx: usize,
    bar_idx: usize,
    total_bars: usize,
    meter_7_8: bool,
    seed: u64,
) -> u16 {
    if bar_idx == 0 || total_bars <= 1 || base == 0 {
        return base;
    }
    let bar_len = if meter_7_8 { 14usize } else { 16usize };
    let valid_mask = ((1u32 << bar_len) - 1) as u16;
    let base_clean = base & valid_mask;
    if base_clean == 0 {
        return base;
    }
    let mut m = base_clean;
    let is_last = bar_idx + 1 == total_bars;
    let is_mid_a = total_bars == 4 && bar_idx == 2;
    let h0 = bar_var_hash(seed, track_idx, bar_idx, 0);
    let h1 = bar_var_hash(seed, track_idx, bar_idx, 1);

    match track_idx {
        // KICK: keep beat 1 anchored, subtle syncopation/pickup on A' and turnaround B
        0 => {
            if meter_7_8 {
                if is_mid_a {
                    if !h0.is_multiple_of(2) {
                        const POOL: [u8; 2] = [9, 11];
                        m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                    }
                } else if is_last {
                    const POOL: [u8; 3] = [11, 12, 13];
                    m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                    if m == base_clean {
                        m ^= 1u16 << 12;
                    }
                } else {
                    const POOL: [u8; 4] = [6, 9, 11, 12];
                    m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                }
            } else if is_mid_a {
                if !h0.is_multiple_of(2) {
                    const POOL: [u8; 2] = [10, 11];
                    m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                }
            } else if is_last {
                const POOL: [u8; 2] = [11, 14];
                m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                if !h1.is_multiple_of(3) {
                    let pickup = if h1.is_multiple_of(2) { 14 } else { 15 };
                    m |= 1u16 << pickup;
                }
                if m == base_clean {
                    m ^= 1u16 << 14;
                }
            } else {
                const POOL: [u8; 4] = [6, 10, 11, 14];
                m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
            }
            if (base_clean & 1) != 0 {
                m |= 1;
            }
        }
        // SNARE: keep main backbeats anchored, ghost notes on A', fill/turnaround on B
        1 => {
            if meter_7_8 {
                if is_mid_a {
                    if h0.is_multiple_of(2) {
                        const POOL: [u8; 2] = [6, 9];
                        m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                    }
                } else if is_last {
                    const P1: [u8; 2] = [10, 12];
                    const P2: [u8; 2] = [12, 13];
                    m ^= 1u16 << P1[(h0 as usize) % P1.len()];
                    m ^= 1u16 << P2[(h1 as usize) % P2.len()];
                    if m == base_clean {
                        m ^= 1u16 << 13;
                    }
                } else {
                    const POOL: [u8; 3] = [6, 9, 13];
                    m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                }
            } else if is_mid_a {
                if h0.is_multiple_of(2) {
                    const POOL: [u8; 2] = [7, 9];
                    m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                }
            } else if is_last {
                const P1: [u8; 2] = [11, 13];
                const P2: [u8; 2] = [14, 15];
                m ^= 1u16 << P1[(h0 as usize) % P1.len()];
                m ^= 1u16 << P2[(h1 as usize) % P2.len()];
                if m == base_clean {
                    m ^= 1u16 << 15;
                }
            } else {
                const POOL: [u8; 3] = [7, 9, 15];
                m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
            }
            if (base_clean & (1 << 4)) != 0 {
                m |= 1 << 4;
            }
            if !meter_7_8 && (base_clean & (1 << 12)) != 0 {
                m |= 1 << 12;
            }
        }
        // HATS: gentle offbeat variation and turnaround lift/breath
        2 => {
            if meter_7_8 {
                if is_mid_a {
                    const POOL: [u8; 3] = [3, 7, 11];
                    m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                } else if is_last {
                    const POOL: [u8; 4] = [10, 11, 12, 13];
                    let i0 = (h0 as usize) % POOL.len();
                    let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                    m ^= 1u16 << POOL[i0];
                    m ^= 1u16 << POOL[i1];
                } else {
                    const POOL: [u8; 3] = [5, 9, 12];
                    let i0 = (h0 as usize) % POOL.len();
                    m ^= 1u16 << POOL[i0];
                    if h1.is_multiple_of(2) {
                        let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                        m ^= 1u16 << POOL[i1];
                    }
                }
            } else if is_mid_a {
                const POOL: [u8; 4] = [3, 7, 11, 15];
                m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
            } else if is_last {
                const POOL: [u8; 5] = [11, 12, 13, 14, 15];
                let i0 = (h0 as usize) % POOL.len();
                let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                m ^= 1u16 << POOL[i0];
                m ^= 1u16 << POOL[i1];
            } else {
                const POOL: [u8; 4] = [3, 6, 11, 14];
                let i0 = (h0 as usize) % POOL.len();
                m ^= 1u16 << POOL[i0];
                if h1.is_multiple_of(2) {
                    let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                    m ^= 1u16 << POOL[i1];
                }
            }
        }
        // LEAD mask / SMPL1..4: tasteful accents on A' and turnaround B
        _ => {
            if meter_7_8 {
                if is_mid_a {
                    if h0.is_multiple_of(2) {
                        const POOL: [u8; 2] = [6, 10];
                        m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                    }
                } else if is_last {
                    const POOL: [u8; 4] = [10, 11, 12, 13];
                    let i0 = (h0 as usize) % POOL.len();
                    m ^= 1u16 << POOL[i0];
                    if h1.is_multiple_of(2) {
                        let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                        m ^= 1u16 << POOL[i1];
                    }
                } else {
                    const POOL: [u8; 4] = [3, 6, 9, 12];
                    m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
                }
            } else if is_mid_a {
                if h0.is_multiple_of(2) {
                    const POOL: [u8; 2] = [7, 11];
                    m ^= 1u16 << POOL[(h1 as usize) % POOL.len()];
                }
            } else if is_last {
                const POOL: [u8; 4] = [11, 13, 14, 15];
                let i0 = (h0 as usize) % POOL.len();
                m ^= 1u16 << POOL[i0];
                if h1.is_multiple_of(2) {
                    let i1 = (i0 + 1 + ((h1 as usize) % (POOL.len() - 1))) % POOL.len();
                    m ^= 1u16 << POOL[i1];
                }
            } else {
                const POOL: [u8; 4] = [3, 7, 11, 14];
                m ^= 1u16 << POOL[(h0 as usize) % POOL.len()];
            }
        }
    }

    m &= valid_mask;
    if m == 0 { base_clean } else { m }
}

fn vary_bar_melody(
    base: [u8; 16],
    scale: &[u8; 12],
    bar_idx: usize,
    total_bars: usize,
    meter_7_8: bool,
    seed: u64,
) -> [u8; 16] {
    if bar_idx == 0 || total_bars <= 1 || base.iter().all(|&n| n < 24) {
        return base;
    }
    let bar_len = if meter_7_8 { 14usize } else { 16usize };
    let half = bar_len / 2;
    let mut out = base;
    let is_last = bar_idx + 1 == total_bars;
    let is_mid_a = total_bars == 4 && bar_idx == 2;

    let shift_in_scale = |midi: u8, delta: i32| -> u8 {
        let cur_idx = scale
            .iter()
            .enumerate()
            .min_by_key(|(_, m)| m.abs_diff(midi))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let next_idx = (cur_idx as i32 + delta).clamp(0, 11) as usize;
        scale[next_idx]
    };

    let mut active: Vec<usize> = (half..bar_len).filter(|&s| base[s] >= 24).collect();
    if active.is_empty() {
        active = (1..bar_len).filter(|&s| base[s] >= 24).collect();
    }

    let h0 = bar_var_hash(seed, 3, bar_idx, 0);
    let h1 = bar_var_hash(seed, 3, bar_idx, 1);

    if is_mid_a {
        if let Some(&step) = active.get((h0 as usize) % active.len().max(1)) {
            let delta = if h1.is_multiple_of(2) { 1 } else { -1 };
            out[step] = shift_in_scale(out[step], delta);
        }
    } else if is_last {
        const CADENCE_DEGS: [usize; 4] = [4, 6, 7, 2]; // 5th, 7th, octave, 3rd
        let tail_start = bar_len.saturating_sub(4);
        let tail: Vec<usize> = (tail_start..bar_len).filter(|&s| base[s] >= 24).collect();
        if !tail.is_empty() {
            let last_step = *tail.last().unwrap();
            let cad = CADENCE_DEGS[(h0 as usize) % CADENCE_DEGS.len()];
            out[last_step] = scale[cad];
            if tail.len() >= 2 {
                let prev_step = tail[tail.len() - 2];
                let delta = if h1.is_multiple_of(2) { 1 } else { -1 };
                out[prev_step] = shift_in_scale(out[prev_step], delta);
            }
        } else if let Some(&last_step) = active.last() {
            let cad = CADENCE_DEGS[(h0 as usize) % CADENCE_DEGS.len()];
            out[last_step] = scale[cad];
        }
    } else if !active.is_empty() {
        const DELTAS: [i32; 4] = [-2, -1, 1, 2];
        let s0 = active[(h0 as usize) % active.len()];
        out[s0] = shift_in_scale(out[s0], DELTAS[(h1 as usize) % DELTAS.len()]);
        if active.len() >= 2 && h0.is_multiple_of(2) {
            let h2 = bar_var_hash(seed, 3, bar_idx, 2);
            let s1 = active[((h0 as usize) + 1) % active.len()];
            out[s1] = shift_in_scale(out[s1], DELTAS[(h2 as usize) % DELTAS.len()]);
        }
    }

    for slot in out.iter_mut().skip(bar_len) {
        *slot = 0;
    }
    out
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
    melody_div: usize,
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
    // Dual-Drone dédié façon Niagara Drift / Sillon (automations, FX, scènes, gestes)
    drone_enabled: bool,
    drone_level: f32,
    drone_mode: usize,
    drone: DroneParams,
    drone_mood_idx: usize,
    drone_auto: DroneAutoState,
    drone_last_sync: std::time::Instant,
    drone_vis_time: f32,
    last_drone_pushed: Option<[f32; 19]>,
    // Insert FX avancés par piste (0=LEAD, 1=CHORDS, 2=DRUMS, 3=SAMPLER) + sélection multi-pistes
    fx_selected_bus: usize,
    track_fx: [TrackFxParams; 4],
    fx_multi_targets: [bool; 4],
    // Verrous manuels / débrayages intelligents (Knobs, Macros, Mélodie) & Lien Mute Drums->Sampler
    knobs_manual_lock: bool,
    macros_manual_lock: bool,
    melody_manual_lock: bool,
    sampler_link_drums: bool,
    // Sound Lab organique (Pad XY + dérive autonome) & Pads XY généralisés
    lab_xy: (f32, f32),
    lab_xy_mode: usize,
    lab_organic_drift: bool,
    lab_organic_depth: f32,
    lab_drift_phase: f32,
    lab_last_drift_sync: std::time::Instant,
    fx_xy_mode: usize,
    drone_xy_mode: usize,
    macros_xy_view: bool,
    macros_xy_pair: usize,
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
    pattern_bars: u8,
    edit_bar: usize,
    follow_bar: bool,
    bar_var_enabled: bool,
    bar_var_seed: u64,
    kick_bars: [u16; 4],
    snare_bars: [u16; 4],
    hat_bars: [u16; 4],
    sample_bars: [[u16; 4]; MAX_SAMPLE_SLOTS],
    melody_bars: [[u8; 16]; 4],
    last_rt_sampler_state: ([[u16; 4]; MAX_SAMPLE_SLOTS], u8, u8, bool, bool, bool),
    // Mode Euclidien façon JIANT FM par piste : [0=KICK, 1=SNARE, 2=HATS, 3=LEAD, 4..7=SMPL1..4]
    euclid_view_all: bool,
    euclid_selected: usize,
    euclid_all_density: f32,
    euclid_all_phase: u8,
    euclid_steps: [u8; 8],
    euclid_hits: [u8; 8],
    euclid_rot: [u8; 8],
    euclid_prob: [u8; 8],
    // Transition douce quantifiée au temps 1 pour NEW RIFF et GEN TRACK
    pending_riff: Option<([u8; 16], &'static str, f32)>,
    pending_gen_track: Option<(f32, f32)>, // (saved_master_cutoff, saved_master_reverb)
    gen_same_category: bool,               // Si true, GEN TRACK reste dans la catégorie active
    gen_same_substyle: bool, // Si true, GEN TRACK reste sur le sous-style/preset exact
    // Reproducible seed, favorites, Tap Tempo, Mutation Gravity, MIDI Learn & Toast
    track_seed: u64,
    favorites: Vec<String>,
    preset_search: String,
    presets_fav_only: bool,
    tap_times: VecDeque<std::time::Instant>,
    mutate_gravity: f32,
    auto_mutate_count: u64,
    midi_learn_map: MidiLearnMap,
    midi_learn_armed: Option<MidiLearnTarget>,
    status_toast: Option<(String, std::time::Instant)>,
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
    pad_mouse_held: Option<u8>,
    pad_hold_timer: f32,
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

    visuals_mode: usize,
    spec_history: VecDeque<[f32; 32]>,
    wave_ribbon: VecDeque<(f32, f32, f32, f32)>,
    stem_history: VecDeque<[f32; 5]>,
    spec_hist_decim: usize,
    scope_buf: VecDeque<f32>,
    scope_l: VecDeque<f32>,
    scope_r: VecDeque<f32>,
    spec_bands: [f32; 32],
    spec_peaks: [f32; 32],
    step_energy: [f32; 16],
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
        let mut scope_l = VecDeque::with_capacity(SCOPE_HISTORY);
        scope_l.resize(SCOPE_HISTORY, 0.0);
        let mut scope_r = VecDeque::with_capacity(SCOPE_HISTORY);
        scope_r.resize(SCOPE_HISTORY, 0.0);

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
            selected_category: PresetCategory::AmbientDrone,
            active_preset_idx: Some(0),
            kick_mask: (1 << 0) | (1 << 10),
            snare_mask: (1 << 4) | (1 << 12),
            hat_mask: 0xFFFF,
            meter_7_8: false,
            lead_engine: 1,
            drum_kit: 1,
            style_mode: 0,
            arp_mode: 0,
            melody_div: 2,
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
            drone_level: 0.58,
            drone_mode: 1,
            drone: DRONE_MOODS[0].params,
            drone_mood_idx: 0,
            drone_auto: DroneAutoState::default(),
            drone_last_sync: std::time::Instant::now(),
            drone_vis_time: 0.0,
            last_drone_pushed: None,
            fx_selected_bus: 0,
            track_fx: [TrackFxParams::default(); 4],
            fx_multi_targets: [true, true, false, false],
            knobs_manual_lock: true,
            macros_manual_lock: false,
            melody_manual_lock: false,
            sampler_link_drums: true,
            lab_xy: (0.52, 0.50),
            lab_xy_mode: 0,
            lab_organic_drift: false,
            lab_organic_depth: 0.35,
            lab_drift_phase: 0.0,
            lab_last_drift_sync: std::time::Instant::now(),
            fx_xy_mode: 0,
            drone_xy_mode: 0,
            macros_xy_view: false,
            macros_xy_pair: 0,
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
            pattern_bars: 1,
            edit_bar: 0,
            follow_bar: true,
            bar_var_enabled: true,
            bar_var_seed: 1,
            kick_bars: [(1 << 0) | (1 << 10); 4],
            snare_bars: [(1 << 4) | (1 << 12); 4],
            hat_bars: [0xFFFF; 4],
            sample_bars: [[0; 4]; MAX_SAMPLE_SLOTS],
            melody_bars: [[0; 16]; 4],
            last_rt_sampler_state: ([[0; 4]; MAX_SAMPLE_SLOTS], 1, 0, false, false, false),
            euclid_view_all: true,
            euclid_selected: 0,
            euclid_all_density: 0.45,
            euclid_all_phase: 0,
            euclid_steps: [16, 16, 16, 12, 16, 12, 8, 7],
            euclid_hits: [4, 2, 8, 5, 3, 2, 3, 3],
            euclid_rot: [0, 4, 2, 0, 0, 3, 1, 0],
            euclid_prob: [100, 100, 100, 100, 100, 100, 100, 100],
            pending_riff: None,
            pending_gen_track: None,
            gen_same_category: false,
            gen_same_substyle: false,
            track_seed: 0,
            favorites: load_favorites(),
            preset_search: String::new(),
            presets_fav_only: false,
            tap_times: VecDeque::new(),
            mutate_gravity: 0.60,
            auto_mutate_count: 0,
            midi_learn_map: MidiLearnMap::load_midi_learn(),
            midi_learn_armed: None,
            status_toast: None,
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
            pad_mouse_held: None,
            pad_hold_timer: 0.0,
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
            visuals_mode: 0,
            spec_history: VecDeque::with_capacity(64),
            wave_ribbon: VecDeque::with_capacity(160),
            stem_history: VecDeque::with_capacity(96),
            spec_hist_decim: 0,
            scope_buf,
            scope_l,
            scope_r,
            spec_bands: [0.0; 32],
            spec_peaks: [0.0; 32],
            step_energy: [0.0; 16],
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

        let nb = self.pattern_bars.clamp(1, 4) as usize;
        let b = self.edit_bar.min(nb - 1);
        let spread_across_bars = nb > 1
            && self.bar_var_enabled
            && (self.euclid_view_all || self.follow_bar || self.edit_bar == 0);
        match track_idx {
            0 => {
                if nb == 1 {
                    self.kick_bars = [mask; 4];
                } else if spread_across_bars {
                    self.kick_bars[0] = mask;
                    for bi in 1..nb {
                        self.kick_bars[bi] = vary_bar_mask(
                            mask,
                            track_idx,
                            bi,
                            nb,
                            self.meter_7_8,
                            self.bar_var_seed,
                        );
                    }
                } else {
                    self.kick_bars[b] = mask;
                }
                self.sync_multibar_to_rt();
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_sequencer_and_engines();
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
            1 => {
                if nb == 1 {
                    self.snare_bars = [mask; 4];
                } else if spread_across_bars {
                    self.snare_bars[0] = mask;
                    for bi in 1..nb {
                        self.snare_bars[bi] = vary_bar_mask(
                            mask,
                            track_idx,
                            bi,
                            nb,
                            self.meter_7_8,
                            self.bar_var_seed,
                        );
                    }
                } else {
                    self.snare_bars[b] = mask;
                }
                self.sync_multibar_to_rt();
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_sequencer_and_engines();
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
            2 => {
                if nb == 1 {
                    self.hat_bars = [mask; 4];
                } else if spread_across_bars {
                    self.hat_bars[0] = mask;
                    for bi in 1..nb {
                        self.hat_bars[bi] = vary_bar_mask(
                            mask,
                            track_idx,
                            bi,
                            nb,
                            self.meter_7_8,
                            self.bar_var_seed,
                        );
                    }
                } else {
                    self.hat_bars[b] = mask;
                }
                self.sync_multibar_to_rt();
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_sequencer_and_engines();
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
            3 => {
                let scale = self.scale_notes_12();
                const DEGS: [usize; 8] = [0, 2, 4, 7, 5, 4, 2, 0];
                let mut bar_mel = [0u8; 16];
                let mut note_i = 0usize;
                for (s, slot) in bar_mel.iter_mut().enumerate().take(bar_len as usize) {
                    if (mask & (1u16 << s)) != 0 {
                        *slot = scale[DEGS[note_i % DEGS.len()]];
                        note_i += 1;
                    }
                }
                if nb == 1 {
                    self.melody_bars = [bar_mel; 4];
                } else if spread_across_bars {
                    self.melody_bars[0] = bar_mel;
                    for bi in 1..nb {
                        self.melody_bars[bi] = vary_bar_melody(
                            bar_mel,
                            &scale,
                            bi,
                            nb,
                            self.meter_7_8,
                            self.bar_var_seed,
                        );
                    }
                } else {
                    self.melody_bars[b] = bar_mel;
                }
                self.user_melody_ui = self.melody_bars[0];
                self.sync_multibar_to_rt();
            }
            4..=7 => {
                let slot = track_idx - 4;
                if slot < MAX_SAMPLE_SLOTS {
                    if nb == 1 {
                        self.sample_bars[slot] = [mask; 4];
                    } else if spread_across_bars {
                        self.sample_bars[slot][0] = mask;
                        for bi in 1..nb {
                            self.sample_bars[slot][bi] = vary_bar_mask(
                                mask,
                                track_idx,
                                bi,
                                nb,
                                self.meter_7_8,
                                self.bar_var_seed,
                            );
                        }
                    } else {
                        self.sample_bars[slot][b] = mask;
                    }
                    self.sync_single_bar_aliases();
                    self.sync_rt_sampler_sequencer(self.sampler_muted);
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

    fn rotate_euclid_all_dir(&mut self, dir: i8) {
        self.push_undo();
        for t in 0..8 {
            if self.euclid_track_targeted(t) {
                let len = self.euclid_steps[t].clamp(2, 16) as i32;
                let cur = (self.euclid_rot[t] as i32).rem_euclid(len);
                self.euclid_rot[t] = (cur + dir as i32).rem_euclid(len) as u8;
                self.apply_euclid_track(t);
            }
        }
    }

    fn apply_euclid_groove_stack(&mut self, preset_name: &str) {
        self.push_undo();
        type TrackCfg = (u8, u8, u8);
        type GroovePreset = ([TrackCfg; 4], Option<[u16; 4]>);
        let (cfgs, direct_masks): GroovePreset = match preset_name {
            // Exact DnB Two-Step groove from reference radar (kick 1.0/3.3, snare 2.0/4.0, hats 8ths, ghost 3.2/3.4)
            "DNB 2-STEP" => (
                [(16, 2, 0), (16, 2, 4), (16, 8, 0), (16, 2, 7)],
                Some([
                    (1 << 0) | (1 << 10),
                    (1 << 4) | (1 << 12),
                    0x5555,
                    (1 << 7) | (1 << 9),
                ]),
            ),
            "4/4 TECHNO" => ([(16, 4, 0), (16, 2, 4), (16, 4, 2), (16, 7, 0)], None),
            "AFRO 3+5" => ([(8, 3, 0), (16, 2, 4), (8, 5, 1), (12, 5, 0)], None),
            "HALF BREAK" => ([(16, 5, 0), (16, 1, 8), (16, 4, 0), (16, 5, 0)], None),
            "7/8 GROOVE" => ([(14, 4, 0), (14, 2, 4), (14, 7, 0), (14, 5, 0)], None),
            _ => ([(16, 5, 0), (12, 3, 4), (12, 7, 0), (7, 5, 0)], None),
        };
        for (t, &(st, h, r)) in cfgs.iter().enumerate() {
            self.euclid_steps[t] = st;
            self.euclid_hits[t] = h;
            self.euclid_rot[t] = r;
            self.euclid_prob[t] = 100;
        }
        self.bar_var_seed = self.bar_var_seed.wrapping_add(1);
        if let Some([km, sm, hm, lm]) = direct_masks {
            self.meter_7_8 = false;
            self.kick_bars = [km; 4];
            self.snare_bars = [sm; 4];
            self.hat_bars = [hm; 4];
            let scale = self.scale_notes_12();
            let mut bar_mel = [0u8; 16];
            let mut ni = 0usize;
            const DEGS: [usize; 4] = [0, 4, 2, 7];
            for (s, slot) in bar_mel.iter_mut().enumerate() {
                if (lm & (1u16 << s)) != 0 {
                    *slot = scale[DEGS[ni % DEGS.len()]];
                    ni += 1;
                }
            }
            self.melody_bars = [bar_mel; 4];
            self.user_melody_ui = bar_mel;
            if self.pattern_bars > 1 {
                self.propagate_bar_variations_from_bar0(false);
            } else {
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_multibar_to_rt();
                self.sync_sequencer_and_engines();
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
        } else {
            self.meter_7_8 = preset_name == "7/8 GROOVE";
            let saved_edit = self.edit_bar;
            self.edit_bar = 0;
            for t in 0..4 {
                self.apply_euclid_track(t);
            }
            if self.pattern_bars > 1 {
                self.propagate_bar_variations_from_bar0(false);
            }
            self.edit_bar = saved_edit.min((self.pattern_bars.clamp(1, 4) - 1) as usize);
        }
        self.push_log(format!("[EUCLID STACK] Applied preset {preset_name}"));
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
        self.bar_var_seed = self.bar_var_seed.wrapping_add(1);
        let saved_edit = self.edit_bar;
        let active_bars = self.pattern_bars.clamp(1, 4) as usize;
        self.edit_bar = 0;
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
                if active_bars > 1 && !self.bar_var_enabled {
                    for b in 1..active_bars {
                        match t {
                            0 => self.kick_bars[b] = self.kick_bars[0],
                            1 => self.snare_bars[b] = self.snare_bars[0],
                            2 => self.hat_bars[b] = self.hat_bars[0],
                            3 => self.melody_bars[b] = self.melody_bars[0],
                            4..=7 => {
                                let slot = t - 4;
                                if slot < MAX_SAMPLE_SLOTS {
                                    self.sample_bars[slot][b] = self.sample_bars[slot][0];
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        self.edit_bar = saved_edit.min(active_bars - 1);
        self.sync_multibar_to_rt();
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

    fn set_toast(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.status_toast = Some((s, std::time::Instant::now()));
    }

    fn key_scale_badge(&self) -> String {
        const NOTE_NAMES: [&str; 12] = [
            "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
        ];
        let (base_semi, mode_tag): (i32, &str) = match self.style_mode {
            1 => (0, "Phryg"),
            2 => (4, "m"),
            3 => (0, "m Dub"),
            4 => (5, "Lyd"),
            5 => (2, "m9"),
            6 => (0, "DropC"),
            _ => (0, "m9"),
        };
        let semi = (base_semi + self.key_transpose as i32).rem_euclid(12) as usize;
        let meter = if self.meter_7_8 { "7/8" } else { "4/4" };
        format!("{}{} {meter}", NOTE_NAMES[semi], mode_tag)
    }

    fn handle_tap_tempo(&mut self) {
        let now = std::time::Instant::now();
        if let Some(&last) = self.tap_times.back()
            && now.duration_since(last).as_secs_f32() > 2.0
        {
            self.tap_times.clear();
        }
        self.tap_times.push_back(now);
        while self.tap_times.len() > 5 {
            self.tap_times.pop_front();
        }
        if self.tap_times.len() >= 2 {
            let mut sum = 0.0f32;
            let count = self.tap_times.len() - 1;
            for w in self.tap_times.as_slices().0.windows(2) {
                sum += w[1].duration_since(w[0]).as_secs_f32();
            }
            if sum <= 0.0 && !self.tap_times.as_slices().1.is_empty() {
                let all: Vec<std::time::Instant> = self.tap_times.iter().copied().collect();
                sum = all
                    .windows(2)
                    .map(|w| w[1].duration_since(w[0]).as_secs_f32())
                    .sum();
            }
            let avg = sum / count as f32;
            if avg > 0.1 {
                let bpm = (60.0 / avg).clamp(40.0, 240.0).round();
                self.dispatch_command(ControlCommand::SetBpm(bpm));
                self.set_toast(format!("TAP {bpm:.0} BPM"));
            }
        }
    }

    fn save_current_session(&mut self, custom_name: Option<String>) {
        let name = custom_name.unwrap_or_else(|| format!("Session {:06}", self.track_seed));
        let preset_name = self
            .active_preset_idx
            .and_then(|i| PRESETS.get(i))
            .map(|p| p.name.to_string());
        let sess = SessionData {
            name: name.clone(),
            seed: self.track_seed,
            preset_name,
            snapshot: self.capture_snapshot(),
            pattern_bars: self.pattern_bars as usize,
            kick_bars: self.kick_bars,
            snare_bars: self.snare_bars,
            hat_bars: self.hat_bars,
            sample_bars: self.sample_bars,
            melody_bars: self.melody_bars,
            scenes: self.scenes.clone(),
            mutate_gravity: self.mutate_gravity,
            auto_mutate_bars: self.auto_mutate_bars,
        };
        match save_session(&sess) {
            Ok(path) => {
                self.set_toast(format!("SAVED {name}"));
                self.push_log(format!("[SESSION] Saved {}", path.display()));
            }
            Err(e) => {
                self.set_toast("SAVE ERR");
                self.push_log(format!("[SESSION] Save failed: {e}"));
            }
        }
    }

    fn export_current_midi(&mut self) {
        let preset_name = self
            .active_preset_idx
            .and_then(|i| PRESETS.get(i))
            .map(|p| p.name)
            .unwrap_or("LeVigilant");
        let s12 = self.scale_notes_12();
        let mut scale7 = [48u8; 7];
        scale7.copy_from_slice(&s12[..7]);
        let spec = MidiExportSpec {
            preset_name,
            bpm: self.kernel.bpm,
            meter_7_8: self.meter_7_8,
            style_mode: self.style_mode,
            key_transpose: self.key_transpose,
            pattern_bars: self.pattern_bars as usize,
            kick_bars: &self.kick_bars,
            snare_bars: &self.snare_bars,
            hat_bars: &self.hat_bars,
            sample_bars: &self.sample_bars,
            melody_bars: &self.melody_bars,
            scale_notes: scale7,
        };
        match export_midi_file(&spec) {
            Ok(path) => {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("export.mid");
                self.set_toast(format!("MIDI: {fname}"));
                self.push_log(format!("[MIDI EXPORT] {}", path.display()));
            }
            Err(e) => {
                self.set_toast("MIDI ERR");
                self.push_log(format!("[MIDI EXPORT] Failed: {e}"));
            }
        }
    }

    fn toggle_favorite(&mut self, name: &str) {
        if let Some(pos) = self.favorites.iter().position(|n| n == name) {
            self.favorites.remove(pos);
        } else {
            self.favorites.push(name.to_string());
        }
        let _ = save_favorites(&self.favorites);
    }

    fn generate_fresh_track(&mut self) {
        let seed = MutateRng::from_clock(self.last_telem.bar_index + 777).next_u64() % 1_000_000;
        self.generate_fresh_track_with_seed(seed);
    }

    fn generate_fresh_track_with_seed(&mut self, seed: u64) {
        let seed = seed % 1_000_000;
        self.track_seed = seed;
        let mut rng = MutateRng::from_seed(seed);
        let cur_idx = self.active_preset_idx;
        let prev_key = self.key_transpose;
        let saved_bars = self.pattern_bars.clamp(1, 4);
        let locked_cat = if self.gen_same_category || self.gen_same_substyle {
            cur_idx.and_then(|i| PRESETS.get(i)).map(|p| p.category)
        } else {
            None
        };
        let pick_opt = if self.gen_same_substyle {
            cur_idx.filter(|&i| i < PRESETS.len())
        } else {
            let mut pool: Vec<usize> = PRESETS
                .iter()
                .enumerate()
                .filter(|(_, p)| match locked_cat {
                    Some(cat) => p.category == cat,
                    None => true,
                })
                .map(|(i, _)| i)
                .collect();
            // Évite de retomber sur exactement le même preset si la catégorie en contient plusieurs
            if pool.len() > 1
                && let Some(ci) = cur_idx
            {
                pool.retain(|&i| i != ci);
            }
            if pool.is_empty() {
                None
            } else {
                Some(pool[(rng.next_u64() as usize) % pool.len()])
            }
        };
        if let Some(pick) = pick_opt {
            self.apply_preset(pick);

            // 1. Nouvelle tonalité harmonique (0 fixe sur Médiéval / Dungeon pour rester accordé avec la harpe WAV !)
            let p_ref = &PRESETS[pick];
            let picked_cat = p_ref.category;
            let is_world = matches!(picked_cat, PresetCategory::WorldMedieval);
            let is_tibetan = is_world && p_ref.name.contains("Tibetan");
            let is_gaming = matches!(picked_cat, PresetCategory::GamingRetro);
            let is_dungeon = is_gaming && p_ref.name.contains("Dungeon");
            let is_ambient = matches!(picked_cat, PresetCategory::AmbientDrone);
            let is_cinema = matches!(picked_cat, PresetCategory::CinemaOst);
            let is_indus = matches!(picked_cat, PresetCategory::IndustrialEbm);
            let is_lofi = matches!(picked_cat, PresetCategory::LoFiChill);
            let is_ghibli = is_gaming && p_ref.name.contains("Ghibli");
            let is_noir = is_cinema && p_ref.name.contains("Noir");

            let new_key = if (is_world && !is_tibetan) || is_dungeon {
                0
            } else {
                let semi = ((rng.next_u64() as usize) % 12) as i8;
                let mut k = if semi >= 7 { semi - 12 } else { semi };
                if self.gen_same_substyle && k == prev_key {
                    let shift = 1 + ((rng.next_u64() as usize) % 5) as i8;
                    let wrapped = (prev_key + shift + 12) % 12;
                    k = if wrapped >= 7 { wrapped - 12 } else { wrapped };
                }
                k
            };
            self.key_transpose = new_key;

            // 1b. Micro-variation musicale du BPM (±4 BPM) et du Swing calibré par genre
            let bpm_jitter = (rng.next_f32() * 2.0 - 1.0) * 4.0;
            let new_bpm = (self.kernel.bpm + bpm_jitter).clamp(48.0, 198.0).round();
            self.dispatch_command(ControlCommand::SetBpm(new_bpm));

            let swing = match picked_cat {
                PresetCategory::LoFiChill => {
                    if p_ref.name.contains("Trip-Hop") {
                        0.32 + rng.next_f32() * 0.12
                    } else {
                        0.34 + rng.next_f32() * 0.18
                    }
                }
                PresetCategory::HouseAndBass => {
                    if p_ref.name.contains("Garage") {
                        0.38 + rng.next_f32() * 0.12
                    } else {
                        0.16 + rng.next_f32() * 0.16
                    }
                }
                PresetCategory::SynthwaveAnalog => {
                    if p_ref.name.contains("P-Funk") || p_ref.name.contains("G-Funk") {
                        0.26 + rng.next_f32() * 0.14
                    } else {
                        0.06 + rng.next_f32() * 0.10
                    }
                }
                PresetCategory::DnbIdm | PresetCategory::DubAndBass => {
                    if p_ref.name.contains("One-Drop") {
                        0.20 + rng.next_f32() * 0.10
                    } else if p_ref.name.contains("Dubstep") || p_ref.name.contains("Trap") {
                        0.02 + rng.next_f32() * 0.06
                    } else {
                        0.10 + rng.next_f32() * 0.14
                    }
                }
                PresetCategory::GamingRetro => {
                    if is_ghibli {
                        0.10 + rng.next_f32() * 0.08
                    } else {
                        0.02 + rng.next_f32() * 0.04
                    }
                }
                _ => 0.02 + rng.next_f32() * 0.08,
            };
            self.dispatch_command(ControlCommand::SetNodeParam {
                node: NodeId(0),
                param: 1,
                value: swing,
            });

            // 2. Arpégiateur musical fidèle au genre (préserve Interstellar/Italo/Berlin/Retro 8-Bit/EBM/Darksynth)
            let preserve_arp = p_ref.name.contains("Italo")
                || p_ref.name.contains("Berlin School")
                || p_ref.name.contains("Interstellar")
                || p_ref.name.contains("Retro 8-Bit")
                || p_ref.name.contains("EBM Body")
                || p_ref.name.contains("Darksynth");
            let arp_allowed = matches!(
                picked_cat,
                PresetCategory::TechnoAcid
                    | PresetCategory::SynthwaveAnalog
                    | PresetCategory::DnbIdm
                    | PresetCategory::HouseAndBass
                    | PresetCategory::GamingRetro
                    | PresetCategory::IndustrialEbm
            ) && !is_dungeon
                && !is_ghibli;
            if !preserve_arp {
                if arp_allowed && rng.next_f32() < 0.25 {
                    const MUSICAL_ARPS: [usize; 5] = [1, 3, 4, 6, 7];
                    self.arp_mode = MUSICAL_ARPS[(rng.next_u64() as usize) % MUSICAL_ARPS.len()];
                    self.sync_sequencer_and_engines();
                } else {
                    self.arp_mode = 0;
                    self.sync_sequencer_and_engines();
                    if !is_indus && !is_ambient && !is_cinema && !is_dungeon {
                        self.roll_new_seed();
                    }
                }
            } else {
                self.sync_sequencer_and_engines();
            }

            // 3. Nuances FX & Dual-Drone respectant strictement l'esthétique du genre (Niagara / Sillon)
            if let Some((base_mode, base_lvl)) = preset_default_drone(p_ref) {
                self.drone_enabled = true;
                let chosen_mode = if is_ambient || is_cinema {
                    if rng.next_f32() < 0.25 { 2 } else { base_mode }
                } else {
                    base_mode
                };
                let lvl = (base_lvl + (rng.next_f32() * 0.12 - 0.06)).clamp(0.24, 0.78);
                self.drone = DroneParams::from_preset_default(chosen_mode, lvl);
                self.drone_mood_idx = match chosen_mode {
                    0 => 7,
                    1 => 0,
                    2 => 1,
                    _ => 3,
                };
                self.drone_auto.evolve_enabled = is_ambient || is_cinema;
                self.drone_level = self.drone.level;
                self.drone_mode = self.drone.interval.min(3);
            } else {
                let allow_drone = matches!(
                    picked_cat,
                    PresetCategory::DubAndBass | PresetCategory::TechnoAcid
                ) && !p_ref.name.contains("Schranz")
                    && !p_ref.name.contains("Trap");
                self.drone_enabled = allow_drone && rng.next_f32() < 0.22;
                let lvl = 0.24 + rng.next_f32() * 0.14;
                self.drone = DroneParams::from_preset_default(3, lvl);
                self.drone_mood_idx = 3;
                self.drone_auto.evolve_enabled = false;
                self.drone_level = self.drone.level;
                self.drone_mode = 3;
            }

            if is_indus {
                self.fx_rack = [
                    0.20 + rng.next_f32() * 0.16,
                    if p_ref.name.contains("Darksynth") {
                        0.22
                    } else {
                        0.08
                    },
                    0.0,
                    if p_ref.name.contains("NIN") {
                        0.18
                    } else {
                        0.36 + rng.next_f32() * 0.14
                    },
                ];
            } else if is_ambient || (is_cinema && !is_noir) {
                self.fx_rack = [0.0, 0.22 + rng.next_f32() * 0.18, 0.0, 0.0];
            } else if is_world || is_dungeon || is_ghibli {
                self.fx_rack = [0.0, 0.14 + rng.next_f32() * 0.12, 0.0, 0.0];
            } else if is_gaming {
                let crush = if p_ref.name.contains("Retro 8-Bit") {
                    0.22
                } else if p_ref.name.contains("Arcade Boss") {
                    0.14
                } else {
                    0.0
                };
                self.fx_rack = [
                    if rng.next_f32() < 0.35 { 0.14 } else { 0.0 },
                    if p_ref.name.contains("Stealth") {
                        0.18
                    } else {
                        0.0
                    },
                    crush,
                    0.0,
                ];
            } else {
                self.fx_rack[0] = if p_ref.name.contains("Schranz") {
                    0.42
                } else if rng.next_f32() < 0.45 {
                    0.10 + rng.next_f32() * 0.22
                } else {
                    0.0
                }; // Tape Drive subtil (soutenu sur Schranz)
                self.fx_rack[1] = if p_ref.name.contains("Outrun") || p_ref.name.contains("Italo") {
                    0.28
                } else if rng.next_f32() < 0.45 {
                    0.14 + rng.next_f32() * 0.26
                } else {
                    0.0
                }; // Stereo Chorus
                self.fx_rack[2] = if is_lofi || is_noir { 0.22 } else { 0.0 }; // Grain 12-bit préservé en Lo-Fi / Noir
                let allow_pump = matches!(
                    picked_cat,
                    PresetCategory::HouseAndBass
                        | PresetCategory::HardtekRave
                        | PresetCategory::TechnoAcid
                ) && !p_ref.name.contains("Garage")
                    && !p_ref.name.contains("Breakbeat");
                self.fx_rack[3] = if p_ref.name.contains("Psytrance") {
                    0.48
                } else if p_ref.name.contains("Schranz") {
                    0.44
                } else if allow_pump && rng.next_f32() < 0.55 {
                    0.22 + rng.next_f32() * 0.30
                } else {
                    0.0
                }; // Club Sidechain Pump uniquement sur les styles club 4/4
            }
            self.sync_drone();
            self.sync_fx_rack();

            // 4. Auto-Mutate doux aléatoire (OFF sur Ambient/Cinema/World/Dungeon pour préserver leur calme organique)
            self.mutate_amount = 0.20 + rng.next_f32() * 0.20;
            self.auto_mutate_bars = if is_ambient || is_cinema || is_world || is_dungeon {
                0
            } else {
                match (rng.next_u64() as usize) % 3 {
                    0 => 8,
                    1 => 16,
                    _ => 0,
                }
            };

            // En mode SAME SUB, légère variation rythmique autour de l'ADN du kit pour renouveler le groove
            if self.gen_same_substyle {
                self.anchor = Some(self.capture_snapshot());
                self.mutate_single_track(3, 0.26);
            }

            if saved_bars > 1 {
                self.pattern_bars = saved_bars;
                self.propagate_bar_variations_from_bar0(true);
            }
            self.anchor = Some(self.capture_snapshot());
            let tag = if self.gen_same_substyle {
                "GEN TRACK · SAME SUB"
            } else if self.gen_same_category {
                "GEN TRACK · SAME STYLE"
            } else {
                "GEN TRACK"
            };
            self.push_log(format!(
                "[{tag}] #{seed:06} · {:.0} BPM · Swing {:.0}% · Arp {} · AutoMut {}B",
                new_bpm,
                swing * 100.0,
                ARP_MODES[self.arp_mode],
                self.auto_mutate_bars
            ));
            self.set_toast(format!("SEED #{seed:06} · {new_bpm:.0} BPM"));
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

    fn sync_single_bar_aliases(&mut self) {
        self.kick_mask = self.kick_bars[0];
        self.snare_mask = self.snare_bars[0];
        self.hat_mask = self.hat_bars[0];
        for s in 0..MAX_SAMPLE_SLOTS {
            self.sample_masks[s] = self.sample_bars[s][0];
        }
        self.user_melody_ui = self.melody_bars[0];
    }

    fn sync_multibar_to_rt(&mut self) {
        self.sync_single_bar_aliases();
        let _ = self.cmd_tx.push(AudioCommand::SetClockPatternBars {
            kick: self.kick_bars,
            snare: self.snare_bars,
            hat: self.hat_bars,
            melody: self.melody_bars,
            pattern_bars: self.pattern_bars.clamp(1, 4),
        });
        self.sync_rt_sampler_sequencer(self.sampler_muted);
    }

    fn set_pattern_bars(&mut self, new_bars: u8) {
        let nb = match new_bars {
            4 => 4,
            2 => 2,
            _ => 1,
        };
        let old = self.pattern_bars.clamp(1, 4) as usize;
        if (nb as usize) > old {
            let total = nb as usize;
            let scale = self.scale_notes_12();
            let m78 = self.meter_7_8;
            let seed = self.bar_var_seed;
            for b in old..total {
                if self.bar_var_enabled {
                    self.kick_bars[b] = vary_bar_mask(self.kick_bars[0], 0, b, total, m78, seed);
                    self.snare_bars[b] = vary_bar_mask(self.snare_bars[0], 1, b, total, m78, seed);
                    self.hat_bars[b] = vary_bar_mask(self.hat_bars[0], 2, b, total, m78, seed);
                    self.melody_bars[b] =
                        vary_bar_melody(self.melody_bars[0], &scale, b, total, m78, seed);
                    for s in 0..MAX_SAMPLE_SLOTS {
                        self.sample_bars[s][b] =
                            vary_bar_mask(self.sample_bars[s][0], 4 + s, b, total, m78, seed);
                    }
                } else {
                    let src = b % old;
                    self.kick_bars[b] = self.kick_bars[src];
                    self.snare_bars[b] = self.snare_bars[src];
                    self.hat_bars[b] = self.hat_bars[src];
                    self.melody_bars[b] = self.melody_bars[src];
                    for s in 0..MAX_SAMPLE_SLOTS {
                        self.sample_bars[s][b] = self.sample_bars[s][src];
                    }
                }
            }
        }
        self.pattern_bars = nb;
        self.edit_bar = self.edit_bar.min((nb - 1) as usize);
        self.sync_kit_wav_masks_if_acoustic();
        self.sync_multibar_to_rt();
        self.sync_sequencer_and_engines();
    }

    fn duplicate_edit_bar_to_all(&mut self) {
        let src = self.edit_bar.min(3);
        let k = self.kick_bars[src];
        let s = self.snare_bars[src];
        let h = self.hat_bars[src];
        let m = self.melody_bars[src];
        self.kick_bars = [k; 4];
        self.snare_bars = [s; 4];
        self.hat_bars = [h; 4];
        self.melody_bars = [m; 4];
        for slot in 0..MAX_SAMPLE_SLOTS {
            let sm = self.sample_bars[slot][src];
            self.sample_bars[slot] = [sm; 4];
        }
        self.sync_multibar_to_rt();
        self.push_log(format!(
            "[PATTERN] Duplicated bar {} across all {} bars",
            src + 1,
            self.pattern_bars
        ));
    }

    fn propagate_bar_variations_from_bar0(&mut self, bump_seed: bool) {
        if bump_seed {
            self.bar_var_seed = self.bar_var_seed.wrapping_add(1);
        }
        let nb = self.pattern_bars.clamp(1, 4) as usize;
        if nb <= 1 {
            return;
        }
        let scale = self.scale_notes_12();
        let m78 = self.meter_7_8;
        let seed = self.bar_var_seed;
        for b in 1..nb {
            if self.bar_var_enabled {
                self.kick_bars[b] = vary_bar_mask(self.kick_bars[0], 0, b, nb, m78, seed);
                self.snare_bars[b] = vary_bar_mask(self.snare_bars[0], 1, b, nb, m78, seed);
                self.hat_bars[b] = vary_bar_mask(self.hat_bars[0], 2, b, nb, m78, seed);
                self.melody_bars[b] =
                    vary_bar_melody(self.melody_bars[0], &scale, b, nb, m78, seed);
                for slot in 0..MAX_SAMPLE_SLOTS {
                    self.sample_bars[slot][b] =
                        vary_bar_mask(self.sample_bars[slot][0], 4 + slot, b, nb, m78, seed);
                }
            } else {
                self.kick_bars[b] = self.kick_bars[0];
                self.snare_bars[b] = self.snare_bars[0];
                self.hat_bars[b] = self.hat_bars[0];
                self.melody_bars[b] = self.melody_bars[0];
                for slot in 0..MAX_SAMPLE_SLOTS {
                    self.sample_bars[slot][b] = self.sample_bars[slot][0];
                }
            }
        }
        self.sync_kit_wav_masks_if_acoustic();
        self.sync_multibar_to_rt();
        self.sync_sequencer_and_engines();
    }

    fn draw_pattern_bars_strip(&mut self, ui: &mut egui::Ui, id_prefix: &str) {
        let step_unit = if self.meter_7_8 { 14usize } else { 16usize };
        let pat_bars = self.pattern_bars.clamp(1, 4) as usize;
        let playing_bar = (self.last_telem.bar_index as usize) % pat_bars;
        if self.follow_bar && self.kernel.playing {
            self.edit_bar = playing_bar;
        }
        self.edit_bar = self.edit_bar.min(pat_bars - 1);

        let mut req_len: Option<u8> = None;
        let mut req_dup = false;
        let mut req_var_bars = false;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new("BARS")
                    .monospace()
                    .strong()
                    .size(9.0)
                    .color(AMBER_GOLD),
            );
            for len in [1u8, 2u8, 4u8] {
                let active = self.pattern_bars == len;
                let total_steps = step_unit * len as usize;
                let txt = format!("{len}B ({total_steps})");
                if ui
                    .selectable_label(
                        active,
                        RichText::new(txt)
                            .monospace()
                            .strong()
                            .size(8.8)
                            .color(if active { NEON_CYAN } else { TEXT_MUTED }),
                    )
                    .clicked()
                {
                    req_len = Some(len);
                }
            }

            if pat_bars > 1 {
                ui.separator();
                ui.label(
                    RichText::new("PAGE")
                        .monospace()
                        .size(8.8)
                        .color(TEXT_MUTED),
                );
                for b in 0..pat_bars {
                    let is_edit = self.edit_bar == b;
                    let is_play = self.kernel.playing && playing_bar == b;
                    let lbl = if is_play {
                        format!("[{}*]", b + 1)
                    } else {
                        format!("{}", b + 1)
                    };
                    let col = if is_edit {
                        AMBER_GOLD
                    } else if is_play {
                        NEON_MINT
                    } else {
                        TEXT_MUTED
                    };
                    if ui
                        .selectable_label(
                            is_edit,
                            RichText::new(lbl).monospace().strong().size(9.0).color(col),
                        )
                        .clicked()
                    {
                        self.edit_bar = b;
                        self.follow_bar = false;
                    }
                }

                let mut slide_bar = (self.edit_bar + 1) as f32;
                let sl_resp = ui
                    .push_id(format!("{id_prefix}_bar_slider"), |ui| {
                        ui.add_sized(
                            Vec2::new(72.0, 14.0),
                            egui::Slider::new(&mut slide_bar, 1.0..=(pat_bars as f32))
                                .show_value(false)
                                .step_by(1.0),
                        )
                    })
                    .inner;
                if sl_resp.changed() {
                    self.edit_bar = (slide_bar.round() as usize)
                        .saturating_sub(1)
                        .min(pat_bars - 1);
                    self.follow_bar = false;
                }

                if ui
                    .selectable_label(
                        self.follow_bar,
                        RichText::new("FOLLOW")
                            .monospace()
                            .size(8.5)
                            .color(if self.follow_bar {
                                NEON_MINT
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text("Suivre automatiquement la mesure en cours de lecture")
                    .clicked()
                {
                    self.follow_bar = !self.follow_bar;
                    if self.follow_bar {
                        self.edit_bar = playing_bar;
                    }
                }

                if ui
                    .selectable_label(
                        self.bar_var_enabled,
                        RichText::new("BAR VAR")
                            .monospace()
                            .size(8.3)
                            .color(if self.bar_var_enabled {
                                NEON_MINT
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text(
                        "Auto-varier subtilement les mesures (A - A' - A - B) en generation et sur Euclid",
                    )
                    .clicked()
                {
                    self.bar_var_enabled = !self.bar_var_enabled;
                }

                if ui
                    .small_button(
                        RichText::new("VAR BARS")
                            .monospace()
                            .size(8.2)
                            .color(AMBER_GOLD),
                    )
                    .on_hover_text(
                        "Generer de nouvelles variations musicales subtiles sur les mesures 2..N",
                    )
                    .clicked()
                {
                    req_var_bars = true;
                }

                if ui
                    .small_button(
                        RichText::new("DUP>ALL")
                            .monospace()
                            .size(8.2)
                            .color(NEON_CYAN),
                    )
                    .on_hover_text("Copier la mesure affichée sur toutes les mesures")
                    .clicked()
                {
                    req_dup = true;
                }
            }
        });

        if let Some(len) = req_len {
            self.set_pattern_bars(len);
        }
        if req_var_bars {
            self.push_undo();
            self.propagate_bar_variations_from_bar0(true);
            self.push_log(format!(
                "[PATTERN] Generated subtle A-A'-A-B variations across {} bars",
                self.pattern_bars
            ));
        }
        if req_dup {
            self.duplicate_edit_bar_to_all();
        }
    }

    fn sync_rt_sampler_sequencer(&mut self, muted_override: bool) {
        let swing_q = (self.bank.pages[0].slots[1].value * 100.0).round() as u8;
        let metal_mode = self.style_mode == 6;
        let state_key = (
            self.sample_bars,
            self.pattern_bars.clamp(1, 4),
            swing_q,
            self.meter_7_8,
            muted_override,
            metal_mode,
        );
        if state_key != self.last_rt_sampler_state {
            self.last_rt_sampler_state = state_key;
            let _ = self.cmd_tx.push(AudioCommand::SetSamplerSequencer {
                masks: self.sample_bars,
                pattern_bars: self.pattern_bars.clamp(1, 4),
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
                (matches!(p.category, PresetCategory::CinemaOst)
                    && (p.name.contains("Dunes") || p.name.contains("Battle")))
                    || (matches!(p.category, PresetCategory::WorldMedieval)
                        && !p.name.contains("Tibetan"))
                    || (matches!(p.category, PresetCategory::GamingRetro)
                        && p.name.contains("Dungeon"))
            });
        if is_acoustic_kit {
            self.sample_bars[0] = self.kick_bars;
            self.sample_bars[1] = self.snare_bars;
            self.sample_bars[2] = self.hat_bars;
            self.sync_single_bar_aliases();
        }
    }

    fn apply_lab_xy(&mut self, x: f32, y: f32) {
        let x = x.clamp(0.0, 1.0);
        let y = y.clamp(0.0, 1.0);
        match self.lab_xy_mode {
            0 => {
                // TIMBRE / SPACE
                for (node, param, value) in [
                    (1u32, 0u32, (0.14 + x * 0.80).clamp(0.0, 1.0)),
                    (1, 1, (0.18 + x * 0.76).clamp(0.0, 1.0)),
                    (1, 2, (0.22 + y * 0.68).clamp(0.0, 1.0)),
                    (2, 1, (0.24 + y * 0.68).clamp(0.0, 1.0)),
                    (4, 3, (0.16 + y * 0.68).clamp(0.0, 1.0)),
                ] {
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(node),
                        param,
                        value,
                    });
                }
            }
            1 => {
                // FILTER / RESO
                for (node, param, value) in [
                    (1u32, 1u32, (0.10 + x * 0.86).clamp(0.0, 1.0)),
                    (4, 0, (0.20 + x * 0.76).clamp(0.0, 1.0)),
                    (4, 1, (0.08 + y * 0.82).clamp(0.0, 1.0)),
                    (1, 0, (0.15 + y * 0.78).clamp(0.0, 1.0)),
                ] {
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(node),
                        param,
                        value,
                    });
                }
            }
            2 => {
                // CHORD / ATMOS
                for (node, param, value) in [
                    (2u32, 2u32, (0.15 + x * 0.80).clamp(0.0, 1.0)),
                    (2, 1, (0.18 + x * 0.76).clamp(0.0, 1.0)),
                    (4, 2, (0.06 + y * 0.74).clamp(0.0, 1.0)),
                    (4, 3, (0.12 + y * 0.80).clamp(0.0, 1.0)),
                ] {
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(node),
                        param,
                        value,
                    });
                }
            }
            _ => {
                // DRUM / GRIT
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(3),
                    param: 3,
                    value: (0.20 + x * 0.78).clamp(0.0, 1.0),
                });
                self.fx_rack[0] = (x * 0.65).clamp(0.0, 0.75);
                self.fx_rack[2] = (y * 0.58).clamp(0.0, 0.70);
                self.fx_rack[3] = (y * 0.72).clamp(0.0, 0.85);
                self.sync_fx_rack();
            }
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
            value: self.style_mode as f32 / 7.0,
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
            node: NodeId(0),
            param: 16,
            value: self.melody_div as f32 / 3.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(1),
            param: 8,
            value: self.lead_engine as f32 / 11.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 8,
            value: self.style_mode as f32 / 7.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 9,
            value: semi / 11.0,
        });
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 10,
            value: if self.meter_7_8 { 1.0 } else { 0.0 },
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
            5 => (38, [0, 2, 3, 5, 7, 8, 10]), // D Natural Minor (House / Funk / Lo-Fi : Dm9-Gm7-Bbmaj7-Am7)
            7 => (50, [0, 2, 3, 5, 7, 9, 10]), // D Dorian (Medieval lute / harp / pipe)
            1 | 6 => (36, [0, 1, 3, 5, 7, 8, 10]), // C Phrygian (Dark Techno / Metal)
            _ => (36, [0, 2, 3, 5, 7, 8, 10]), // C minor (DnB / Dub)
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
            let pat_bars = self.pattern_bars.clamp(1, 4) as usize;
            let playing_bar = (self.last_telem.bar_index as usize) % pat_bars;
            self.user_melody_ui[step] = m;
            self.melody_bars[playing_bar][step] = m;
            if self.pattern_bars <= 1 {
                self.melody_bars = [self.melody_bars[0]; 4];
            }
            self.sync_multibar_to_rt();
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
        self.melody_bars = [[0; 16]; 4];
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
                ("STYLE", self.style_mode as f32 / 7.0, 0.0),
                ("MUT %", self.mutate_amount.clamp(0.05, 1.0), 0.35),
                ("BPM", bpm_norm, (124.0 - 68.0) / 128.0),
            ],
            // N1 LEAD / BASS
            1 => [
                ("ENGINE", self.lead_engine as f32 / 11.0, 0.0),
                ("KEY", key_norm, 5.0 / 11.0),
                ("ARP", self.arp_mode as f32 / 8.0, 0.0),
                ("ENERGY", self.kernel.macros.energy, 0.55),
            ],
            // N2 CHORDS
            2 => [
                ("KEY", key_norm, 5.0 / 11.0),
                ("PROG", self.style_mode as f32 / 7.0, 0.0),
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
                let s = ((v * 7.0).round() as usize).min(7);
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
                let eng = ((v * 11.0).round() as usize).min(11);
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
                self.drone.level = v;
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

    fn drone_auto_root_semi(&self) -> usize {
        let base_semi: i32 = match self.style_mode {
            2 => 4,     // E
            4 => 5,     // F
            5 | 7 => 2, // D (House Dm9 / Medieval D Dorian)
            _ => 0,     // C
        };
        (base_semi + self.key_transpose as i32).rem_euclid(12) as usize
    }

    fn sync_track_fx(&mut self, bus: usize) {
        if bus < 4 {
            let _ = self.cmd_tx.push(AudioCommand::SetTrackFx {
                bus: bus as u8,
                params: self.track_fx[bus],
            });
        }
    }

    fn sync_anchor_manual_edits(&mut self) {
        if let Some(anc) = self.anchor.as_mut() {
            anc.bpm = self.kernel.bpm;
            anc.lead_engine = self.lead_engine;
            anc.drum_kit = self.drum_kit;
            anc.style_mode = self.style_mode;
            anc.arp_mode = self.arp_mode;
            anc.track_levels = self.track_levels;
            anc.node_muted = core::array::from_fn(|i| self.node_muted[i]);
            anc.fx_rack = self.fx_rack;
            anc.key_transpose = self.key_transpose;
            anc.drone_enabled = self.drone_enabled;
            anc.drone_level = self.drone_level;
            anc.drone_mode = self.drone_mode;
            anc.macros = [
                self.kernel.macros.energy,
                self.kernel.macros.density,
                self.kernel.macros.tension,
                self.kernel.macros.morph,
            ];
            for n in 0..5 {
                for p in 0..4 {
                    anc.node_params[n][p] = self.bank.pages[n].slots[p].value;
                }
            }
        }
    }

    fn restore_patterns_from_snapshot(&mut self, snap: &SceneSnapshot) {
        self.kick_mask = snap.kick_mask;
        self.snare_mask = snap.snare_mask;
        self.hat_mask = snap.hat_mask;
        self.kick_bars = [snap.kick_mask; 4];
        self.snare_bars = [snap.snare_mask; 4];
        self.hat_bars = [snap.hat_mask; 4];
        for s in 0..MAX_SAMPLE_SLOTS {
            self.sample_bars[s] = [snap.sample_masks[s]; 4];
        }
        self.sample_masks = snap.sample_masks;
        if !self.melody_manual_lock {
            if snap.user_melody.iter().any(|&m| m >= 24) {
                self.commit_riff_notes(snap.user_melody, "Restored");
            } else {
                self.clear_user_melody();
            }
        }
        self.sync_sequencer_and_engines();
        self.sync_multibar_to_rt();
    }

    fn sync_drone(&mut self) {
        // Garde les champs legacy alignés (Mixer, Snapshots, Strudel, MIDI Learn)
        self.drone_level = self.drone.level.clamp(0.0, 1.0);
        self.drone_mode = self.drone.interval.min(3);

        let eff = self.drone_auto.effective_params(&self.drone);
        let root_semi = eff.effective_root(self.drone_auto_root_semi());
        let eff_lvl = if self.drone_enabled && self.solo_node.is_none() {
            eff.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let params: [(u32, f32); 19] = [
            (8, eff_lvl),
            (9, root_semi as f32 / 11.0),
            (10, eff.interval.min(7) as f32 / 7.0),
            (16, eff.wave),
            (17, eff.sub),
            (18, eff.detune),
            (19, eff.cutoff),
            (20, eff.reso),
            (21, eff.lfo_rate),
            (22, eff.lfo_depth),
            (23, eff.drift),
            (24, eff.xmod),
            (25, eff.noise),
            (26, eff.swell_depth),
            (27, eff.swell_rate),
            (28, eff.drive),
            (29, eff.delay_send),
            (30, eff.rev_send),
            (31, eff.morph_time),
        ];
        let mut next_vals = [0.0f32; 19];
        for (idx, (param, value)) in params.into_iter().enumerate() {
            let clamped = value.clamp(0.0, 1.0);
            next_vals[idx] = clamped;
            let changed = match self.last_drone_pushed {
                Some(prev) => (prev[idx] - clamped).abs() > 0.0005,
                None => true,
            };
            if changed {
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(4),
                    param,
                    value: clamped,
                });
            }
        }
        self.last_drone_pushed = Some(next_vals);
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
        if self.drone_enabled {
            self.drone_auto.gestures_held[1] = true; // WASH aérien pendant le BREAK
            self.sync_drone();
        }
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
                        if self.drone_auto.gestures_held[1] {
                            self.drone_auto.gestures_held[1] = false;
                            self.sync_drone();
                        }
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

        // 0. Synchronisation du séquenceur Sampler WAV RT-accurate
        // (ne coupe jamais les kits WAV intentionnels des presets Lo-Fi/Médiéval/Rock/Dungeon !)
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
            if self.view_tab == MainViewTab::Euclid {
                for t in 0..8 {
                    if self.euclid_prob[t] < 100 {
                        self.apply_euclid_track(t);
                    }
                }
            }

            // Automations musicales du Dual-Drone (Wander harmonique & Auto-Morph scènes/moods)
            if self.drone_enabled {
                let mut drone_changed = false;
                if self.drone_auto.wander_bars > 0
                    && cur_bar.is_multiple_of(self.drone_auto.wander_bars)
                {
                    let next_iv = self.drone_auto.next_wander_interval(self.drone.interval);
                    self.drone.interval = next_iv;
                    drone_changed = true;
                    self.push_log(format!(
                        "[DRONE WANDER] Gliding interval -> {}",
                        DRONE_INTERVALS[next_iv]
                    ));
                }
                if self.drone_auto.auto_morph_bars > 0
                    && cur_bar.is_multiple_of(self.drone_auto.auto_morph_bars)
                {
                    let keep_lvl = self.drone.level;
                    let keep_root = self.drone.manual_root;
                    let (slot_opt, next_mood, mut target_p) =
                        self.drone_auto.next_morph_target(self.drone_mood_idx);
                    target_p.level = (target_p.level * 0.55 + keep_lvl * 0.45).clamp(0.25, 0.85);
                    target_p.manual_root = keep_root;
                    self.drone = target_p;
                    self.drone_mood_idx = next_mood;
                    drone_changed = true;
                    let label = match slot_opt {
                        Some(s) => format!("Scene S{}", s + 1),
                        None => DRONE_MOODS[next_mood].name.to_string(),
                    };
                    self.set_toast(format!("DRONE -> {label}"));
                    self.push_log(format!(
                        "[DRONE MORPH] Transitioning to {label} ({:.2}s)",
                        self.drone.morph_seconds()
                    ));
                }
                if drone_changed {
                    self.sync_drone();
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
                self.auto_mutate_count = self.auto_mutate_count.wrapping_add(1);
                if self.mutate_gravity >= 0.45
                    && self.auto_mutate_count.is_multiple_of(4)
                    && let Some(anc) = self.anchor.clone()
                {
                    if self.knobs_manual_lock {
                        self.restore_patterns_from_snapshot(&anc);
                        self.push_log("[GRAVITY] Patterns returned to Anchor (knobs/mutes locked)");
                    } else {
                        self.restore_snapshot(&anc);
                        self.push_log("[GRAVITY] Auto-mutate returned home to Anchor");
                    }
                    if self.mutate_gravity < 0.85 {
                        self.mutate_single_track(3, 0.15);
                    }
                } else {
                    self.mutate_targeted_ex(true);
                }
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

        let mel_rate_lbl = ["1/4x", "1/2x", "1x", "2x"][self.melody_div.min(3)];
        let mut out = String::with_capacity(1400);
        out.push_str(&format!(
            "// LeVigilant -> Strudel.cc Live Mirror\n\
             // Track : {preset_name} | {bpm} BPM ({meter_str}) | Key {:+} st | {style_label}\n\
             // Voice : {engine_label} | Mel Rate: {mel_rate_lbl} | Kit: {kit_label}\n\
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
            ".gain(0) /* MUTED */"
        } else {
            ""
        };
        let mut out_drums = String::new();
        let pb = self.pattern_bars.clamp(1, 4) as usize;
        let fmt_bar_struct = |bars: &[u16; 4]| -> String {
            if pb <= 1 {
                Self::mask_to_strudel_struct(bars[0], steps)
            } else {
                let inner = (0..pb)
                    .map(|b| format!("[{}]", Self::mask_to_strudel_struct(bars[b], steps)))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("<{inner}>")
            }
        };
        out_drums.push_str(&format!(
            "  // === DRUMS ({kit_label}, {pb} bar(s)) ===\n\
             \x20 stack(\n\
             \x20   s(\"bd\").struct(\"{}\").gain({:.2}),\n\
             \x20   s(\"sd\").struct(\"{}\").gain({:.2}),\n\
             \x20   s(\"hh\").struct(\"{}\").gain({:.2})\n\
             \x20 ).bank(\"{bank}\"){swing_str}{drum_mute},\n\n",
            fmt_bar_struct(&self.kick_bars),
            k_gain,
            fmt_bar_struct(&self.snare_bars),
            s_gain,
            fmt_bar_struct(&self.hat_bars),
            h_gain,
        ));
        out.push_str(&out_drums);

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
            let s_tok = if lower.contains("bass")
                || lower.contains("kick")
                || lower.contains("bd")
                || lower.contains("bodhran")
                || lower.contains("cajon")
                || lower.contains("grancassa")
                || lower.contains("frame")
                || lower.contains("sub")
            {
                "bd"
            } else if lower.contains("snare")
                || lower.contains("sd")
                || lower.contains("tapan")
                || lower.contains("davul")
            {
                "sd"
            } else if lower.contains("clap") || lower.contains("cp") {
                "cp"
            } else if lower.contains("tamb") || lower.contains("shaker") || lower.contains("chat") {
                "hh"
            } else if lower.contains("hat") || lower.contains("hh") || lower.contains("cym") {
                "oh"
            } else if lower.contains("darbuka")
                || lower.contains("timpani")
                || lower.contains("conga")
                || lower.contains("tom")
            {
                "lt"
            } else {
                "rim"
            };
            let smpl_gain = (self.sampler_gain * 0.78).clamp(0.05, 1.0);
            let smpl_mute = if self.sampler_muted {
                ".gain(0) /* MUTED */"
            } else {
                ""
            };
            out.push_str(&format!(
                "  s(\"{s_tok}\").bank(\"{bank}\").struct(\"{}\").gain({smpl_gain:.2}){smpl_mute}, // S{}: {}\n",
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
                    None,
                    None,
                    None,
                    None,
                    Some(48),
                    None,
                    None,
                    None,
                    None,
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
                    None,
                    Some(45),
                    None,
                    Some(38),
                    None,
                    Some(48),
                    None,
                    None,
                    Some(41),
                    None,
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
                7 => [
                    Some(50),
                    None,
                    None,
                    None,
                    Some(53),
                    None,
                    None,
                    None,
                    Some(57),
                    None,
                    None,
                    None,
                    Some(60),
                    None,
                    Some(55),
                    None,
                ],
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
            1 => format!(".s(\"supersaw\").lpf({lead_flt}).decay({lead_dec:.2})"),
            2 => format!(
                ".s(\"sawtooth\").lpf({lead_flt}).distort(0.75).decay({:.2})",
                lead_dec.min(0.24)
            ),
            3 => format!(".s(\"supersaw\").attack(0.08).release(0.45).lpf({lead_flt})"),
            4 => format!(".s(\"triangle\").fm(3.5).fmh(2).lpf({lead_flt}).decay({lead_dec:.2})"),
            5 => format!(".s(\"sawtooth\").lpf(sine.range(180,{lead_flt}).fast(2)).lpq(5)"),
            6 => format!(".s(\"sawtooth\").lpf({lead_flt}).lpq(6).lpenv(2.5).decay({lead_dec:.2})"),
            7 => format!(".s(\"sine\").fm(4.2).fmh(3).lpf({lead_flt}).decay({lead_dec:.2})"),
            8 => format!(
                ".s(\"triangle\").lpf({lead_flt}).decay({:.2}).sustain(0) /* LUTE/HARP KS */",
                lead_dec.max(0.28)
            ),
            9 => format!(
                ".s(\"sawtooth\").bpf(1100).bpq(3.2).vib(5.2).decay({lead_dec:.2}) /* HURDY/PIPE */"
            ),
            10 => format!(
                ".s(\"sine\").fm(1.8).fmh(7).lpf({lead_flt}).decay({lead_dec:.2}).sustain(0.15) /* RHODES/WURLI */"
            ),
            _ => format!(
                ".s(\"supersaw\").attack(0.18).release(0.65).lpf({lead_flt}) /* ANALOG STRINGS */"
            ),
        };
        let mel_rate_str = match self.melody_div {
            0 => ".slow(4)",
            1 => ".slow(2)",
            3 => ".fast(2)",
            _ => "",
        };
        let arp_chain = if self.arp_mode > 0 {
            let arp_lbl = ARP_MODES.get(self.arp_mode).copied().unwrap_or("ARP");
            format!(".off(1/16, x => x.add(7)) /* ARP: {arp_lbl} */")
        } else {
            String::new()
        };
        let lead_mute = if self.node_muted[1] {
            ".gain(0) /* MUTED */"
        } else {
            ""
        };
        out.push_str(&format!(
            "  // === LEAD / BASS ({engine_label}) ===\n\
             \x20 note(\"{}\"){mel_rate_str}\n\
             \x20   {voice_chain}{arp_chain}.gain({lead_gain:.2}){lead_mute},\n\n",
            lead_tokens.join(" ")
        ));

        // 4. CHORDS PAD (exact 4-bar voicings matching chord-pad + key_transpose)
        let chord_midis: [[i32; 4]; 4] = match self.style_mode {
            1 => [
                [48, 55, 60, 63],
                [48, 51, 55, 58],
                [49, 53, 56, 60],
                [48, 55, 58, 63],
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
                [53, 57, 60, 64],
                [55, 59, 62, 67],
                [57, 60, 64, 67],
                [53, 57, 60, 67],
            ],
            5 => [
                [50, 53, 57, 64],
                [55, 58, 62, 65],
                [58, 62, 65, 69],
                [57, 60, 64, 67],
            ],
            6 => [
                [48, 55, 60, 67],
                [49, 56, 61, 68],
                [46, 53, 58, 65],
                [44, 51, 56, 63],
            ],
            7 => [
                [50, 57, 62, 65],
                [48, 55, 60, 64],
                [55, 59, 62, 67],
                [50, 57, 62, 69],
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
            ".gain(0) /* MUTED */"
        } else {
            ""
        };
        let ch_comma = if self.drone_enabled { "," } else { "" };
        out.push_str(&format!(
            "  // === CHORDS PAD ({style_label}) ===\n\
             \x20 note(\"<{chord_seq}>\")\n\
             \x20   .s(\"supersaw\").lpf({ch_flt}).attack(0.18).release(0.65).gain({ch_gain:.2}){ch_mute}{ch_comma}\n"
        ));

        // 5. BACKGROUND DRONE (synced to live root, interval & level)
        if self.drone_enabled {
            let eff_root = self.drone.effective_root(self.drone_auto_root_semi()) as i32;
            let root = (36 + eff_root).clamp(24, 60) as u8;
            let iv_semi: i32 = match self.drone.interval {
                0 => 0,
                1 => 7,
                2 => 12,
                3 => 5,
                4 => 3,
                5 => 4,
                6 => 10,
                _ => 19,
            };
            let second = (root as i32 + iv_semi).clamp(24, 79) as u8;
            let dr_gain = (self.drone.level * 0.45).clamp(0.05, 0.55);
            out.push_str(&format!(
                "\n  // === BACKGROUND DRONE ===\n\
                 \x20 note(\"[{},{}]\").s(\"sine\").lpf(420).attack(0.6).release(1.2).gain({dr_gain:.2}).room(0.65)\n",
                Self::strudel_note_name(root),
                Self::strudel_note_name(second),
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
        self.melody_div = preset_default_melody_div(p);
        self.arp_mode = 0;
        self.key_transpose = 0;
        self.clear_user_melody();
        self.dispatch_command(ControlCommand::SetNodeParam {
            node: NodeId(2),
            param: 9,
            value: 0.0,
        });
        // Chaque preset reçoit un seed et un swing fidèles à son genre (Ambient / Cinema / Metal / Dungeon restent sur leur grille curatée !)
        let preset_seed = if matches!(
            p.category,
            PresetCategory::AmbientDrone
                | PresetCategory::CinemaOst
                | PresetCategory::WorldMedieval
        ) || (matches!(p.category, PresetCategory::IndustrialEbm)
            && p.style_mode == 6)
            || (matches!(p.category, PresetCategory::GamingRetro) && p.name.contains("Dungeon"))
        {
            0.50
        } else {
            ((idx * 37 + 13) % 97) as f32 / 97.0
        };
        let preset_swing = match p.category {
            PresetCategory::LoFiChill => {
                if p.name.contains("Trip-Hop") {
                    0.38
                } else {
                    0.46
                }
            }
            PresetCategory::HouseAndBass => {
                if p.name.contains("Garage") {
                    0.46
                } else {
                    0.24
                }
            }
            PresetCategory::SynthwaveAnalog => {
                if p.name.contains("P-Funk") || p.name.contains("G-Funk") {
                    0.32
                } else {
                    0.10
                }
            }
            PresetCategory::DubAndBass => {
                if p.name.contains("One-Drop") {
                    0.24
                } else if p.name.contains("Dubstep") || p.name.contains("Trap") {
                    0.06
                } else {
                    0.14
                }
            }
            PresetCategory::DnbIdm => 0.16,
            PresetCategory::GamingRetro if p.name.contains("Ghibli") => 0.14,
            _ => 0.04,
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
        self.macros_manual_lock = !p.auto_arrange;
        self.melody_manual_lock = false;
        self.track_fx = [TrackFxParams::default(); 4];
        for b in 0..4 {
            self.sync_track_fx(b);
        }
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
        self.drone_enabled = false;
        let local_auto: Option<(&str, [u16; 4])> = match p.category {
            PresetCategory::AmbientDrone => {
                if p.name.contains("Zen") {
                    Some(("VCSL-Orchestra", [0, 0, 0, 1 << 0]))
                } else {
                    None
                }
            }
            PresetCategory::IndustrialEbm => {
                if p.name.contains("Darksynth") {
                    Some((
                        "LinnDrum",
                        [0, p.snare_mask, p.snare_mask, p.hat_mask & 0x4444],
                    ))
                } else if p.name.contains("EBM") {
                    Some(("TR-909", [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                } else {
                    None
                }
            }
            PresetCategory::SynthwaveAnalog => {
                if p.name.contains("Outrun") {
                    Some((
                        "LinnDrum",
                        [0, p.snare_mask, p.snare_mask, p.hat_mask & 0x4444],
                    ))
                } else if p.name.contains("Italo") {
                    Some(("TR-909", [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                } else if p.name.contains("G-Funk") {
                    Some(("TR-808", [0, 0, p.snare_mask, 0]))
                } else if p.name.contains("808") || p.name.contains("P-Funk") {
                    Some(("TR-808", [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                } else {
                    None
                }
            }
            PresetCategory::DubAndBass => {
                if p.name.contains("Trap") {
                    Some(("TR-808", [0, 0, p.snare_mask, 0]))
                } else {
                    None
                }
            }
            PresetCategory::GamingRetro => {
                if p.name.contains("Dungeon") {
                    Some((
                        "VCSL-Medieval",
                        [p.kick_mask, p.snare_mask, p.hat_mask & 0x5555, 0],
                    ))
                } else {
                    None
                }
            }
            PresetCategory::WorldMedieval => {
                if p.name.contains("Tibetan") {
                    Some(("VCSL-AcousticBells", [0, 1 << 0, 0, 0]))
                } else {
                    Some(("VCSL-Medieval", [p.kick_mask, p.snare_mask, p.hat_mask, 0]))
                }
            }
            PresetCategory::CinemaOst => {
                if p.name.contains("Castle") {
                    Some(("VCSL-AcousticBells", [1 << 0, 0, 0, 0]))
                } else if p.name.contains("Dunes") {
                    Some(("VCSL-Orchestra", [p.kick_mask, p.snare_mask, 0, 1 << 0]))
                } else if p.name.contains("Battle") {
                    Some(("VCSL-Orchestra", [p.kick_mask, p.snare_mask, 1 << 0, 0]))
                } else if p.name.contains("Thriller") {
                    Some(("TR-909", [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                } else if !p.mute_drums && !p.name.contains("Noir") {
                    Some(("VCSL-Orchestra", [p.kick_mask, p.snare_mask, 0, 0]))
                } else {
                    None
                }
            }
            PresetCategory::LoFiChill => Some((
                "AkaiMPC60",
                [p.kick_mask, p.snare_mask, p.hat_mask, 1 << 15],
            )),
            PresetCategory::TechnoAcid => {
                if p.drum_kit == 5 {
                    None
                } else {
                    let folder = if p.drum_kit == 4 { "TR-808" } else { "TR-909" };
                    Some((folder, [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                }
            }
            PresetCategory::HouseAndBass => {
                if p.name.contains("Garage") {
                    Some(("TR-909", [0, 0, p.snare_mask, 0]))
                } else if p.name.contains("Afro") {
                    Some((
                        "VCSL-WorldPerc",
                        [0, p.snare_mask, p.hat_mask & 0x5555, p.hat_mask & 0xAAAA],
                    ))
                } else {
                    Some(("TR-909", [0, 0, p.snare_mask, p.hat_mask & 0x4444]))
                }
            }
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
        let is_medieval_perc_kit = (matches!(p.category, PresetCategory::WorldMedieval)
            && !p.name.contains("Tibetan"))
            || (matches!(p.category, PresetCategory::GamingRetro) && p.name.contains("Dungeon"));
        if is_medieval_perc_kit && !loaded_local {
            // Fallback to built-in organic Bodhran / Tapan / Tambourine kit when samples/ is absent
            self.load_sample_pack(2);
            let h_mask = if matches!(p.category, PresetCategory::GamingRetro) {
                p.hat_mask & 0x5555
            } else {
                p.hat_mask
            };
            self.sample_masks = [p.kick_mask, p.snare_mask, h_mask, 0];
            loaded_local = true;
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
        self.pattern_bars = 1;
        self.edit_bar = 0;
        self.kick_bars = [self.kick_mask; 4];
        self.snare_bars = [self.snare_mask; 4];
        self.hat_bars = [self.hat_mask; 4];
        for s in 0..MAX_SAMPLE_SLOTS {
            self.sample_bars[s] = [self.sample_masks[s]; 4];
        }
        self.melody_bars = [[0; 16]; 4];

        let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.0));
        match p.category {
            PresetCategory::IndustrialEbm => {
                let is_darksynth = p.name.contains("Darksynth");
                let is_ebm = p.name.contains("EBM");
                let is_argent = p.name.contains("Argent");
                let is_nin = p.name.contains("NIN");
                let is_techno = p.name.contains("Berlin Industrial");
                self.fx_rack[0] = if is_argent {
                    0.34
                } else if is_nin {
                    0.28
                } else if is_techno {
                    0.24
                } else {
                    0.20
                };
                self.fx_rack[1] = if is_darksynth { 0.24 } else { 0.08 };
                self.fx_rack[3] = if is_nin {
                    0.18
                } else if is_techno {
                    0.50
                } else {
                    0.38
                };
                self.sampler_gain = if loaded_local { 0.88 } else { 0.78 };
                let _ = self
                    .cmd_tx
                    .push(AudioCommand::SetSamplerGain(self.sampler_gain));
                let _ =
                    self.cmd_tx
                        .push(AudioCommand::SetSamplerPunch(if is_argent || is_techno {
                            0.52
                        } else {
                            0.36
                        }));
                if !loaded_local {
                    self.sample_masks = [0, 0, p.snare_mask, 1 << 0];
                    for s in 0..MAX_SAMPLE_SLOTS {
                        self.sample_bars[s] = [self.sample_masks[s]; 4];
                    }
                }
                if is_darksynth {
                    self.arp_mode = 1;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                } else if is_ebm {
                    self.arp_mode = 6;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                }
            }
            PresetCategory::SynthwaveAnalog => {
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.42));
                self.sampler_gain = 0.90;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.90));
                if p.name.contains("Outrun") {
                    self.fx_rack[1] = 0.34;
                } else if p.name.contains("Italo") {
                    self.fx_rack[1] = 0.14;
                    self.arp_mode = 6;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                } else if p.name.contains("Berlin") {
                    self.arp_mode = 3;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                }
                if p.name.contains("P-Funk") || p.name.contains("G-Funk") {
                    self.bank.pages[0].slots[1].value = 0.32;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 1,
                        value: 0.32,
                    });
                }
            }
            PresetCategory::LoFiChill => {
                self.fx_rack[2] = 0.22; // Grain 12-bit subtil
                self.sampler_gain = 0.62;
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.62));
                let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.18));
                if loaded_local {
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: true,
                    });
                }
                let sw = if p.name.contains("Trip-Hop") {
                    0.38
                } else {
                    0.46
                };
                self.bank.pages[0].slots[1].value = sw;
                self.dispatch_command(ControlCommand::SetNodeParam {
                    node: NodeId(0),
                    param: 1,
                    value: sw,
                });
            }
            PresetCategory::HouseAndBass => {
                if p.name.contains("Garage") {
                    self.fx_rack[1] = 0.16;
                    self.fx_rack[3] = 0.0;
                    self.bank.pages[0].slots[1].value = 0.46;
                } else if p.name.contains("Night Bass") || p.name.contains("G-House") {
                    self.fx_rack[0] = 0.16;
                    self.fx_rack[3] = 0.42;
                }
            }
            PresetCategory::WorldMedieval => {
                if !p.name.contains("Tibetan") {
                    self.sampler_gain = 1.06;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.06));
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.42));
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: true,
                    });
                } else {
                    self.fx_rack[1] = 0.24; // Singing bowl stereo shimmer
                }
            }
            PresetCategory::AmbientDrone => {
                self.fx_rack[1] = if p.name.contains("Submerge") {
                    0.18
                } else {
                    0.28 // Lush Sillon stereo chorus
                };
                if p.name.contains("Zen") {
                    self.sampler_gain = 0.52;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.52));
                }
            }
            PresetCategory::CinemaOst => {
                if p.name.contains("Interstellar") {
                    self.arp_mode = 1;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                    self.fx_rack[1] = 0.24;
                } else if p.name.contains("Noir") {
                    self.fx_rack[2] = 0.14; // Subtle vinyl grain
                } else if p.name.contains("Castle") {
                    self.sampler_gain = 0.58;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.58));
                    self.fx_rack[1] = 0.22;
                } else if p.name.contains("Dunes") {
                    self.sampler_gain = 0.92;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.92));
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.32));
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: loaded_local,
                    });
                } else if p.name.contains("Battle") {
                    self.sampler_gain = 1.02;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.02));
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.45));
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: loaded_local,
                    });
                } else if p.name.contains("Thriller") {
                    self.sampler_gain = 0.72;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.72));
                    self.fx_rack[0] = 0.18;
                    self.fx_rack[3] = 0.36;
                } else if !p.mute_drums {
                    self.sampler_gain = 0.88;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(0.88));
                }
            }
            PresetCategory::GamingRetro => {
                if p.name.contains("Retro 8-Bit") {
                    self.fx_rack[2] = 0.22;
                    self.arp_mode = 1;
                    self.dispatch_command(ControlCommand::SetNodeParam {
                        node: NodeId(0),
                        param: 15,
                        value: self.arp_mode as f32 / 8.0,
                    });
                } else if p.name.contains("Arcade Boss") {
                    self.fx_rack[2] = 0.14;
                } else if p.name.contains("Ghibli") {
                    self.fx_rack[1] = 0.24; // Music-box warmth
                } else if p.name.contains("Dungeon") {
                    self.sampler_gain = 1.06;
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerGain(1.06));
                    let _ = self.cmd_tx.push(AudioCommand::SetSamplerPunch(0.42));
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: true,
                    });
                }
            }
            PresetCategory::TechnoAcid => {
                if p.name.contains("Schranz") {
                    self.fx_rack[0] = 0.42;
                    self.fx_rack[3] = 0.44;
                } else if p.name.contains("Psytrance") {
                    self.fx_rack[3] = 0.48;
                }
            }
            PresetCategory::HardtekRave => {
                if !p.name.contains("Breakbeat") {
                    self.fx_rack[0] = 0.45;
                    self.fx_rack[3] = 0.50;
                }
            }
            PresetCategory::DnbIdm if p.name.contains("Glitch") => {
                self.fx_rack[2] = 0.16;
                self.fx_rack[1] = 0.24;
            }
            _ => {}
        }
        if let Some((d_mode, d_lvl)) = preset_default_drone(p) {
            self.drone_enabled = true;
            self.drone = DroneParams::from_preset_default(d_mode, d_lvl);
            self.drone_mood_idx = match d_mode {
                0 => 7,
                1 => 0,
                2 => 1,
                _ => 3,
            };
            self.drone_auto.evolve_enabled = matches!(
                p.category,
                PresetCategory::AmbientDrone | PresetCategory::CinemaOst
            );
            self.drone_level = self.drone.level;
            self.drone_mode = self.drone.interval.min(3);
        }
        self.sync_drone();
        self.sync_fx_rack();
        self.sync_multibar_to_rt();

        self.kernel.director_style = match p.category {
            PresetCategory::AmbientDrone => DirectorStyle::Ambient,
            PresetCategory::CinemaOst => {
                if p.name.contains("Noir") {
                    DirectorStyle::LoFi
                } else {
                    DirectorStyle::Cinema
                }
            }
            PresetCategory::WorldMedieval => DirectorStyle::Cinema,
            PresetCategory::GamingRetro => {
                if p.name.contains("Dungeon") {
                    DirectorStyle::Ambient
                } else if p.name.contains("Ghibli") {
                    DirectorStyle::LoFi
                } else {
                    DirectorStyle::Club
                }
            }
            PresetCategory::LoFiChill => DirectorStyle::LoFi,
            PresetCategory::DubAndBass if p.name.contains("One-Drop") => DirectorStyle::LoFi,
            PresetCategory::SynthwaveAnalog
                if p.name.contains("G-Funk") || p.name.contains("P-Funk") =>
            {
                DirectorStyle::LoFi
            }
            PresetCategory::IndustrialEbm => DirectorStyle::IndustrialEbm,
            _ => DirectorStyle::Club,
        };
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
            drone_level: self.drone.level,
            drone_mode: self.drone.interval,
            arp_mode: self.arp_mode,
            melody_div: self.melody_div,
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
        self.drone_mode = snap.drone_mode.min(7);
        self.drone.level = self.drone_level;
        self.drone.interval = self.drone_mode;
        self.sync_drone();
        self.arp_mode = snap.arp_mode.min(ARP_MODES.len() - 1);
        self.melody_div = snap.melody_div.min(3);
        self.fx_rack = snap.fx_rack;
        self.key_transpose = snap.key_transpose.clamp(-5, 6);
        self.kick_bars = [snap.kick_mask; 4];
        self.snare_bars = [snap.snare_mask; 4];
        self.hat_bars = [snap.hat_mask; 4];
        for s in 0..MAX_SAMPLE_SLOTS {
            self.sample_bars[s] = [snap.sample_masks[s]; 4];
        }
        self.sample_masks = snap.sample_masks;
        if snap.user_melody.iter().any(|&m| m >= 24) {
            self.commit_riff_notes(snap.user_melody, "Restored");
        } else {
            self.clear_user_melody();
        }
        self.sync_sequencer_and_engines();
        self.sync_multibar_to_rt();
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
                    let nb = self.pattern_bars.clamp(1, 4) as usize;
                    let s_edits = ((amt * 4.0).round() as usize).clamp(1, 3);
                    for slot in 0..MAX_SAMPLE_SLOTS {
                        if self.sample_masks[slot] != 0 {
                            let mut m = self.sample_masks[slot];
                            for _ in 0..s_edits {
                                let bit = 1u16 << ((rng.next_u64() as usize) % step_count);
                                m ^= bit;
                            }
                            self.sample_masks[slot] = m;
                            if nb == 1 {
                                self.sample_bars[slot] = [m; 4];
                            } else {
                                self.sample_bars[slot][0] = m;
                                for bi in 1..nb {
                                    self.sample_bars[slot][bi] = if self.bar_var_enabled {
                                        vary_bar_mask(
                                            m,
                                            4 + slot,
                                            bi,
                                            nb,
                                            self.meter_7_8,
                                            self.bar_var_seed,
                                        )
                                    } else {
                                        m
                                    };
                                }
                            }
                        }
                    }
                    self.sync_multibar_to_rt();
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
                self.bar_var_seed = self.bar_var_seed.wrapping_add(1);
                let nb = self.pattern_bars.clamp(1, 4) as usize;
                self.kick_mask = k;
                self.snare_mask = s;
                self.hat_mask = h;
                if nb == 1 {
                    self.kick_bars = [k; 4];
                    self.snare_bars = [s; 4];
                    self.hat_bars = [h; 4];
                } else {
                    self.kick_bars[0] = k;
                    self.snare_bars[0] = s;
                    self.hat_bars[0] = h;
                    for bi in 1..nb {
                        if self.bar_var_enabled {
                            self.kick_bars[bi] =
                                vary_bar_mask(k, 0, bi, nb, self.meter_7_8, self.bar_var_seed);
                            self.snare_bars[bi] =
                                vary_bar_mask(s, 1, bi, nb, self.meter_7_8, self.bar_var_seed);
                            self.hat_bars[bi] =
                                vary_bar_mask(h, 2, bi, nb, self.meter_7_8, self.bar_var_seed);
                        } else {
                            self.kick_bars[bi] = k;
                            self.snare_bars[bi] = s;
                            self.hat_bars[bi] = h;
                        }
                    }
                }
                self.sync_kit_wav_masks_if_acoustic();
                self.sync_multibar_to_rt();
                self.sync_sequencer_and_engines();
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
        self.mutate_targeted_ex(false);
    }

    fn mutate_targeted_ex(&mut self, from_auto: bool) {
        if self.anchor.is_none() {
            self.anchor = Some(self.capture_snapshot());
        }
        self.push_undo();
        // Gravité musicale façon Sillon : plus la gravité est élevée, plus la mutation reste proche de l'Anchor
        let amt = (self.mutate_amount * (1.0 - self.mutate_gravity * 0.60)).clamp(0.06, 1.0);
        let skip_melody = from_auto && self.melody_manual_lock;
        let skip_knobs = from_auto && self.knobs_manual_lock;
        // En mode TARGET = ALL : on mute uniquement NOTES (mélodie) + PERCUSSIONS (drums) sans toucher aux FX !
        // Les FX / Chords ne sont mutés que si l'utilisateur cible explicitement FX ou CHRD (et hors KNOB LOCK en auto).
        if self.target_tracks.iter().all(|&t| t) {
            if !skip_melody {
                self.mutate_single_track(0, amt);
            }
            self.mutate_single_track(3, amt);
        } else {
            let mut mutated_melody = false;
            for n in 0..5 {
                if self.target_tracks[n] {
                    if (n == 0 || n == 1) && (mutated_melody || skip_melody) {
                        continue;
                    }
                    if (n == 2 || n == 4) && skip_knobs {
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

        // Choisit un archétype mélodique cohérent avec la catégorie active (zéro acid 303 sur Ambient/Médiéval!)
        let is_noir_active = self
            .active_preset_idx
            .and_then(|i| PRESETS.get(i))
            .is_some_and(|p| p.name.contains("Noir"));
        if matches!(
            self.selected_category,
            PresetCategory::AmbientDrone | PresetCategory::CinemaOst
        ) && !is_noir_active
        {
            let mut notes = [0u8; 16];
            let deg_a = (rng.next_u64() as usize) % 4;
            let deg_b = (deg_a + 2 + (rng.next_u64() as usize % 2)) % 7;
            notes[0] = scale[deg_a].clamp(36, 72);
            if step_count > 8 {
                notes[8] = scale[deg_b].clamp(36, 76);
            }
            return (notes, "Ambient Breath");
        }
        if matches!(self.selected_category, PresetCategory::WorldMedieval) {
            // Calm lyrical D Dorian ballad phrasing (4-5 breathing notes in warm D3..A4 register)
            let mut notes = [0u8; 16];
            let deg_a = (rng.next_u64() as usize) % 3;
            let deg_b = (deg_a + 2 + (rng.next_u64() as usize % 2)).min(7);
            let deg_c = (deg_a + 4 + (rng.next_u64() as usize % 2)).min(7);
            let deg_d = (deg_a + 1 + (rng.next_u64() as usize % 3)).min(7);
            let step2 = if rng.next_f32() < 0.55 { 4 } else { 6 };
            notes[0] = scale[deg_a].clamp(50, 69);
            notes[step2] = scale[deg_b].clamp(50, 69);
            if step_count > 8 {
                notes[8] = scale[deg_c].clamp(50, 69);
            }
            if step_count > 12 {
                notes[12] = scale[deg_d].clamp(50, 69);
            }
            if step_count == 16 && rng.next_f32() < 0.40 {
                notes[14] = scale[(deg_a + 2).min(7)].clamp(50, 69);
            }
            return (notes, "Bardic Ballad");
        }
        let allowed: &[usize] = match self.selected_category {
            PresetCategory::DubAndBass | PresetCategory::IndustrialEbm => &[0, 1, 5],
            PresetCategory::LoFiChill | PresetCategory::WorldMedieval => &[0, 4, 6, 2],
            PresetCategory::GamingRetro => {
                if self
                    .active_preset_idx
                    .and_then(|i| PRESETS.get(i))
                    .is_some_and(|p| p.name.contains("Dungeon"))
                {
                    &[0, 4]
                } else if self
                    .active_preset_idx
                    .and_then(|i| PRESETS.get(i))
                    .is_some_and(|p| p.name.contains("Ghibli"))
                {
                    &[0, 2, 4]
                } else {
                    &[1, 2, 3, 6]
                }
            }
            PresetCategory::TechnoAcid | PresetCategory::HardtekRave => &[3, 7, 1, 5],
            _ => &[0, 1, 2, 5, 6, 3],
        };
        let mut pick_i = (rng.next_u64() as usize) % allowed.len();
        if allowed.len() > 1 && allowed[pick_i] == self.last_riff_archetype {
            pick_i = (pick_i + 1) % allowed.len();
        }
        let archetype = allowed[pick_i];
        self.last_riff_archetype = archetype;

        // Transposition octaviale aléatoire subtile (+0 ou +12 sur les styles mélodiques uniquement)
        let allow_oct = !matches!(
            self.selected_category,
            PresetCategory::DubAndBass | PresetCategory::IndustrialEbm
        ) && self.style_mode != 7;
        let oct_shift: u8 = if allow_oct && self.style_mode != 0 && rng.next_f32() < 0.25 {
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
        let mut bar_mel = [0u8; 16];
        for (s, &midi) in notes.iter().enumerate().take(step_count) {
            if midi > 0 {
                bar_mel[s] = midi;
            }
        }
        let nb = self.pattern_bars.clamp(1, 4) as usize;
        let b = self.edit_bar.min(nb - 1);
        if nb <= 1 {
            self.melody_bars = [bar_mel; 4];
        } else if self.bar_var_enabled && (self.follow_bar || self.edit_bar == 0) {
            self.bar_var_seed = self.bar_var_seed.wrapping_add(1);
            let scale = self.scale_notes_12();
            self.melody_bars[0] = bar_mel;
            for bi in 1..nb {
                self.melody_bars[bi] =
                    vary_bar_melody(bar_mel, &scale, bi, nb, self.meter_7_8, self.bar_var_seed);
            }
        } else {
            self.melody_bars[b] = bar_mel;
        }
        self.user_melody_ui = self.melody_bars[0];
        self.sync_multibar_to_rt();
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
                    if let Some(target) = self.midi_learn_armed.take() {
                        self.midi_learn_map.bind(cc, target);
                        let _ = self.midi_learn_map.save_midi_learn();
                        let lbl = target.label();
                        self.set_toast(format!("CC{cc} -> {lbl}"));
                        self.push_log(format!("[MIDI LEARN] CC {cc} -> {lbl}"));
                    }
                    if let Some(target) = self.midi_learn_map.get(cc) {
                        let v = value.clamp(0.0, 1.0);
                        match target {
                            MidiLearnTarget::DirectKnob(i) if i < 4 => {
                                let cmd_opt = {
                                    let page = self.bank.current_mut();
                                    page.slots[i].value = v;
                                    page.slots[i].command_for_value(v)
                                };
                                if let Some(cmd) = cmd_opt {
                                    self.dispatch_command(cmd);
                                }
                            }
                            MidiLearnTarget::ShiftKnob(j) if j < 4 => {
                                let active_idx = self.bank.active_page;
                                self.apply_shift_knob(active_idx, j, v);
                            }
                            MidiLearnTarget::Macro(m) if m < 4 => {
                                let slot_idx = 4 + m;
                                let cmd_opt = {
                                    let page = self.bank.current_mut();
                                    page.slots[slot_idx].value = v;
                                    page.slots[slot_idx].command_for_value(v)
                                };
                                if let Some(cmd) = cmd_opt {
                                    self.dispatch_command(cmd);
                                }
                            }
                            MidiLearnTarget::DjFilter => {
                                self.dj_filter = v * 2.0 - 1.0;
                                let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
                            }
                            MidiLearnTarget::DroneLevel => {
                                self.drone.level = v;
                                self.drone_level = v;
                                self.drone_enabled = v > 0.02;
                                self.sync_drone();
                            }
                            MidiLearnTarget::MutateAmount => {
                                self.mutate_amount = v.clamp(0.05, 1.0);
                            }
                            MidiLearnTarget::FxRack(i) if i < 4 => {
                                self.fx_rack[i] = v;
                                self.sync_fx_rack();
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        while let Ok(block) = self.telem_rx.pop() {
            for i in 0..block.valid_len {
                if self.scope_buf.len() >= SCOPE_HISTORY {
                    self.scope_buf.pop_front();
                }
                self.scope_buf.push_back(block.samples[i]);
                if self.scope_l.len() >= SCOPE_HISTORY {
                    self.scope_l.pop_front();
                }
                self.scope_l.push_back(block.samples_l[i]);
                if self.scope_r.len() >= SCOPE_HISTORY {
                    self.scope_r.pop_front();
                }
                self.scope_r.push_back(block.samples_r[i]);
            }
            let st = (block.step_16 as usize) & 15;
            self.step_energy[st] = self.step_energy[st].max(block.gate_lanes[0]);
            self.last_telem = block;
        }

        compute_spectrum_32(&self.scope_buf, 48_000.0, &mut self.spec_bands);
        for (p, &b) in self.spec_peaks.iter_mut().zip(self.spec_bands.iter()) {
            *p = if b > *p { b } else { (*p - 0.008).max(0.0) };
        }
        let w_sub = (self.spec_bands[..6].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
        let w_mid = (self.spec_bands[6..20].iter().sum::<f32>() / 14.0).clamp(0.0, 1.0);
        let w_air = (self.spec_bands[20..].iter().sum::<f32>() / 12.0).clamp(0.0, 1.0);
        if self.wave_ribbon.len() >= 160 {
            self.wave_ribbon.pop_front();
        }
        self.wave_ribbon
            .push_back((self.last_telem.peak.clamp(0.0, 1.0), w_sub, w_mid, w_air));

        self.spec_hist_decim = (self.spec_hist_decim + 1) % 2;
        if self.spec_hist_decim == 0 {
            if self.spec_history.len() >= 64 {
                self.spec_history.pop_front();
            }
            self.spec_history.push_back(self.spec_bands);

            let p = self.last_telem.node_peaks;
            if self.stem_history.len() >= 96 {
                self.stem_history.pop_front();
            }
            self.stem_history.push_back([p[0], p[1], p[2], p[3], p[4]]);
        }
        for e in &mut self.step_energy {
            *e *= 0.992;
        }

        if !self.macros_manual_lock
            && let Some(vals) = self.kernel.tick_auto_arrange(self.last_telem.bar_index)
        {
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
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.1);
        self.poll_runtime();
        self.update_live_automation();
        self.drone_vis_time += dt;
        if self.drone_enabled && self.drone_auto.evolve_enabled {
            let speed_hz = 0.015 + self.drone_auto.evolve_speed.clamp(0.0, 1.0) * 0.22;
            self.drone_auto.evolve_phase = (self.drone_auto.evolve_phase + dt * speed_hz) % 1000.0;
            if self.drone_last_sync.elapsed().as_millis() >= 55 {
                self.drone_last_sync = std::time::Instant::now();
                self.sync_drone();
            }
        }
        if self.lab_organic_drift && self.kernel.playing {
            self.lab_drift_phase = (self.lab_drift_phase + dt * 0.28) % 1000.0;
            if self.lab_last_drift_sync.elapsed().as_millis() >= 58 {
                self.lab_last_drift_sync = std::time::Instant::now();
                let d = self.lab_organic_depth.clamp(0.0, 1.0) * 0.22;
                let p = self.lab_drift_phase;
                let nx = (self.lab_xy.0 + (p * std::f32::consts::TAU * 0.71).sin() * d)
                    .clamp(0.04, 0.96);
                let ny = (self.lab_xy.1 + (p * std::f32::consts::TAU * 0.43 + 1.2).sin() * d)
                    .clamp(0.04, 0.96);
                self.apply_lab_xy(nx, ny);
            }
        }
        if self.pad_hold_timer > 0.0 {
            self.pad_hold_timer = (self.pad_hold_timer - dt).max(0.0);
            if self.pad_hold_timer == 0.0
                && self.pad_mouse_held.is_none()
                && self.held_midi.is_some()
            {
                self.release_live_note(None);
            }
        }
        ctx.request_repaint();

        // Raccourcis globaux (hors saisie texte) : Espace, Ctrl+Z/R/M/G/S, F1-F8 (Shift = Save Scene)
        if !ctx.wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
                self.dispatch_command(ControlCommand::SetPlaying(!self.kernel.playing));
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z)) {
                self.undo_last();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::R)) {
                self.queue_new_riff();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::M)) {
                self.mutate_targeted();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::G)) {
                self.queue_gen_track();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S)) {
                self.save_current_session(None);
            }
            let f_keys = [
                egui::Key::F1,
                egui::Key::F2,
                egui::Key::F3,
                egui::Key::F4,
                egui::Key::F5,
                egui::Key::F6,
                egui::Key::F7,
                egui::Key::F8,
            ];
            for (s_idx, fk) in f_keys.into_iter().enumerate() {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, fk)) {
                    self.active_scene = s_idx;
                    self.scenes[s_idx] = Some(self.capture_snapshot());
                    self.set_toast(format!("SCENE {} SAVED", (b'A' + s_idx as u8) as char));
                } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, fk))
                    && let Some(snap) = self.scenes[s_idx].clone()
                {
                    self.active_scene = s_idx;
                    self.restore_snapshot(&snap);
                    self.set_toast(format!("SCENE {}", (b'A' + s_idx as u8) as char));
                }
            }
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
                if ui
                    .small_button(RichText::new("EXP .MID").monospace().size(9.5).color(NEON_CYAN))
                    .on_hover_text("Exporter le morceau multi-mesures (Lead, Chords, Drums) en .mid")
                    .clicked()
                {
                    self.export_current_midi();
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
                if ui
                    .small_button(RichText::new("TAP").monospace().size(9.5).color(AMBER_GOLD))
                    .on_hover_text("Tap Tempo (cliquer en rythme pour caler le BPM)")
                    .clicked()
                {
                    self.handle_tap_tempo();
                }

                ui.separator();
                let sec_txt = format!(
                    "{} · B{:02}",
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
                    .on_hover_text(format!(
                        "Director [{}] : clic pour activer/désactiver",
                        self.kernel.director_style.label()
                    ))
                    .clicked()
                {
                    self.dispatch_command(ControlCommand::SetAutoArrange(
                        !self.kernel.auto_arrange,
                    ));
                }
                let key_resp = ui
                    .small_button(
                        RichText::new(self.key_scale_badge())
                            .monospace()
                            .size(9.5)
                            .color(NEON_CYAN),
                    )
                    .on_hover_text("Tonalité/Gamme active · Clic +1 demi-ton · Clic droit reset");
                if key_resp.clicked() {
                    let next = self.key_transpose + 1;
                    self.key_transpose = if next > 6 { -5 } else { next };
                    self.sync_sequencer_and_engines();
                    self.sync_drone();
                } else if key_resp.secondary_clicked() {
                    self.key_transpose = 0;
                    self.sync_sequencer_and_engines();
                    self.sync_drone();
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
                    if ui
                        .checkbox(
                            &mut self.gen_same_category,
                            RichText::new("SAME STYLE")
                                .monospace()
                                .size(9.5)
                                .color(same_style_col),
                        )
                        .on_hover_text(
                            "Si coché, GEN TRACK reste dans la même catégorie/style que le preset actif",
                        )
                        .changed()
                        && !self.gen_same_category
                    {
                        self.gen_same_substyle = false;
                    }
                    let same_sub_col = if self.gen_same_substyle {
                        NEON_MINT
                    } else {
                        TEXT_MUTED
                    };
                    if ui
                        .checkbox(
                            &mut self.gen_same_substyle,
                            RichText::new("SAME SUB")
                                .monospace()
                                .size(9.5)
                                .color(same_sub_col),
                        )
                        .on_hover_text(
                            "Si coché, GEN TRACK reste sur ce sous-style exact (même son/kit, nouvelle tonalité, riff et groove)",
                        )
                        .changed()
                        && self.gen_same_substyle
                    {
                        self.gen_same_category = true;
                    }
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
            ui.add_space(3.0);
            ui.separator();
            ui.add_space(2.0);
            // Global persistent track mute/unmute strip visible from every tab
            let mut strip_node_mute: Option<(usize, bool)> = None;
            let mut strip_solo_toggle: Option<usize> = None;
            let mut strip_sampler_toggle = false;
            let mut strip_drone_toggle = false;
            let mut strip_all_on = false;
            let mut strip_clear_solo = false;
            let mut strip_open_packs = false;
            let mut strip_cycle_mel_rate = false;
            let any_muted_or_solo = self.solo_node.is_some()
                || self.node_muted[1]
                || self.node_muted[2]
                || self.sampler_muted
                || !self.drone_enabled;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    RichText::new("TRACKS:")
                        .monospace()
                        .strong()
                        .size(8.8)
                        .color(TEXT_MUTED),
                );
                let tracks: [(usize, &str, Color32); 3] = [
                    (1, "LEAD", NEON_MINT),
                    (2, "CHORDS", Color32::from_rgb(145, 130, 255)),
                    (3, "SYN DRUM", NEON_MAGENTA),
                ];
                for (n_idx, lbl, col) in tracks {
                    let muted = self.node_muted[n_idx];
                    let is_solo = self.solo_node == Some(n_idx);
                    let text = if muted {
                        format!("{lbl} [M]")
                    } else if is_solo {
                        format!("{lbl} [S]")
                    } else {
                        lbl.to_string()
                    };
                    let fg = if muted {
                        ALERT_RED
                    } else if is_solo {
                        AMBER_GOLD
                    } else {
                        col
                    };
                    let fill = if muted {
                        Color32::from_rgb(44, 14, 18)
                    } else if is_solo {
                        Color32::from_rgb(52, 42, 14)
                    } else {
                        Color32::from_rgb(14, 24, 34)
                    };
                    let resp = ui.add(
                        egui::Button::new(
                            RichText::new(text)
                                .monospace()
                                .strong()
                                .size(9.0)
                                .color(fg),
                        )
                        .fill(fill)
                        .stroke(egui::Stroke::new(
                            1.0,
                            if muted {
                                Color32::from_rgba_unmultiplied(255, 86, 102, 120)
                            } else if is_solo {
                                AMBER_GOLD
                            } else {
                                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 100)
                            },
                        ))
                        .min_size(Vec2::new(0.0, 18.0)),
                    );
                    if resp.clicked() {
                        strip_node_mute = Some((n_idx, !muted));
                    }
                    if resp.secondary_clicked() {
                        strip_solo_toggle = Some(n_idx);
                    }
                    resp.on_hover_text("Clic : Mute/Unmute · Clic droit : Solo");
                }
                let s_lbl = if self.sampler_muted {
                    "SAMPLER [M]"
                } else {
                    "SAMPLER"
                };
                let s_fg = if self.sampler_muted {
                    ALERT_RED
                } else {
                    NEON_CYAN
                };
                let s_fill = if self.sampler_muted {
                    Color32::from_rgb(44, 14, 18)
                } else {
                    Color32::from_rgb(14, 24, 34)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(s_lbl)
                                .monospace()
                                .strong()
                                .size(9.0)
                                .color(s_fg),
                        )
                        .fill(s_fill)
                        .stroke(egui::Stroke::new(
                            1.0,
                            if self.sampler_muted {
                                Color32::from_rgba_unmultiplied(255, 86, 102, 120)
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    NEON_CYAN.r(),
                                    NEON_CYAN.g(),
                                    NEON_CYAN.b(),
                                    100,
                                )
                            },
                        ))
                        .min_size(Vec2::new(0.0, 18.0)),
                    )
                    .on_hover_text("Mute/Unmute le sampler WAV (kits reels VCSL / integres)")
                    .clicked()
                {
                    strip_sampler_toggle = true;
                }
                let drone_col = Color32::from_rgb(175, 145, 255);
                let d_muted = !self.drone_enabled;
                let d_lbl = if d_muted { "DRONE [M]" } else { "DRONE" };
                let d_fg = if d_muted { ALERT_RED } else { drone_col };
                let d_fill = if d_muted {
                    Color32::from_rgb(44, 14, 18)
                } else {
                    Color32::from_rgb(20, 18, 38)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(d_lbl)
                                .monospace()
                                .strong()
                                .size(9.0)
                                .color(d_fg),
                        )
                        .fill(d_fill)
                        .stroke(egui::Stroke::new(
                            1.0,
                            if d_muted {
                                Color32::from_rgba_unmultiplied(255, 86, 102, 120)
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    drone_col.r(),
                                    drone_col.g(),
                                    drone_col.b(),
                                    110,
                                )
                            },
                        ))
                        .min_size(Vec2::new(0.0, 18.0)),
                    )
                    .on_hover_text("Activer/Couper le Dual-Drone stereo depuis n'importe quel onglet")
                    .clicked()
                {
                    strip_drone_toggle = true;
                }

                ui.separator();
                if ui
                    .small_button(
                        RichText::new("ALL ON")
                            .monospace()
                            .strong()
                            .size(8.8)
                            .color(if any_muted_or_solo {
                                AMBER_GOLD
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text("Demuter toutes les pistes utiles (et quitter le mode Solo)")
                    .clicked()
                {
                    strip_all_on = true;
                }
                let mel_lbl = ["MEL 1/4x", "MEL 1/2x", "MEL 1x", "MEL 2x"][self.melody_div.min(3)];
                let mel_col = match self.melody_div {
                    0 | 1 => NEON_MINT,
                    3 => AMBER_GOLD,
                    _ => TEXT_MUTED,
                };
                if ui
                    .small_button(RichText::new(mel_lbl).monospace().strong().size(8.8).color(mel_col))
                    .on_hover_text("Vitesse melodique / arpegiateur independante des drums (1/4x -> 1/2x -> 1x -> 2x)")
                    .clicked()
                {
                    strip_cycle_mel_rate = true;
                }
                if let Some(sn) = self.solo_node {
                    let sname = match sn {
                        1 => "LEAD",
                        2 => "CHORDS",
                        3 => "SYN DRUM",
                        _ => "TRACK",
                    };
                    if ui
                        .small_button(
                            RichText::new(format!("SOLO: {sname} (X)"))
                                .monospace()
                                .strong()
                                .size(8.8)
                                .color(AMBER_GOLD),
                        )
                        .clicked()
                    {
                        strip_clear_solo = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pack_hint = if !self.sampler_names[0].is_empty() {
                        format!("PACK: {}", self.sampler_names[0])
                    } else {
                        format!("PACK: {}", SAMPLE_PACK_NAMES[self.active_sample_pack])
                    };
                    if ui
                        .small_button(
                            RichText::new(pack_hint)
                                .monospace()
                                .size(8.6)
                                .color(NEON_CYAN),
                        )
                        .on_hover_text("Ouvrir l'onglet MIXER pour choisir un pack WAV ou integre")
                        .clicked()
                    {
                        strip_open_packs = true;
                    }
                });
            });
            if let Some((n_idx, m)) = strip_node_mute {
                self.solo_node = None;
                self.dispatch_command(ControlCommand::SetNodeMuted {
                    node: NodeId(n_idx as u32),
                    muted: m,
                });
            }
            if let Some(n_idx) = strip_solo_toggle {
                self.toggle_solo(n_idx);
            }
            if strip_sampler_toggle {
                self.sampler_muted = !self.sampler_muted;
                self.sync_rt_sampler_sequencer(self.sampler_muted);
            }
            if strip_drone_toggle {
                self.drone_enabled = !self.drone_enabled;
                self.sync_drone();
            }
            if strip_clear_solo
                && let Some(sn) = self.solo_node
            {
                self.toggle_solo(sn);
            }
            if strip_all_on {
                self.solo_node = None;
                for n_idx in 1..=2 {
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(n_idx as u32),
                        muted: false,
                    });
                }
                let sampler_has_kit = self.sample_masks.iter().any(|&m| m != 0);
                let exclusive_acoustic = self
                    .active_preset_idx
                    .and_then(|i| PRESETS.get(i))
                    .is_some_and(|p| {
                        (matches!(p.category, PresetCategory::WorldMedieval)
                            && !p.name.contains("Tibetan"))
                            || (matches!(p.category, PresetCategory::GamingRetro)
                                && p.name.contains("Dungeon"))
                            || (matches!(p.category, PresetCategory::CinemaOst)
                                && (p.name.contains("Dunes") || p.name.contains("Battle")))
                    });
                if !exclusive_acoustic || !sampler_has_kit {
                    self.dispatch_command(ControlCommand::SetNodeMuted {
                        node: NodeId(3),
                        muted: false,
                    });
                }
                self.sampler_muted = false;
                self.sync_rt_sampler_sequencer(false);
                self.drone_enabled = true;
                self.sync_drone();
            }
            if strip_open_packs {
                self.view_tab = MainViewTab::Mixer;
            }
            if strip_cycle_mel_rate {
                self.melody_div = (self.melody_div + 1) % 4;
                self.sync_sequencer_and_engines();
            }
            ui.add_space(4.0);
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
                    .width(146.0)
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
                let drone_col = Color32::from_rgb(175, 145, 255);
                if ui
                    .selectable_label(
                        self.drone_enabled,
                        RichText::new("DRONE")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(if self.drone_enabled {
                                drone_col
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text("Activer / couper le moteur Dual-Drone (Niagara / Sillon)")
                    .clicked()
                {
                    self.drone_enabled = !self.drone_enabled;
                    self.sync_drone();
                }
                let iv_tag = DRONE_INTERVALS[self.drone.interval.min(7)];
                if ui
                    .small_button(
                        RichText::new(format!("{iv_tag} ->"))
                            .monospace()
                            .size(9.0)
                            .color(if self.drone_enabled {
                                NEON_CYAN
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text(
                        "Ouvrir l'onglet dédié DRONES (FX, automations, transitions & gestes)",
                    )
                    .clicked()
                {
                    self.view_tab = MainViewTab::Drones;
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
                    if let Some((msg, ts)) = &self.status_toast {
                        if ts.elapsed().as_secs_f32() < 3.5 {
                            ui.label(
                                RichText::new(msg)
                                    .monospace()
                                    .strong()
                                    .size(9.5)
                                    .color(AMBER_GOLD),
                            );
                        } else {
                            self.status_toast = None;
                        }
                    }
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
            let central_h = ui.available_height();
            egui::ScrollArea::vertical()
                .id_salt("main_cockpit_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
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
                                self.view_tab == MainViewTab::NotesArp,
                                RichText::new("NOTES/ARP")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::NotesArp {
                                        NEON_MINT
                                    } else if self.melody_manual_lock || self.arp_mode > 0 {
                                        Color32::from_rgb(90, 210, 170)
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::NotesArp;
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
                                self.view_tab == MainViewTab::Euclid,
                                RichText::new("EUCLID")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Euclid {
                                        AMBER_GOLD
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Euclid;
                        }
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Drones,
                                RichText::new("DRONES")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Drones {
                                        Color32::from_rgb(175, 145, 255)
                                    } else if self.drone_enabled {
                                        Color32::from_rgb(138, 118, 210)
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Drones;
                        }
                        let any_tfx = self.track_fx.iter().any(|f| f.is_active());
                        if ui
                            .selectable_label(
                                self.view_tab == MainViewTab::Fx,
                                RichText::new("FX")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(if self.view_tab == MainViewTab::Fx {
                                        AMBER_GOLD
                                    } else if any_tfx {
                                        Color32::from_rgb(225, 170, 72)
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .clicked()
                        {
                            self.view_tab = MainViewTab::Fx;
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
                            let mut probe_req: Option<Option<usize>> = None;
                            const KEY_LABELS: [&str; 12] = [
                                "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
                            ];
                            let root_base: i32 = match self.style_mode {
                                2 => 4,
                                4 => 5,
                                5 | 7 => 2,
                                _ => 0,
                            };
                            let key_name =
                                KEY_LABELS[(root_base + self.key_transpose as i32).rem_euclid(12) as usize];

                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                for (m_idx, lbl) in [
                                    (0usize, "SONAR"),
                                    (1, "BRIDGE"),
                                    (2, "WATERFALL"),
                                    (3, "ABYSS 3D"),
                                    (4, "ORBITAL"),
                                    (5, "RGB WAVE"),
                                    (6, "VECTOR"),
                                    (7, "PULSAR"),
                                ] {
                                    let active = self.visuals_mode == m_idx;
                                    if ui
                                        .selectable_label(
                                            active,
                                            RichText::new(lbl)
                                                .monospace()
                                                .strong()
                                                .size(9.3)
                                                .color(if active { NEON_MINT } else { TEXT_MUTED }),
                                        )
                                        .clicked()
                                    {
                                        self.visuals_mode = m_idx;
                                    }
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "BAR {:02} · {:.0} BPM · {}m",
                                            self.last_telem.bar_index + 1,
                                            self.kernel.bpm,
                                            key_name
                                        ))
                                        .monospace()
                                        .size(9.0)
                                        .color(NEON_CYAN),
                                    );
                                });
                            });
                            ui.add_space(4.0);

                            // Hauteur équilibrée : plus de place pour VISUALS tout en gardant les 8 knobs visibles en bas
                            let vis_h = (central_h - 420.0).clamp(235.0, 390.0);

                            match self.visuals_mode {
                                1 => {
                                    let top_h = (vis_h * 0.56).round();
                                    let bot_h = (vis_h - top_h - 6.0).max(106.0);
                                    let scope_w = (left_w * 0.65 - 4.0).max(200.0);
                                    let sonar_w = (left_w - scope_w - 8.0).max(120.0);
                                    ui.horizontal(|ui| {
                                        draw_phosphor_scope(
                                            ui,
                                            ScopeView {
                                                width: scope_w,
                                                height: top_h,
                                                scope_buf: &self.scope_buf,
                                                scope_window: SCOPE_WINDOW,
                                                probe_label: &probe_label,
                                                peak: self.last_telem.peak,
                                                rms: self.last_telem.rms,
                                                beat_phase: self.last_telem.beat_phase,
                                                limiter_active: self.last_telem.limiter_active,
                                            },
                                        );
                                        ui.add_space(4.0);
                                        draw_sonar_phase_scope(
                                            ui,
                                            Vec2::new(sonar_w, top_h),
                                            &self.scope_buf,
                                            &self.spec_bands,
                                            self.last_telem.beat_phase,
                                            self.kernel.playing,
                                            self.last_telem.peak,
                                        );
                                    });
                                    ui.add_space(6.0);
                                    draw_spectrum_32(
                                        ui,
                                        left_w,
                                        bot_h,
                                        &self.spec_bands,
                                        &self.spec_peaks,
                                    );
                                }
                                2 => {
                                    let top_h = (vis_h * 0.28).clamp(80.0, 128.0);
                                    let bot_h = (vis_h - top_h - 6.0).max(160.0);
                                    draw_phosphor_scope(
                                        ui,
                                        ScopeView {
                                            width: left_w,
                                            height: top_h,
                                            scope_buf: &self.scope_buf,
                                            scope_window: SCOPE_WINDOW,
                                            probe_label: &probe_label,
                                            peak: self.last_telem.peak,
                                            rms: self.last_telem.rms,
                                            beat_phase: self.last_telem.beat_phase,
                                            limiter_active: self.last_telem.limiter_active,
                                        },
                                    );
                                    ui.add_space(6.0);
                                    draw_sonar_waterfall(ui, left_w, bot_h, &self.spec_history);
                                }
                                3 => {
                                    draw_abyss_3d_terrain(
                                        ui,
                                        left_w,
                                        vis_h,
                                        &self.spec_history,
                                        self.last_telem.beat_phase,
                                    );
                                }
                                4 => {
                                    draw_orbital_mandala(
                                        ui,
                                        OrbitalView {
                                            width: left_w,
                                            height: vis_h,
                                            scope_buf: &self.scope_buf,
                                            bands: &self.spec_bands,
                                            beat_phase: self.last_telem.beat_phase,
                                            playing: self.kernel.playing,
                                            peak: self.last_telem.peak,
                                            rms: self.last_telem.rms,
                                        },
                                    );
                                }
                                5 => {
                                    draw_rgb_waveform_and_stems(
                                        ui,
                                        RgbWaveView {
                                            width: left_w,
                                            height: vis_h,
                                            wave_ribbon: &self.wave_ribbon,
                                            stem_history: &self.stem_history,
                                            bands: &self.spec_bands,
                                            peak: self.last_telem.peak,
                                            rms: self.last_telem.rms,
                                        },
                                    );
                                }
                                6 => {
                                    draw_stereo_vectorscope(
                                        ui,
                                        VectorView {
                                            width: left_w,
                                            height: vis_h,
                                            scope_l: &self.scope_l,
                                            scope_r: &self.scope_r,
                                            peak: self.last_telem.peak,
                                            rms: self.last_telem.rms,
                                        },
                                    );
                                }
                                7 => {
                                    draw_pulsar_tunnel(
                                        ui,
                                        PulsarView {
                                            width: left_w,
                                            height: vis_h,
                                            scope_buf: &self.scope_buf,
                                            bands: &self.spec_bands,
                                            beat_phase: self.last_telem.beat_phase,
                                            playing: self.kernel.playing,
                                            peak: self.last_telem.peak,
                                        },
                                    );
                                }
                                _ => {
                                    let radar_side = vis_h.min(left_w * 0.58);
                                    let info_w = (left_w - radar_side - 8.0).max(160.0);
                                    let scope_h = (vis_h - 154.0).max(96.0);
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
                                    let crest_db = (peak_db - rms_db).clamp(0.0, 48.0);
                                    let sub = (self.spec_bands[..6].iter().sum::<f32>() / 6.0)
                                        .clamp(0.0, 1.0);
                                    let mid = (self.spec_bands[6..20].iter().sum::<f32>() / 14.0)
                                        .clamp(0.0, 1.0);
                                    let air = (self.spec_bands[20..].iter().sum::<f32>() / 12.0)
                                        .clamp(0.0, 1.0);
                                    let eng_lbl = LEAD_ENGINES
                                        .get(self.lead_engine)
                                        .copied()
                                        .unwrap_or("LEAD");
                                    let kit_lbl =
                                        DRUM_KITS.get(self.drum_kit).copied().unwrap_or("KIT");
                                    let preset_lbl = self
                                        .active_preset_idx
                                        .and_then(|i| PRESETS.get(i))
                                        .map(|p| p.name)
                                        .unwrap_or("Custom");

                                    ui.horizontal(|ui| {
                                        draw_sonar_phase_scope(
                                            ui,
                                            Vec2::new(radar_side, vis_h),
                                            &self.scope_buf,
                                            &self.spec_bands,
                                            self.last_telem.beat_phase,
                                            self.kernel.playing,
                                            self.last_telem.peak,
                                        );
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.set_width(info_w);
                                            egui::Frame::group(ui.style())
                                                .fill(Color32::from_rgb(7, 13, 19))
                                                .show(ui, |ui| {
                                                    ui.set_width((info_w - 14.0).max(120.0));
                                                    ui.label(
                                                        RichText::new("SONAR // TELEMETRY")
                                                            .monospace()
                                                            .strong()
                                                            .size(9.0)
                                                            .color(NEON_CYAN),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "PK {peak_db:+.1} dB  RMS {rms_db:+.1} dB  CF +{crest_db:.1}"
                                                        ))
                                                        .monospace()
                                                        .size(8.8)
                                                        .color(Color32::from_rgb(210, 228, 240)),
                                                    );
                                                    ui.add_space(3.0);
                                                    for (lbl, val, col) in [
                                                        ("SUB", sub, NEON_MINT),
                                                        ("MID", mid, NEON_CYAN),
                                                        ("AIR", air, AMBER_GOLD),
                                                    ] {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(lbl)
                                                                    .monospace()
                                                                    .size(8.2)
                                                                    .color(col),
                                                            );
                                                            let (bar_r, _) = ui.allocate_exact_size(
                                                                Vec2::new((info_w - 64.0).max(60.0), 8.0),
                                                                egui::Sense::hover(),
                                                            );
                                                            ui.painter().rect_filled(
                                                                bar_r,
                                                                2.0,
                                                                Color32::from_rgb(14, 24, 34),
                                                            );
                                                            if val > 0.01 {
                                                                let f = Rect::from_min_size(
                                                                    bar_r.min,
                                                                    Vec2::new(bar_r.width() * val, 8.0),
                                                                );
                                                                ui.painter().rect_filled(f, 2.0, col);
                                                            }
                                                        });
                                                    }
                                                    ui.add_space(4.0);
                                                    ui.label(
                                                        RichText::new(format!("PRESET : {preset_lbl}"))
                                                            .monospace()
                                                            .size(8.3)
                                                            .color(NEON_MINT),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!("ENGINE : {eng_lbl}"))
                                                            .monospace()
                                                            .size(8.2)
                                                            .color(TEXT_MUTED),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!("DRUMS  : {kit_lbl}"))
                                                            .monospace()
                                                            .size(8.2)
                                                            .color(TEXT_MUTED),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "KEY    : {key_name}m · {} BARS",
                                                            self.pattern_bars
                                                        ))
                                                        .monospace()
                                                        .size(8.2)
                                                        .color(AMBER_GOLD),
                                                    );
                                                });
                                            ui.add_space(6.0);
                                            draw_phosphor_scope(
                                                ui,
                                                ScopeView {
                                                    width: info_w,
                                                    height: scope_h,
                                                    scope_buf: &self.scope_buf,
                                                    scope_window: SCOPE_WINDOW,
                                                    probe_label: &probe_label,
                                                    peak: self.last_telem.peak,
                                                    rms: self.last_telem.rms,
                                                    beat_phase: self.last_telem.beat_phase,
                                                    limiter_active: self.last_telem.limiter_active,
                                                },
                                            );
                                        });
                                    });
                                }
                            }

                            ui.add_space(6.0);
                            let active_probe = self.probe_node.map(|n| n.0 as usize);
                            if let Some(next_probe) = draw_bus_probe_meters(
                                ui,
                                left_w,
                                &self.last_telem.node_peaks,
                                active_probe,
                                &self.node_muted,
                            ) {
                                probe_req = Some(next_probe);
                            }
                            if let Some(next_p) = probe_req {
                                let node_opt = next_p.map(|n| NodeId(n as u32));
                                self.probe_node = node_opt;
                                self.dispatch_command(ControlCommand::SetProbeNode(node_opt));
                            }
                        }
                        MainViewTab::NotesArp => {
                            let step_count = if self.meter_7_8 { 14 } else { 16 };
                            let nb = self.pattern_bars.clamp(1, 4) as usize;
                            let e_bar = self.edit_bar.min(nb - 1);
                            let playing_step = self.last_telem.step_16 as usize % step_count;
                            let playing_bar = (self.last_telem.bar_index as usize) % nb;
                            let scale = self.scale_notes_12();
                            let mut eng_dirty = false;
                            let mut mel_dirty = false;
                            let mut audition_note: Option<u8> = None;

                            // Header: Instrument, Harmony, Key, Scale Lock, Mel Lock (Smart Auto vs Manual)
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(RichText::new("NOTES/ARP").monospace().strong().size(10.0).color(NEON_MINT));
                                    egui::ComboBox::from_id_salt("notes_eng_cb")
                                        .width(126.0)
                                        .selected_text(RichText::new(LEAD_ENGINES[self.lead_engine]).monospace().size(9.5))
                                        .show_ui(ui, |ui| {
                                            for (idx, name) in LEAD_ENGINES.iter().enumerate() {
                                                if ui.selectable_value(&mut self.lead_engine, idx, *name).clicked() {
                                                    eng_dirty = true;
                                                }
                                            }
                                        });
                                    egui::ComboBox::from_id_salt("notes_style_cb")
                                        .width(122.0)
                                        .selected_text(RichText::new(STYLE_NAMES[self.style_mode]).monospace().size(9.5))
                                        .show_ui(ui, |ui| {
                                            for (idx, name) in STYLE_NAMES.iter().enumerate() {
                                                if ui.selectable_value(&mut self.style_mode, idx, *name).clicked() {
                                                    eng_dirty = true;
                                                }
                                            }
                                        });
                                    if ui.small_button("OCT-").clicked() {
                                        self.play_octave = (self.play_octave - 1).max(-1);
                                    }
                                    ui.label(RichText::new(format!("O{:+}", self.play_octave)).monospace().size(9.0).color(NEON_CYAN));
                                    if ui.small_button("OCT+").clicked() {
                                        self.play_octave = (self.play_octave + 1).min(2);
                                    }
                                    ui.separator();
                                    for (di, dlbl) in ["1/4x", "1/2x", "1x", "2x"].iter().enumerate() {
                                        let on = self.melody_div == di;
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(*dlbl)
                                                    .monospace()
                                                    .strong()
                                                    .size(8.8)
                                                    .color(if on { NEON_MINT } else { TEXT_MUTED }),
                                            )
                                            .on_hover_text("Diviseur d'horloge melodique independant des percussions")
                                            .clicked()
                                        {
                                            self.melody_div = di;
                                            eng_dirty = true;
                                        }
                                    }
                                    if ui
                                        .selectable_label(
                                            self.melody_manual_lock,
                                            RichText::new(if self.melody_manual_lock { "MEL: MANUAL" } else { "MEL: AUTO" })
                                                .monospace()
                                                .strong()
                                                .size(9.0)
                                                .color(if self.melody_manual_lock { AMBER_GOLD } else { NEON_MINT }),
                                        )
                                        .on_hover_text("MANUAL verrouille vos notes contre Auto-Mutate & Gravity")
                                        .clicked()
                                    {
                                        self.melody_manual_lock = !self.melody_manual_lock;
                                    }
                                    let is_solo = self.solo_node == Some(1);
                                    if ui
                                        .selectable_label(
                                            is_solo,
                                            RichText::new("SOLO")
                                                .monospace()
                                                .size(9.0)
                                                .color(if is_solo { AMBER_GOLD } else { TEXT_MUTED }),
                                        )
                                        .clicked()
                                    {
                                        self.toggle_solo(1);
                                    }
                                });
                            });

                            ui.add_space(3.0);
                            self.draw_pattern_bars_strip(ui, "notes_multibar");
                            ui.add_space(3.0);

                            // Interactive 8-row x 16/14-step Piano Roll Matrix
                            ui.group(|ui| {
                                let label_w = 34.0;
                                let avail_row_w = (left_w - label_w - 36.0).max(240.0);
                                let cell_w = ((avail_row_w / step_count as f32) - 3.0).clamp(14.0, 34.0);
                                let cell_h = 18.0;

                                // Playhead step indicator
                                ui.horizontal(|ui| {
                                    ui.add_space(label_w + 4.0);
                                    for s in 0..step_count {
                                        let is_now = playing_bar == e_bar && s == playing_step && self.kernel.playing;
                                        let col = if is_now {
                                            AMBER_GOLD
                                        } else if s % 4 == 0 {
                                            NEON_CYAN
                                        } else {
                                            TEXT_MUTED
                                        };
                                        ui.add_sized(
                                            Vec2::new(cell_w, 12.0),
                                            egui::Label::new(
                                                RichText::new(format!("{:02}", s + 1))
                                                    .monospace()
                                                    .size(7.6)
                                                    .color(col),
                                            ),
                                        );
                                    }
                                });

                                for row_rev in (0..8).rev() {
                                    let midi = scale[row_rev];
                                    let nname = Self::midi_note_name(midi);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        ui.add_sized(
                                            Vec2::new(label_w, cell_h),
                                            egui::Label::new(
                                                RichText::new(nname)
                                                    .monospace()
                                                    .strong()
                                                    .size(8.6)
                                                    .color(if row_rev == 0 {
                                                        AMBER_GOLD
                                                    } else if row_rev == 4 {
                                                        NEON_CYAN
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            ),
                                        );
                                        for s in 0..step_count {
                                            let cur = self.melody_bars[e_bar][s];
                                            let active = cur > 0
                                                && scale
                                                    .iter()
                                                    .take(8)
                                                    .enumerate()
                                                    .min_by_key(|(_, m)| m.abs_diff(cur))
                                                    .map(|(i, _)| i)
                                                    == Some(row_rev);
                                            let is_now = playing_bar == e_bar && s == playing_step && self.kernel.playing;
                                            let fill = if active && is_now {
                                                Color32::from_rgb(255, 240, 175)
                                            } else if active {
                                                if row_rev == 0 { AMBER_GOLD } else { NEON_MINT }
                                            } else if is_now {
                                                Color32::from_rgb(42, 60, 76)
                                            } else if s % 4 == 0 {
                                                Color32::from_rgb(20, 30, 42)
                                            } else {
                                                Color32::from_rgb(12, 18, 26)
                                            };
                                            let resp = ui.add_sized(
                                                Vec2::new(cell_w, cell_h),
                                                egui::Button::new("").fill(fill),
                                            );
                                            if resp.clicked() {
                                                if active {
                                                    self.melody_bars[e_bar][s] = 0;
                                                } else {
                                                    self.melody_bars[e_bar][s] = midi;
                                                    audition_note = Some(midi);
                                                }
                                                self.melody_manual_lock = true;
                                                mel_dirty = true;
                                            } else if resp.secondary_clicked() {
                                                self.melody_bars[e_bar][s] = 0;
                                                self.melody_manual_lock = true;
                                                mel_dirty = true;
                                            }
                                        }
                                    });
                                }
                            });

                            ui.add_space(3.0);
                            // Elektron / Oxi One Pattern Transform Bar
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(RichText::new("TRANSFORM:").monospace().size(8.8).color(TEXT_MUTED));
                                    if ui.small_button(RichText::new("RND RIFF").monospace().color(AMBER_GOLD)).clicked() {
                                        self.melody_manual_lock = false;
                                        self.roll_new_seed();
                                    }
                                    if ui.small_button(RichText::new("EUCLID").monospace().color(NEON_CYAN)).clicked() {
                                        self.push_undo();
                                        let mask = euclidean_mask(5, step_count as u8, 0);
                                        let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 515);
                                        const DEGS: [usize; 6] = [0, 2, 3, 4, 5, 7];
                                        for s in 0..step_count {
                                            self.melody_bars[e_bar][s] = if (mask & (1 << s)) != 0 {
                                                scale[DEGS[(rng.next_u64() as usize) % DEGS.len()]]
                                            } else {
                                                0
                                            };
                                        }
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button("ROT <").clicked() {
                                        let first = self.melody_bars[e_bar][0];
                                        for s in 0..step_count - 1 {
                                            self.melody_bars[e_bar][s] = self.melody_bars[e_bar][s + 1];
                                        }
                                        self.melody_bars[e_bar][step_count - 1] = first;
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button("ROT >").clicked() {
                                        let last = self.melody_bars[e_bar][step_count - 1];
                                        for s in (1..step_count).rev() {
                                            self.melody_bars[e_bar][s] = self.melody_bars[e_bar][s - 1];
                                        }
                                        self.melody_bars[e_bar][0] = last;
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button("INVERT").clicked() {
                                        for s in 0..step_count {
                                            let cur = self.melody_bars[e_bar][s];
                                            if cur >= 24 {
                                                let idx = scale
                                                    .iter()
                                                    .take(8)
                                                    .enumerate()
                                                    .min_by_key(|(_, m)| m.abs_diff(cur))
                                                    .map(|(i, _)| i)
                                                    .unwrap_or(0);
                                                self.melody_bars[e_bar][s] = scale[7 - idx];
                                            }
                                        }
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button("TR-").clicked() {
                                        for s in 0..step_count {
                                            if self.melody_bars[e_bar][s] >= 24 {
                                                self.melody_bars[e_bar][s] =
                                                    self.melody_bars[e_bar][s].saturating_sub(1).max(24);
                                            }
                                        }
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button("TR+").clicked() {
                                        for s in 0..step_count {
                                            if self.melody_bars[e_bar][s] >= 24 {
                                                self.melody_bars[e_bar][s] =
                                                    self.melody_bars[e_bar][s].saturating_add(1).min(96);
                                            }
                                        }
                                        self.melody_manual_lock = true;
                                        mel_dirty = true;
                                    }
                                    if ui.small_button(RichText::new("CLR").monospace().color(ALERT_RED)).clicked() {
                                        self.melody_bars[e_bar] = [0; 16];
                                        self.melody_manual_lock = false;
                                        mel_dirty = true;
                                    }
                                });
                            });

                            ui.add_space(3.0);
                            // Arpeggiator Pro Strip (9 modes) + Quick Timbre Sliders
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(RichText::new("ARP:").monospace().strong().size(9.0).color(NEON_MAGENTA));
                                    for (a_i, a_name) in ARP_MODES.iter().enumerate() {
                                        let on = self.arp_mode == a_i;
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(*a_name)
                                                    .monospace()
                                                    .size(8.6)
                                                    .color(if on { NEON_MAGENTA } else { TEXT_MUTED }),
                                            )
                                            .clicked()
                                        {
                                            self.arp_mode = a_i;
                                            eng_dirty = true;
                                        }
                                    }
                                });
                                ui.add_space(3.0);
                                let mut p_updates: Vec<(u32, u32, f32)> = Vec::new();
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    for (node, p, lbl) in [
                                        (1u32, 0u32, "COLOR"),
                                        (1, 1, "FLT"),
                                        (1, 2, "DECAY"),
                                        (2, 0, "CHRD LVL"),
                                        (2, 1, "SPREAD"),
                                        (0, 1, "SWING"),
                                    ] {
                                        let mut v = self.bank.pages[node as usize].slots[p as usize].value;
                                        ui.label(RichText::new(lbl).monospace().size(8.6).color(TEXT_MUTED));
                                        if ui
                                            .add_sized(
                                                Vec2::new(58.0, 14.0),
                                                egui::Slider::new(&mut v, 0.0..=1.0).show_value(false),
                                            )
                                            .changed()
                                        {
                                            p_updates.push((node, p, v));
                                        }
                                    }
                                });
                                for (node, p, v) in p_updates {
                                    self.dispatch_command(ControlCommand::SetNodeParam {
                                        node: NodeId(node),
                                        param: p,
                                        value: v,
                                    });
                                    self.sync_anchor_manual_edits();
                                }
                            });

                            if eng_dirty {
                                self.sync_sequencer_and_engines();
                                self.sync_anchor_manual_edits();
                            }
                            if mel_dirty {
                                self.user_melody_ui = self.melody_bars[0];
                                self.sync_multibar_to_rt();
                            }
                            if let Some(m) = audition_note {
                                self.pad_hold_timer = 0.18;
                                self.trigger_live_note(m, false);
                            }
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
                            let mut pad_clicked: Option<u8> = None;
                            let pointer_down = ui.input(|i| i.pointer.primary_down());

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
                                            .small_button(RichText::new("FM-1 MAP").monospace().size(9.0).color(NEON_CYAN))
                                            .on_hover_text("Charger le profil MIDI CC M-VAVE FM-1")
                                            .clicked()
                                        {
                                            self.midi_learn_map = MidiLearnMap::fm1_default();
                                            let _ = self.midi_learn_map.save_midi_learn();
                                            self.midi_learn_armed = None;
                                            self.set_toast("FM-1 MAP LOADED");
                                        }
                                        if ui
                                            .small_button(RichText::new("CLR CC").monospace().size(9.0).color(TEXT_MUTED))
                                            .on_hover_text("Effacer tous les mappings MIDI Learn")
                                            .clicked()
                                        {
                                            self.midi_learn_map.clear();
                                            let _ = self.midi_learn_map.save_midi_learn();
                                            self.midi_learn_armed = None;
                                            self.set_toast("MIDI CC CLEARED");
                                        }
                                        if let Some(armed) = self.midi_learn_armed {
                                            ui.label(
                                                RichText::new(format!("LEARN {}...", armed.label()))
                                                    .monospace()
                                                    .strong()
                                                    .size(9.5)
                                                    .color(AMBER_GOLD),
                                            );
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
                                        if !self.kernel.playing {
                                            ui.separator();
                                            ui.label(
                                                RichText::new("STOPPED (SPACE TO PLAY)")
                                                    .monospace()
                                                    .strong()
                                                    .size(9.0)
                                                    .color(AMBER_GOLD),
                                            );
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
                                                    .sense(egui::Sense::click_and_drag())
                                                    .min_size(Vec2::new(pad_w, 46.0)),
                                                );
                                                if resp.is_pointer_button_down_on()
                                                    || (resp.hovered() && pointer_down)
                                                {
                                                    pad_down = Some(midi);
                                                } else if resp.clicked() {
                                                    pad_clicked = Some(midi);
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
                                if self.pad_mouse_held != Some(m) {
                                    self.pad_mouse_held = Some(m);
                                    self.pad_hold_timer = 0.0;
                                    self.trigger_live_note(m, true);
                                }
                            } else if let Some(m) = pad_clicked {
                                self.pad_mouse_held = None;
                                self.pad_hold_timer = 0.22;
                                self.trigger_live_note(m, true);
                            } else if self.pad_mouse_held.take().is_some() {
                                self.pad_hold_timer = self.pad_hold_timer.max(0.10);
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
                                                self.view_tab == MainViewTab::Euclid,
                                                RichText::new("EUCLID")
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(AMBER_GOLD),
                                            )
                                            .on_hover_text(
                                                "Ouvrir le radar circulaire Euclidien (mode ALL empilé + par piste)",
                                            )
                                            .clicked()
                                        {
                                            self.view_tab = MainViewTab::Euclid;
                                        }
                                    });

                                    ui.add_space(6.0);
                                    self.draw_pattern_bars_strip(ui, "seq");
                                    ui.add_space(4.0);
                                    let seq_bar = self.edit_bar.min((self.pattern_bars.clamp(1, 4) - 1) as usize);
                                    let seq_playing_bar = (self.last_telem.bar_index as usize)
                                        % (self.pattern_bars.clamp(1, 4) as usize);
                                    let seq_playhead_here =
                                        self.kernel.playing && seq_playing_bar == seq_bar;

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
                                    let mut grid_edited = false;

                                    egui::Grid::new("drum_seq_7track_grid")
                                        .num_columns(2)
                                        .spacing([8.0, 4.0])
                                        .show(ui, |ui| {
                                            let rows: [(&str, Color32, &mut u16); 3] = [
                                                ("SYN KICK", NEON_MAGENTA, &mut self.kick_bars[seq_bar]),
                                                ("SYN SNARE", AMBER_GOLD, &mut self.snare_bars[seq_bar]),
                                                ("SYN HATS", NEON_CYAN, &mut self.hat_bars[seq_bar]),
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
                                                        let is_playhead =
                                                            seq_playhead_here && s == cur_step;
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
                                                            grid_edited = true;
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
                                                let mask = &mut self.sample_bars[slot][seq_bar];
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.0;
                                                    for s in 0..step_count {
                                                        let bit = 1u16 << s;
                                                        let active = (*mask & bit) != 0;
                                                        let is_playhead =
                                                            seq_playhead_here && s == cur_step;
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
                                                            grid_edited = true;
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                        });
                                    if grid_edited {
                                        if self.pattern_bars == 1 {
                                            self.kick_bars = [self.kick_bars[0]; 4];
                                            self.snare_bars = [self.snare_bars[0]; 4];
                                            self.hat_bars = [self.hat_bars[0]; 4];
                                            for s in 0..MAX_SAMPLE_SLOTS {
                                                self.sample_bars[s] = [self.sample_bars[s][0]; 4];
                                            }
                                        }
                                        self.sync_multibar_to_rt();
                                    }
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
                        MainViewTab::Euclid => {
                            let bar_steps = if self.meter_7_8 { 14u8 } else { 16u8 };
                            let pat_bars = self.pattern_bars.clamp(1, 4) as usize;
                            let playing_bar = (self.last_telem.bar_index as usize) % pat_bars;
                            if self.follow_bar && self.kernel.playing {
                                self.edit_bar = playing_bar;
                            }
                            let eb = self.edit_bar.min(pat_bars - 1);
                            let playhead_here = self.kernel.playing && playing_bar == eb;
                            let cur_step = (self.last_telem.step_16 as usize) % (bar_steps as usize);
                            let mut lead_mask = 0u16;
                            for s in 0..(bar_steps as usize) {
                                if self.melody_bars[eb][s] >= 24 {
                                    lead_mask |= 1u16 << s;
                                }
                            }
                            if lead_mask == 0 {
                                let ls = self.euclid_steps[3].clamp(2, 16);
                                let lh = self.euclid_hits[3].min(ls);
                                let lr = self.euclid_rot[3] % ls;
                                lead_mask = euclidean_mask(lh, ls, lr);
                            }

                            let c_kick = Color32::from_rgb(76, 152, 255);
                            let c_snare = Color32::from_rgb(176, 118, 255);
                            let c_hat = NEON_MINT;
                            let c_lead = AMBER_GOLD;
                            let c_s1 = NEON_CYAN;
                            let c_s2 = Color32::from_rgb(255, 130, 110);
                            let c_s3 = Color32::from_rgb(255, 185, 80);
                            let c_s4 = Color32::from_rgb(190, 145, 255);
                            let e_tracks: [(usize, &str, Color32); 8] = [
                                (0, "KICK", c_kick),
                                (1, "SNARE", c_snare),
                                (2, "HATS", c_hat),
                                (3, "LEAD", c_lead),
                                (4, "S1", c_s1),
                                (5, "S2", c_s2),
                                (6, "S3", c_s3),
                                (7, "S4", c_s4),
                            ];
                            let live_masks: [u16; 8] = [
                                self.kick_bars[eb],
                                self.snare_bars[eb],
                                self.hat_bars[eb],
                                lead_mask,
                                self.sample_bars[0][eb],
                                self.sample_bars[1][eb],
                                self.sample_bars[2][eb],
                                self.sample_bars[3][eb],
                            ];

                            let mut euclid_apply: Option<usize> = None;
                            let mut euclid_do_all = false;
                            let mut euclid_do_rot_dir: Option<i8> = None;
                            let mut euclid_do_rnd = false;
                            let mut groove_preset_pick: Option<&'static str> = None;
                            let mut toggle_matrix_step: Option<(usize, usize)> = None;

                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(7, 11, 16))
                                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(28, 54, 68)))
                                .show(ui, |ui| {
                                    // Top Track Selector Bar (ALL STACK + 8 individual tracks)
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let all_col = if self.euclid_view_all {
                                            Color32::WHITE
                                        } else {
                                            TEXT_MUTED
                                        };
                                        if ui
                                            .selectable_label(
                                                self.euclid_view_all,
                                                RichText::new("ALL (STACK)")
                                                    .monospace()
                                                    .strong()
                                                    .size(9.5)
                                                    .color(all_col),
                                            )
                                            .clicked()
                                        {
                                            self.euclid_view_all = true;
                                        }
                                        ui.separator();
                                        for &(t_idx, lbl, col) in &e_tracks {
                                            let is_active = !self.euclid_view_all
                                                && self.euclid_selected == t_idx;
                                            let has_hits = live_masks[t_idx] != 0;
                                            let tc = if is_active {
                                                col
                                            } else if has_hits || t_idx < 4 {
                                                Color32::from_rgba_unmultiplied(
                                                    col.r(),
                                                    col.g(),
                                                    col.b(),
                                                    185,
                                                )
                                            } else {
                                                TEXT_MUTED
                                            };
                                            if ui
                                                .selectable_label(
                                                    is_active,
                                                    RichText::new(lbl)
                                                        .monospace()
                                                        .strong()
                                                        .size(9.5)
                                                        .color(tc),
                                                )
                                                .clicked()
                                            {
                                                self.euclid_view_all = false;
                                                self.euclid_selected = t_idx;
                                            }
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{:.0} BPM | {}",
                                                        self.kernel.bpm,
                                                        if self.meter_7_8 { "7/8" } else { "4/4" }
                                                    ))
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(TEXT_MUTED),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(3.0);
                                    self.draw_pattern_bars_strip(ui, "euc");
                                    ui.add_space(4.0);

                                    // Main Split: Glowing Radar Clock (Left) + Global/Track Controls (Right)
                                    let sel = self.euclid_selected.min(7);
                                    let mut radar_layers: Vec<EuclidLayer<'_>> = Vec::with_capacity(8);
                                    let radar_steps = if self.euclid_view_all {
                                        for &(t_idx, lbl, col) in &e_tracks {
                                            let m = live_masks[t_idx];
                                            if m == 0 {
                                                continue;
                                            }
                                            // Deduplicate acoustic mirror WAV layers (Metal/Rock S1..S3 == Kick/Snare/Hats)
                                            if t_idx >= 4
                                                && (m == self.kick_bars[eb]
                                                    || m == self.snare_bars[eb]
                                                    || m == self.hat_bars[eb])
                                            {
                                                continue;
                                            }
                                            radar_layers.push(EuclidLayer {
                                                name: lbl,
                                                mask: m,
                                                steps: bar_steps,
                                                color: col,
                                                prominent: true,
                                            });
                                        }
                                        bar_steps
                                    } else {
                                        let sel_steps = self.euclid_steps[sel].clamp(2, 16);
                                        if sel_steps == bar_steps {
                                            for &(t_idx, lbl, col) in &e_tracks {
                                                if t_idx != sel && live_masks[t_idx] != 0 {
                                                    radar_layers.push(EuclidLayer {
                                                        name: lbl,
                                                        mask: live_masks[t_idx],
                                                        steps: bar_steps,
                                                        color: col,
                                                        prominent: false,
                                                    });
                                                }
                                            }
                                        }
                                        let (_, sel_lbl, sel_col) = e_tracks[sel];
                                        let disp_mask = if sel_steps == bar_steps {
                                            live_masks[sel]
                                        } else {
                                            euclidean_mask(
                                                self.euclid_hits[sel].min(sel_steps),
                                                sel_steps,
                                                self.euclid_rot[sel] % sel_steps,
                                            )
                                        };
                                        radar_layers.push(EuclidLayer {
                                            name: sel_lbl,
                                            mask: disp_mask,
                                            steps: sel_steps,
                                            color: sel_col,
                                            prominent: true,
                                        });
                                        sel_steps
                                    };

                                    ui.horizontal_top(|ui| {
                                        let radar_size = 202.0;
                                        let clicked_step = draw_euclid_stack_radar(
                                            ui,
                                            radar_size,
                                            radar_steps,
                                            &radar_layers,
                                            cur_step,
                                            self.last_telem.beat_phase,
                                            playhead_here,
                                        );
                                        if let Some(step_i) = clicked_step
                                            && !self.euclid_view_all
                                            && radar_steps == bar_steps
                                        {
                                            toggle_matrix_step = Some((sel, step_i));
                                        }

                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            // Header showing target & M-VAVE FM-1 knob mapping
                                            let sel_hdr = if self.euclid_view_all {
                                                "ALL (STACK) // FM-1 K1-K4".to_string()
                                            } else {
                                                let (_, sname, _) = e_tracks[sel];
                                                let sl = self.euclid_steps[sel].clamp(2, 16);
                                                let sh = self.euclid_hits[sel].min(sl);
                                                let sr = self.euclid_rot[sel] % sl;
                                                format!(
                                                    "{sname} // E({sh},{sl})+{sr} · FM-1 K1-K4"
                                                )
                                            };
                                            let hdr_col = if self.euclid_view_all {
                                                NEON_CYAN
                                            } else {
                                                e_tracks[sel].2
                                            };
                                            ui.label(
                                                RichText::new(sel_hdr)
                                                    .monospace()
                                                    .strong()
                                                    .size(9.2)
                                                    .color(hdr_col),
                                            );
                                            ui.add_space(4.0);

                                            // 4 M-VAVE FM-1 ready Rotary Knobs (E1..E4)
                                            let mut clear_req = false;
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if self.euclid_view_all {
                                                    let first_s = self.euclid_steps[0].clamp(2, 16);
                                                    let mixed = self
                                                        .euclid_steps
                                                        .iter()
                                                        .take(4)
                                                        .any(|&s| s.clamp(2, 16) != first_s);
                                                    let mut st_v = (first_s - 2) as f32 / 14.0;
                                                    let st_txt = if mixed {
                                                        "POLY".to_string()
                                                    } else {
                                                        format!("{first_s} ST")
                                                    };
                                                    if draw_euclid_knob(
                                                        ui,
                                                        1,
                                                        "STEPS",
                                                        &st_txt,
                                                        &mut st_v,
                                                        1.0,
                                                        NEON_CYAN,
                                                    ) {
                                                        let new_s =
                                                            (2.0 + st_v * 14.0).round() as u8;
                                                        for t in 0..8 {
                                                            if self.euclid_track_targeted(t) {
                                                                self.euclid_steps[t] = new_s;
                                                                self.euclid_hits[t] =
                                                                    self.euclid_hits[t].min(new_s);
                                                                self.apply_euclid_track(t);
                                                            }
                                                        }
                                                    }

                                                    let mut den_v = self.euclid_all_density;
                                                    let den_txt =
                                                        format!("{:.0}%", den_v * 100.0);
                                                    if draw_euclid_knob(
                                                        ui,
                                                        2,
                                                        "DENS",
                                                        &den_txt,
                                                        &mut den_v,
                                                        0.45,
                                                        NEON_MINT,
                                                    ) {
                                                        self.euclid_all_density = den_v;
                                                        const RANGES: [(u8, u8); 8] = [
                                                            (1, 6),
                                                            (1, 5),
                                                            (2, 14),
                                                            (2, 10),
                                                            (1, 5),
                                                            (1, 4),
                                                            (1, 5),
                                                            (1, 4),
                                                        ];
                                                        for (t, &(lo, hi)) in
                                                            RANGES.iter().enumerate()
                                                        {
                                                            if self.euclid_track_targeted(t) {
                                                                let max_s =
                                                                    self.euclid_steps[t].clamp(2, 16);
                                                                let hits = (lo as f32
                                                                    + den_v
                                                                        * (hi.saturating_sub(lo))
                                                                            as f32)
                                                                    .round()
                                                                    as u8;
                                                                self.euclid_hits[t] =
                                                                    hits.min(max_s);
                                                                self.apply_euclid_track(t);
                                                            }
                                                        }
                                                    }

                                                    let mut ph_v =
                                                        self.euclid_all_phase as f32 / 15.0;
                                                    let ph_txt =
                                                        format!("+{}", self.euclid_all_phase);
                                                    if draw_euclid_knob(
                                                        ui,
                                                        3,
                                                        "PHASE",
                                                        &ph_txt,
                                                        &mut ph_v,
                                                        0.0,
                                                        AMBER_GOLD,
                                                    ) {
                                                        let next_p = (ph_v * 15.0).round() as u8;
                                                        if next_p != self.euclid_all_phase {
                                                            let delta = next_p as i8
                                                                - self.euclid_all_phase as i8;
                                                            self.euclid_all_phase = next_p;
                                                            self.rotate_euclid_all_dir(delta);
                                                        }
                                                    }

                                                    let first_p = self.euclid_prob[0].clamp(25, 100);
                                                    let mut pr_v = (first_p - 25) as f32 / 75.0;
                                                    let pr_txt = format!("{first_p}%");
                                                    if draw_euclid_knob(
                                                        ui,
                                                        4,
                                                        "PROB",
                                                        &pr_txt,
                                                        &mut pr_v,
                                                        1.0,
                                                        NEON_MAGENTA,
                                                    ) {
                                                        let snapped =
                                                            (((25.0 + pr_v * 75.0) / 5.0).round()
                                                                * 5.0)
                                                                .clamp(25.0, 100.0)
                                                                as u8;
                                                        if snapped != first_p {
                                                            for t in 0..8 {
                                                                if self.euclid_track_targeted(t) {
                                                                    self.euclid_prob[t] = snapped;
                                                                    self.apply_euclid_track(t);
                                                                }
                                                            }
                                                        }
                                                    }
                                                } else {
                                                    let (_, _, t_col) = e_tracks[sel];
                                                    let st_len =
                                                        self.euclid_steps[sel].clamp(2, 16);
                                                    let h = self.euclid_hits[sel].min(st_len);
                                                    let r = self.euclid_rot[sel] % st_len;
                                                    let p = self.euclid_prob[sel].clamp(25, 100);

                                                    let mut st_v = (st_len - 2) as f32 / 14.0;
                                                    if draw_euclid_knob(
                                                        ui,
                                                        1,
                                                        "STEPS",
                                                        &format!("{st_len} ST"),
                                                        &mut st_v,
                                                        1.0,
                                                        t_col,
                                                    ) {
                                                        let ns = (2.0 + st_v * 14.0).round() as u8;
                                                        if ns != st_len {
                                                            self.euclid_steps[sel] = ns;
                                                            self.euclid_hits[sel] = h.min(ns);
                                                            self.euclid_rot[sel] = r % ns;
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }

                                                    let mut h_v = h as f32 / st_len as f32;
                                                    if draw_euclid_knob(
                                                        ui,
                                                        2,
                                                        "HITS",
                                                        &format!("{h} HIT"),
                                                        &mut h_v,
                                                        0.25,
                                                        t_col,
                                                    ) {
                                                        let nh = (h_v * st_len as f32).round() as u8;
                                                        if nh != h {
                                                            self.euclid_hits[sel] = nh.min(st_len);
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }

                                                    let max_r = (st_len - 1).max(1) as f32;
                                                    let mut r_v = r as f32 / max_r;
                                                    if draw_euclid_knob(
                                                        ui,
                                                        3,
                                                        "ROT",
                                                        &format!("+{r}"),
                                                        &mut r_v,
                                                        0.0,
                                                        t_col,
                                                    ) {
                                                        let nr = (r_v * max_r).round() as u8;
                                                        if nr != r {
                                                            self.euclid_rot[sel] = nr % st_len;
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }

                                                    let mut p_v = (p - 25) as f32 / 75.0;
                                                    if draw_euclid_knob(
                                                        ui,
                                                        4,
                                                        "PROB",
                                                        &format!("{p}%"),
                                                        &mut p_v,
                                                        1.0,
                                                        t_col,
                                                    ) {
                                                        let np = (((25.0 + p_v * 75.0) / 5.0)
                                                            .round()
                                                            * 5.0)
                                                            .clamp(25.0, 100.0)
                                                            as u8;
                                                        if np != p {
                                                            self.euclid_prob[sel] = np;
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }
                                                }
                                            });

                                            ui.add_space(6.0);
                                            // Global Action Buttons
                                            let all_targeted =
                                                self.target_tracks.iter().all(|&t| t);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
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
                                                if ui
                                                    .small_button(
                                                        RichText::new("ROT-")
                                                            .monospace()
                                                            .size(8.8)
                                                            .color(NEON_CYAN),
                                                    )
                                                    .clicked()
                                                {
                                                    euclid_do_rot_dir = Some(-1);
                                                }
                                                if ui
                                                    .small_button(
                                                        RichText::new("ROT+")
                                                            .monospace()
                                                            .size(8.8)
                                                            .color(NEON_CYAN),
                                                    )
                                                    .clicked()
                                                {
                                                    euclid_do_rot_dir = Some(1);
                                                }
                                                if ui
                                                    .small_button(
                                                        RichText::new("CLEAR")
                                                            .monospace()
                                                            .size(8.8)
                                                            .color(ALERT_RED),
                                                    )
                                                    .clicked()
                                                {
                                                    clear_req = true;
                                                }
                                            });
                                            if clear_req {
                                                if self.euclid_view_all {
                                                    groove_preset_pick = Some("4/4 TECHNO");
                                                } else {
                                                    self.euclid_hits[sel] = 0;
                                                    euclid_apply = Some(sel);
                                                }
                                            }
                                            ui.add_space(5.0);

                                            // Preset Row: Groove Stacks in ALL mode, Classic Ratios in Single-Track mode
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 3.0;
                                                if self.euclid_view_all {
                                                    for glbl in [
                                                        "DNB 2-STEP",
                                                        "4/4 TECHNO",
                                                        "AFRO 3+5",
                                                        "HALF BREAK",
                                                        "7/8 GROOVE",
                                                        "POLYRHYTHM",
                                                    ] {
                                                        if ui
                                                            .small_button(
                                                                RichText::new(glbl)
                                                                    .monospace()
                                                                    .size(8.2)
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .clicked()
                                                        {
                                                            groove_preset_pick = Some(glbl);
                                                        }
                                                    }
                                                } else {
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
                                                                    .size(8.2)
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.euclid_steps[sel] = ps;
                                                            self.euclid_hits[sel] = ph;
                                                            self.euclid_rot[sel] = pr;
                                                            euclid_apply = Some(sel);
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                    });

                                    // Bottom Synchronized Linear Step Matrix (live groove bar below radar)
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new("LIVE GROOVE MATRIX (CLIC = TOGGLE)")
                                            .monospace()
                                            .size(8.5)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(2.0);
                                    let mat_pad_w =
                                        ((left_w - 86.0) / bar_steps as f32 - 3.0).clamp(12.0, 26.0);
                                    egui::Grid::new("euclid_live_matrix")
                                        .spacing([3.0, 3.0])
                                        .show(ui, |ui| {
                                            for &(t_idx, lbl, col) in &e_tracks {
                                                if t_idx >= 4
                                                    && live_masks[t_idx] == 0
                                                    && (self.euclid_view_all || sel != t_idx)
                                                {
                                                    continue;
                                                }
                                                let row_active =
                                                    self.euclid_view_all || sel == t_idx;
                                                ui.label(
                                                    RichText::new(format!("{lbl:<5}"))
                                                        .monospace()
                                                        .strong()
                                                        .size(8.5)
                                                        .color(if row_active {
                                                            col
                                                        } else {
                                                            TEXT_MUTED
                                                        }),
                                                );
                                                for s in 0..(bar_steps as usize) {
                                                    let on = (live_masks[t_idx] & (1u16 << s)) != 0;
                                                    let is_now = self.kernel.playing && s == cur_step;
                                                    let fill = if on && is_now {
                                                        Color32::WHITE
                                                    } else if on {
                                                        Color32::from_rgba_unmultiplied(
                                                            col.r(),
                                                            col.g(),
                                                            col.b(),
                                                            if row_active { 235 } else { 75 },
                                                        )
                                                    } else if is_now {
                                                        Color32::from_rgb(42, 60, 74)
                                                    } else if s.is_multiple_of(4) {
                                                        Color32::from_rgb(24, 34, 46)
                                                    } else {
                                                        Color32::from_rgb(16, 23, 31)
                                                    };
                                                    let (r_pad, r_resp) = ui.allocate_exact_size(
                                                        Vec2::new(mat_pad_w, 12.0),
                                                        egui::Sense::click(),
                                                    );
                                                    ui.painter().rect_filled(r_pad, 2.0, fill);
                                                    if r_resp.clicked() {
                                                        toggle_matrix_step = Some((t_idx, s));
                                                    }
                                                }
                                                ui.end_row();
                                            }
                                        });
                                });

                            if let Some(name) = groove_preset_pick {
                                self.apply_euclid_groove_stack(name);
                            }
                            if let Some(t_idx) = euclid_apply {
                                self.apply_euclid_track(t_idx);
                            }
                            if euclid_do_all {
                                self.apply_euclid_all();
                            }
                            if let Some(dir) = euclid_do_rot_dir {
                                self.rotate_euclid_all_dir(dir);
                            }
                            if euclid_do_rnd {
                                self.randomize_euclid_poly();
                            }
                            if let Some((t_idx, step_i)) = toggle_matrix_step {
                                let bit = 1u16 << step_i;
                                let target_b = self.edit_bar.min((self.pattern_bars.clamp(1, 4) - 1) as usize);
                                match t_idx {
                                    0 => {
                                        self.kick_bars[target_b] ^= bit;
                                        if self.pattern_bars == 1 {
                                            self.kick_bars = [self.kick_bars[0]; 4];
                                        }
                                        self.sync_kit_wav_masks_if_acoustic();
                                        self.sync_multibar_to_rt();
                                        self.sync_sequencer_and_engines();
                                    }
                                    1 => {
                                        self.snare_bars[target_b] ^= bit;
                                        if self.pattern_bars == 1 {
                                            self.snare_bars = [self.snare_bars[0]; 4];
                                        }
                                        self.sync_kit_wav_masks_if_acoustic();
                                        self.sync_multibar_to_rt();
                                        self.sync_sequencer_and_engines();
                                    }
                                    2 => {
                                        self.hat_bars[target_b] ^= bit;
                                        if self.pattern_bars == 1 {
                                            self.hat_bars = [self.hat_bars[0]; 4];
                                        }
                                        self.sync_kit_wav_masks_if_acoustic();
                                        self.sync_multibar_to_rt();
                                        self.sync_sequencer_and_engines();
                                    }
                                    3 => {
                                        if self.melody_bars[target_b][step_i] >= 24 {
                                            self.melody_bars[target_b][step_i] = 0;
                                        } else {
                                            let sc = self.scale_notes_12();
                                            self.melody_bars[target_b][step_i] = sc[step_i % 5];
                                        }
                                        let m_copy = self.melody_bars[target_b];
                                        self.commit_riff_notes(m_copy, "Euclid Click");
                                    }
                                    4..=7 => {
                                        let slot = t_idx - 4;
                                        if slot < MAX_SAMPLE_SLOTS {
                                            self.sample_bars[slot][target_b] ^= bit;
                                            if self.pattern_bars == 1 {
                                                self.sample_bars[slot] = [self.sample_bars[slot][0]; 4];
                                            }
                                            self.sync_multibar_to_rt();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        MainViewTab::Drones => {
                            let mut dirty = false;
                            let drone_violet = Color32::from_rgb(175, 145, 255);
                            let auto_root = self.drone_auto_root_semi();
                            let eff_root = self.drone.effective_root(auto_root);
                            let key_label = DRONE_KEY_NAMES[eff_root];
                            let iv_label = DRONE_INTERVALS[self.drone.interval.min(7)];

                            // Row 1: Master bar + Key sync + Morph time + Randomize + 8 Moods
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if ui
                                        .selectable_label(
                                            self.drone_enabled,
                                            RichText::new(if self.drone_enabled {
                                                "DRONE ON"
                                            } else {
                                                "DRONE OFF"
                                            })
                                            .monospace()
                                            .strong()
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
                                        dirty = true;
                                    }

                                    let is_auto = self.drone.manual_root.is_none();
                                    if ui
                                        .selectable_label(
                                            is_auto,
                                            RichText::new(if is_auto {
                                                format!("KEY: AUTO ({key_label})")
                                            } else {
                                                format!("KEY: {key_label} LOCK")
                                            })
                                            .monospace()
                                            .size(9.5)
                                            .color(if is_auto { NEON_CYAN } else { AMBER_GOLD }),
                                        )
                                        .on_hover_text("AUTO suit la tonalité du morceau ; cliquez pour verrouiller manuellement")
                                        .clicked()
                                    {
                                        self.drone.manual_root = if is_auto {
                                            Some(auto_root)
                                        } else {
                                            None
                                        };
                                        dirty = true;
                                    }
                                    if self.drone.manual_root.is_some() {
                                        egui::ComboBox::from_id_salt("drone_manual_root_cb")
                                            .width(48.0)
                                            .selected_text(
                                                RichText::new(key_label).monospace().size(9.5),
                                            )
                                            .show_ui(ui, |ui| {
                                                for (k_idx, kn) in
                                                    DRONE_KEY_NAMES.iter().enumerate()
                                                {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.drone.manual_root,
                                                            Some(k_idx),
                                                            *kn,
                                                        )
                                                        .clicked()
                                                    {
                                                        dirty = true;
                                                    }
                                                }
                                            });
                                    }

                                    ui.label(
                                        RichText::new(format!(
                                            "MORPH {:.2}s",
                                            self.drone.morph_seconds()
                                        ))
                                        .monospace()
                                        .size(9.0)
                                        .color(AMBER_GOLD),
                                    );
                                    if ui
                                        .add_sized(
                                            Vec2::new(72.0, 15.0),
                                            egui::Slider::new(
                                                &mut self.drone.morph_time,
                                                0.0..=1.0,
                                            )
                                            .show_value(false),
                                        )
                                        .on_hover_text("Temps de transition fluide lors des changements de mood, scène ou intervalle")
                                        .changed()
                                    {
                                        dirty = true;
                                    }

                                    if ui
                                        .small_button(
                                            RichText::new("RND")
                                                .monospace()
                                                .strong()
                                                .size(9.5)
                                                .color(AMBER_GOLD),
                                        )
                                        .on_hover_text("Générer un nouveau patch Dual-Drone musical")
                                        .clicked()
                                    {
                                        let seed = MutateRng::from_clock(
                                            self.last_telem.bar_index + 313,
                                        )
                                        .next_u64();
                                        let keep_root = self.drone.manual_root;
                                        let mut next_d =
                                            random_musical_drone(seed, self.drone.level);
                                        next_d.manual_root = keep_root;
                                        self.drone = next_d;
                                        self.drone_enabled = true;
                                        dirty = true;
                                        self.set_toast("NEW DRONE PATCH");
                                    }
                                });
                                ui.add_space(3.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (m_idx, mood) in DRONE_MOODS.iter().enumerate() {
                                        let active = self.drone_mood_idx == m_idx;
                                        if ui
                                            .selectable_label(
                                                active,
                                                RichText::new(mood.name)
                                                    .monospace()
                                                    .strong()
                                                    .size(8.8)
                                                    .color(if active {
                                                        drone_violet
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .on_hover_text(mood.hint)
                                            .clicked()
                                        {
                                            let keep_root = self.drone.manual_root;
                                            let keep_morph = self.drone.morph_time;
                                            self.drone = mood.params;
                                            self.drone.manual_root = keep_root;
                                            self.drone.morph_time = keep_morph;
                                            self.drone_mood_idx = m_idx;
                                            self.drone_enabled = true;
                                            dirty = true;
                                            self.set_toast(format!("DRONE: {}", mood.name));
                                        }
                                    }
                                });
                            });

                            ui.add_space(4.0);
                            // Row 2: Live Dual-Breath Visualizer + Dual-Drone Phosphor XY Pad
                            let eff = self.drone_auto.effective_params(&self.drone);
                            let drone_pad_w = (left_w * 0.36).clamp(195.0, 265.0);
                            let drone_vis_w = (left_w - drone_pad_w - 14.0).max(220.0);
                            ui.horizontal_top(|ui| {
                                draw_drone_visualizer(
                                    ui,
                                    DroneVisState {
                                        width: drone_vis_w,
                                        height: 136.0,
                                        enabled: self.drone_enabled,
                                        key_label,
                                        interval_label: iv_label,
                                        level: eff.level,
                                        wave: eff.wave,
                                        cutoff: eff.cutoff,
                                        reso: eff.reso,
                                        lfo_rate: eff.lfo_rate,
                                        lfo_depth: eff.lfo_depth,
                                        xmod: eff.xmod,
                                        swell_depth: eff.swell_depth,
                                        swell_beats: eff.swell_beats(),
                                        morph_sec: eff.morph_seconds(),
                                        time_sec: self.drone_vis_time,
                                        evolve_active: self.drone_auto.evolve_enabled,
                                        wander_active: self.drone_auto.wander_bars > 0,
                                        active_gestures: [
                                            self.drone_auto.gesture_active(0),
                                            self.drone_auto.gesture_active(1),
                                            self.drone_auto.gesture_active(2),
                                            self.drone_auto.gesture_active(3),
                                        ],
                                    },
                                );
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        for (mi, mlbl) in ["CUT/RES", "WAV/XMD", "DLY/REV"].iter().enumerate() {
                                            let on = self.drone_xy_mode == mi;
                                            if ui
                                                .selectable_label(
                                                    on,
                                                    RichText::new(*mlbl)
                                                        .monospace()
                                                        .size(8.4)
                                                        .color(if on { drone_violet } else { TEXT_MUTED }),
                                                )
                                                .clicked()
                                            {
                                                self.drone_xy_mode = mi;
                                            }
                                        }
                                    });
                                    let (mut dx, mut dy, eff_xy, tl, br, xt, yt, def_xy) =
                                        match self.drone_xy_mode {
                                            1 => (
                                                self.drone.wave,
                                                self.drone.xmod,
                                                (eff.wave, eff.xmod),
                                                "XMOD HARMONIC",
                                                "WAVE MORPH",
                                                "WAV",
                                                "XMD",
                                                (0.28, 0.14),
                                            ),
                                            2 => (
                                                self.drone.delay_send,
                                                self.drone.rev_send,
                                                (eff.delay_send, eff.rev_send),
                                                "REVERB HALL",
                                                "ECHO SEND",
                                                "DLY",
                                                "REV",
                                                (0.32, 0.56),
                                            ),
                                            _ => (
                                                self.drone.cutoff,
                                                self.drone.reso,
                                                (eff.cutoff, eff.reso),
                                                "RESONANCE",
                                                "CUTOFF OPEN",
                                                "CUT",
                                                "RES",
                                                (0.42, 0.24),
                                            ),
                                        };
                                    let dspec = XyPadSpec {
                                        width: drone_pad_w,
                                        height: 116.0,
                                        top_left: tl,
                                        bottom_right: br,
                                        x_tag: xt,
                                        y_tag: yt,
                                        accent: drone_violet,
                                        y_accent: NEON_MINT,
                                        default_xy: def_xy,
                                        drift_active: self.drone_auto.evolve_enabled,
                                        live_xy: if self.drone_auto.evolve_enabled {
                                            Some(eff_xy)
                                        } else {
                                            None
                                        },
                                        time_sec: self.drone_vis_time,
                                        center_cross: false,
                                    };
                                    if draw_phosphor_xy_pad(ui, &dspec, &mut dx, &mut dy) {
                                        match self.drone_xy_mode {
                                            1 => {
                                                self.drone.wave = dx;
                                                self.drone.xmod = dy;
                                            }
                                            2 => {
                                                self.drone.delay_send = dx;
                                                self.drone.rev_send = dy;
                                            }
                                            _ => {
                                                self.drone.cutoff = dx;
                                                self.drone.reso = dy;
                                            }
                                        }
                                        self.drone_enabled = true;
                                        dirty = true;
                                    }
                                });
                            });

                            ui.add_space(4.0);
                            // Row 3: 3 organized tactile knob banks
                            ui.group(|ui| {
                                ui.label(
                                    RichText::new("VOICE & VOICING")
                                        .monospace()
                                        .strong()
                                        .size(9.0)
                                        .color(AMBER_GOLD),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    let lvl_t = format!("{:.0}%", self.drone.level * 100.0);
                                    let wav_t = if self.drone.wave < 0.25 {
                                        "SIN"
                                    } else if self.drone.wave < 0.55 {
                                        "TRI"
                                    } else if self.drone.wave < 0.82 {
                                        "SAW"
                                    } else {
                                        "PLS"
                                    };
                                    let sub_t = format!("{:.0}%", self.drone.sub * 100.0);
                                    let det_t = format!("{:.0}c", self.drone.detune * 35.0);
                                    if draw_euclid_knob(ui, 1, "LEVEL", &lvl_t, &mut self.drone.level, 0.58, drone_violet) {
                                        if self.drone.level > 0.02 {
                                            self.drone_enabled = true;
                                        }
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 2, "WAVE", wav_t, &mut self.drone.wave, 0.45, AMBER_GOLD) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 3, "SUB OCT", &sub_t, &mut self.drone.sub, 0.30, NEON_CYAN) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 4, "DETUNE", &det_t, &mut self.drone.detune, 0.34, NEON_MINT) {
                                        dirty = true;
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (iv_i, iv_name) in DRONE_INTERVALS.iter().enumerate() {
                                        let active = self.drone.interval == iv_i;
                                        if ui
                                            .selectable_label(
                                                active,
                                                RichText::new(*iv_name)
                                                    .monospace()
                                                    .size(8.8)
                                                    .color(if active {
                                                        AMBER_GOLD
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .clicked()
                                        {
                                            self.drone.interval = iv_i;
                                            dirty = true;
                                        }
                                    }
                                });
                            });

                            ui.add_space(3.0);
                            ui.group(|ui| {
                                ui.label(
                                    RichText::new("FILTER, BREATH & LYRA MOD")
                                        .monospace()
                                        .strong()
                                        .size(9.0)
                                        .color(NEON_CYAN),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    let cut_hz = 130.0 * (self.drone.cutoff * 5.20).exp2();
                                    let cut_t = if cut_hz >= 1000.0 {
                                        format!("{:.1}k", cut_hz / 1000.0)
                                    } else {
                                        format!("{cut_hz:.0}Hz")
                                    };
                                    let res_t = format!("{:.0}%", self.drone.reso * 100.0);
                                    let xmd_t = format!("{:.0}%", self.drone.xmod * 100.0);
                                    let nzr_t = format!("{:.0}%", self.drone.noise * 100.0);
                                    if draw_euclid_knob(ui, 1, "CUTOFF", &cut_t, &mut self.drone.cutoff, 0.44, NEON_CYAN) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 2, "RESO", &res_t, &mut self.drone.reso, 0.22, NEON_CYAN) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 3, "X-MOD", &xmd_t, &mut self.drone.xmod, 0.08, NEON_MAGENTA) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 4, "AIR/NOZ", &nzr_t, &mut self.drone.noise, 0.08, TEXT_MUTED) {
                                        dirty = true;
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    let lhz = self.drone.lfo_hz();
                                    let lrt_t = if lhz < 0.1 {
                                        format!("{:.0}s", 1.0 / lhz)
                                    } else {
                                        format!("{lhz:.2}Hz")
                                    };
                                    let ldp_t = format!("{:.0}%", self.drone.lfo_depth * 100.0);
                                    let drf_t = format!("{:.0}%", self.drone.drift * 100.0);
                                    let swd_t = format!("{:.0}%", self.drone.swell_depth * 100.0);
                                    if draw_euclid_knob(ui, 5, "BREATH RT", &lrt_t, &mut self.drone.lfo_rate, 0.20, drone_violet) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 6, "BREATH DP", &ldp_t, &mut self.drone.lfo_depth, 0.48, drone_violet) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 7, "DRIFT/AGE", &drf_t, &mut self.drone.drift, 0.28, AMBER_GOLD) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 8, "SWELL DP", &swd_t, &mut self.drone.swell_depth, 0.22, NEON_MINT) {
                                        dirty = true;
                                    }
                                });
                            });

                            ui.add_space(3.0);
                            ui.group(|ui| {
                                ui.label(
                                    RichText::new("DRONE FX & SPACE SENDS")
                                        .monospace()
                                        .strong()
                                        .size(9.0)
                                        .color(NEON_MINT),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    let swb = self.drone.swell_beats();
                                    let swr_t = if swb >= 4.0 {
                                        format!("{:.0}B", swb / 4.0)
                                    } else {
                                        format!("{swb:.1}bt")
                                    };
                                    let drv_t = format!("{:.0}%", self.drone.drive * 100.0);
                                    let dly_t = format!("{:.0}%", self.drone.delay_send * 100.0);
                                    let rev_t = format!("{:.0}%", self.drone.rev_send * 100.0);
                                    if draw_euclid_knob(ui, 1, "SWELL RT", &swr_t, &mut self.drone.swell_rate, 0.20, NEON_MINT) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 2, "DRIVE", &drv_t, &mut self.drone.drive, 0.08, ALERT_RED) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 3, "DLY SEND", &dly_t, &mut self.drone.delay_send, 0.24, NEON_CYAN) {
                                        dirty = true;
                                    }
                                    if draw_euclid_knob(ui, 4, "REV SEND", &rev_t, &mut self.drone.rev_send, 0.68, drone_violet) {
                                        dirty = true;
                                    }
                                });
                            });

                            ui.add_space(3.0);
                            // Row 4: Automations, Smooth Scene Transitions & Niagara Gestures
                            ui.group(|ui| {
                                ui.label(
                                    RichText::new("AUTOMATIONS, TRANSITIONS & GESTURES")
                                        .monospace()
                                        .strong()
                                        .size(9.0)
                                        .color(NEON_MAGENTA),
                                );
                                // Auto-Evolve + targets
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    if ui
                                        .selectable_label(
                                            self.drone_auto.evolve_enabled,
                                            RichText::new("AUTO-EVOLVE")
                                                .monospace()
                                                .strong()
                                                .size(9.0)
                                                .color(if self.drone_auto.evolve_enabled {
                                                    NEON_MINT
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .clicked()
                                    {
                                        self.drone_auto.evolve_enabled =
                                            !self.drone_auto.evolve_enabled;
                                        dirty = true;
                                    }
                                    ui.label(RichText::new("D").monospace().size(8.5).color(TEXT_MUTED));
                                    if ui
                                        .add_sized(
                                            Vec2::new(56.0, 14.0),
                                            egui::Slider::new(
                                                &mut self.drone_auto.evolve_depth,
                                                0.0..=1.0,
                                            )
                                            .show_value(false),
                                        )
                                        .changed()
                                    {
                                        dirty = true;
                                    }
                                    ui.label(RichText::new("S").monospace().size(8.5).color(TEXT_MUTED));
                                    if ui
                                        .add_sized(
                                            Vec2::new(56.0, 14.0),
                                            egui::Slider::new(
                                                &mut self.drone_auto.evolve_speed,
                                                0.0..=1.0,
                                            )
                                            .show_value(false),
                                        )
                                        .changed()
                                    {
                                        dirty = true;
                                    }
                                    for (t_i, t_name) in DRONE_EVOLVE_TARGETS.iter().enumerate() {
                                        let on = self.drone_auto.evolve_targets[t_i];
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(*t_name)
                                                    .monospace()
                                                    .size(8.5)
                                                    .color(if on { AMBER_GOLD } else { TEXT_MUTED }),
                                            )
                                            .clicked()
                                        {
                                            self.drone_auto.evolve_targets[t_i] = !on;
                                            dirty = true;
                                        }
                                    }
                                });
                                // Wander & Auto-Morph bar rates
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(RichText::new("WANDER:").monospace().size(8.8).color(TEXT_MUTED));
                                    for (bars, lbl) in [(0u64, "OFF"), (2, "2B"), (4, "4B"), (8, "8B")] {
                                        let on = self.drone_auto.wander_bars == bars;
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(lbl)
                                                    .monospace()
                                                    .size(8.8)
                                                    .color(if on { NEON_CYAN } else { TEXT_MUTED }),
                                            )
                                            .clicked()
                                        {
                                            self.drone_auto.wander_bars = bars;
                                        }
                                    }
                                    ui.separator();
                                    ui.label(RichText::new("AUTO-MORPH:").monospace().size(8.8).color(TEXT_MUTED));
                                    for (bars, lbl) in [(0u64, "OFF"), (4, "4B"), (8, "8B"), (16, "16B")] {
                                        let on = self.drone_auto.auto_morph_bars == bars;
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(lbl)
                                                    .monospace()
                                                    .size(8.8)
                                                    .color(if on { drone_violet } else { TEXT_MUTED }),
                                            )
                                            .clicked()
                                        {
                                            self.drone_auto.auto_morph_bars = bars;
                                        }
                                    }
                                });
                                // Scenes S1..S4 for smooth morph transitions
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(RichText::new("SCENES:").monospace().size(8.8).color(TEXT_MUTED));
                                    if ui
                                        .selectable_label(
                                            self.drone_auto.scene_store_mode,
                                            RichText::new("STORE")
                                                .monospace()
                                                .size(8.8)
                                                .color(if self.drone_auto.scene_store_mode {
                                                    ALERT_RED
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .on_hover_text("Activer pour mémoriser le drone courant dans S1..S4")
                                        .clicked()
                                    {
                                        self.drone_auto.scene_store_mode =
                                            !self.drone_auto.scene_store_mode;
                                    }
                                    let shift_down = ui.input(|i| i.modifiers.shift);
                                    for s_i in 0..4 {
                                        let has = self.drone_auto.scenes[s_i].is_some();
                                        let active = self.drone_auto.active_scene == Some(s_i);
                                        let lbl = if has {
                                            format!("S{}*", s_i + 1)
                                        } else {
                                            format!("S{}", s_i + 1)
                                        };
                                        if ui
                                            .selectable_label(
                                                active,
                                                RichText::new(lbl)
                                                    .monospace()
                                                    .strong()
                                                    .size(9.0)
                                                    .color(if active {
                                                        NEON_MINT
                                                    } else if has {
                                                        NEON_CYAN
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .on_hover_text("Clic : transition fluide (Morph) · Shift+clic ou STORE : sauvegarder")
                                            .clicked()
                                        {
                                            if self.drone_auto.scene_store_mode || shift_down {
                                                self.drone_auto.scenes[s_i] = Some(self.drone);
                                                self.drone_auto.active_scene = Some(s_i);
                                                self.drone_auto.scene_store_mode = false;
                                                self.set_toast(format!("DRONE S{} SAVED", s_i + 1));
                                            } else if let Some(saved_p) = self.drone_auto.scenes[s_i] {
                                                let keep_morph = self.drone.morph_time;
                                                self.drone = saved_p;
                                                self.drone.morph_time = keep_morph;
                                                self.drone_auto.active_scene = Some(s_i);
                                                self.drone_enabled = true;
                                                dirty = true;
                                                self.set_toast(format!(
                                                    "MORPH -> S{} ({:.1}s)",
                                                    s_i + 1,
                                                    self.drone.morph_seconds()
                                                ));
                                            }
                                        }
                                    }
                                });
                                // Niagara momentary / latched gestures
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new("GESTURES:").monospace().size(8.8).color(TEXT_MUTED));
                                    for (g_i, g_name) in DRONE_GESTURE_NAMES.iter().enumerate() {
                                        let latched = self.drone_auto.gestures_latched[g_i];
                                        let held = self.drone_auto.gestures_held[g_i];
                                        let on = latched || held;
                                        let resp = ui.add(
                                            egui::Button::new(
                                                RichText::new(if latched {
                                                    format!("{g_name} [L]")
                                                } else {
                                                    (*g_name).to_string()
                                                })
                                                .monospace()
                                                .strong()
                                                .size(9.0)
                                                .color(if on { Color32::BLACK } else { AMBER_GOLD }),
                                            )
                                            .fill(if on {
                                                AMBER_GOLD
                                            } else {
                                                PANEL_DARK
                                            }),
                                        );
                                        let now_held = resp.is_pointer_button_down_on();
                                        if now_held != self.drone_auto.gestures_held[g_i] {
                                            self.drone_auto.gestures_held[g_i] = now_held;
                                            dirty = true;
                                        }
                                        if resp.secondary_clicked() {
                                            self.drone_auto.gestures_latched[g_i] = !latched;
                                            dirty = true;
                                        }
                                        resp.on_hover_text(
                                            "Maintenir : geste momentané · Clic droit : verrouiller [L]",
                                        );
                                    }
                                });
                            });

                            if dirty {
                                self.sync_drone();
                            }
                        }
                        MainViewTab::Fx => {
                            let bus_names = ["MASTER", "LEAD / BASS", "CHORDS", "DRUMS", "SAMPLER"];
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new("STUDIO FX RACK").monospace().strong().size(10.0).color(AMBER_GOLD));
                                    for (bi, bname) in bus_names.iter().enumerate() {
                                        let active = self.fx_selected_bus == bi;
                                        let has_fx = if bi == 0 {
                                            self.fx_rack.iter().any(|&v| v > 0.02)
                                        } else {
                                            self.track_fx[bi - 1].is_active()
                                        };
                                        let lbl = if has_fx { format!("{bname}*") } else { (*bname).to_string() };
                                        if ui
                                            .selectable_label(
                                                active,
                                                RichText::new(lbl)
                                                    .monospace()
                                                    .strong()
                                                    .size(9.5)
                                                    .color(if active {
                                                        AMBER_GOLD
                                                    } else if has_fx {
                                                        NEON_MINT
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .clicked()
                                        {
                                            self.fx_selected_bus = bi;
                                        }
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button(RichText::new("DRONE FX ->").monospace().size(9.0).color(Color32::from_rgb(175, 145, 255))).clicked() {
                                            self.view_tab = MainViewTab::Drones;
                                        }
                                        if ui.small_button(RichText::new("RESET ALL").monospace().size(9.0).color(ALERT_RED)).clicked() {
                                            self.track_fx = [TrackFxParams::default(); 4];
                                            for b in 0..4 {
                                                self.sync_track_fx(b);
                                            }
                                            self.fx_rack = [0.0; 4];
                                            self.dj_filter = 0.0;
                                            let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(0.0));
                                            self.sync_fx_rack();
                                            self.set_toast("ALL FX RESET");
                                        }
                                    });
                                });
                                ui.add_space(3.0);
                                // Multi-Track Routing Selection + 6 Studio FX Presets
                                let fx_presets: [(&str, TrackFxParams); 6] = [
                                    ("CLEAN", TrackFxParams::default()),
                                    ("DUB ECHO", TrackFxParams { filter: 0.22, reso: 0.28, drive: 0.14, delay: 0.62, wet: 0.85, ..Default::default() }),
                                    ("LO-FI 12B", TrackFxParams { filter: 0.34, reso: 0.20, drive: 0.24, crush: 0.56, wet: 0.90, ..Default::default() }),
                                    ("ACID DRIVE", TrackFxParams { filter: 0.42, reso: 0.72, drive: 0.68, delay: 0.24, wet: 0.95, ..Default::default() }),
                                    ("PHASE WIDE", TrackFxParams { mod_fx: 0.76, delay: 0.28, filter: -0.14, wet: 0.88, ..Default::default() }),
                                    ("TRANCE GATE", TrackFxParams { gate: 0.82, delay: 0.44, mod_fx: 0.32, wet: 1.0, ..Default::default() }),
                                ];
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(RichText::new("MULTI:").monospace().size(8.8).color(TEXT_MUTED));
                                    for (ti, tlbl) in ["LEAD", "CHRD", "DRUM", "SMPL"].iter().enumerate() {
                                        let on = self.fx_multi_targets[ti];
                                        if ui
                                            .selectable_label(
                                                on,
                                                RichText::new(*tlbl)
                                                    .monospace()
                                                    .size(8.8)
                                                    .color(if on { NEON_CYAN } else { TEXT_MUTED }),
                                            )
                                            .clicked()
                                        {
                                            self.fx_multi_targets[ti] = !on;
                                        }
                                    }
                                    ui.separator();
                                    for (pname, pval) in fx_presets {
                                        if ui.small_button(RichText::new(pname).monospace().size(8.6).color(NEON_MINT)).clicked() {
                                            if self.fx_selected_bus == 0 {
                                                for ti in 0..4 {
                                                    if self.fx_multi_targets[ti] {
                                                        self.track_fx[ti] = pval;
                                                        self.sync_track_fx(ti);
                                                    }
                                                }
                                                self.set_toast(format!("MULTI FX: {pname}"));
                                            } else {
                                                let ti = self.fx_selected_bus - 1;
                                                self.track_fx[ti] = pval;
                                                self.sync_track_fx(ti);
                                                self.set_toast(format!("{} -> {pname}", bus_names[self.fx_selected_bus]));
                                            }
                                        }
                                    }
                                });
                            });

                            ui.add_space(6.0);
                            if self.fx_selected_bus == 0 {
                                // MASTER BUS (dub-space + FX Rack + DJ Perform + Kaoss XY Pad)
                                let fx_pad_w = (left_w * 0.36).clamp(195.0, 290.0);
                                ui.group(|ui| {
                                    ui.label(RichText::new("MASTER SPACE & RACK").monospace().strong().size(9.5).color(AMBER_GOLD));
                                    let mut m_cmds: Vec<(u32, f32)> = Vec::new();
                                    let mut r_dirty = false;
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                for (p_idx, lbl, col) in [
                                                    (0u32, "CUTOFF", NEON_CYAN),
                                                    (1, "RESO", NEON_CYAN),
                                                    (2, "DLY MIX", NEON_MINT),
                                                    (3, "REVERB", NEON_MINT),
                                                ] {
                                                    let mut v = self.bank.pages[4].slots[p_idx as usize].value;
                                                    let txt = format!("{:.0}%", v * 100.0);
                                                    if draw_euclid_knob(ui, p_idx as usize + 1, lbl, &txt, &mut v, 0.45, col) {
                                                        m_cmds.push((p_idx, v));
                                                    }
                                                }
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                for (ri, lbl, col) in [
                                                    (0usize, "DRIVE", ALERT_RED),
                                                    (1, "CHORUS", NEON_CYAN),
                                                    (2, "CRUSH", AMBER_GOLD),
                                                    (3, "PUMP", NEON_MAGENTA),
                                                ] {
                                                    let txt = format!("{:.0}%", self.fx_rack[ri] * 100.0);
                                                    if draw_euclid_knob(ui, ri + 5, lbl, &txt, &mut self.fx_rack[ri], 0.0, col) {
                                                        r_dirty = true;
                                                    }
                                                }
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(RichText::new("DJ HPF/LPF").monospace().size(9.5).color(NEON_CYAN));
                                                if ui.add_sized(Vec2::new(150.0, 18.0), egui::Slider::new(&mut self.dj_filter, -1.0..=1.0).fixed_decimals(2)).changed() {
                                                    let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
                                                }
                                                if ui.small_button("0").clicked() {
                                                    self.dj_filter = 0.0;
                                                    let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(0.0));
                                                }
                                                let ts_resp = ui.add(
                                                    egui::Button::new(RichText::new("TAPE STOP").monospace().size(9.5).color(if self.tape_stop_held { Color32::BLACK } else { ALERT_RED }))
                                                        .fill(if self.tape_stop_held { ALERT_RED } else { PANEL_DARK }),
                                                );
                                                let ts_down = ts_resp.is_pointer_button_down_on();
                                                if ts_down != self.tape_stop_held {
                                                    self.tape_stop_held = ts_down;
                                                    let _ = self.cmd_tx.push(AudioCommand::SetTapeStop(ts_down));
                                                }
                                            });
                                        });
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                for (mi, mlbl) in ["DJ FLT/SPC", "CUT/RESO", "DRV/CRUSH"].iter().enumerate() {
                                                    let on = self.fx_xy_mode == mi;
                                                    if ui
                                                        .selectable_label(
                                                            on,
                                                            RichText::new(*mlbl)
                                                                .monospace()
                                                                .size(8.2)
                                                                .color(if on { NEON_CYAN } else { TEXT_MUTED }),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.fx_xy_mode = mi;
                                                    }
                                                }
                                            });
                                            let (mut fx_x, mut fx_y, tl, br, xt, yt, def_xy, acc, y_acc, mid_c) =
                                                match self.fx_xy_mode {
                                                    1 => (
                                                        self.bank.pages[4].slots[0].value,
                                                        self.bank.pages[4].slots[1].value,
                                                        "RESONANCE",
                                                        "CUTOFF OPEN",
                                                        "CUT",
                                                        "RES",
                                                        (0.80, 0.25),
                                                        NEON_CYAN,
                                                        AMBER_GOLD,
                                                        false,
                                                    ),
                                                    2 => (
                                                        self.fx_rack[0],
                                                        self.fx_rack[2],
                                                        "LO-FI CRUSH",
                                                        "TAPE DRIVE",
                                                        "DRV",
                                                        "CRS",
                                                        (0.0, 0.0),
                                                        ALERT_RED,
                                                        AMBER_GOLD,
                                                        false,
                                                    ),
                                                    _ => (
                                                        (self.dj_filter + 1.0) * 0.5,
                                                        self.bank.pages[4].slots[3].value,
                                                        "REVERB / ECHO",
                                                        "LPF < 0 > HPF",
                                                        "FLT",
                                                        "SPC",
                                                        (0.5, 0.30),
                                                        NEON_CYAN,
                                                        NEON_MINT,
                                                        true,
                                                    ),
                                                };
                                            let fspec = XyPadSpec {
                                                width: fx_pad_w,
                                                height: 154.0,
                                                top_left: tl,
                                                bottom_right: br,
                                                x_tag: xt,
                                                y_tag: yt,
                                                accent: acc,
                                                y_accent: y_acc,
                                                default_xy: def_xy,
                                                drift_active: false,
                                                live_xy: None,
                                                time_sec: self.drone_vis_time,
                                                center_cross: mid_c,
                                            };
                                            if draw_phosphor_xy_pad(ui, &fspec, &mut fx_x, &mut fx_y) {
                                                match self.fx_xy_mode {
                                                    1 => {
                                                        m_cmds.push((0, fx_x));
                                                        m_cmds.push((1, fx_y));
                                                    }
                                                    2 => {
                                                        self.fx_rack[0] = fx_x;
                                                        self.fx_rack[2] = fx_y;
                                                        r_dirty = true;
                                                    }
                                                    _ => {
                                                        self.dj_filter = (fx_x * 2.0 - 1.0).clamp(-1.0, 1.0);
                                                        let _ = self.cmd_tx.push(AudioCommand::SetDjFilter(self.dj_filter));
                                                        m_cmds.push((3, fx_y));
                                                        m_cmds.push((2, (fx_y * 0.72).clamp(0.0, 1.0)));
                                                    }
                                                }
                                            }
                                        });
                                    });
                                    for (p_idx, v) in m_cmds {
                                        self.dispatch_command(ControlCommand::SetNodeParam {
                                            node: NodeId(4),
                                            param: p_idx,
                                            value: v,
                                        });
                                        self.sync_anchor_manual_edits();
                                    }
                                    if r_dirty {
                                        self.sync_fx_rack();
                                        self.sync_anchor_manual_edits();
                                    }
                                });
                            } else {
                                // PER-TRACK INSERT FX (LEAD / CHORDS / DRUMS / SAMPLER) + Kaoss XY Pad
                                let ti = self.fx_selected_bus - 1;
                                let mut fx = self.track_fx[ti];
                                let mut fx_dirty = false;
                                let mut apply_to_multi = false;
                                let fx_pad_w = (left_w * 0.36).clamp(195.0, 290.0);
                                ui.group(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(format!("INSERT FX // {}", bus_names[self.fx_selected_bus]))
                                                .monospace()
                                                .strong()
                                                .size(9.8)
                                                .color(NEON_CYAN),
                                        );
                                        if ui
                                            .selectable_label(
                                                fx.bypass,
                                                RichText::new(if fx.bypass { "BYPASSED" } else { "ACTIVE" })
                                                    .monospace()
                                                    .size(9.2)
                                                    .color(if fx.bypass { ALERT_RED } else { NEON_MINT }),
                                            )
                                            .clicked()
                                        {
                                            fx.bypass = !fx.bypass;
                                            fx_dirty = true;
                                        }
                                        if ui.small_button("RESET BUS").clicked() {
                                            fx = TrackFxParams::default();
                                            fx_dirty = true;
                                        }
                                        if ui.small_button(RichText::new("COPY -> MULTI").monospace().size(9.0).color(AMBER_GOLD)).clicked() {
                                            apply_to_multi = true;
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            let mut flt_norm = (fx.filter + 1.0) * 0.5;
                                            let flt_t = if fx.filter.abs() < 0.03 {
                                                "FLAT".to_string()
                                            } else if fx.filter < 0.0 {
                                                format!("HP {:.0}%", -fx.filter * 100.0)
                                            } else {
                                                format!("LP {:.0}%", fx.filter * 100.0)
                                            };
                                            ui.horizontal_wrapped(|ui| {
                                                if draw_euclid_knob(ui, 1, "FILTER", &flt_t, &mut flt_norm, 0.5, NEON_CYAN) {
                                                    fx.filter = (flt_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
                                                    fx_dirty = true;
                                                }
                                                let r_t = format!("{:.0}%", fx.reso * 100.0);
                                                if draw_euclid_knob(ui, 2, "RESO", &r_t, &mut fx.reso, 0.0, NEON_CYAN) {
                                                    fx_dirty = true;
                                                }
                                                let d_t = format!("{:.0}%", fx.drive * 100.0);
                                                if draw_euclid_knob(ui, 3, "DRIVE", &d_t, &mut fx.drive, 0.0, ALERT_RED) {
                                                    fx_dirty = true;
                                                }
                                                let m_t = format!("{:.0}%", fx.mod_fx * 100.0);
                                                if draw_euclid_knob(ui, 4, "MOD/CHOR", &m_t, &mut fx.mod_fx, 0.0, NEON_MINT) {
                                                    fx_dirty = true;
                                                }
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                let c_t = format!("{:.0}%", fx.crush * 100.0);
                                                if draw_euclid_knob(ui, 5, "CRUSH", &c_t, &mut fx.crush, 0.0, AMBER_GOLD) {
                                                    fx_dirty = true;
                                                }
                                                let e_t = format!("{:.0}%", fx.delay * 100.0);
                                                if draw_euclid_knob(ui, 6, "BPM ECHO", &e_t, &mut fx.delay, 0.0, NEON_CYAN) {
                                                    fx_dirty = true;
                                                }
                                                let g_t = format!("{:.0}%", fx.gate * 100.0);
                                                if draw_euclid_knob(ui, 7, "GATE", &g_t, &mut fx.gate, 0.0, NEON_MAGENTA) {
                                                    fx_dirty = true;
                                                }
                                                let w_t = format!("{:.0}%", fx.wet * 100.0);
                                                if draw_euclid_knob(ui, 8, "DRY/WET", &w_t, &mut fx.wet, 1.0, NEON_MINT) {
                                                    fx_dirty = true;
                                                }
                                            });
                                        });
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                for (mi, mlbl) in ["FLT/RESO", "DRV/CRUSH", "ECHO/GATE"].iter().enumerate() {
                                                    let on = self.fx_xy_mode == mi;
                                                    if ui
                                                        .selectable_label(
                                                            on,
                                                            RichText::new(*mlbl)
                                                                .monospace()
                                                                .size(8.2)
                                                                .color(if on { NEON_CYAN } else { TEXT_MUTED }),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.fx_xy_mode = mi;
                                                    }
                                                }
                                            });
                                            let (mut ix, mut iy, tl, br, xt, yt, def_xy, acc, y_acc, mid_c) =
                                                match self.fx_xy_mode {
                                                    1 => (
                                                        fx.drive,
                                                        fx.crush,
                                                        "BIT CRUSH",
                                                        "DRIVE SAT",
                                                        "DRV",
                                                        "CRS",
                                                        (0.0, 0.0),
                                                        ALERT_RED,
                                                        AMBER_GOLD,
                                                        false,
                                                    ),
                                                    2 => (
                                                        fx.delay,
                                                        fx.gate,
                                                        "TRANCE GATE",
                                                        "BPM ECHO",
                                                        "DLY",
                                                        "GAT",
                                                        (0.0, 0.0),
                                                        NEON_CYAN,
                                                        NEON_MAGENTA,
                                                        false,
                                                    ),
                                                    _ => (
                                                        (fx.filter + 1.0) * 0.5,
                                                        fx.reso,
                                                        "RESONANCE",
                                                        "HP < 0 > LP",
                                                        "FLT",
                                                        "RES",
                                                        (0.5, 0.0),
                                                        NEON_CYAN,
                                                        AMBER_GOLD,
                                                        true,
                                                    ),
                                                };
                                            let ispec = XyPadSpec {
                                                width: fx_pad_w,
                                                height: 148.0,
                                                top_left: tl,
                                                bottom_right: br,
                                                x_tag: xt,
                                                y_tag: yt,
                                                accent: acc,
                                                y_accent: y_acc,
                                                default_xy: def_xy,
                                                drift_active: false,
                                                live_xy: None,
                                                time_sec: self.drone_vis_time,
                                                center_cross: mid_c,
                                            };
                                            if draw_phosphor_xy_pad(ui, &ispec, &mut ix, &mut iy) {
                                                match self.fx_xy_mode {
                                                    1 => {
                                                        fx.drive = ix;
                                                        fx.crush = iy;
                                                    }
                                                    2 => {
                                                        fx.delay = ix;
                                                        fx.gate = iy;
                                                    }
                                                    _ => {
                                                        fx.filter = (ix * 2.0 - 1.0).clamp(-1.0, 1.0);
                                                        fx.reso = iy;
                                                    }
                                                }
                                                fx_dirty = true;
                                            }
                                        });
                                    });
                                });
                                if fx_dirty {
                                    self.track_fx[ti] = fx;
                                    self.sync_track_fx(ti);
                                }
                                if apply_to_multi {
                                    for m_i in 0..4 {
                                        if self.fx_multi_targets[m_i] {
                                            self.track_fx[m_i] = fx;
                                            self.sync_track_fx(m_i);
                                        }
                                    }
                                    self.set_toast("FX COPIED TO MULTI");
                                }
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
                                    let mut lab_note_clicked: Option<u8> = None;
                                    let lab_ptr_down = ui.input(|i| i.pointer.primary_down());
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
                                            let resp = ui.add(
                                                egui::Button::new(
                                                    RichText::new(Self::midi_note_name(m))
                                                        .monospace()
                                                        .size(9.5),
                                                )
                                                .small()
                                                .sense(egui::Sense::click_and_drag()),
                                            );
                                            if resp.is_pointer_button_down_on()
                                                || (resp.hovered() && lab_ptr_down)
                                            {
                                                lab_note_down = Some(m);
                                            } else if resp.clicked() {
                                                lab_note_clicked = Some(m);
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
                                        if self.pad_mouse_held != Some(m) {
                                            self.pad_mouse_held = Some(m);
                                            self.pad_hold_timer = 0.0;
                                            self.trigger_live_note(m, false);
                                        }
                                    } else if let Some(m) = lab_note_clicked {
                                        self.pad_mouse_held = None;
                                        self.pad_hold_timer = 0.22;
                                        self.trigger_live_note(m, false);
                                    } else if self.pad_mouse_held.take().is_some() {
                                        self.pad_hold_timer = self.pad_hold_timer.max(0.10);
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
                                    // Pad XY organique agrandi + 4 cibles + Dérive vivante + Génétique Sound Design
                                    let mut xy_changed = false;
                                    let mut lab_flavor: Option<usize> = None;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(RichText::new("XY TARGET:").monospace().size(8.6).color(TEXT_MUTED));
                                        for (mi, mlbl) in [
                                            "TIMBRE/SPACE",
                                            "FLT/RESO",
                                            "CHRD/ATMOS",
                                            "DRUM/GRIT",
                                        ]
                                        .iter()
                                        .enumerate()
                                        {
                                            let on = self.lab_xy_mode == mi;
                                            if ui
                                                .selectable_label(
                                                    on,
                                                    RichText::new(*mlbl)
                                                        .monospace()
                                                        .strong()
                                                        .size(8.6)
                                                        .color(if on { AMBER_GOLD } else { TEXT_MUTED }),
                                                )
                                                .clicked()
                                            {
                                                self.lab_xy_mode = mi;
                                            }
                                        }
                                    });
                                    let lab_pad_w = (left_w * 0.48).clamp(245.0, 345.0);
                                    let (tl, br, xt, yt, acc, y_acc) = match self.lab_xy_mode {
                                        1 => ("RESO / BITE", "CUTOFF OPEN", "FLT", "RES", NEON_CYAN, AMBER_GOLD),
                                        2 => ("DEEP ECHO", "WIDE CHORD", "CHRD", "ATM", Color32::from_rgb(175, 145, 255), NEON_MINT),
                                        3 => ("CRUSH / PUMP", "PUNCH / DRV", "DRV", "GRT", ALERT_RED, NEON_MAGENTA),
                                        _ => ("WARM / SPACE", "BRIGHT / BITE", "TIM", "SPC", AMBER_GOLD, NEON_MINT),
                                    };
                                    let live_xy = if self.lab_organic_drift && self.kernel.playing {
                                        let d = self.lab_organic_depth.clamp(0.0, 1.0) * 0.22;
                                        let p = self.lab_drift_phase;
                                        Some((
                                            (self.lab_xy.0 + (p * std::f32::consts::TAU * 0.71).sin() * d)
                                                .clamp(0.04, 0.96),
                                            (self.lab_xy.1 + (p * std::f32::consts::TAU * 0.43 + 1.2).sin() * d)
                                                .clamp(0.04, 0.96),
                                        ))
                                    } else {
                                        None
                                    };
                                    let lspec = XyPadSpec {
                                        width: lab_pad_w,
                                        height: 172.0,
                                        top_left: tl,
                                        bottom_right: br,
                                        x_tag: xt,
                                        y_tag: yt,
                                        accent: acc,
                                        y_accent: y_acc,
                                        default_xy: (0.52, 0.50),
                                        drift_active: self.lab_organic_drift,
                                        live_xy,
                                        time_sec: self.drone_vis_time,
                                        center_cross: false,
                                    };
                                    ui.horizontal_top(|ui| {
                                        xy_changed = draw_phosphor_xy_pad(
                                            ui,
                                            &lspec,
                                            &mut self.lab_xy.0,
                                            &mut self.lab_xy.1,
                                        );
                                        ui.vertical(|ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui
                                                    .selectable_label(
                                                        self.lab_organic_drift,
                                                        RichText::new("ORGANIC BREATH")
                                                            .monospace()
                                                            .strong()
                                                            .size(9.0)
                                                            .color(if self.lab_organic_drift { NEON_MINT } else { TEXT_MUTED }),
                                                    )
                                                    .on_hover_text("Dérive organique autonome lente du timbre et de l'espace")
                                                    .clicked()
                                                {
                                                    self.lab_organic_drift = !self.lab_organic_drift;
                                                }
                                                ui.add_sized(
                                                    Vec2::new(66.0, 14.0),
                                                    egui::Slider::new(&mut self.lab_organic_depth, 0.05..=1.0).show_value(false),
                                                );
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                if ui.small_button(RichText::new("ORGANIC RND").monospace().color(AMBER_GOLD)).clicked() {
                                                    let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 809);
                                                    self.lead_engine = (rng.next_u64() as usize) % LEAD_ENGINES.len();
                                                    eng_changed = true;
                                                    self.lab_xy = (0.18 + rng.next_f32() * 0.68, 0.22 + rng.next_f32() * 0.68);
                                                    xy_changed = true;
                                                    param_updates.push((1, 2, 0.28 + rng.next_f32() * 0.62));
                                                    param_updates.push((4, 2, 0.16 + rng.next_f32() * 0.44));
                                                    param_updates.push((4, 3, 0.24 + rng.next_f32() * 0.54));
                                                    self.set_toast("ORGANIC PATCH");
                                                }
                                                if ui.small_button(RichText::new("MUTATE").monospace().color(NEON_CYAN)).clicked() {
                                                    let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 419);
                                                    self.lab_xy.0 = (self.lab_xy.0 + (rng.next_f32() - 0.5) * 0.34).clamp(0.05, 0.95);
                                                    self.lab_xy.1 = (self.lab_xy.1 + (rng.next_f32() - 0.5) * 0.34).clamp(0.05, 0.95);
                                                    xy_changed = true;
                                                    self.set_toast("TIMBRE MUTATED");
                                                }
                                                if ui.small_button(RichText::new("BREED").monospace().color(NEON_MAGENTA)).clicked() {
                                                    let mut rng = MutateRng::from_clock(self.last_telem.bar_index + 971);
                                                    let p_idx = (rng.next_u64() as usize) % PRESETS.len();
                                                    let donor = &PRESETS[p_idx];
                                                    for k in 0..4 {
                                                        let cur_l = self.bank.pages[1].slots[k].value;
                                                        param_updates.push((1, k as u32, cur_l * 0.5 + donor.lead_params[k] * 0.5));
                                                        let cur_c = self.bank.pages[2].slots[k].value;
                                                        param_updates.push((2, k as u32, cur_c * 0.5 + donor.chord_params[k] * 0.5));
                                                    }
                                                    self.set_toast(format!("BRED W/ {}", donor.name));
                                                }
                                            });
                                            ui.add_space(3.0);
                                            ui.horizontal_wrapped(|ui| {
                                                for (fi, fname) in [
                                                    "WARM WOOD", "GLASS BELL", "ACID BITE",
                                                    "TAPE LO-FI", "ABYSS PAD", "MEDIEVAL",
                                                ].iter().enumerate() {
                                                    if ui.small_button(RichText::new(*fname).monospace().size(8.3).color(NEON_MINT)).clicked() {
                                                        lab_flavor = Some(fi);
                                                    }
                                                }
                                            });
                                        });
                                    });
                                    if xy_changed {
                                        self.apply_lab_xy(self.lab_xy.0, self.lab_xy.1);
                                        self.sync_anchor_manual_edits();
                                    }
                                    if let Some(fi) = lab_flavor {
                                        match fi {
                                            0 => { self.lead_engine = 6; param_updates.extend([(1, 0, 0.34), (1, 1, 0.44), (1, 2, 0.68), (4, 3, 0.46)]); }
                                            1 => { self.lead_engine = 4; param_updates.extend([(1, 0, 0.72), (1, 1, 0.76), (1, 2, 0.86), (4, 3, 0.78)]); }
                                            2 => { self.lead_engine = 0; param_updates.extend([(1, 0, 0.82), (1, 1, 0.74), (1, 2, 0.36), (4, 2, 0.28)]); }
                                            3 => { self.lead_engine = 10; param_updates.extend([(1, 0, 0.32), (1, 1, 0.52), (1, 2, 0.64), (4, 3, 0.58)]); self.fx_rack[2] = 0.24; self.sync_fx_rack(); }
                                            4 => { self.lead_engine = 11; param_updates.extend([(1, 0, 0.48), (1, 1, 0.46), (1, 2, 0.92), (4, 3, 0.88)]); }
                                            _ => { self.lead_engine = 8; self.style_mode = 7; param_updates.extend([(1, 0, 0.48), (1, 1, 0.76), (1, 2, 0.66), (4, 3, 0.62)]); }
                                        }
                                        eng_changed = true;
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
                            let mut fav_toggle: Option<String> = None;
                            let fav_count = self.favorites.len();
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(10, 15, 21))
                                .show(ui, |ui| {
                                    ui.set_min_height(276.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("SEARCH")
                                                .monospace()
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_sized(
                                            Vec2::new(190.0, 20.0),
                                            egui::TextEdit::singleline(&mut self.preset_search)
                                                .hint_text("140, moog, dub, 7/8..."),
                                        );
                                        if !self.preset_search.is_empty()
                                            && ui.small_button("CLR").clicked()
                                        {
                                            self.preset_search.clear();
                                        }
                                        if ui
                                            .selectable_label(
                                                self.presets_fav_only,
                                                RichText::new(format!("FAV ({fav_count})"))
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(if self.presets_fav_only {
                                                        AMBER_GOLD
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .clicked()
                                        {
                                            self.presets_fav_only = !self.presets_fav_only;
                                        }
                                    });
                                    ui.add_space(4.0);
                                    let q = self.preset_search.trim().to_lowercase();
                                    let filter_all = !q.is_empty() || self.presets_fav_only;
                                    if !filter_all {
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
                                    }
                                    ui.add_space(6.0);
                                    ui.separator();
                                    ui.add_space(6.0);

                                    egui::ScrollArea::vertical()
                                        .id_salt("presets_list_scroll")
                                        .max_height(280.0)
                                        .show(ui, |ui| {
                                            for (idx, preset) in PRESETS.iter().enumerate() {
                                                let is_fav = self
                                                    .favorites
                                                    .iter()
                                                    .any(|n| n == preset.name);
                                                if self.presets_fav_only && !is_fav {
                                                    continue;
                                                }
                                                if !q.is_empty() {
                                                    let hay = format!(
                                                        "{} {} {} {:.0}",
                                                        preset.name,
                                                        preset.subtitle,
                                                        preset.category.label(),
                                                        preset.bpm
                                                    )
                                                    .to_lowercase();
                                                    if !hay.contains(&q) {
                                                        continue;
                                                    }
                                                } else if !self.presets_fav_only
                                                    && preset.category != self.selected_category
                                                {
                                                    continue;
                                                }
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
                                                                    if filter_all {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                preset
                                                                                    .category
                                                                                    .label(),
                                                                            )
                                                                            .monospace()
                                                                            .size(9.0)
                                                                            .color(NEON_CYAN),
                                                                        );
                                                                    }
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
                                                                    if ui
                                                                        .selectable_label(
                                                                            is_fav,
                                                                            RichText::new(if is_fav {
                                                                                "*"
                                                                            } else {
                                                                                "+"
                                                                            })
                                                                            .monospace()
                                                                            .strong()
                                                                            .size(12.0)
                                                                            .color(if is_fav {
                                                                                AMBER_GOLD
                                                                            } else {
                                                                                TEXT_MUTED
                                                                            }),
                                                                        )
                                                                        .on_hover_text(
                                                                            "Ajouter / retirer des favoris",
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        fav_toggle = Some(
                                                                            preset.name.to_string(),
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                ui.add_space(5.0);
                                            }
                                        });
                                });
                            if let Some(name) = fav_toggle {
                                self.toggle_favorite(&name);
                            }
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
                                                        &mut self.drone.level,
                                                        0.0..=1.0,
                                                    )
                                                    .fixed_decimals(2),
                                                )
                                                .changed()
                                            {
                                                self.drone_level = self.drone.level;
                                                self.drone_enabled = self.drone.level > 0.01;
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
                                            if ui
                                                .small_button(
                                                    RichText::new("DRONES ->")
                                                        .monospace()
                                                        .size(9.5)
                                                        .color(drone_col),
                                                )
                                                .clicked()
                                            {
                                                self.view_tab = MainViewTab::Drones;
                                            }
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
                                                .selectable_label(
                                                    self.sampler_link_drums,
                                                    RichText::new("LINK DRUMS")
                                                        .monospace()
                                                        .size(8.8)
                                                        .color(if self.sampler_link_drums {
                                                            NEON_MINT
                                                        } else {
                                                            TEXT_MUTED
                                                        }),
                                                )
                                                .on_hover_text("Quand actif, cliquer MUTE sur DRUMS coupe/réactive aussi SAMPLER WAV")
                                                .clicked()
                                            {
                                                self.sampler_link_drums = !self.sampler_link_drums;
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
                                        // Barre d'activité visuelle Sampler WAV
                                        let smpl_on = self.kernel.playing
                                            && !self.sampler_muted
                                            && self.sample_masks.iter().any(|&m| m != 0);
                                        let (svu_rect, _) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width() - 8.0, 5.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(svu_rect, 2.0, Color32::from_rgb(7, 11, 15));
                                        let smpl_fill_w = if smpl_on {
                                            svu_rect.width() * (self.sampler_gain * 0.72).clamp(0.1, 1.0)
                                        } else {
                                            0.0
                                        };
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(svu_rect.min, Vec2::new(smpl_fill_w, 5.0)),
                                            2.0,
                                            if smpl_on { NEON_MINT } else { ALERT_RED },
                                        );
                                        ui.add_space(3.0);
                                        // Sélecteur 1-clic des 10 Packs natifs (100% GPLv3)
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
                                if n == 3 && self.sampler_link_drums {
                                    self.sampler_muted = m;
                                    self.sync_rt_sampler_sequencer(m);
                                }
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
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("PERFORMANCE // MACROS")
                                .monospace()
                                .strong()
                                .color(AMBER_GOLD),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .selectable_label(
                                    self.macros_manual_lock,
                                    RichText::new(if self.macros_manual_lock {
                                        "MACROS: MANUAL"
                                    } else {
                                        "MACROS: AUTO"
                                    })
                                    .monospace()
                                    .strong()
                                    .size(9.0)
                                    .color(if self.macros_manual_lock {
                                        NEON_MINT
                                    } else {
                                        NEON_CYAN
                                    }),
                                )
                                .on_hover_text("Débrayer l'Auto-Director sur ENERGY/DENSITY/TENSION/MORPH")
                                .clicked()
                            {
                                self.macros_manual_lock = !self.macros_manual_lock;
                                self.sync_anchor_manual_edits();
                            }
                            if ui
                                .selectable_label(
                                    self.macros_xy_view,
                                    RichText::new("XY PAD")
                                        .monospace()
                                        .strong()
                                        .size(9.0)
                                        .color(if self.macros_xy_view {
                                            AMBER_GOLD
                                        } else {
                                            TEXT_MUTED
                                        }),
                                )
                                .on_hover_text("Basculer entre 4 encodeurs et grand Pad XY Macros")
                                .clicked()
                            {
                                self.macros_xy_view = !self.macros_xy_view;
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let mut macro_cmds = Vec::new();
                    let mut macro_learn_click: Option<MidiLearnTarget> = None;
                    if self.macros_xy_view {
                        let (i_x, i_y, tl, br, xt, yt, def_xy, acc, y_acc) =
                            if self.macros_xy_pair == 0 {
                                (
                                    4usize,
                                    5usize,
                                    "DENSITY HIGH",
                                    "ENERGY HIGH",
                                    "ENG",
                                    "DNS",
                                    (0.65, 0.55),
                                    AMBER_GOLD,
                                    NEON_MINT,
                                )
                            } else {
                                (
                                    6usize,
                                    7usize,
                                    "MORPH HIGH",
                                    "TENSION HIGH",
                                    "TEN",
                                    "MRP",
                                    (0.45, 0.35),
                                    NEON_MAGENTA,
                                    NEON_CYAN,
                                )
                            };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (pi, plbl) in ["ENERGY x DENSITY", "TENSION x MORPH"].iter().enumerate() {
                                let on = self.macros_xy_pair == pi;
                                if ui
                                    .selectable_label(
                                        on,
                                        RichText::new(*plbl)
                                            .monospace()
                                            .strong()
                                            .size(8.6)
                                            .color(if on { AMBER_GOLD } else { TEXT_MUTED }),
                                    )
                                    .clicked()
                                {
                                    self.macros_xy_pair = pi;
                                }
                            }
                        });
                        let (mut mx, mut my, all_vals) = {
                            let page = self.bank.current_mut();
                            (
                                page.slots[i_x].value,
                                page.slots[i_y].value,
                                [
                                    page.slots[4].value,
                                    page.slots[5].value,
                                    page.slots[6].value,
                                    page.slots[7].value,
                                ],
                            )
                        };
                        let mspec = XyPadSpec {
                            width: (right_w - 8.0).clamp(260.0, 440.0),
                            height: 150.0,
                            top_left: tl,
                            bottom_right: br,
                            x_tag: xt,
                            y_tag: yt,
                            accent: acc,
                            y_accent: y_acc,
                            default_xy: def_xy,
                            drift_active: !self.macros_manual_lock,
                            live_xy: None,
                            time_sec: self.drone_vis_time,
                            center_cross: false,
                        };
                        if draw_phosphor_xy_pad(ui, &mspec, &mut mx, &mut my) {
                            let page = self.bank.current_mut();
                            page.slots[i_x].value = mx;
                            if let Some(cmd) = page.slots[i_x].command_for_value(mx) {
                                macro_cmds.push(cmd);
                            }
                            page.slots[i_y].value = my;
                            if let Some(cmd) = page.slots[i_y].command_for_value(my) {
                                macro_cmds.push(cmd);
                            }
                        }
                        ui.label(
                            RichText::new(format!(
                                "E {:>3}%   D {:>3}%   T {:>3}%   M {:>3}%",
                                (all_vals[0] * 100.0).round() as i32,
                                (all_vals[1] * 100.0).round() as i32,
                                (all_vals[2] * 100.0).round() as i32,
                                (all_vals[3] * 100.0).round() as i32
                            ))
                            .monospace()
                            .size(8.4)
                            .color(TEXT_MUTED),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            let page = self.bank.current_mut();
                            for i in 4..8 {
                                let target = MidiLearnTarget::Macro(i - 4);
                                let learning = self.midi_learn_armed == Some(target);
                                let learned_cc = self.midi_learn_map.cc_for_target(target);
                                let slot = &mut page.slots[i];
                                let mut v = slot.value;
                                let (ch, rc) = draw_rotary_encoder_learn(
                                    ui,
                                    i + 1,
                                    &slot.label,
                                    &mut v,
                                    slot.default_value,
                                    AMBER_GOLD,
                                    learning,
                                    learned_cc,
                                );
                                if rc {
                                    macro_learn_click = Some(target);
                                }
                                if ch {
                                    slot.value = v;
                                    if let Some(cmd) = slot.command_for_value(v) {
                                        macro_cmds.push(cmd);
                                    }
                                }
                            }
                        });
                    }
                    if let Some(t) = macro_learn_click {
                        self.midi_learn_armed = if self.midi_learn_armed == Some(t) {
                            None
                        } else {
                            self.set_toast(format!("TURN CC FOR {}", t.label()));
                            Some(t)
                        };
                    }
                    for cmd in macro_cmds {
                        self.macros_manual_lock = true;
                        self.dispatch_command(cmd);
                        self.sync_anchor_manual_edits();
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
                                    "Fait muter (varier) automatiquement les pistes ciblées à cet intervalle de mesures"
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
                        ui.separator();
                        ui.label(
                            RichText::new(format!("GRAV {:.0}%", self.mutate_gravity * 100.0))
                                .monospace()
                                .size(9.0)
                                .color(TEXT_MUTED),
                        )
                        .on_hover_text(
                            "Gravité (façon Sillon) : plus elle est haute, plus les mutations restent proches de l'Anchor et y reviennent",
                        );
                        ui.add_sized(
                            Vec2::new(62.0, 14.0),
                            egui::Slider::new(&mut self.mutate_gravity, 0.0..=1.0)
                                .show_value(false),
                        );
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
                if node.0 == 3 && self.sampler_link_drums {
                    self.sampler_muted = muted;
                    self.sync_rt_sampler_sequencer(muted);
                }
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
            let mut knob_learn_click: Option<MidiLearnTarget> = None;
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
                        ui.add_space(16.0);
                        if ui
                            .selectable_label(
                                self.knobs_manual_lock,
                                RichText::new(if self.knobs_manual_lock {
                                    "KNOB LOCK: ON"
                                } else {
                                    "KNOB LOCK: FREE"
                                })
                                .monospace()
                                .strong()
                                .size(9.0)
                                .color(if self.knobs_manual_lock {
                                    NEON_MINT
                                } else {
                                    AMBER_GOLD
                                }),
                            )
                            .on_hover_text("Protège vos réglages manuels de knobs & mutes contre Auto-Mutate et Gravity")
                            .clicked()
                        {
                            self.knobs_manual_lock = !self.knobs_manual_lock;
                            self.sync_anchor_manual_edits();
                        }
                        ui.add_space(56.0);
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
                            let target = MidiLearnTarget::DirectKnob(i);
                            let learning = self.midi_learn_armed == Some(target);
                            let learned_cc = self.midi_learn_map.cc_for_target(target);
                            let slot = &mut page.slots[i];
                            let mut v = slot.value;
                            let (ch, rc) = draw_rotary_encoder_learn(
                                ui,
                                i + 1,
                                &slot.label,
                                &mut v,
                                slot.default_value,
                                active_accent,
                                learning,
                                learned_cc,
                            );
                            if rc {
                                knob_learn_click = Some(target);
                            }
                            if ch {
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
                            let target = MidiLearnTarget::ShiftKnob(j);
                            let learning = self.midi_learn_armed == Some(target);
                            let learned_cc = self.midi_learn_map.cc_for_target(target);
                            let mut v = cur_v;
                            let (ch, rc) = draw_rotary_encoder_learn(
                                ui,
                                j + 5,
                                lbl,
                                &mut v,
                                def_v,
                                AMBER_GOLD,
                                learning,
                                learned_cc,
                            );
                            if rc {
                                knob_learn_click = Some(target);
                            }
                            if ch {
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

            if let Some(t) = knob_learn_click {
                self.midi_learn_armed = if self.midi_learn_armed == Some(t) {
                    None
                } else {
                    self.set_toast(format!("TURN CC FOR {}", t.label()));
                    Some(t)
                };
            }
            for cmd in node_cmds {
                self.dispatch_command(cmd);
                self.sync_anchor_manual_edits();
            }
            for (slot_idx, val) in shift_changes {
                self.apply_shift_knob(active_idx, slot_idx, val);
                self.sync_anchor_manual_edits();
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

#[cfg(test)]
mod bar_var_tests {
    use super::{vary_bar_mask, vary_bar_melody};

    #[test]
    fn vary_bar_mask_preserves_bar0_and_silence() {
        let kick_4_4 = (1 << 0) | (1 << 4) | (1 << 8) | (1 << 12);
        assert_eq!(vary_bar_mask(kick_4_4, 0, 0, 4, false, 42), kick_4_4);
        assert_eq!(vary_bar_mask(kick_4_4, 0, 2, 1, false, 42), kick_4_4);
        assert_eq!(vary_bar_mask(0, 0, 3, 4, false, 42), 0);
        for seed in 0..32u64 {
            for b in 1..4 {
                let k4 = vary_bar_mask(kick_4_4, 0, b, 4, false, seed);
                assert_ne!(k4 & 1, 0, "kick beat 1 must stay anchored");
                let k7 = vary_bar_mask((1 << 0) | (1 << 4) | (1 << 8), 0, b, 4, true, seed);
                assert_eq!(k7 & !0x3FFF, 0, "7/8 mask must not exceed 14 steps");
                assert_ne!(k7 & 1, 0, "7/8 kick beat 1 must stay anchored");
            }
        }
    }

    #[test]
    fn vary_bar_mask_creates_subtle_turnaround_on_last_bar() {
        let kick = (1 << 0) | (1 << 4) | (1 << 8) | (1 << 12);
        let snare = (1 << 4) | (1 << 12);
        let hat = 0x5555u16;
        for (track_idx, base) in [(0, kick), (1, snare), (2, hat)] {
            let v = vary_bar_mask(base, track_idx, 3, 4, false, 7);
            assert_ne!(v, base, "last bar on track {track_idx} should vary subtly");
            assert!(
                (base ^ v).count_ones() <= 4,
                "variation on track {track_idx} must stay subtle"
            );
        }
    }

    #[test]
    fn vary_bar_melody_stays_in_scale_and_preserves_bar0() {
        let scale: [u8; 12] = [48, 50, 51, 53, 55, 56, 58, 60, 62, 63, 65, 67];
        let mut mel = [0u8; 16];
        mel[0] = 48;
        mel[4] = 51;
        mel[8] = 55;
        mel[12] = 58;
        mel[14] = 60;
        assert_eq!(vary_bar_melody(mel, &scale, 0, 4, false, 11), mel);
        assert_eq!(
            vary_bar_melody([0u8; 16], &scale, 3, 4, false, 11),
            [0u8; 16]
        );
        for seed in 0..16u64 {
            for b in 1..4 {
                let v4 = vary_bar_melody(mel, &scale, b, 4, false, seed);
                for &n in &v4 {
                    assert!(
                        n == 0 || scale.contains(&n),
                        "note {n} must remain in scale"
                    );
                }
                let v7 = vary_bar_melody(mel, &scale, b, 4, true, seed);
                assert_eq!(&v7[14..16], &[0, 0], "7/8 melody must zero steps 14..15");
                for &n in &v7[..14] {
                    assert!(
                        n == 0 || scale.contains(&n),
                        "7/8 note {n} must remain in scale"
                    );
                }
            }
        }
    }
}
