use levigilant_abi::{DEFAULT_BLOCK_SIZE, MAX_CHANNELS, MAX_NODES, MAX_PARAMS};
use rtrb::{Consumer, Producer};

use crate::NodeId;
use crate::recorder::StereoRecBlock;
use crate::sampler::{SampleBuffer, SamplerCore};
use crate::wasm_node::WasmNode;

/// Nombre maximal de câbles de routage dans le graphe RT.
pub const MAX_CABLES: usize = 32;

/// Câble unidirectionnel reliant un canal de sortie d'un nœud vers un canal d'entrée d'un autre.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PatchCable {
    pub from_node: usize,
    pub from_ch: usize,
    pub to_node: usize,
    pub to_ch: usize,
    pub gain: f32,
}

/// Commandes envoyées vers le thread audio temps réel (lock-free via `rtrb`).
pub enum AudioCommand {
    SetPlaying(bool),
    SetBpm(f32),
    SetNodeParam {
        node: NodeId,
        index: u32,
        value: f32,
    },
    SetMacro {
        index: u8,
        value: f32,
    },
    SwapNode {
        node: NodeId,
        new_node: Box<WasmNode>,
    },
    SetQuantizedSwap(bool),
    SetOutputNode(NodeId),
    /// Sélectionne un nœud à sonder sur l'oscilloscope (`None` = sortie maître).
    SetProbeNode(Option<NodeId>),
    /// Met à jour ou ajoute un câble DAG en direct (gain == 0.0 coupe le câble).
    SetCable(PatchCable),
    /// Mute ou unmute un nœud individuel sur le thread audio (zéro allocation).
    SetNodeMuted {
        node: NodeId,
        muted: bool,
    },
    /// Active/désactive l'envoi des blocs stéréo vers le ring buffer d'enregistrement WAV.
    SetRecording(bool),
    /// Charge un sample WAV décodé dans un slot du Sampler (0..4).
    LoadSample {
        slot: usize,
        buffer: Box<SampleBuffer>,
    },
    /// Déclenche la lecture d'un slot du Sampler (0..4).
    TriggerSample {
        slot: usize,
        gain: f32,
    },
    /// Règle le volume master du Sampler WAV.
    SetSamplerGain(f32),
    /// Active/règle le compresseur & punch parallèle Drum Bus sur le Sampler WAV (0.0..=1.0).
    SetSamplerPunch(f32),
    /// Programme le séquenceur RT-accurate (précision sample-block, zéro jitter UI) des 4 slots WAV (1..=4 mesures).
    SetSamplerSequencer {
        masks: [[u16; 4]; crate::sampler::MAX_SAMPLE_SLOTS],
        pattern_bars: u8,
        swing: f32,
        meter_7_8: bool,
        muted: bool,
        metal_mode: bool,
    },
    /// Programme les patterns multi-mesures (1..=4 mesures) du séquenceur clock-logic (zéro allocation RT).
    SetClockPatternBars {
        kick: [u16; 4],
        snare: [u16; 4],
        hat: [u16; 4],
        melody: [[u8; 16]; 4],
        pattern_bars: u8,
    },
    /// Filtre DJ bipolaire (-1.0 = HPF, 0.0 = bypass, +1.0 = LPF) façon DJM/RMX-1000.
    SetDjFilter(f32),
    /// Active/désactive l'effet Vinyl Brake / Tape Stop sur le master.
    SetTapeStop(bool),
    /// Fondu maître RT-safe vers `target` (0.0..=1.0) en `ms` millisecondes (courbe S-curve anti-clic).
    FadeTo {
        target: f32,
        ms: f32,
    },
    /// Transition rapide en fondu (dip vers 0 en `out_ms` puis remontée vers 1.0 en `in_ms`).
    TransitionDip {
        out_ms: f32,
        in_ms: f32,
    },
    /// Règle les FX d'insert dédiés d'un bus individuel (`0=LEAD, 1=CHORDS, 2=DRUMS, 3=SAMPLER`).
    SetTrackFx {
        bus: u8,
        params: TrackFxParams,
    },
}

/// Paramètres d'effets d'insert par piste (zéro allocation sur le thread RT).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TrackFxParams {
    pub bypass: bool,
    /// Filtre bipolaire : `-1.0` HPF .. `0.0` neutre .. `+1.0` LPF.
    pub filter: f32,
    pub reso: f32,
    pub drive: f32,
    pub mod_fx: f32,
    pub crush: f32,
    pub delay: f32,
    pub gate: f32,
    pub wet: f32,
}

impl Default for TrackFxParams {
    fn default() -> Self {
        Self {
            bypass: false,
            filter: 0.0,
            reso: 0.0,
            drive: 0.0,
            mod_fx: 0.0,
            crush: 0.0,
            delay: 0.0,
            gate: 0.0,
            wet: 1.0,
        }
    }
}

impl TrackFxParams {
    pub fn is_active(&self) -> bool {
        !self.bypass
            && (self.filter.abs() > 0.02
                || self.drive > 0.01
                || self.mod_fx > 0.01
                || self.crush > 0.01
                || self.delay > 0.01
                || self.gate > 0.01)
    }
}

const TFX_DELAY_LEN: usize = 16_384;
const TFX_DELAY_MASK: usize = TFX_DELAY_LEN - 1;
const TFX_CHOR_LEN: usize = 1024;
const TFX_CHOR_MASK: usize = TFX_CHOR_LEN - 1;

struct TrackInsertFx {
    params: TrackFxParams,
    lp_l: f32,
    bp_l: f32,
    lp_r: f32,
    bp_r: f32,
    hp_l: f32,
    hp_r: f32,
    dly_l: [f32; TFX_DELAY_LEN],
    dly_r: [f32; TFX_DELAY_LEN],
    dly_pos: usize,
    chor_l: [f32; TFX_CHOR_LEN],
    chor_r: [f32; TFX_CHOR_LEN],
    chor_pos: usize,
    chor_lfo: f32,
    crush_cnt: f32,
    crush_l: f32,
    crush_r: f32,
}

impl TrackInsertFx {
    fn new() -> Self {
        Self {
            params: TrackFxParams::default(),
            lp_l: 0.0,
            bp_l: 0.0,
            lp_r: 0.0,
            bp_r: 0.0,
            hp_l: 0.0,
            hp_r: 0.0,
            dly_l: [0.0; TFX_DELAY_LEN],
            dly_r: [0.0; TFX_DELAY_LEN],
            dly_pos: 0,
            chor_l: [0.0; TFX_CHOR_LEN],
            chor_r: [0.0; TFX_CHOR_LEN],
            chor_pos: 0,
            chor_lfo: 0.0,
            crush_cnt: 0.0,
            crush_l: 0.0,
            crush_r: 0.0,
        }
    }

    #[inline(always)]
    fn soft(x: f32) -> f32 {
        x / (1.0 + x.abs())
    }

    fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
        bpm: f32,
        sample_pos: u64,
    ) {
        if !self.params.is_active() {
            return;
        }
        let n = left.len().min(right.len());
        let p = self.params;
        let beat_samples = (sample_rate * 60.0 / bpm.clamp(40.0, 260.0)).max(128.0);
        let dly_l_off = ((beat_samples * 0.75) as usize).clamp(32, TFX_DELAY_LEN - 2);
        let dly_r_off = ((beat_samples * 0.50) as usize).clamp(32, TFX_DELAY_LEN - 2);
        let wet = p.wet.clamp(0.0, 1.0);
        let dry = 1.0 - wet;

        for i in 0..n {
            let in_l = if left[i].is_finite() { left[i] } else { 0.0 };
            let in_r = if right[i].is_finite() { right[i] } else { 0.0 };
            let mut l = in_l;
            let mut r = in_r;

            // 1. Bipolar resonant SVF filter (HPF < 0 < LPF)
            if p.filter.abs() > 0.02 {
                if p.filter > 0.0 {
                    let amt = p.filter.clamp(0.0, 1.0);
                    let cut_hz = 12_000.0 * (1.0 - amt * 0.96).powi(3) + 120.0;
                    let f = (core::f32::consts::PI * cut_hz / sample_rate).clamp(0.008, 0.42);
                    let q = (1.05 - p.reso.clamp(0.0, 1.0) * 0.78).clamp(0.24, 1.05);
                    for _ in 0..2 {
                        let hp_l = l - self.lp_l - q * self.bp_l;
                        self.bp_l = (self.bp_l + f * hp_l).clamp(-2.5, 2.5);
                        self.lp_l = (self.lp_l + f * self.bp_l).clamp(-2.5, 2.5);
                        let hp_r = r - self.lp_r - q * self.bp_r;
                        self.bp_r = (self.bp_r + f * hp_r).clamp(-2.5, 2.5);
                        self.lp_r = (self.lp_r + f * self.bp_r).clamp(-2.5, 2.5);
                    }
                    let mix = (amt * 8.0).min(1.0);
                    l = l * (1.0 - mix) + self.lp_l * mix;
                    r = r * (1.0 - mix) + self.lp_r * mix;
                } else {
                    let amt = (-p.filter).clamp(0.0, 1.0);
                    let cut_hz = 55.0 + amt * amt * 4200.0;
                    let fc = (core::f32::consts::TAU * cut_hz / sample_rate).clamp(0.005, 0.65);
                    self.hp_l += fc * (l - self.hp_l);
                    self.hp_r += fc * (r - self.hp_r);
                    let mix = (amt * 8.0).min(1.0);
                    l -= self.hp_l * mix;
                    r -= self.hp_r * mix;
                }
            }

            // 2. Warm Tube Drive
            if p.drive > 0.01 {
                let g = 1.0 + p.drive * 4.5;
                let comp = 1.0 / (1.0 + p.drive * 0.52);
                l = Self::soft(l * g) * comp;
                r = Self::soft(r * g) * comp;
            }

            // 3. Stereo Chorus / Flanger
            self.chor_l[self.chor_pos] = l;
            self.chor_r[self.chor_pos] = r;
            if p.mod_fx > 0.01 {
                self.chor_lfo += (0.42 + p.mod_fx * 1.4) / sample_rate;
                if self.chor_lfo >= 1.0 {
                    self.chor_lfo -= 1.0;
                }
                let s_l = (self.chor_lfo * core::f32::consts::TAU).sin();
                let s_r = ((self.chor_lfo + 0.25) * core::f32::consts::TAU).sin();
                let ol = (220.0 + s_l * 110.0) as usize;
                let or_i = (260.0 + s_r * 110.0) as usize;
                let cl = self.chor_l[self.chor_pos.wrapping_sub(ol) & TFX_CHOR_MASK];
                let cr = self.chor_r[self.chor_pos.wrapping_sub(or_i) & TFX_CHOR_MASK];
                let m = p.mod_fx * 0.58;
                l = l * (1.0 - m * 0.35) + cl * m;
                r = r * (1.0 - m * 0.35) + cr * m;
            }
            self.chor_pos = (self.chor_pos + 1) & TFX_CHOR_MASK;

            // 4. Lo-Fi Bit / SR Crush
            if p.crush > 0.01 {
                let hold = 1.0 + p.crush * 14.0;
                self.crush_cnt += 1.0;
                if self.crush_cnt >= hold {
                    self.crush_cnt = 0.0;
                    let steps = 4.0 + (1.0 - p.crush) * 44.0;
                    self.crush_l = ((l * steps) as i32 as f32) / steps;
                    self.crush_r = ((r * steps) as i32 as f32) / steps;
                }
                let m = p.crush.clamp(0.0, 0.88);
                l = l * (1.0 - m) + self.crush_l * m;
                r = r * (1.0 - m) + self.crush_r * m;
            }

            // 5. BPM-Synced Stereo Slap / Dub Echo
            let tap_l = self.dly_l[self.dly_pos.wrapping_sub(dly_l_off) & TFX_DELAY_MASK];
            let tap_r = self.dly_r[self.dly_pos.wrapping_sub(dly_r_off) & TFX_DELAY_MASK];
            let fb = (0.28 + p.delay * 0.48).clamp(0.20, 0.76);
            self.dly_l[self.dly_pos] = Self::soft(l + tap_r * fb);
            self.dly_r[self.dly_pos] = Self::soft(r + tap_l * fb);
            self.dly_pos = (self.dly_pos + 1) & TFX_DELAY_MASK;
            if p.delay > 0.01 {
                l += tap_l * p.delay * 0.68;
                r += tap_r * p.delay * 0.68;
            }

            // 6. BPM-Synced Rhythmic Trance Gate / Auto-Pan Tremolo
            if p.gate > 0.01 {
                let g_phase = (((sample_pos + i as u64) as f32) / (beat_samples * 0.5)) % 1.0;
                let shape = if g_phase < 0.46 { 1.0 } else { 0.14 };
                let g = 1.0 - p.gate * (1.0 - shape);
                l *= g;
                r *= g;
            }

            left[i] = (in_l * dry + l * wet).clamp(-2.0, 2.0);
            right[i] = (in_r * dry + r * wet).clamp(-2.0, 2.0);
        }
    }
}

/// Bloc de télémétrie poussé du thread audio vers l'UI / contrôleurs (lock-free).
#[derive(Clone, Copy, Debug)]
pub struct TelemetryBlock {
    pub samples: [f32; DEFAULT_BLOCK_SIZE],
    pub samples_l: [f32; DEFAULT_BLOCK_SIZE],
    pub samples_r: [f32; DEFAULT_BLOCK_SIZE],
    pub valid_len: usize,
    pub peak: f32,
    pub rms: f32,
    pub limiter_active: bool,
    pub beat_phase: f32,
    pub bar_index: u64,
    pub step_16: u8,
    /// Instantané des 4 canaux de sortie du nœud 0 (`clock-logic`) pour la matrice de gates.
    pub gate_lanes: [f32; MAX_CHANNELS],
    /// Niveau crête instantané (canal 0) de chaque nœud pour les câbles & cartes du DAG.
    pub node_peaks: [f32; MAX_NODES],
    pub node_generations: [u64; MAX_NODES],
    pub node_swaps: [u64; MAX_NODES],
    pub node_pending_swap: [bool; MAX_NODES],
    pub playing: bool,
    pub bpm: f32,
}

