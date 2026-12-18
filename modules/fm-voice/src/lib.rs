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

const KS_BUF_LEN: usize = 2048;
const KS_STR_LEN: usize = 1024;
const DT_DELAY_LEN: usize = 1024;
const DT_DELAY_MASK: usize = DT_DELAY_LEN - 1;

// 6 cordes physiques Karplus-Strong (3 Guitare Gauche : Root/5th/Oct + 3 Guitare Droite double-trackée)
static mut KS_STRINGS: [[f32; KS_STR_LEN]; 6] = [[0.0; KS_STR_LEN]; 6];
static mut DT_R_BUF: [f32; DT_DELAY_LEN] = [0.0; DT_DELAY_LEN];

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
    prev_gate: f32,
    lp1: f32,
    lp2: f32,
    lp3: f32,
    lp4: f32,
    ph4: f32,
    cab_lp: f32,
    cab_hp: f32,
    // États stéréo dédiés Guitare Double-Trackée 6 cordes (L + R)
    ks_str_pos: [usize; 6],
    ks_str_prev: [f32; 6],
    cab_hp_r: f32,
    cab_lp_r: f32,
    cab_lp2_r: f32,
    dt_pos: usize,
    ks_buf: [f32; KS_BUF_LEN],
    ks_pos: usize,
    ks_prev: f32,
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
    prev_gate: 0.0,
    lp1: 0.0,
    lp2: 0.0,
    lp3: 0.0,
    lp4: 0.0,
    ph4: 0.0,
    cab_lp: 0.0,
    cab_hp: 0.0,
    ks_str_pos: [0; 6],
    ks_str_prev: [0.0; 6],
    cab_hp_r: 0.0,
    cab_lp_r: 0.0,
    cab_lp2_r: 0.0,
    dt_pos: 0,
    ks_buf: [0.0; KS_BUF_LEN],
    ks_pos: 0,
    ks_prev: 0.0,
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

                // ===== 2: ROCK GUITAR / FUZZ RIFF =====
                2 => {
                    // ===== VRAIE GUITARE METAL / ROCK DOUBLE-TRACKÉE STÉRÉO (6 CORDES KARPLUS-STRONG) =====
                    // 3 cordes Gauche (Root + Quinte + Octave) + 3 cordes Droite (double-track indépendant +10.5 ms)
                    // + Préampli 5150 / Mesa 2 étages stéréo + Baffle 4x12" Celestion V30 + Basse électrique centrée !
                    let f = st.freq_smooth.clamp(55.0, 390.0);
                    let str_freqs = [
                        f,          // L0: Root (ex. C2 65.4 Hz)
                        f * 1.4983, // L1: Quinte juste (G2)
                        f * 2.0000, // L2: Octave (C3)
                        f * 1.0028, // R0: Double-track Root (+4.8 cents)
                        f * 1.4955, // R1: Double-track Quinte (-3.2 cents)
                        f * 2.0052, // R2: Double-track Octave (+4.5 cents)
                    ];
                    let str_lens: [usize; 6] = [
                        ((sr / str_freqs[0]) as usize).clamp(32, KS_STR_LEN - 2),
                        ((sr / str_freqs[1]) as usize).clamp(32, KS_STR_LEN - 2),
                        ((sr / str_freqs[2]) as usize).clamp(32, KS_STR_LEN - 2),
                        ((sr / str_freqs[3]) as usize).clamp(32, KS_STR_LEN - 2),
                        ((sr / str_freqs[4]) as usize).clamp(32, KS_STR_LEN - 2),
                        ((sr / str_freqs[5]) as usize).clamp(32, KS_STR_LEN - 2),
                    ];

                    if rising {
                        // Excitation physique au médiator (bruit filtré pick-scrape indépendant par corde L et R)
                        for s_i in 0..6 {
                            let len = str_lens[s_i];
                            let mut acc = 0.0f32;
                            let mut prev_n = 0.0f32;
                            for k in 0..len {
                                let idx = (st.ks_str_pos[s_i] + KS_STR_LEN - k) % KS_STR_LEN;
                                let n = next_noise(st);
                                let pick_hp = n - prev_n * 0.55;
                                prev_n = n;
                                acc = acc * 0.35 + pick_hp * 0.65;
                                KS_STRINGS[s_i][idx] = acc * 0.95;
                            }
                        }
                        st.env = 1.0;
                    } else if gate < 0.22 {
                        // Vrai Palm-Mute + Noise Gate serré (silences nets sur les breakdowns !)
                        st.env *= 0.9942;
                    } else {
                        st.env *= 0.99945;
                    }

                    // Amortissement physique de la paume sur les cordes (palm-mute réel !)
                    let is_muted = gate < 0.25;
                    let damp = if is_muted {
                        0.58
                    } else {
                        (0.14 + (1.0 - st.s_p1) * 0.34).clamp(0.10, 0.52)
                    };
                    let fb_gain = if is_muted {
                        0.955
                    } else {
                        (0.988 + st.s_p2 * 0.009).clamp(0.982, 0.997)
                    };

                    let mut g_l = 0.0f32;
                    let mut g_r = 0.0f32;
                    const STR_W: [f32; 3] = [0.58, 0.44, 0.24];
                    for s_i in 0..6 {
                        let len = str_lens[s_i];
                        let pos = st.ks_str_pos[s_i];
                        let read_idx = (pos + KS_STR_LEN - len) % KS_STR_LEN;
                        let delayed = KS_STRINGS[s_i][read_idx];
                        let filt = delayed * (1.0 - damp) + st.ks_str_prev[s_i] * damp;
                        st.ks_str_prev[s_i] = filt;
                        KS_STRINGS[s_i][pos] = filt * fb_gain;
                        st.ks_str_pos[s_i] = (pos + 1) % KS_STR_LEN;
                        let w = STR_W[s_i % 3];
                        if s_i < 3 {
                            g_l += filt * w;
                        } else {
                            g_r += filt * w;
                        }
                    }

                    // Micro-décalage humain (~10.5 ms) sur la prise guitare Droite pour un vrai mur stéréo L/R !
                    DT_R_BUF[st.dt_pos] = g_r;
                    let g_r_dt = DT_R_BUF[st.dt_pos.wrapping_sub(504) & DT_DELAY_MASK];
                    st.dt_pos = (st.dt_pos + 1) & DT_DELAY_MASK;

                    // Pre-EQ Tube Screamer TS9 indépendant L/R (coupe < 120 Hz avant saturation = chug chirurgical)
                    st.cab_hp += (g_l - st.cab_hp) * 0.017;
                    let tight_l = (g_l - st.cab_hp * 0.82) * st.env;
                    st.cab_hp_r += (g_r_dt - st.cab_hp_r) * 0.017;
                    let tight_r = (g_r_dt - st.cab_hp_r * 0.82) * st.env;

                    // Préampli High-Gain 2 étages en cascade (type Peavey 5150 / Mesa Rectifier) L & R
                    let g1 = 3.2 + st.s_p0 * 8.5;
                    let g2 = 1.8 + st.s_p0 * 4.4;
                    let s1_l = tube_overdrive(tight_l * g1, st.s_p0);
                    let s2_l = soft_sat((s1_l + 0.16 * s1_l * s1_l) * g2);
                    let s1_r = tube_overdrive(tight_r * g1, st.s_p0);
                    let s2_r = soft_sat((s1_r + 0.16 * s1_r * s1_r) * g2);

                    // Baffle 4x12" Celestion V30 (2 pôles coupe-haut anti-abeille ~2.6..3.8 kHz) indépendant L & R
                    let cab_fc = (0.16 + st.s_p1 * 0.20).clamp(0.12, 0.38);
                    st.cab_lp += (s2_l - st.cab_lp) * cab_fc;
                    st.lp2 += (st.cab_lp - st.lp2) * (cab_fc * 1.15).min(0.48);

                    st.cab_lp_r += (s2_r - st.cab_lp_r) * cab_fc;
                    st.cab_lp2_r += (st.cab_lp_r - st.cab_lp2_r) * (cab_fc * 1.15).min(0.48);

                    // Guitare Basse électrique centrée (Darkglass B7K crunch subtil, verrouillée sur le riff !)
                    st.ph1 += f / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let bass_raw = (fast_sin(st.ph1 * TAU) * 0.72
                        + fast_sin(st.ph1 * TAU * 2.0) * 0.28)
                        * st.env;
                    let bass_crunch = soft_sat(bass_raw * 1.8) * 0.36;

                    // Mix stéréo studio : Guitare L (85% G / 15% D) + Guitare R (15% G / 85% D) + Basse centrée
                    let out_gl = soft_sat(
                        (st.lp2 * 0.96 + st.cab_lp2_r * 0.18 + bass_crunch)
                            * (0.90 + st.energy * 0.20),
                    );
                    let out_gr = soft_sat(
                        (st.cab_lp2_r * 0.96 + st.lp2 * 0.18 + bass_crunch)
                            * (0.90 + st.energy * 0.20),
                    );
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

                // ===== 6: MOOG LADDER (3-Osc Analog PolyBLEP + 4-Pole 24dB/oct Transistor Ladder) =====
                6 => {
                    if rising {
                        st.env = 1.0;
                    } else if gate > 0.5 {
                        let dec = 0.9994 + st.s_p2 * 0.00045;
                        st.env = (st.env * dec).max(0.35);
                    } else {
                        st.env *= 0.9982 + st.s_p2 * 0.0014;
                    }

                    // Légère dérive analogique chaude (0.18 Hz)
                    st.ph_lfo += 0.18 / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let drift = fast_sin(st.ph_lfo * TAU) * 0.0018;

                    let f1 = (st.freq_smooth * (1.0 + drift)).clamp(28.0, 960.0);
                    let f2 = f1 * (1.0045 + st.morph * 0.008); // Osc 2 detuned saw
                    let f3 = (f1 * 0.5).clamp(24.0, 480.0); // Osc 3 sub-octave square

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

                    let drive = 1.0 + st.s_p0 * 2.4;
                    let mix = soft_sat(
                        (osc1 * 0.42 + osc2 * 0.36 + osc3 * (0.28 + st.s_p0 * 0.35)) * drive,
                    );

                    // Vrai Filtre Transistor Ladder 4-pôles (24 dB/oct) avec saturation dans chaque étage
                    let cut_hz = 75.0
                        + (st.s_p1 * 0.52 + st.env * 0.48 + st.energy * 0.20).clamp(0.0, 1.0)
                            * 3800.0;
                    let g = (TAU * cut_hz / sr).clamp(0.008, 0.72);
                    let k_res = (st.tension * 1.85 + st.s_p0 * 0.45).clamp(0.0, 2.35);

                    let fb_in = soft_sat(mix - k_res * st.lp4);
                    st.lp1 += g * (fb_in - st.lp1);
                    st.lp2 += g * (st.lp1 - st.lp2);
                    st.lp3 += g * (st.lp2 - st.lp3);
                    st.lp4 += g * (st.lp3 - st.lp4);

                    soft_sat(st.lp4 * 1.45) * st.env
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
                1 | 5 | 6 => 0.38, // Reese, Bass House Wub, Moog Ladder : sub massif
                0 | 3 | 7 => 0.30, // Acid 303, Dystopic Brass, FM-1
                _ => 0.20,         // Rock Guitar, FM Pluck : assise contrôlée
            };
            let sub_sig = fast_sin(st.sub_ph * TAU) * st.env * sub_weight;

            // Calibrage mastering inter-moteurs (RMS homogène ~ -11..-8 dBFS + Crest Factor punchy)
            let engine_trim = match engine {
                1 => 0.58, // Reese Bass (très dense)
                2 => 0.82, // Double-Tracked Karplus-Strong Metal/Rock Guitar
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
