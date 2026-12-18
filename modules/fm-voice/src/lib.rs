#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `fm-voice` (ABI v2) : Synthétiseur Multi-Moteurs 6 voix distinctes (param 8 = ENGINE).
//! - 0 : ACID 303 (Saw/Square + filtre résonant squelchy)
//! - 1 : REESE BASS (Sub sinus C1 + double saw désaccordée + LFO filtre)
//! - 2 : ROCK GUITAR (Karplus-Strong corde pincée + Overdrive lampe asymétrique + Baffle 12")
//! - 3 : DYSTOPIC BRASS (3 oscillateurs CS-style veloutés + drift analogique + enveloppe lente)
//! - 4 : FM PLUCK (Modulation FM 2 opérateurs cristalline)
//! - 5 : BASS HOUSE WUB (Sub sinus massif + FM Growl Waveshaper + Wobble LFO sync BPM + Pitch Bounce)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

const DT_DELAY_LEN: usize = 1024;
const DT_DELAY_MASK: usize = DT_DELAY_LEN - 1;

// Ligne de retard ~11.5 ms pour la 2e prise guitare stéréo double-trackée (L/R Wall of Sound)
static mut DT_R_BUF: [f32; DT_DELAY_LEN] = [0.0; DT_DELAY_LEN];

/// Modèle de Baffle 4x12" Celestion Vintage 30 + Micro SM57 (zéro libm, ultra-stable à 48 kHz) :
/// - Coupe-bas 85 Hz (excursion HP)
/// - Résonance caisson 118 Hz (+5 dB palm-mute thump)
/// - Creux médiums Mesa/5150 à 480 Hz (-5 dB anti-son synthé nasal)
/// - Bosse vocale Celestion V30 à 2.45 kHz (+6 dB morsure guitare)
/// - Filtre 4 pôles cône papier à 4.6 kHz (supprime le fizz aigu)
#[derive(Copy, Clone)]
struct CabV30 {
    hp: f32,
    // SVF 1 : Bosse résonance caisson 118 Hz
    thump_lp: f32,
    thump_bp: f32,
    // SVF 2 : Creux médiums 480 Hz
    scoop_lp: f32,
    scoop_bp: f32,
    // SVF 3 : Bosse Celestion V30 2.45 kHz
    bite_lp: f32,
    bite_bp: f32,
    // Cône 4 pôles @ ~4.6 kHz
    cone1: f32,
    cone2: f32,
    cone3: f32,
    cone4: f32,
    // Inter-stage coupling HPF pour le préampli 12AX7 4 étages
    pre_hp1: f32,
    pre_hp2: f32,
    pre_hp3: f32,
    prev_in: f32,
}

impl CabV30 {
    const fn new() -> Self {
        Self {
            hp: 0.0,
            thump_lp: 0.0,
            thump_bp: 0.0,
            scoop_lp: 0.0,
            scoop_bp: 0.0,
            bite_lp: 0.0,
            bite_bp: 0.0,
            cone1: 0.0,
            cone2: 0.0,
            cone3: 0.0,
            cone4: 0.0,
            pre_hp1: 0.0,
            pre_hp2: 0.0,
            pre_hp3: 0.0,
            prev_in: 0.0,
        }
    }

    /// 4 étages 12AX7 asymétriques (Peavey 5150 / Mesa Rectifier) avec suréchantillonnage 2x anti-aliasing
    #[inline(always)]
    fn process_preamp_2x(&mut self, x: f32, drive: f32) -> f32 {
        let mid = 0.5 * (self.prev_in + x);
        self.prev_in = x;
        let y0 = self.preamp_step(mid, drive);
        let y1 = self.preamp_step(x, drive);
        0.5 * (y0 + y1)
    }