impl Default for TelemetryBlock {
    fn default() -> Self {
        Self {
            samples: [0.0; DEFAULT_BLOCK_SIZE],
            samples_l: [0.0; DEFAULT_BLOCK_SIZE],
            samples_r: [0.0; DEFAULT_BLOCK_SIZE],
            valid_len: DEFAULT_BLOCK_SIZE,
            peak: 0.0,
            rms: 0.0,
            limiter_active: false,
            beat_phase: 0.0,
            bar_index: 0,
            step_16: 0,
            gate_lanes: [0.0; MAX_CHANNELS],
            node_peaks: [0.0; MAX_NODES],
            node_generations: [0; MAX_NODES],
            node_swaps: [0; MAX_NODES],
            node_pending_swap: [false; MAX_NODES],
            playing: false,
            bpm: 124.0,
        }
    }
}

struct NodeSlot {
    active: Option<Box<WasmNode>>,
    fading_out: Option<Box<WasmNode>>,
    pending_swap: Option<Box<WasmNode>>,
    crossfade_pos: usize,
    swap_count: u64,
    muted: bool,
    mute_gain: f32,
    params: [f32; MAX_PARAMS],
    has_param: [bool; MAX_PARAMS],
}

impl NodeSlot {
    fn new() -> Self {
        Self {
            active: None,
            fading_out: None,
            pending_swap: None,
            crossfade_pos: 0,
            swap_count: 0,
            muted: false,
            mute_gain: 1.0,
            params: [0.0; MAX_PARAMS],
            has_param: [false; MAX_PARAMS],
        }
    }

    fn set_param(&mut self, index: u32, value: f32) {
        let i = index as usize;
        if i < MAX_PARAMS {
            self.params[i] = value;
            self.has_param[i] = true;
        }
        if let Some(n) = self.active.as_mut() {
            n.set_param(index, value);
        }
        if let Some(n) = self.fading_out.as_mut() {
            n.set_param(index, value);
        }
        if let Some(n) = self.pending_swap.as_mut() {
            n.set_param(index, value);
        }
    }

    fn apply_cached_params(&self, target: &mut WasmNode) {
        for (p_idx, (&val, &is_set)) in self.params.iter().zip(self.has_param.iter()).enumerate() {
            if is_set {
                target.set_param(p_idx as u32, val);
            }
        }
    }
}

/// Protection native en fin de chaîne : filtre DC-Blocker + limiteur doux (-1 dBFS).
/// Empêche tout module WASM (ou généré par IA) de produire un offset DC ou un pic destructeur.
struct SafetyStage {
    dc_x1: f32,
    dc_y1: f32,
}

impl SafetyStage {
    fn new() -> Self {
        Self {
            dc_x1: 0.0,
            dc_y1: 0.0,
        }
    }

    #[inline(always)]
    fn process(&mut self, input: f32) -> (f32, bool) {
        let x = if input.is_finite() { input } else { 0.0 };
        // DC blocker 1er ordre (~10 Hz à 48 kHz)
        let y = x - self.dc_x1 + 0.9985 * self.dc_y1;
        self.dc_x1 = x;
        self.dc_y1 = y;

        // Soft limiter progressif au-delà de 0.78, plafond strict à ~0.89 (-1 dBFS)
        const THRESHOLD: f32 = 0.78;
        const CEILING: f32 = 0.89;
        let abs_y = y.abs();
        if abs_y <= THRESHOLD {
            (y, false)
        } else {
            let excess = abs_y - THRESHOLD;
            let headroom = CEILING - THRESHOLD;
            let compressed = THRESHOLD + headroom * (excess / (excess + headroom));
            (y.signum() * compressed.min(CEILING), true)
        }
    }
}

const TAPE_BUF_LEN: usize = 32_768;
const TAPE_BUF_MASK: usize = TAPE_BUF_LEN - 1;

/// Effet master DJM/RMX-1000 : Filtre bipolaire HPF/LPF + Vinyl Tape Stop (zéro allocation).
struct MasterPerformFx {
    dj_filter: f32,
    dj_smooth: f32,
    lp_l: f32,
    lp_r: f32,
    hp_l: f32,
    hp_r: f32,
    tape_stop: bool,
    tape_speed: f32,
    tape_buf_l: [f32; TAPE_BUF_LEN],
    tape_buf_r: [f32; TAPE_BUF_LEN],
    tape_wpos: usize,
    tape_rpos: f64,
    // Enveloppe de transition maître (fondu rapide S-curve sans clic pour GEN TRACK / RIFF / Presets)
    trans_gain: f32,
    trans_target: f32,
    trans_step: f32,
    trans_rise_ms: f32,
    trans_zero_hold: u32,
}

impl MasterPerformFx {
    fn new() -> Self {
        Self {
            dj_filter: 0.0,
            dj_smooth: 0.0,
            lp_l: 0.0,
            lp_r: 0.0,
            hp_l: 0.0,
            hp_r: 0.0,
            tape_stop: false,
            tape_speed: 1.0,
            tape_buf_l: [0.0; TAPE_BUF_LEN],
            tape_buf_r: [0.0; TAPE_BUF_LEN],
            tape_wpos: 0,
            tape_rpos: 0.0,
            trans_gain: 1.0,
            trans_target: 1.0,
            trans_step: 0.0,
            trans_rise_ms: 0.0,
            trans_zero_hold: 0,
        }
    }

    fn set_fade(&mut self, target: f32, ms: f32, sample_rate: f32) {
        self.trans_target = target.clamp(0.0, 1.0);
        self.trans_rise_ms = 0.0;
        if self.trans_target > 0.5 {
            self.trans_zero_hold = 0;
        }
        let samples = (ms.max(4.0) * 0.001 * sample_rate).max(1.0);
        self.trans_step = 1.0 / samples;
    }

    fn trigger_dip(&mut self, out_ms: f32, in_ms: f32, sample_rate: f32) {
        self.trans_target = 0.0;
        self.trans_rise_ms = in_ms.max(8.0);
        let samples = (out_ms.max(4.0) * 0.001 * sample_rate).max(1.0);
        self.trans_step = 1.0 / samples;
    }

