#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `fm-voice` (ABI v2) : "JET BASS" — Synthé Basse/Lead Combat Top Gun / 007
//! - Couche Sub sinus + Dual Saw désaccordée style Prophet/Oberheim 80s
//! - Transitoire FM métallique (ratio 2:1 / 3:1) façon DX7 / basse espionnage
//! - Filtre passe-bas 2 pôles résonant avec enveloppe punchy + saturation analogique douce

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct JetBassState {
    sample_rate: f32,
    ph_sub: f32,
    ph_saw1: f32,
    ph_saw2: f32,
    ph_mod: f32,
    freq_smooth: f32,
    amp_env: f32,
    flt_env: f32,
    prev_gate: f32,
    lp1: f32,
    lp2: f32,
    lp1_r: f32,
    lp2_r: f32,

    p0_bite: f32,
    p1_cutoff: f32,
    p2_decay: f32,
    p3_gain: f32,
    s_p0: f32,
    s_p1: f32,
    s_p2: f32,
    s_p3: f32,

    energy: f32,
    tension: f32,
    morph: f32,
}

static mut STATE: JetBassState = JetBassState {
    sample_rate: 48_000.0,
    ph_sub: 0.0,
    ph_saw1: 0.0,
    ph_saw2: 0.25,
    ph_mod: 0.0,
    freq_smooth: 82.41,
    amp_env: 0.0,
    flt_env: 0.0,
    prev_gate: 0.0,
    lp1: 0.0,
    lp2: 0.0,
    lp1_r: 0.0,
    lp2_r: 0.0,
    p0_bite: 0.72,
    p1_cutoff: 0.68,
    p2_decay: 0.45,
    p3_gain: 0.88,
    s_p0: 0.72,
    s_p1: 0.68,
    s_p2: 0.45,
    s_p3: 0.88,
    energy: 0.85,
    tension: 0.60,
    morph: 0.35,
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
            0 => st.p0_bite = v,
            1 => st.p1_cutoff = v,
            2 => st.p2_decay = v,
            3 => st.p3_gain = v,
            4 => st.energy = v,
            6 => st.tension = v,
            7 => st.morph = v,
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

        for i in 0..n {
            st.s_p0 += (st.p0_bite - st.s_p0) * 0.0012;
            st.s_p1 += (st.p1_cutoff - st.s_p1) * 0.0012;
            st.s_p2 += (st.p2_decay - st.s_p2) * 0.0012;
            st.s_p3 += (st.p3_gain - st.s_p3) * 0.0012;

            let gate = INPUT_BUF[i];
            let rising = gate > 0.5 && st.prev_gate <= 0.5;
            st.prev_gate = gate;

            let raw_hz = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let target_hz = if raw_hz > 20.0 {
                raw_hz.clamp(30.0, 960.0)
            } else {
                82.41
            };
            st.freq_smooth += (target_hz - st.freq_smooth) * 0.06;

            if rising {
                st.amp_env = 1.0;
                st.flt_env = 1.0;
            } else if gate > 0.5 {
                let dec_a = 0.9993 + st.s_p2 * 0.00055;
                let dec_f = 0.9984 + st.s_p2 * 0.0011;
                st.amp_env *= dec_a;
                st.flt_env *= dec_f;
            } else {
                st.amp_env *= 0.9965;
                st.flt_env *= 0.9955;
            }

            let f = st.freq_smooth;
            let det = 0.0055 + st.s_p0 * 0.0065;

            // Sub fondamental propre + punch FM 80s
            st.ph_sub += f / sr;
            if st.ph_sub >= 1.0 {
                st.ph_sub -= 1.0;
            }
            let mod_ratio = if st.morph > 0.55 { 3.0 } else { 2.0 };
            st.ph_mod += (f * mod_ratio) / sr;
            if st.ph_mod >= 1.0 {
                st.ph_mod -= 1.0;
            }
            let fm_idx = (0.35 + st.s_p0 * 2.1 + st.tension * 0.9) * st.flt_env;
            let fm_core = fast_sin(st.ph_sub * TAU + fast_sin(st.ph_mod * TAU) * fm_idx);
            let sub_pure = fast_sin(st.ph_sub * TAU);

            // Dual Saw 80s (légèrement stéréo L/R)
            st.ph_saw1 += (f * (1.0 + det)) / sr;
            st.ph_saw2 += (f * (1.0 - det)) / sr;
            if st.ph_saw1 >= 1.0 {
                st.ph_saw1 -= 1.0;
            }
            if st.ph_saw2 >= 1.0 {
                st.ph_saw2 -= 1.0;
            }
            let saw1 = st.ph_saw1 * 2.0 - 1.0;
            let saw2 = st.ph_saw2 * 2.0 - 1.0;

            let mix_l = saw1 * 0.55 + saw2 * 0.25 + fm_core * (0.45 + st.s_p0 * 0.35);
            let mix_r = saw2 * 0.55 + saw1 * 0.25 + fm_core * (0.45 + st.s_p0 * 0.35);

            // Filtre résonant 2 pôles stéréo façon Prophet-5 / Oberheim
            let cut_hz = 170.0
                + (st.s_p1 * 0.45 + st.flt_env * 0.65 + st.energy * 0.22).clamp(0.0, 1.15) * 3400.0;
            let fc = (TAU * cut_hz / sr).clamp(0.015, 0.78);
            let reso = (0.28 + st.tension * 0.36 + st.s_p0 * 0.14).clamp(0.0, 0.78);

            let fb_l = (mix_l - st.lp2 * reso * 1.9).clamp(-2.5, 2.5);
            st.lp1 += fc * (fb_l - st.lp1);
            st.lp2 += fc * (st.lp1 - st.lp2);

            let fb_r = (mix_r - st.lp2_r * reso * 1.9).clamp(-2.5, 2.5);
            st.lp1_r += fc * (fb_r - st.lp1_r);
            st.lp2_r += fc * (st.lp1_r - st.lp2_r);

            let body_l = (st.lp2 * 0.82 + sub_pure * 0.48) * st.amp_env;
            let body_r = (st.lp2_r * 0.82 + sub_pure * 0.48) * st.amp_env;

            let drive = 1.25 + st.s_p0 * 0.85;
            OUTPUT_BUF[i] = soft_sat(body_l * drive * st.s_p3 * 0.85);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_sat(body_r * drive * st.s_p3 * 0.85);
        }
    }
}