    #[inline(always)]
    fn preamp_step(&mut self, x: f32, drive: f32) -> f32 {
        // Étage 1 : Tube Screamer TS9 HPF serré (145 Hz @ 96 kHz) + 1re triode 12AX7
        self.pre_hp1 += (x - self.pre_hp1) * 0.0095;
        let ts9 = x - self.pre_hp1 * 0.92;
        let g1 = 2.8 + drive * 6.5;
        let s1 = triode_clip(ts9 * g1 + 0.08);

        // Étage 2 : Condensateur inter-étage + 2e triode 12AX7 (saturation asymétrique)
        self.pre_hp2 += (s1 - self.pre_hp2) * 0.011;
        let c2 = s1 - self.pre_hp2;
        let g2 = 2.4 + drive * 5.2;
        let s2 = triode_clip(c2 * g2 - 0.11);

        // Étage 3 : 3e triode 12AX7 High-Gain
        self.pre_hp3 += (s2 - self.pre_hp3) * 0.008;
        let c3 = s2 - self.pre_hp3;
        let g3 = 1.9 + drive * 3.8;
        let s3 = triode_clip(c3 * g3 + 0.06);

        // Étage 4 : Push-pull 6L6 Power Amp (compression symétrique chaude)
        soft_sat(s3 * (1.4 + drive * 1.2))
    }

    /// Simulation Baffle 4x12" Celestion V30 + SM57 (L ou R indépendant)
    #[inline(always)]
    fn process_cab(&mut self, x: f32, sr: f32, bright: f32) -> f32 {
        // 1. Coupe-bas caisson ~85 Hz
        let hp_c = (TAU * 85.0 / sr).clamp(0.004, 0.08);
        self.hp += (x - self.hp) * hp_c;
        let s = x - self.hp;

        // 2. Bosse résonance caisson 118 Hz (SVF BP, Q ~ 1.6)
        let f_thump = (TAU * 118.0 / sr).clamp(0.008, 0.12);
        let h_thump = s - self.thump_lp - 0.62 * self.thump_bp;
        self.thump_bp += f_thump * h_thump;
        self.thump_lp += f_thump * self.thump_bp;

        // 3. Creux médiums Mesa/5150 à 480 Hz (SVF BP soustrait)
        let f_scoop = (TAU * 480.0 / sr).clamp(0.02, 0.30);
        let h_scoop = s - self.scoop_lp - 0.85 * self.scoop_bp;
        self.scoop_bp += f_scoop * h_scoop;
        self.scoop_lp += f_scoop * self.scoop_bp;

        // 4. Bosse vocale Celestion V30 à 2.35..2.85 kHz
        let bite_hz = 2150.0 + bright * 850.0;
        let f_bite = (TAU * bite_hz / sr).clamp(0.10, 0.58);
        let h_bite = s - self.bite_lp - 0.68 * self.bite_bp;
        self.bite_bp += f_bite * h_bite;
        self.bite_lp += f_bite * self.bite_bp;

        let shaped =
            s + self.thump_bp * 0.62 - self.scoop_bp * 0.48 + self.bite_bp * (0.58 + bright * 0.36);

        // 5. Cône papier 12" (4 pôles raides ~3.6..5.2 kHz = zéro fizz numérique!)
        let cone_hz = 3400.0 + bright * 1800.0;
        let fc = (TAU * cone_hz / sr).clamp(0.18, 0.64);
        self.cone1 += (shaped - self.cone1) * fc;
        self.cone2 += (self.cone1 - self.cone2) * fc;
        self.cone3 += (self.cone2 - self.cone3) * fc;
        self.cone4 += (self.cone3 - self.cone4) * fc;
        self.cone4
    }
}

#[inline(always)]
fn triode_clip(x: f32) -> f32 {
    // Saturation asymétrique 12AX7 : grille positive clippée sèchement, cathode négative plus douce (harmoniques paires!)
    if x >= 0.0 {
        let a = x * 1.35;
        a / (1.0 + a)
    } else {
        let a = -x * 0.88;
        -(a / (1.0 + a * 0.78))
    }
}

struct VoiceState {
    sample_rate: f32,
    ph1: f32,
    ph2: f32,
    ph3: f32,
    ph_lfo: f32,
    // Phase-locked analog sub-octave sine (-1 oct, 34..100 Hz) pour assise profonde
    sub_ph: f32,
    freq_smooth: f32,
    env: f32,
    f_env: f32,
    pick_env: f32,
    prev_gate: f32,
    lp1: f32,
    lp2: f32,
    lp3: f32,
    lp4: f32,
    ph4: f32,
    // États dédiés Guitare Metal Double-Trackée (6 oscillateurs micro chevalet + 2 chaînes 5150/V30 L & R)
    g_ph: [f32; 6],
    cab_l: CabV30,
    cab_r: CabV30,
    dt_pos: usize,
    rng: u32,

