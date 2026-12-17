#![no_std]

//! Module WASM `fm-voice` (ABI v2) : synthétiseur FM 2 opérateurs RT-safe.
//!
//! Entrées planaires :
//! - ch0 : Gate (front montant déclenche l'enveloppe)
//! - ch1 : Pitch CV [0.0..1.0] (base 55 Hz sur 3 octaves)
//! - ch2 : Accent / Mod CV [0.0..1.0]
//!
//! Sorties planaires :
//! - ch0 : Audio FM [-1.0..1.0]
//!
//! Paramètres :
//! - P0 : RATIO (ratio modulateur / porteur)
//! - P1 : INDEX (profondeur FM)
//! - P2 : DECAY (durée d'enveloppe)
//! - P3 : GAIN (niveau de sortie)
//! - P4..P7 : Macros Kernel (ENERGY, DENSITY, TENSION, MORPH)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct FmState {
    sample_rate: f32,
    car_phase: f32,
    mod_phase: f32,
    env: f32,
    prev_gate: f32,
    freq_hz: f32,

    ratio: f32,
    index: f32,
    decay: f32,
    gain: f32,
    macro_energy: f32,
    macro_tension: f32,
    macro_morph: f32,
}

static mut STATE: FmState = FmState {
    sample_rate: 48_000.0,
    car_phase: 0.0,
    mod_phase: 0.0,
    env: 0.0,
    prev_gate: 0.0,
    freq_hz: 110.0,
    ratio: 0.35,
    index: 0.45,
    decay: 0.55,
    gain: 0.65,
    macro_energy: 0.50,
    macro_tension: 0.25,
    macro_morph: 0.00,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

/// Sinus rapide sans libm sur angle quelconque.
#[inline(always)]
fn fast_sin(mut angle: f32) -> f32 {
    // Repli dans [0, TAU)
    let k = (angle / TAU) as i32;
    angle -= (k as f32) * TAU;
    if angle < 0.0 {
        angle += TAU;
    }
    let x = angle - PI;
    const B: f32 = 4.0 / PI;
    const C: f32 = -4.0 / (PI * PI);
    const P: f32 = 0.225;
    let ax = if x < 0.0 { -x } else { x };
    let y = B * x + C * x * ax;
    let ay = if y < 0.0 { -y } else { y };
    -(P * (y * ay - y) + y)
}

/// Approximation rapide de 2^x sur [0, 3] sans libm (interpolation quadratique par octave).
#[inline(always)]
fn fast_pow2(x: f32) -> f32 {
    let clamped = x.clamp(0.0, 4.0);
    let oct = clamped as u32;
    let frac = clamped - (oct as f32);
    let base = (1u32 << oct) as f32;
    // 2^frac ≈ 1 + 0.6931*f + 0.3069*f^2
    base * (1.0 + frac * (0.6931 + 0.3069 * frac))
}

#[inline(always)]
fn soft_clip(x: f32) -> f32 {
    x / (1.0 + if x < 0.0 { -x } else { x })
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_init(sample_rate: f32, _block_size: u32) {
    unsafe {
        STATE.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
        STATE.car_phase = 0.0;
        STATE.mod_phase = 0.0;
        STATE.env = 0.0;
        STATE.prev_gate = 0.0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        match index {
            0 => STATE.ratio = v,
            1 => STATE.index = v,
            2 => STATE.decay = v,
            3 => STATE.gain = v,
            4 => STATE.macro_energy = v,
            6 => STATE.macro_tension = v,
            7 => STATE.macro_morph = v,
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
        let sr = STATE.sample_rate;
        let mod_ratio = 0.5 + STATE.ratio * 5.5 + STATE.macro_tension * 0.73;
        let fm_depth = (STATE.index * 5.0 + STATE.macro_energy * 3.0).clamp(0.0, 9.0);
        let decay_coeff = 0.9980 + STATE.decay * 0.00192;
        let gain = STATE.gain;
        let morph = STATE.macro_morph;

        for i in 0..n {
            let gate = INPUT_BUF[i];
            let pitch_cv = INPUT_BUF[DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);
            let accent = INPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            // Front montant sur Gate -> déclenche l'enveloppe et verrouille la note
            if gate > 0.5 && STATE.prev_gate <= 0.5 {
                STATE.env = 1.0;
                STATE.freq_hz = 65.41 * fast_pow2(pitch_cv * 3.0); // C2 .. C5
            }
            STATE.prev_gate = gate;

            let env = STATE.env;
            STATE.env *= decay_coeff;

            let car_inc = TAU * STATE.freq_hz / sr;
            let mod_inc = car_inc * mod_ratio;

            let mod_sig = fast_sin(STATE.mod_phase) * (fm_depth * env * (0.5 + 0.5 * accent));
            let car_sig = fast_sin(STATE.car_phase + mod_sig);
            // Morph ajoute une composante sub-harmonique saturée
            let sub_sig = fast_sin(STATE.car_phase * 0.5);
            let mixed = car_sig * (1.0 - morph * 0.4) + soft_clip(sub_sig * 2.0) * (morph * 0.4);

            OUTPUT_BUF[i] = soft_clip(mixed * env * gain * 1.4);

            STATE.car_phase += car_inc;
            if STATE.car_phase >= TAU {
                STATE.car_phase -= TAU;
            }
            STATE.mod_phase += mod_inc;
            if STATE.mod_phase >= TAU {
                STATE.mod_phase -= TAU;
            }
        }
    }
}
