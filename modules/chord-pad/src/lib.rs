#![no_std]

//! Module WASM `chord-pad` (ABI v2) : nappe polyphonique 4 voix stéréo avec sidechain ducking.
//!
//! Entrées planaires :
//! - ch0 : Pitch CV depuis `clock-logic` ch1 (ancre harmonique)
//! - ch1 : Bus percussions depuis `clock-logic` ch3 (>0.75 = Kick -> déclenche le sidechain)
//!
//! Sorties planaires :
//! - ch0 : Audio Left
//! - ch1 : Audio Right (voix réparties en stéréo)
//!
//! Paramètres :
//! - P0 : LEVEL (niveau de la nappe)
//! - P1 : SPREAD (detune / richesse harmonique)
//! - P2 : FILTER (ouverture passe-bas interne)
//! - P3 : SIDECHAIN (profondeur de pompage sur le kick)
//! - P4..P7 : Macros Kernel (ENERGY, DENSITY, TENSION, MORPH)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

/// 4 accords mineurs / cinématiques en demi-tons (progression lente sur 4 mesures)
const CHORD_VOICINGS: [[f32; 4]; 4] = [
    [0.0, 3.0, 7.0, 10.0],   // Cm7
    [5.0, 8.0, 12.0, 15.0],  // Fm7
    [8.0, 12.0, 15.0, 19.0], // Abmaj7
    [7.0, 10.0, 14.0, 17.0], // Gm7
];

struct PadState {
    sample_rate: f32,
    phases: [f32; 4],
    lp_l: f32,
    lp_r: f32,
    sc_env: f32,
    prev_kick: f32,

    level: f32,
    spread: f32,
    filter: f32,
    sidechain: f32,
    macro_energy: f32,
    macro_tension: f32,
    macro_morph: f32,
}

static mut STATE: PadState = PadState {
    sample_rate: 48_000.0,
    phases: [0.0; 4],
    lp_l: 0.0,
    lp_r: 0.0,
    sc_env: 0.0,
    prev_kick: 0.0,
    level: 0.48,
    spread: 0.55,
    filter: 0.48,
    sidechain: 0.68,
    macro_energy: 0.50,
    macro_tension: 0.25,
    macro_morph: 0.00,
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
    const B: f32 = 4.0 / PI;
    const C: f32 = -4.0 / (PI * PI);
    const P: f32 = 0.225;
    let ax = if x < 0.0 { -x } else { x };
    let y = B * x + C * x * ax;
    let ay = if y < 0.0 { -y } else { y };
    -(P * (y * ay - y) + y)
}

#[inline(always)]
fn fast_pow2(x: f32) -> f32 {
    let clamped = x.clamp(0.0, 4.0);
    let oct = clamped as u32;
    let frac = clamped - (oct as f32);
    let base = (1u32 << oct) as f32;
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
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        st.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
        st.phases = [0.0, 0.7, 1.9, 3.1];
        st.lp_l = 0.0;
        st.lp_r = 0.0;
        st.sc_env = 0.0;
        st.prev_kick = 0.0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.level = v,
            1 => st.spread = v,
            2 => st.filter = v,
            3 => st.sidechain = v,
            4 => st.macro_energy = v,
            6 => st.macro_tension = v,
            7 => st.macro_morph = v,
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
pub extern "C" fn lv_process(block_size: u32, sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let safe_bpm = bpm.clamp(30.0, 280.0);
        // Un accord toutes les 2 mesures (8 temps)
        let samples_per_chord = (sr * 60.0 / safe_bpm) * 8.0;
        let chord_idx = (((sample_pos as f32) / samples_per_chord) as usize) & 3;
        let voicing = CHORD_VOICINGS[chord_idx];

        let detune_cents = 0.002 + st.spread * 0.012 + st.macro_tension * 0.008;
        let lp_coeff = (0.018 + (st.filter + st.macro_energy * 0.35).clamp(0.0, 1.0) * 0.24)
            .clamp(0.015, 0.35);
        let sc_depth = st.sidechain;
        let lvl = st.level * (0.55 + 0.45 * st.macro_energy);
        let morph = st.macro_morph;

        let mut incs = [0.0f32; 4];
        for v in 0..4 {
            let semi = voicing[v] + if v == 3 { st.macro_tension * 2.0 } else { 0.0 };
            let detune = 1.0 + (v as f32 - 1.5) * detune_cents;
            let hz = 130.81 * fast_pow2(semi / 12.0) * detune; // C3 base
            incs[v] = TAU * hz / sr;
        }

        for i in 0..n {
            let kick_bus = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            if kick_bus > 0.75 && st.prev_kick <= 0.75 {
                st.sc_env = 1.0;
            }
            st.prev_kick = kick_bus;
            st.sc_env *= 0.9990;

            // Somme stéréo des 4 voix (onde riche sinus + saw douce contrôlée par morph)
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let pans_l = [0.85, 0.35, 0.65, 0.20];
            let pans_r = [0.25, 0.75, 0.35, 0.85];

            for v in 0..4 {
                let ph = st.phases[v];
                let s_sin = fast_sin(ph);
                let s_saw = (ph / PI) - 1.0; // [-1, 1]
                let wave = s_sin * (0.65 - morph * 0.35) + s_saw * (0.35 + morph * 0.35);

                sum_l += wave * pans_l[v];
                sum_r += wave * pans_r[v];

                st.phases[v] += incs[v];
                if st.phases[v] >= TAU {
                    st.phases[v] -= TAU;
                }
            }

            // Filtre passe-bas chaud + pompage sidechain
            st.lp_l += (sum_l * 0.32 - st.lp_l) * lp_coeff;
            st.lp_r += (sum_r * 0.32 - st.lp_r) * lp_coeff;

            let duck = (1.0 - st.sc_env * sc_depth * 0.85).clamp(0.12, 1.0);
            OUTPUT_BUF[i] = soft_clip(st.lp_l * duck * lvl);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_clip(st.lp_r * duck * lvl);
        }
    }
}