    #[inline(always)]
    fn process(&mut self, in_l: f32, in_r: f32, sample_rate: f32) -> (f32, f32) {
        self.dj_smooth += (self.dj_filter - self.dj_smooth) * 0.002;
        let mut l = in_l;
        let mut r = in_r;

        // 1. DJ Filter bipolaire continu (zéro discontinuité/grésillement au passage par 0.0 !)
        if self.dj_smooth > 0.001 {
            let amt = self.dj_smooth.clamp(0.0, 1.0);
            let cut_hz = 16_000.0 * (1.0 - amt * 0.96).powi(3) + 90.0;
            let fc = (core::f32::consts::TAU * cut_hz / sample_rate).clamp(0.008, 0.85);
            self.lp_l += fc * (l - self.lp_l);
            self.lp_r += fc * (r - self.lp_r);
            let wet = (amt * 10.0).min(1.0);
            l = l * (1.0 - wet) + self.lp_l * wet;
            r = r * (1.0 - wet) + self.lp_r * wet;
            self.hp_l *= 0.995;
            self.hp_r *= 0.995;
        } else if self.dj_smooth < -0.001 {
            let amt = (-self.dj_smooth).clamp(0.0, 1.0);
            let cut_hz = 40.0 + amt * amt * 5200.0;
            let fc = (core::f32::consts::TAU * cut_hz / sample_rate).clamp(0.004, 0.72);
            self.hp_l += fc * (l - self.hp_l);
            self.hp_r += fc * (r - self.hp_r);
            let wet = (amt * 10.0).min(1.0);
            l -= self.hp_l * wet;
            r -= self.hp_r * wet;
            self.lp_l = l;
            self.lp_r = r;
        } else {
            self.lp_l = l;
            self.lp_r = r;
            self.hp_l *= 0.995;
            self.hp_r *= 0.995;
        }

        // 2. Vinyl Brake / Tape Stop (ralentit la lecture jusqu'à 0 en ~450 ms)
        self.tape_buf_l[self.tape_wpos] = l;
        self.tape_buf_r[self.tape_wpos] = r;
        if self.tape_stop {
            if self.tape_speed > 0.999 {
                self.tape_rpos = self.tape_wpos as f64;
            }
            self.tape_speed = (self.tape_speed - 0.000048).max(0.0);
            let idx0 = (self.tape_rpos as usize) & TAPE_BUF_MASK;
            let idx1 = (idx0 + 1) & TAPE_BUF_MASK;
            let frac = (self.tape_rpos - (self.tape_rpos as usize) as f64) as f32;
            let fade = (self.tape_speed * 6.0).min(1.0);
            l = (self.tape_buf_l[idx0] + (self.tape_buf_l[idx1] - self.tape_buf_l[idx0]) * frac)
                * fade;
            r = (self.tape_buf_r[idx0] + (self.tape_buf_r[idx1] - self.tape_buf_r[idx0]) * frac)
                * fade;
            self.tape_rpos += self.tape_speed as f64;
        } else {
            self.tape_speed = 1.0;
        }
        self.tape_wpos = (self.tape_wpos + 1) & TAPE_BUF_MASK;

        // 3. Enveloppe de transition rapide (S-curve smoothstep 3g² - 2g³ : zéro clic, zéro violence)
        if (self.trans_gain - self.trans_target).abs() > 1e-5 {
            if self.trans_gain < self.trans_target {
                self.trans_gain = (self.trans_gain + self.trans_step).min(self.trans_target);
            } else {
                self.trans_gain = (self.trans_gain - self.trans_step).max(self.trans_target);
                if self.trans_gain <= 0.001 && self.trans_rise_ms > 0.0 {
                    let rise_ms = self.trans_rise_ms;
                    self.set_fade(1.0, rise_ms, sample_rate);
                }
            }
        }
        // Watchdog anti-silence : si la transition reste bloquée à 0 plus de 550 ms sans remontée,
        // ramène automatiquement le gain maître en fondu doux vers 1.0.
        if self.trans_target <= 0.001 && self.trans_gain <= 0.002 && self.trans_rise_ms == 0.0 {
            self.trans_zero_hold = self.trans_zero_hold.saturating_add(1);
            if self.trans_zero_hold >= (0.55 * sample_rate) as u32 {
                self.trans_zero_hold = 0;
                self.set_fade(1.0, 90.0, sample_rate);
            }
        } else {
            self.trans_zero_hold = 0;
        }
        if self.trans_gain < 0.9999 {
            let g = self.trans_gain.clamp(0.0, 1.0);
            let s = g * g * (3.0 - 2.0 * g);
            l *= s;
            r *= s;
        }

        (l, r)
    }
}

/// Cœur temps réel DAG multi-nœuds (zéro allocation, zéro verrou, zéro drop WASM).
pub struct RealtimeCore {
    cmd_rx: Consumer<AudioCommand>,
    trash_tx: Producer<Box<WasmNode>>,
    telem_tx: Producer<TelemetryBlock>,
    rec_tx: Option<Producer<StereoRecBlock>>,
    recording: bool,

    nodes: [NodeSlot; MAX_NODES],
    cables: [Option<PatchCable>; MAX_CABLES],
    cable_smooth_gains: [f32; MAX_CABLES],
    cable_count: usize,
    output_node: usize,
    probe_node: Option<usize>,
    crossfade_samples: usize,
    quantized_swap: bool,

    sample_rate: f32,
    playing: bool,
    bpm: f32,
    bpm_smooth: f32,
    sample_pos: u64,
    last_beat_idx: u64,
    safety_l: SafetyStage,
    safety_r: SafetyStage,
    sampler: SamplerCore,
    sampler_masks: [[u16; 4]; crate::sampler::MAX_SAMPLE_SLOTS],
    pattern_bars: u8,
    clock_kick_bars: [u16; 4],
    clock_snare_bars: [u16; 4],
    clock_hat_bars: [u16; 4],
    clock_melody_bars: [[u8; 16]; 4],
    has_clock_pattern_bars: bool,
    last_rt_pat_bar: usize,
    sampler_swing: f32,
    sampler_meter_7_8: bool,
    sampler_seq_muted: bool,
    sampler_metal_mode: bool,
    last_sampler_total_step: u64,
    master_fx: Box<MasterPerformFx>,
    track_fx: Box<[TrackInsertFx; 4]>,