    p0_color: f32,
    p1_filter: f32,
    p2_decay: f32,
    p3_gain: f32,
    s_p0: f32,
    s_p1: f32,
    s_p2: f32,
    s_p3: f32,

    energy: f32,
    tension: f32,
    morph: f32,
    engine: usize,
}

static mut STATE: VoiceState = VoiceState {
    sample_rate: 48_000.0,
    ph1: 0.0,
    ph2: 0.0,
    ph3: 0.0,
    ph_lfo: 0.0,
    sub_ph: 0.0,
    freq_smooth: 65.41,
    env: 0.0,
    f_env: 0.0,
    pick_env: 0.0,
    prev_gate: 0.0,
    lp1: 0.0,
    lp2: 0.0,
    lp3: 0.0,
    lp4: 0.0,
    ph4: 0.0,
    g_ph: [0.0, 0.17, 0.39, 0.61, 0.23, 0.77],
    cab_l: CabV30::new(),
    cab_r: CabV30::new(),
    dt_pos: 0,
    rng: 0x1357_9BDF,
    p0_color: 0.74,
    p1_filter: 0.62,
    p2_decay: 0.66,
    p3_gain: 0.96,
    s_p0: 0.74,
    s_p1: 0.62,
    s_p2: 0.66,
    s_p3: 0.96,
    energy: 0.85,
    tension: 0.50,
    morph: 0.48,
    engine: 5, // Bass House Wub prêt par défaut
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

#[inline(always)]
fn fast_sin(mut angle: f32) -> f32 {
    let k = (angle / TAU) as i32;
    angle -= (k as f32) * TAU;
    if angle < 0.0 {
        angle += TAU;
    }
    let x = angle - PI;
    let ax = if x < 0.0 { -x } else { x };
    let y = (4.0 / PI) * x - (4.0 / (PI * PI)) * x * ax;
    let ay = if y < 0.0 { -y } else { y };
    -(0.225 * (y * ay - y) + y)
}

#[inline(always)]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

#[inline(always)]
fn soft_sat(x: f32) -> f32 {
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

#[inline(always)]
fn tube_overdrive(x: f32, drive: f32) -> f32 {
    let g = x * (1.5 + drive * 6.5);
    if g >= 0.0 {
        soft_sat(g * 1.15)
    } else {
        soft_sat(g * 0.85) * 0.92
    }
}

#[inline(always)]
fn next_noise(st: &mut VoiceState) -> f32 {
    let mut x = st.rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    st.rng = x;
    ((x >> 9) as f32 / 8_388_608.0) - 1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_init(sample_rate: f32, _block_size: u32) {
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        st.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.p0_color = v,
            1 => st.p1_filter = v,
            2 => st.p2_decay = v,
            3 => st.p3_gain = v,
            4 => st.energy = v,
            6 => st.tension = v,
            7 => st.morph = v,
            8 => st.engine = ((v * 7.0 + 0.5) as usize).min(7),
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_input_ptr() -> *mut f32 {
    core::ptr::addr_of_mut!(INPUT_BUF) as *mut f32
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_output_ptr() -> *const f32 {
    core::ptr::addr_of!(OUTPUT_BUF) as *const f32
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_process(block_size: u32, _sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let engine = st.engine;
        let beat_hz = bpm.clamp(60.0, 220.0) / 60.0;

        for i in 0..n {
            st.s_p0 += (st.p0_color - st.s_p0) * 0.001;
            st.s_p1 += (st.p1_filter - st.s_p1) * 0.001;
            st.s_p2 += (st.p2_decay - st.s_p2) * 0.001;
            st.s_p3 += (st.p3_gain - st.s_p3) * 0.001;

            let gate = INPUT_BUF[i];
            let rising = gate > 0.5 && st.prev_gate <= 0.5;
            st.prev_gate = gate;

            let raw_hz = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let target_hz = if raw_hz > 20.0 {
                raw_hz.clamp(28.0, 880.0)
            } else {
                65.41
            };

            let glide_c = if engine == 1 || engine == 3 {
                0.0012 + (1.0 - st.s_p2) * 0.006
            } else {
                0.025
            };
            st.freq_smooth += (target_hz - st.freq_smooth) * glide_c;

            let mut stereo_r_override: Option<f32> = None;
            let sample = match engine {
                // ===== 0: ACID 303 =====
                0 => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        let dec = 0.9988 + st.s_p2 * 0.00105;
                        st.env *= dec;
                    }
                    st.ph1 += st.freq_smooth / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let saw = st.ph1 * 2.0 - 1.0;
                    let sq = if st.ph1 < 0.5 { 0.85 } else { -0.85 };
                    let osc = saw * (1.0 - st.s_p0) + sq * st.s_p0;

                    let cut_hz = 160.0
                        + (st.s_p1 * 0.5 + st.env * 0.55 + st.energy * 0.25).clamp(0.0, 1.0)
                            * 3200.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.015, 0.78);
                    let reso = (0.28 + st.tension * 0.32 + st.s_p1 * 0.12).clamp(0.0, 0.70);
                    let fb = (osc - st.lp2 * reso * 2.2).clamp(-2.5, 2.5);
                    st.lp1 += fc * (fb - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    soft_sat(st.lp2 * 1.9) * st.env
                }

                // ===== 1: REESE DNB BASS =====
                1 => {
                    let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                    let rate = if target_e > st.env { 0.016 } else { 0.0018 };
                    st.env += (target_e - st.env) * rate;

                    st.ph1 += st.freq_smooth / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let sub = fast_sin(st.ph1 * TAU);

                    let det = 0.006 + st.s_p0 * 0.014 + st.morph * 0.008;
                    let mid_hz = st.freq_smooth * 2.0;
                    st.ph2 += (mid_hz * (1.0 + det)) / sr;
                    st.ph3 += (mid_hz * (1.0 - det)) / sr;
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    let saw = (st.ph2 * 2.0 - 1.0) * 0.5 + (st.ph3 * 2.0 - 1.0) * 0.5;

                    st.ph_lfo += (0.5 + st.tension * 2.2) / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let lfo = 0.5 + 0.5 * fast_sin(st.ph_lfo * TAU);

                    let cut_hz = 130.0
                        + (st.s_p1 * 0.65 + st.energy * 0.25 + lfo * 0.35).clamp(0.0, 1.0) * 1450.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.01, 0.72);
                    let reso = (st.tension * 0.45 + st.s_p0 * 0.28).clamp(0.0, 0.76);
                    let fb = (saw - st.lp2 * reso * 1.5).clamp(-2.0, 2.0);
                    st.lp1 += fc * (fb - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);

                    let mid = soft_sat(st.lp2 * (1.4 + st.s_p0 * 1.9)) * (0.38 + st.s_p0 * 0.52);
                    soft_sat((sub * 0.72 + mid) * st.env)
                }

                // ===== 2: HIGH-GAIN 5150 / MESA METAL & ROCK GUITAR (DOUBLE-TRACKED STEREO + 4x12" V30 CAB) =====
                2 => {
                    // Corde électrique + Micro chevalet EMG-81 (peigne à 1/6 de la corde !)
                    // + Attaque médiator acier + Préampli 4 étages 12AX7 suréchantillonné 2x
                    // + Baffle 4x12" Celestion V30 (Thump 118 Hz + Mid-Scoop 480 Hz + Bite 2.5 kHz + Cône 4.6 kHz)
                    // + Basse électrique Darkglass B7K centrée !
                    let f = st.freq_smooth.clamp(48.0, 390.0);
                    if rising {
                        st.env = 1.0;
                        st.pick_env = 1.0;
                    } else if gate < 0.22 {
                        // Noise Gate serré studio (silences tranchants sur les breakdowns Metalcore !)
                        st.env *= 0.9922;
                        st.pick_env *= 0.990;
                    } else {
                        st.env *= 0.9994 + st.s_p2 * 0.00042;
                        st.pick_env *= 0.9968;
                    }

                    // 6 oscillateurs indépendants (3 Prise Gauche + 3 Prise Droite désaccordées naturellement)
                    let str_freqs = [
                        f,          // L0: Root (ex. C2 Drop-C)
                        f * 1.4983, // L1: Quinte juste (Power Chord)
                        f * 2.0012, // L2: Octave
                        f * 1.0031, // R0: Double-track Root (+5.3 cents)
                        f * 1.4950, // R1: Double-track Quinte (-3.8 cents)
                        f * 1.9966, // R2: Double-track Octave (-2.9 cents)
                    ];
                    // Position micro chevalet (1/6 de corde = peigne harmonique guitare électrique authentique!)
                    // En palm-mute / relâchement, la largeur se ferme légèrement = étouffement paume réel
                    let pm_pos = 0.165 + (1.0 - st.pick_env) * 0.065;
                    let mut raw_l = 0.0f32;
                    let mut raw_r = 0.0f32;
                    const STR_W: [f32; 3] = [0.64, 0.46, 0.24];

                    for s_i in 0..6 {
                        let dt = str_freqs[s_i] / sr;
                        let mut p = st.g_ph[s_i] + dt;
                        if p >= 1.0 {
                            p -= 1.0;
                        }
                        st.g_ph[s_i] = p;
                        // PolyBLEP Saw - déphasé à la position du micro chevalet = spectre exact d'une corde acier !
                        let p2 = (p + pm_pos) % 1.0;
                        let saw1 = (p * 2.0 - 1.0) - poly_blep(p, dt);
                        let saw2 = (p2 * 2.0 - 1.0) - poly_blep(p2, dt);
                        let string_sig = (saw1 - saw2 * 0.86) * 0.72;
                        let w = STR_W[s_i % 3];
                        if s_i < 3 {
                            raw_l += string_sig * w;
                        } else {
                            raw_r += string_sig * w;
                        }
                    }

                    // Transitoire mécanique du médiator sur les cordes filées (pick scrape L & R indépendant)
                    let pick_burst = st.pick_env * st.pick_env * st.pick_env;
                    let pick_l = next_noise(st) * pick_burst * 0.55;
                    let pick_r = next_noise(st) * pick_burst * 0.55;

                    let drv = (0.42 + st.s_p0 * 0.58).clamp(0.25, 1.0);
                    let in_l = (raw_l + pick_l) * st.env;
                    // Micro-décalage humain ~11.5 ms (552 samples) sur la guitare Droite = vrai mur stéréo L/R !
                    let in_r_now = (raw_r + pick_r) * st.env;
                    DT_R_BUF[st.dt_pos] = in_r_now;
                    let in_r = DT_R_BUF[st.dt_pos.wrapping_sub(552) & DT_DELAY_MASK];
                    st.dt_pos = (st.dt_pos + 1) & DT_DELAY_MASK;

                    // Chaîne 5150 / Mesa Dual Rectifier 2x oversamplée + Baffle 4x12" Celestion V30 (L & R indépendants!)
                    let amp_l = st.cab_l.process_preamp_2x(in_l, drv);
                    let cab_out_l = st.cab_l.process_cab(amp_l, sr, st.s_p1);

                    let amp_r = st.cab_r.process_preamp_2x(in_r, drv);
                    let cab_out_r = st.cab_r.process_cab(amp_r, sr, st.s_p1);

                    // Basse électrique Darkglass B7K centrée (fondamentale lourde + clank métallique 800 Hz verrouillé au riff)
                    st.ph1 += f / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let bass_sub =
                        fast_sin(st.ph1 * TAU) * 0.78 + fast_sin(st.ph1 * TAU * 2.0) * 0.26;
                    let bass_clank =
                        soft_sat((st.ph1 * 2.0 - 1.0) * 2.6) * (0.20 + pick_burst * 0.32);
                    let bass_c = soft_sat((bass_sub + bass_clank) * 1.45) * st.env * 0.34;

                    // Wall of Sound Stéréo (92% L / 8% R + 8% L / 92% R + Basse centrée)
                    let gate_clamp = if st.env < 0.025 { 0.0 } else { 1.0 };
                    let out_gl = soft_sat(
                        (cab_out_l * 1.18 + cab_out_r * 0.10 + bass_c) * (0.94 + st.energy * 0.18),
                    ) * gate_clamp;
                    let out_gr = soft_sat(
                        (cab_out_r * 1.18 + cab_out_l * 0.10 + bass_c) * (0.94 + st.energy * 0.18),
                    ) * gate_clamp;
                    stereo_r_override = Some(out_gr);
                    out_gl
                }

                // ===== 3: DYSTOPIC BRASS =====
                3 => {
                    let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                    let rate = if target_e > st.env { 0.0032 } else { 0.0006 };
                    st.env += (target_e - st.env) * rate;

                    st.ph_lfo += 0.22 / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let drift = fast_sin(st.ph_lfo * TAU) * 0.004;

                    let f = st.freq_smooth * 2.0 * (1.0 + drift);
                    let det = 0.004 + st.s_p0 * 0.010;
                    st.ph1 += f / sr;
                    st.ph2 += (f * (1.0 + det)) / sr;
                    st.ph3 += (f * (1.0 - det)) / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    let osc =
                        ((st.ph1 * 2.0 - 1.0) + (st.ph2 * 2.0 - 1.0) + (st.ph3 * 2.0 - 1.0)) * 0.33;
                    let cut_hz = 180.0 + (st.s_p1 * 0.45 + st.env * 0.55).clamp(0.0, 1.0) * 1800.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.01, 0.55);
                    st.lp1 += fc * (osc - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    soft_sat(st.lp2 * 1.65) * st.env
                }

                // ===== 4: FM PLUCK / BELL =====
                4 => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        st.env *= 0.99945 + st.s_p2 * 0.00045;
                    }
                    let f = st.freq_smooth * 2.0;
                    let mod_ratio = 2.0 + (st.s_p0 * 3.0) as u32 as f32;
                    st.ph1 += f / sr;
                    st.ph2 += (f * mod_ratio) / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }

                    let fm_index = (0.4 + st.s_p1 * 3.2) * st.env;
                    let m = fast_sin(st.ph2 * TAU) * fm_index;
                    fast_sin(st.ph1 * TAU + m) * st.env * 0.85
                }

                // ===== 5: BASS HOUSE WUB / DIRTY FM GROWL (Sub Sinus massif + FM Wobble sync BPM) =====
                5 => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        let dec = 0.9991 + st.s_p2 * 0.0007;
                        st.env *= dec;
                    }

                    let wub_mul = if st.morph > 0.68 {
                        4.0
                    } else if st.morph > 0.35 {
                        3.0 // Triolets rebondissants Bass House !
                    } else {
                        2.0
                    };
                    st.ph_lfo += (beat_hz * wub_mul) / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let wub = 0.5 - 0.5 * fast_sin(st.ph_lfo * TAU);

                    // Pitch-drop élastique sur l'attaque ("rubber bounce")
                    let pitch_drop = 1.0 + (st.env * st.env * st.env) * (0.28 + st.s_p0 * 0.35);
                    let sub_hz = (st.freq_smooth * 0.5).clamp(29.0, 90.0);
                    let mid_hz = (st.freq_smooth * pitch_drop).clamp(45.0, 260.0);

                    st.ph1 += sub_hz / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let sub = fast_sin(st.ph1 * TAU);

                    st.ph2 += mid_hz / sr;
                    st.ph3 += (mid_hz * (1.5 + (st.s_p0 * 2.0) as u32 as f32)) / sr;
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    let fm_depth = (0.8 + st.s_p0 * 3.8) * (0.35 + wub * 0.65) * st.env;
                    let mod_sig = fast_sin(st.ph3 * TAU) * fm_depth;
                    let carrier = fast_sin(st.ph2 * TAU + mod_sig);
                    let dirty_fm = tube_overdrive(carrier, st.s_p0 * 0.85);

                    let cut_hz = 110.0
                        + (st.s_p1 * 0.40 + wub * 0.45 + st.energy * 0.25).clamp(0.0, 1.0) * 2100.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.012, 0.76);
                    let reso = (0.28 + st.tension * 0.30).clamp(0.0, 0.66);
                    let fb = (dirty_fm - st.lp2 * reso * 1.9).clamp(-2.4, 2.4);
                    st.lp1 += fc * (fb - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);

                    let growl_mid = soft_sat(st.lp2 * 2.1);
                    soft_sat(
                        (sub * 0.78 + growl_mid * (0.62 + st.s_p0 * 0.35)) * (0.25 + 0.75 * st.env),
                    )
                }

                // ===== 6: MOOG LADDER (Minimoog Model D 3-Osc PolyBLEP + CP3 Overdrive + 24dB Ladder + Filter Contour) =====
                6 => {
                    if rising {
                        st.env = 1.0;
                        st.f_env = 1.0;
                    } else if gate > 0.5 {
                        let dec = 0.99945 + st.s_p2 * 0.00042;
                        st.env = (st.env * dec).max(0.42);
                        let f_dec = 0.9980 + st.s_p2 * 0.0014;
                        st.f_env *= f_dec;
                    } else {
                        st.env *= 0.9982 + st.s_p2 * 0.0014;
                        st.f_env *= 0.9974;
                    }

                    // Légère dérive analogique chaude (0.18 Hz) + glide onctueux Minimoog
                    st.ph_lfo += 0.18 / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let drift = fast_sin(st.ph_lfo * TAU) * 0.0018;

                    let f1 = (st.freq_smooth * (1.0 + drift)).clamp(28.0, 960.0);
                    let f2 = f1 * (1.0055 + st.morph * 0.009); // Osc 2 fat detuned saw
                    let f3 = (f1 * 0.5).clamp(24.0, 480.0); // Osc 3 sub-octave square/triangle

                    let dt1 = f1 / sr;
                    let dt2 = f2 / sr;
                    let dt3 = f3 / sr;
                    st.ph1 += dt1;
                    st.ph2 += dt2;
                    st.ph3 += dt3;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    // Oscillateurs PolyBLEP (zéro aliasing métallique)
                    let osc1 = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let osc2 = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let mut osc3 = if st.ph3 < 0.5 { 1.0 } else { -1.0 };
                    osc3 += poly_blep(st.ph3, dt3);
                    osc3 -= poly_blep((st.ph3 + 0.5) % 1.0, dt3);

                    // Mixeur CP3 Minimoog à saturation asymétrique chaude (harmoniques paires analogiques!)
                    let drive = 1.15 + st.s_p0 * 2.65;
                    let sum_osc = osc1 * 0.44 + osc2 * 0.38 + osc3 * (0.34 + st.s_p0 * 0.36);
                    let mix = soft_sat((sum_osc + 0.14 * sum_osc * sum_osc) * drive);

                    // Vrai Filtre Transistor Ladder 4-pôles (24 dB/oct) avec Contour Filtre dédié (slap "BWAOW" Moog!)
                    let env_contour = st.f_env * st.f_env;
                    let cut_hz = 68.0
                        + (st.s_p1 * 0.44 + env_contour * 0.62 + st.energy * 0.18).clamp(0.0, 1.0)
                            * 4200.0;
                    let g = (TAU * cut_hz / sr).clamp(0.008, 0.72);
                    let k_res = (st.tension * 1.85 + st.s_p0 * 0.45).clamp(0.0, 2.35);

                    let fb_in = soft_sat(mix - k_res * st.lp4);
                    st.lp1 += g * (fb_in - st.lp1);
                    st.lp2 += g * (st.lp1 - st.lp2);
                    st.lp3 += g * (st.lp2 - st.lp3);
                    st.lp4 += g * (st.lp3 - st.lp4);

                    soft_sat(st.lp4 * 1.55) * st.env
                }

                // ===== 7: FM-1 MINI (4-Operator DX/FM-1 Synth avec 4 Algorithmes) =====
                _ => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        let dec = 0.9988 + st.s_p2 * 0.00105;
                        st.env *= dec;
                    }

                    let f = (st.freq_smooth * 2.0).clamp(40.0, 1200.0);
                    let algo = ((st.s_p0 * 3.99) as usize).min(3);
                    let (r1, r2, r3, r4) = match algo {
                        0 => (1.0, 1.0, 1.0, 14.0), // Algo 1 : Electric Piano / Bell (DX / FM-1)
                        1 => (0.5, 1.0, 2.0, 3.0),  // Algo 2 : Solid FM Bass (4-op cascade)
                        2 => (1.0, 2.0, 3.0, 4.0),  // Algo 3 : Warm FM Organ / Pad
                        _ => (1.0, 2.0, 3.0, 7.0),  // Algo 4 : Glassy Pluck / Koto
                    };

                    st.ph1 += (f * r1) / sr;
                    st.ph2 += (f * r2) / sr;
                    st.ph3 += (f * r3) / sr;
                    st.ph4 += (f * r4) / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    if st.ph4 >= 1.0 {
                        st.ph4 -= 1.0;
                    }

                    let idx = (0.3 + st.s_p1 * 3.4 + st.energy * 0.8) * st.env;
                    let idx_fast = idx * st.env; // Enveloppe harmonique rapide façon DX7/FM-1

                    let sig = match algo {
                        0 => {
                            // (Op4 -> Op3) bell tine + (Op2 -> Op1) warm body
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 0.55;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * 0.35;
                            let op2 = fast_sin(st.ph2 * TAU) * idx * 0.9;
                            let op1 = fast_sin(st.ph1 * TAU + op2) * 0.72;
                            op1 + op3
                        }
                        1 => {
                            // Cascade 4-op Solid FM Bass
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 0.8;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * idx * 0.9;
                            let op2 = fast_sin(st.ph2 * TAU + op3) * idx * 0.85;
                            fast_sin(st.ph1 * TAU + op2)
                        }
                        2 => {
                            // 3 modulateurs parallèles -> 1 porteur
                            let m = (fast_sin(st.ph2 * TAU)
                                + fast_sin(st.ph3 * TAU) * 0.6
                                + fast_sin(st.ph4 * TAU) * 0.35)
                                * idx
                                * 0.45;
                            fast_sin(st.ph1 * TAU + m)
                        }
                        _ => {
                            // Glassy Pluck / Koto
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 1.4;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * idx_fast * 0.9;
                            let op2 = fast_sin(st.ph2 * TAU) * idx * 0.5;
                            fast_sin(st.ph1 * TAU + op3 + op2)
                        }
                    };

                    soft_sat(sig * 1.15) * st.env
                }
            };

            // Sous-oscillateur sinusoïdal analogique (-1 octave, 34..105 Hz) pour une vraie profondeur sub
            let mut sub_hz = st.freq_smooth * 0.5;
            while sub_hz > 105.0 {
                sub_hz *= 0.5;
            }
            if sub_hz < 34.0 {
                sub_hz *= 2.0;
            }
            st.sub_ph += sub_hz / sr;
            if st.sub_ph >= 1.0 {
                st.sub_ph -= 1.0;
            }
            let sub_weight = match engine {
                1 | 5 | 6 => 0.42, // Reese, Bass House Wub, Moog Ladder : sub massif
                0 | 3 | 7 => 0.30, // Acid 303, Dystopic Brass, FM-1
                2 => 0.0, // Metal Guitar : basse Darkglass B7K déjà intégrée (zéro boue sub dans le cab!)
                _ => 0.20, // FM Pluck : assise contrôlée
            };
            let sub_sig = fast_sin(st.sub_ph * TAU) * st.env * sub_weight;

            // Calibrage mastering inter-moteurs (RMS homogène ~ -11..-8 dBFS + Crest Factor punchy)
            let engine_trim = match engine {
                1 => 0.58, // Reese Bass (très dense)
                2 => 0.92, // Double-Tracked 5150 / Mesa V30 Metal Guitar
                5 => 0.68, // Bass House Wub
                3 => 0.78, // Dystopic Brass
                _ => 0.92, // Acid 303, FM Pluck, Moog Ladder, FM-1
            };
            let out_l = soft_sat((sample + sub_sig) * st.s_p3 * engine_trim);
            let out_r = if let Some(sr_v) = stereo_r_override {
                soft_sat((sr_v + sub_sig) * st.s_p3 * engine_trim)
            } else {
                out_l
            };
            OUTPUT_BUF[i] = out_l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out_r;
        }
    }
}
