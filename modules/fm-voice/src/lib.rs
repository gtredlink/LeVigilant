#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `fm-voice` (ABI v2) : Synthétiseur Multi-Moteurs 5 voix distinctes (param 8 = ENGINE).
//! - 0 : ACID 303 (Saw/Square + filtre résonant squelchy)
//! - 1 : REESE BASS (Sub sinus C1 + double saw désaccordée + LFO filtre)
//! - 2 : ROCK GUITAR (Karplus-Strong corde pincée + Overdrive lampe asymétrique + Baffle 12")
//! - 3 : DYSTOPIC BRASS (3 oscillateurs CS-style veloutés + drift analogique + enveloppe lente)
//! - 4 : FM PLUCK (Modulation FM 2 opérateurs cristalline)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

const KS_BUF_LEN: usize = 2048;

struct VoiceState {
    sample_rate: f32,
    ph1: f32,
    ph2: f32,
    ph3: f32,
    ph_lfo: f32,
    freq_smooth: f32,
    env: f32,
    prev_gate: f32,
    lp1: f32,
    lp2: f32,
    cab_lp: f32,
    cab_hp: f32,
    ks_buf: [f32; KS_BUF_LEN],
    ks_pos: usize,
    ks_prev: f32,
    rng: u32,

    // Paramètres cibles + lissés pour transitions douces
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
    freq_smooth: 65.41,
    env: 0.0,
    prev_gate: 0.0,
    lp1: 0.0,
    lp2: 0.0,
    cab_lp: 0.0,
    cab_hp: 0.0,
    ks_buf: [0.0; KS_BUF_LEN],
    ks_pos: 0,
    ks_prev: 0.0,
    rng: 0x1357_9BDF,
    p0_color: 0.55,
    p1_filter: 0.52,
    p2_decay: 0.65,
    p3_gain: 0.85,
    s_p0: 0.55,
    s_p1: 0.52,
    s_p2: 0.65,
    s_p3: 0.85,
    energy: 0.75,
    tension: 0.35,
    morph: 0.40,
    engine: 1,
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
fn soft_sat(x: f32) -> f32 {
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

#[inline(always)]
fn tube_overdrive(x: f32, drive: f32) -> f32 {
    let g = x * (1.5 + drive * 6.5);
    // Saturation asymétrique type lampe guitare (harmoniques paires + impaires)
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
            8 => st.engine = ((v * 4.0 + 0.5) as usize).min(4),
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
pub extern "C" fn lv_process(block_size: u32, _sample_pos: u64, _bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let engine = st.engine;

        for i in 0..n {
            // Lissage anti-clic des paramètres (~40 ms)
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

            // Enveloppe adaptée au moteur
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
                    let reso = (0.35 + st.tension * 0.45 + st.s_p1 * 0.15).clamp(0.0, 0.86);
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

                // ===== 2: ROCK GUITAR / FUZZ RIFF (Karplus-Strong + Tube Amp + 12" Cab) =====
                2 => {
                    // Corde pincée Karplus-Strong (une octave au-dessus pour un vrai grain guitare rock)
                    let guitar_hz = (st.freq_smooth * 2.0).clamp(75.0, 660.0);
                    let delay_len = ((sr / guitar_hz) as usize).clamp(32, KS_BUF_LEN - 2);

                    if rising {
                        // Excitation par burst de médiator (bruit filtré)
                        let mut acc = 0.0f32;
                        for k in 0..delay_len {
                            let idx = (st.ks_pos + KS_BUF_LEN - k) % KS_BUF_LEN;
                            let n_s = next_noise(st);
                            acc = acc * 0.45 + n_s * 0.55;
                            st.ks_buf[idx] = acc * 0.9;
                        }
                        st.env = 1.0;
                    } else if gate < 0.2 {
                        // Palm-mute léger quand le gate redescend
                        st.env *= 0.9975;
                    } else {
                        st.env *= 0.9996;
                    }

                    let read_idx = (st.ks_pos + KS_BUF_LEN - delay_len) % KS_BUF_LEN;
                    let delayed = st.ks_buf[read_idx];
                    // Amortissement corde (brightness = s_p1, sustain = s_p2)
                    let damp = 0.20 + (1.0 - st.s_p1) * 0.45;
                    let filtered = delayed * (1.0 - damp) + st.ks_prev * damp;
                    st.ks_prev = filtered;
                    let fb_gain = 0.986 + st.s_p2 * 0.011;
                    st.ks_buf[st.ks_pos] = filtered * fb_gain;
                    st.ks_pos = (st.ks_pos + 1) % KS_BUF_LEN;

                    // Ajout d'une fondamentale basse légère pour l'assise du riff
                    st.ph1 += st.freq_smooth / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let bass_body = fast_sin(st.ph1 * TAU) * 0.28 * st.env;

                    // Ampli overdrive lampe asymétrique (p0 = DRIVE)
                    let driven = tube_overdrive(filtered * 1.6, st.s_p0);

                    // Simulation baffle guitare 12" (coupe-bas ~110 Hz + coupe-haut doux ~3.2 kHz)
                    st.cab_hp += (driven - st.cab_hp) * 0.015;
                    let hp_out = driven - st.cab_hp;
                    st.cab_lp += (hp_out - st.cab_lp) * (0.22 + st.s_p1 * 0.25);

                    soft_sat((st.cab_lp * 0.85 + bass_body) * (0.75 + st.energy * 0.35))
                }

                // ===== 3: DYSTOPIC BRASS (CS-Style Cinematic Analog Synth) =====
                3 => {
                    let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                    // Attaque lente et release majestueux
                    let rate = if target_e > st.env { 0.00045 } else { 0.00025 };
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
                _ => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        st.env *= 0.9990 + st.s_p2 * 0.0008;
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
            };

            let out = soft_sat(sample * st.s_p3 * 0.88);
            OUTPUT_BUF[i] = out;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out;
        }
    }
}