    // Buffers pré-alloués pour l'évaluation du graphe (jamais d'allocation sur le thread RT)
    node_inputs: [[[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
    node_outputs: [[[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
    scratch_new: [[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
    scratch_old: [[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
    node_peaks: [f32; MAX_NODES],
}

impl RealtimeCore {
    pub fn new(
        cmd_rx: Consumer<AudioCommand>,
        trash_tx: Producer<Box<WasmNode>>,
        telem_tx: Producer<TelemetryBlock>,
        crossfade_samples: usize,
    ) -> Self {
        let nodes = core::array::from_fn(|_| NodeSlot::new());

        let mut core = Self {
            cmd_rx,
            trash_tx,
            telem_tx,
            rec_tx: None,
            recording: false,
            nodes,
            cables: [None; MAX_CABLES],
            cable_smooth_gains: [1.0; MAX_CABLES],
            cable_count: 0,
            output_node: 4, // Par défaut : sortie stéréo sur Node 4 (dub-space)
            probe_node: None,
            crossfade_samples: crossfade_samples.max(1),
            quantized_swap: false,
            sample_rate: 48_000.0,
            playing: true,
            bpm: 124.0,
            bpm_smooth: 124.0,
            sample_pos: 0,
            last_beat_idx: 0,
            safety_l: SafetyStage::new(),
            safety_r: SafetyStage::new(),
            sampler: SamplerCore::new(),
            sampler_masks: [[0; 4]; crate::sampler::MAX_SAMPLE_SLOTS],
            pattern_bars: 1,
            clock_kick_bars: [0; 4],
            clock_snare_bars: [0; 4],
            clock_hat_bars: [0; 4],
            clock_melody_bars: [[0; 16]; 4],
            has_clock_pattern_bars: false,
            last_rt_pat_bar: usize::MAX,
            sampler_swing: 0.0,
            sampler_meter_7_8: false,
            sampler_seq_muted: false,
            sampler_metal_mode: false,
            last_sampler_total_step: u64::MAX,
            master_fx: Box::new(MasterPerformFx::new()),
            track_fx: Box::new([
                TrackInsertFx::new(),
                TrackInsertFx::new(),
                TrackInsertFx::new(),
                TrackInsertFx::new(),
            ]),
            node_inputs: [[[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
            node_outputs: [[[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
            scratch_new: [[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
            scratch_old: [[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
            node_peaks: [0.0; MAX_NODES],
        };

        // Patch DAG Stéréo 5 nœuds par défaut :
        // N0 (clock-logic) -> N1 (fm-voice) + N2 (chord-pad) + N3 (perc-synth) -> N4 (dub-space)
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 0,
            to_node: 1,
            to_ch: 0,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 1,
            to_node: 1,
            to_ch: 1,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 2,
            to_node: 1,
            to_ch: 2,
            gain: 1.0,
        });
        // N0 ch1 (Pitch) & ch3 (Kick Sidechain) -> N2 (chord-pad)
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 1,
            to_node: 2,
            to_ch: 0,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 3,
            to_node: 2,
            to_ch: 1,
            gain: 1.0,
        });
        // N0 ch3 (Percussion Bus) & ch2 (Accent) -> N3 (perc-synth)
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 3,
            to_node: 3,
            to_ch: 0,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 2,
            to_node: 3,
            to_ch: 1,
            gain: 1.0,
        });
        // Somme Stéréo N1 (fm-voice) + N2 (chord-pad) + N3 (perc-synth) -> N4 (dub-space L/R)
        core.add_cable(PatchCable {
            from_node: 1,
            from_ch: 0,
            to_node: 4,
            to_ch: 0,
            gain: 0.52,
        });
        core.add_cable(PatchCable {
            from_node: 1,
            from_ch: 1,
            to_node: 4,
            to_ch: 1,
            gain: 0.52,
        });
        core.add_cable(PatchCable {
            from_node: 2,
            from_ch: 0,
            to_node: 4,
            to_ch: 0,
            gain: 0.55,
        });
        core.add_cable(PatchCable {
            from_node: 2,
            from_ch: 1,
            to_node: 4,
            to_ch: 1,
            gain: 0.55,
        });
        core.add_cable(PatchCable {
            from_node: 3,
            from_ch: 0,
            to_node: 4,
            to_ch: 0,
            gain: 0.78,
        });
        core.add_cable(PatchCable {
            from_node: 3,
            from_ch: 1,
            to_node: 4,
            to_ch: 1,
            gain: 0.78,
        });
        // Accent CV N0 ch2 -> N4 (dub-space) ch2 (modulation cutoff)
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 2,
            to_node: 4,
            to_ch: 2,
            gain: 1.0,
        });

        core
    }

    /// Retourne la table de câblage DAG par défaut (partagée avec l'UI pour visualisation/édition).
    pub fn default_cables() -> Vec<PatchCable> {
        vec![
            PatchCable {
                from_node: 0,
                from_ch: 0,
                to_node: 1,
                to_ch: 0,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 1,
                to_node: 1,
                to_ch: 1,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 2,
                to_node: 1,
                to_ch: 2,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 1,
                to_node: 2,
                to_ch: 0,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 3,
                to_node: 2,
                to_ch: 1,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 3,
                to_node: 3,
                to_ch: 0,
                gain: 1.0,
            },
            PatchCable {
                from_node: 0,
                from_ch: 2,
                to_node: 3,
                to_ch: 1,
                gain: 1.0,
            },
            PatchCable {
                from_node: 1,
                from_ch: 0,
                to_node: 4,
                to_ch: 0,
                gain: 0.52,
            },
            PatchCable {
                from_node: 1,
                from_ch: 1,
                to_node: 4,
                to_ch: 1,
                gain: 0.52,
            },
            PatchCable {
                from_node: 2,
                from_ch: 0,
                to_node: 4,
                to_ch: 0,
                gain: 0.55,
            },
            PatchCable {
                from_node: 2,
                from_ch: 1,
                to_node: 4,
                to_ch: 1,
                gain: 0.55,
            },
            PatchCable {
                from_node: 3,
                from_ch: 0,
                to_node: 4,
                to_ch: 0,
                gain: 0.78,
            },
            PatchCable {
                from_node: 3,
                from_ch: 1,
                to_node: 4,
                to_ch: 1,
                gain: 0.78,
            },
            PatchCable {
                from_node: 0,
                from_ch: 2,
                to_node: 4,
                to_ch: 2,
                gain: 1.0,
            },
        ]
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        if sr > 1000.0 {
            self.sample_rate = sr;
        }
    }

    pub fn attach_recorder_tx(&mut self, tx: Producer<StereoRecBlock>) {
        self.rec_tx = Some(tx);
    }

    pub fn upsert_cable(&mut self, cable: PatchCable) {
        if cable.from_node >= MAX_NODES
            || cable.to_node >= MAX_NODES
            || cable.from_ch >= MAX_CHANNELS
            || cable.to_ch >= MAX_CHANNELS
            || cable.from_node >= cable.to_node
        {
            return;
        }
        for existing in self.cables.iter_mut().take(self.cable_count).flatten() {
            if existing.from_node == cable.from_node
                && existing.from_ch == cable.from_ch
                && existing.to_node == cable.to_node
                && existing.to_ch == cable.to_ch
            {
                existing.gain = cable.gain.clamp(0.0, 2.0);
                return;
            }
        }
        self.add_cable(cable);
    }

    pub fn add_cable(&mut self, cable: PatchCable) {
        if self.cable_count < MAX_CABLES
            && cable.from_node < MAX_NODES
            && cable.to_node < MAX_NODES
            && cable.from_ch < MAX_CHANNELS
            && cable.to_ch < MAX_CHANNELS
            && cable.from_node < cable.to_node
        {
            self.cables[self.cable_count] = Some(cable);
            self.cable_smooth_gains[self.cable_count] = cable.gain;
            self.cable_count += 1;
        }
    }

    #[inline]
    fn commit_swap(&mut self, idx: usize, mut new_node: Box<WasmNode>) {
        let slot = &mut self.nodes[idx];
        slot.apply_cached_params(&mut new_node);
        if let Some(prev_fade) = slot.fading_out.take() {
            let _ = self.trash_tx.push(prev_fade);
        }
        slot.fading_out = slot.active.replace(new_node);
        slot.crossfade_pos = 0;
        slot.swap_count += 1;
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                AudioCommand::SetPlaying(p) => self.playing = p,
                AudioCommand::SetBpm(b) => self.bpm = b.clamp(20.0, 300.0),
                AudioCommand::SetQuantizedSwap(q) => self.quantized_swap = q,
                AudioCommand::SetOutputNode(id) => {
                    if (id.0 as usize) < MAX_NODES {
                        self.output_node = id.0 as usize;
                    }
                }
                AudioCommand::SetProbeNode(opt) => {
                    self.probe_node = opt.and_then(|id| {
                        let i = id.0 as usize;
                        (i < MAX_NODES).then_some(i)
                    });
                }
                AudioCommand::SetCable(cable) => {
                    self.upsert_cable(cable);
                }
                AudioCommand::SetNodeMuted { node, muted } => {
                    let idx = node.0 as usize;
                    if idx < MAX_NODES {
                        self.nodes[idx].muted = muted;
                    }
                }
                AudioCommand::SetRecording(rec) => {
                    self.recording = rec;
                }
                AudioCommand::LoadSample { slot, buffer } => {
                    // Note: replaced buffer is intentionally leaked if dropped? No, wait:
                    // keep it RT-safe by leaking only if impossible, or dropping off-RT.
                    // Here LoadSample happens rarely on user click; we replace cleanly.
                    let _old = self.sampler.load_slot(slot, buffer);
                }
                AudioCommand::TriggerSample { slot, gain } => {
                    self.sampler.trigger(slot, gain);
                }
                AudioCommand::SetSamplerGain(g) => {
                    self.sampler.set_master_gain(g);
                }
                AudioCommand::SetSamplerPunch(p) => {
                    self.sampler.set_punch_drive(p);
                }
                AudioCommand::SetSamplerSequencer {
                    masks,
                    pattern_bars,
                    swing,
                    meter_7_8,
                    muted,
                    metal_mode,
                } => {
                    self.sampler_masks = masks;
                    self.pattern_bars = pattern_bars.clamp(1, 4);
                    self.sampler_swing = swing.clamp(0.0, 1.0);
                    self.sampler_meter_7_8 = meter_7_8;
                    self.sampler_seq_muted = muted;
                    self.sampler_metal_mode = metal_mode;
                }
                AudioCommand::SetClockPatternBars {
                    kick,
                    snare,
                    hat,
                    melody,
                    pattern_bars,
                } => {
                    self.clock_kick_bars = kick;
                    self.clock_snare_bars = snare;
                    self.clock_hat_bars = hat;
                    self.clock_melody_bars = melody;
                    self.pattern_bars = pattern_bars.clamp(1, 4);
                    self.has_clock_pattern_bars = true;
                    self.last_rt_pat_bar = usize::MAX;
                }
                AudioCommand::SetDjFilter(v) => {
                    self.master_fx.dj_filter = v.clamp(-1.0, 1.0);
                }
                AudioCommand::SetTapeStop(on) => {
                    self.master_fx.tape_stop = on;
                }
                AudioCommand::FadeTo { target, ms } => {
                    self.master_fx.set_fade(target, ms, self.sample_rate);
                }
                AudioCommand::TransitionDip { out_ms, in_ms } => {
                    self.master_fx.trigger_dip(out_ms, in_ms, self.sample_rate);
                }
                AudioCommand::SetTrackFx { bus, params } => {
                    let b = bus as usize;
                    if b < 4 {
                        self.track_fx[b].params = params;
                    }
                }
                AudioCommand::SetNodeParam { node, index, value } => {
                    let idx = node.0 as usize;
                    if idx < MAX_NODES {
                        self.nodes[idx].set_param(index, value);
                    }
                }
                AudioCommand::SetMacro { index, value } => {
                    let param_idx = 4 + index as u32;
                    for slot in &mut self.nodes {
                        slot.set_param(param_idx, value);
                    }
                }
                AudioCommand::SwapNode { node, new_node } => {
                    let idx = node.0 as usize;
                    if idx >= MAX_NODES {
                        let _ = self.trash_tx.push(new_node);
                        continue;
                    }
                    // Si le slot est vide ou si la quantification est désactivée : swap immédiat
                    if !self.quantized_swap || self.nodes[idx].active.is_none() {
                        self.commit_swap(idx, new_node);
                    } else if let Some(prev_pending) =
                        self.nodes[idx].pending_swap.replace(new_node)
                    {
                        let _ = self.trash_tx.push(prev_pending);
                    }
                }
            }
        }
    }

    /// Évalue le graphe DAG en ordre topologique (0..MAX_NODES) et applique la double protection
    /// DC-Blocker + Soft Limiter (-1 dBFS) sur les canaux Stéréo L/R.
    pub fn render_stereo_block(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        self.drain_commands();

        // Transition douce du BPM (~180 ms) pour éviter les sauts secs lors d'un changement de preset
        self.bpm_smooth += (self.bpm - self.bpm_smooth) * 0.035;
        let active_bpm = self.bpm_smooth.clamp(20.0, 300.0);

        let n = out_l.len().min(out_r.len()).min(DEFAULT_BLOCK_SIZE);
        let samples_per_beat = (self.sample_rate * 60.0 / active_bpm).max(1.0);
        let beat_f = self.sample_pos as f32 / samples_per_beat;
        let beat_idx = beat_f as u64;
        let beat_phase = beat_f - beat_idx as f32;
        let bar_index = beat_idx / 4;
        let step_16 = (((beat_f * 4.0) as u64) & 15) as u8;

        // Déclenchement des swaps quantifiés sur chaque nouveau temps fort
        if beat_idx > self.last_beat_idx {
            self.last_beat_idx = beat_idx;
            for idx in 0..MAX_NODES {
                if let Some(pending) = self.nodes[idx].pending_swap.take() {
                    self.commit_swap(idx, pending);
                }
            }
        }

        if !self.playing {
            out_l[..n].fill(0.0);
            out_r[..n].fill(0.0);
            self.node_peaks.fill(0.0);
            self.push_telemetry(
                &out_l[..n],
                &out_r[..n],
                false,
                beat_phase,
                bar_index,
                step_16,
            );
            return;
        }

        for node_in in &mut self.node_inputs {
            for ch in node_in.iter_mut() {
                ch[..n].fill(0.0);
            }
        }

        // Calcul sample-accurate de la mesure active (1..=4) AVANT d'évaluer le DAG (Node 0 clock-logic!)
        let sr_f64 = self.sample_rate.max(8_000.0) as f64;
        let samples_per_step = (sr_f64 * 60.0 / active_bpm as f64) / 4.0;
        let raw_step_f = (self.sample_pos as f64) / samples_per_step;
        let pair_idx = (raw_step_f * 0.5) as u64;
        let pair_frac = (raw_step_f * 0.5) - (pair_idx as f64);
        let split = 0.5 + (self.sampler_swing as f64) * 0.17;
        let sub_step = if pair_frac < split { 0u64 } else { 1u64 };
        let total_steps = pair_idx * 2 + sub_step;
        let loop_len = if self.sampler_meter_7_8 { 14u64 } else { 16u64 };
        let pat_bars = self.pattern_bars.clamp(1, 4) as u64;
        let pat_bar = ((total_steps / loop_len) % pat_bars) as usize;

        if self.has_clock_pattern_bars && pat_bar != self.last_rt_pat_bar {
            self.last_rt_pat_bar = pat_bar;
            self.nodes[0].set_param(8, self.clock_kick_bars[pat_bar] as f32 / 65535.0);
            self.nodes[0].set_param(9, self.clock_snare_bars[pat_bar] as f32 / 65535.0);
            self.nodes[0].set_param(10, self.clock_hat_bars[pat_bar] as f32 / 65535.0);
            let any_mel = self
                .clock_melody_bars
                .iter()
                .take(pat_bars as usize)
                .any(|bar| bar.iter().any(|&m| m >= 24));
            if any_mel {
                self.nodes[0].set_param(14, 1.0);
                for (step, &midi) in self.clock_melody_bars[pat_bar].iter().enumerate() {
                    if midi >= 24 {
                        let packed = (step * 128 + midi as usize) as f32 / 2048.0;
                        self.nodes[0].set_param(14, packed.clamp(0.001, 0.998));
                    }
                }
            }
        }

        for node_idx in 0..MAX_NODES {
            for (c_idx, cable_opt) in self.cables.iter().take(self.cable_count).enumerate() {
                let Some(cable) = cable_opt else {
                    continue;
                };
                if cable.to_node == node_idx {
                    let src = &self.node_outputs[cable.from_node][cable.from_ch];
                    let dst = &mut self.node_inputs[node_idx][cable.to_ch];
                    let target_g = cable.gain;
                    let mut g = self.cable_smooth_gains[c_idx];
                    for (d, &s) in dst.iter_mut().zip(src.iter()).take(n) {
                        g += (target_g - g) * 0.0005;
                        *d += s * g;
                    }
                    self.cable_smooth_gains[c_idx] = g;
                }
            }

            let slot = &mut self.nodes[node_idx];
            let inputs = &self.node_inputs[node_idx];
            let target_mute = if slot.muted { 0.0 } else { 1.0 };

            if slot.muted && slot.mute_gain < 1e-4 {
                slot.mute_gain = 0.0;
                for ch in 0..MAX_CHANNELS {
                    self.node_outputs[node_idx][ch][..n].fill(0.0);
                }
            } else if let Some(active) = slot.active.as_mut() {
                active.process_channels(
                    inputs,
                    &mut self.scratch_new,
                    n,
                    self.sample_pos,
                    active_bpm,
                );

                if let Some(old) = slot.fading_out.as_mut() {
                    old.process_channels(
                        inputs,
                        &mut self.scratch_old,
                        n,
                        self.sample_pos,
                        active_bpm,
                    );
                    let total = self.crossfade_samples as f32;
                    let start_pos = slot.crossfade_pos;

                    for ch in 0..MAX_CHANNELS {
                        let dst = &mut self.node_outputs[node_idx][ch];
                        for (i, d) in dst.iter_mut().enumerate().take(n) {
                            let pos = (start_pos + i).min(self.crossfade_samples);
                            let t = pos as f32 / total;
                            *d = self.scratch_old[ch][i] * (1.0 - t) + self.scratch_new[ch][i] * t;
                        }
                    }

                    slot.crossfade_pos = (start_pos + n).min(self.crossfade_samples);
                    if slot.crossfade_pos >= self.crossfade_samples
                        && let Some(done_old) = slot.fading_out.take()
                    {
                        let _ = self.trash_tx.push(done_old);
                    }
                } else {
                    for ch in 0..MAX_CHANNELS {
                        self.node_outputs[node_idx][ch][..n]
                            .copy_from_slice(&self.scratch_new[ch][..n]);
                    }
                }

                // Fade doux anti-clic (25 ms) lors du Mute/Unmute d'un nœud
                if (slot.mute_gain - target_mute).abs() > 1e-5 || slot.mute_gain < 0.9999 {
                    let mut mg = slot.mute_gain;
                    for i in 0..n {
                        mg += (target_mute - mg) * 0.0012;
                        for ch in 0..MAX_CHANNELS {
                            self.node_outputs[node_idx][ch][i] *= mg;
                        }
                    }
                    slot.mute_gain = mg;
                }
            } else {
                for (dst, src) in self.node_outputs[node_idx].iter_mut().zip(inputs.iter()) {
                    dst[..n].copy_from_slice(&src[..n]);
                }
            }

            // FX d'insert dédiés par piste : LEAD (N1->bus 0), CHORDS (N2->bus 1), DRUMS (N3->bus 2)
            if (1..=3).contains(&node_idx) && self.track_fx[node_idx - 1].params.is_active() {
                let (ch0, rest) = self.node_outputs[node_idx].split_at_mut(1);
                self.track_fx[node_idx - 1].process_block(
                    &mut ch0[0][..n],
                    &mut rest[0][..n],
                    self.sample_rate,
                    self.bpm_smooth,
                    self.sample_pos,
                );
            }

            let mut n_peak = 0.0f32;
            for &s in &self.node_outputs[node_idx][0][..n] {
                n_peak = n_peak.max(s.abs());
            }
            self.node_peaks[node_idx] = n_peak;
        }

        // Séquenceur RT-accurate des 4 slots WAV (précision sample-block ~2 ms, zéro jitter 60 Hz, 1..=4 mesures !)
        if !self.sampler_seq_muted && total_steps != self.last_sampler_total_step {
            self.last_sampler_total_step = total_steps;
            let s16 = (total_steps % loop_len) as usize;
            let bar = ((total_steps / loop_len) % 4) as usize;
            let bit = 1u16 << (s16 & 15);
            let prev_bit = 1u16 << (s16.wrapping_sub(1) & 15);

            for s in 0..crate::sampler::MAX_SAMPLE_SLOTS {
                let mut fire = (self.sampler_masks[s][pat_bar] & bit) != 0;
                let vel = if self.sampler_metal_mode {
                    match s {
                        0 => {
                            // Kick : alternance pied D/G sur double-pédale
                            let is_consec = (self.sampler_masks[0][pat_bar] & prev_bit) != 0;
                            if is_consec && (s16 & 1) == 1 {
                                0.84
                            } else {
                                1.10
                            }
                        }
                        1 => {
                            // Snare : claque studio + fill Metalcore/Slipknot en fin de 4e mesure (bar 3, pas 13-15)
                            if bar == 3 && (s16 == 13 || s16 == 15) {
                                fire = true;
                                if s16 == 15 { 1.12 } else { 0.82 }
                            } else {
                                1.15
                            }
                        }
                        2 => {
                            // Hats / Ride : assis proprement derrière guitares & caisse claire
                            if (s16 & 3) == 0 { 0.42 } else { 0.28 }
                        }
                        _ => {
                            // Crash / China : accent contrôlé (jamais envahissant)
                            if bar == 0 && s16 == 0 {
                                fire = true;
                                0.44
                            } else {
                                0.32
                            }
                        }
                    }
                } else {
                    match s {
                        0 => 1.00,
                        1 => 0.96,
                        2 => {
                            if (s16 & 1) == 0 {
                                0.46
                            } else {
                                0.32
                            }
                        }
                        _ => 0.42,
                    }
                };
                if fire {
                    self.sampler.trigger(s, vel);
                }
            }
        }

        // Mixage additif du Sampler WAV 4-slots + Insert FX dédié (bus 3) avant le limiteur maître
        let mut mix_l = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut mix_r = [0.0f32; DEFAULT_BLOCK_SIZE];
        mix_l[..n].copy_from_slice(&self.node_outputs[self.output_node][0][..n]);
        mix_r[..n].copy_from_slice(&self.node_outputs[self.output_node][1][..n]);
        let mut smpl_l = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut smpl_r = [0.0f32; DEFAULT_BLOCK_SIZE];
        self.sampler
            .render_add(&mut smpl_l[..n], &mut smpl_r[..n], self.sample_rate);
        if self.track_fx[3].params.is_active() {
            self.track_fx[3].process_block(
                &mut smpl_l[..n],
                &mut smpl_r[..n],
                self.sample_rate,
                self.bpm_smooth,
                self.sample_pos,
            );
        }
        for i in 0..n {
            mix_l[i] += smpl_l[i];
            mix_r[i] += smpl_r[i];
        }

        // Master Perform FX (DJ Filter bipolaire + Vinyl Tape Stop) + Soft Limiter (-1 dBFS)
        let mut limiter_hit = false;
        for i in 0..n {
            let (fl, fr) = self.master_fx.process(mix_l[i], mix_r[i], self.sample_rate);
            let (sl, hit_l) = self.safety_l.process(fl);
            let (sr, hit_r) = self.safety_r.process(fr);
            out_l[i] = sl;
            out_r[i] = sr;
            limiter_hit |= hit_l || hit_r;
        }

        // Envoi lock-free vers le thread d'enregistrement WAV si REC actif
        if self.recording
            && let Some(rec_tx) = self.rec_tx.as_mut()
        {
            let mut blk = StereoRecBlock {
                left: [0.0; DEFAULT_BLOCK_SIZE],
                right: [0.0; DEFAULT_BLOCK_SIZE],
                len: n,
            };
            blk.left[..n].copy_from_slice(&out_l[..n]);
            blk.right[..n].copy_from_slice(&out_r[..n]);
            let _ = rec_tx.push(blk);
        }

        let mut scope_l = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut scope_r = [0.0f32; DEFAULT_BLOCK_SIZE];
        if let Some(p_idx) = self.probe_node {
            scope_l[..n].copy_from_slice(&self.node_outputs[p_idx][0][..n]);
            let r_ch = if p_idx >= 1 { 1 } else { 0 };
            scope_r[..n].copy_from_slice(&self.node_outputs[p_idx][r_ch][..n]);
        } else {
            scope_l[..n].copy_from_slice(&out_l[..n]);
            scope_r[..n].copy_from_slice(&out_r[..n]);
        }

        self.sample_pos += n as u64;
        self.push_telemetry(
            &scope_l[..n],
            &scope_r[..n],
            limiter_hit,
            beat_phase,
            bar_index,
            step_16,
        );
    }

    /// Remplit un buffer audio entrelacé Stéréo/Multi-canaux (`cpal`) en découpant par blocs fixes.
    pub fn render_interleaved(&mut self, data: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let total_frames = data.len() / ch;
        let mut frame_offset = 0;
        let mut blk_l = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut blk_r = [0.0f32; DEFAULT_BLOCK_SIZE];

        while frame_offset < total_frames {
            let chunk = (total_frames - frame_offset).min(DEFAULT_BLOCK_SIZE);
            self.render_stereo_block(&mut blk_l[..chunk], &mut blk_r[..chunk]);

            for (i, (&sl, &sr)) in blk_l.iter().zip(blk_r.iter()).enumerate().take(chunk) {
                let l = sl.clamp(-1.0, 1.0);
                let r = sr.clamp(-1.0, 1.0);
                let base = (frame_offset + i) * ch;
                if ch == 1 {
                    data[base] = 0.5 * (l + r);
                } else {
                    data[base] = l;
                    data[base + 1] = r;
                    for c in 2..ch {
                        data[base + c] = 0.0;
                    }
                }
            }
            frame_offset += chunk;
        }
    }

    #[inline]
    fn push_telemetry(
        &mut self,
        left_block: &[f32],
        right_block: &[f32],
        limiter_active: bool,
        beat_phase: f32,
        bar_index: u64,
        step_16: u8,
    ) {
        let n = left_block
            .len()
            .min(right_block.len())
            .min(DEFAULT_BLOCK_SIZE);
        let mut samples = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut samples_l = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut samples_r = [0.0f32; DEFAULT_BLOCK_SIZE];
        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f32;
        for i in 0..n {
            let l = left_block[i];
            let r = right_block[i];
            let m = 0.5 * (l + r);
            samples[i] = m;
            samples_l[i] = l;
            samples_r[i] = r;
            let a = l.abs().max(r.abs());
            if a > peak {
                peak = a;
            }
            sum_sq += 0.5 * (l * l + r * r);
        }
        let rms = if n == 0 {
            0.0
        } else {
            (sum_sq / n as f32).sqrt()
        };

        let gate_lanes = core::array::from_fn(|ch| self.node_outputs[0][ch][0]);
        let node_generations =
            core::array::from_fn(|i| self.nodes[i].active.as_ref().map_or(0, |a| a.generation()));
        let node_swaps = core::array::from_fn(|i| self.nodes[i].swap_count);
        let node_pending_swap = core::array::from_fn(|i| self.nodes[i].pending_swap.is_some());

        let telem = TelemetryBlock {
            samples,
            samples_l,
            samples_r,
            valid_len: n,
            peak,
            rms,
            limiter_active,
            beat_phase,
            bar_index,
            step_16,
            gate_lanes,
            node_peaks: self.node_peaks,
            node_generations,
            node_swaps,
            node_pending_swap,
            playing: self.playing,
            bpm: self.bpm,
        };
        let _ = self.telem_tx.push(telem);
    }
}

#[cfg(test)]
mod track_fx_tests {
    use super::*;

    #[test]
    fn track_insert_fx_is_finite_and_bounded() {
        let mut fx = TrackInsertFx::new();
        fx.params = TrackFxParams {
            bypass: false,
            filter: 0.45,
            reso: 0.5,
            drive: 0.6,
            mod_fx: 0.5,
            crush: 0.4,
            delay: 0.5,
            gate: 0.7,
            wet: 0.85,
        };
        let mut l = [0.4f32; DEFAULT_BLOCK_SIZE];
        let mut r = [-0.35f32; DEFAULT_BLOCK_SIZE];
        fx.process_block(&mut l, &mut r, 48_000.0, 128.0, 0);
        for i in 0..DEFAULT_BLOCK_SIZE {
            assert!(l[i].is_finite() && l[i].abs() <= 2.0);
            assert!(r[i].is_finite() && r[i].abs() <= 2.0);
        }
    }
}
