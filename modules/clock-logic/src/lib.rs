#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `clock-logic` (ABI v2) : "007 / TOP GUN SEQ"
//! Progression harmonique stricte (verrouillée avec chord-pad) : Em -> C -> Am -> B (Mi mineur harmonique)
//! Uniquement des notes d'accords (fondamentale, quinte, tierce, octave) — zéro fausse note.

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct ClockState {
    sample_rate: f32,
    drive: f32,
    groove: f32,
    octave: f32,
    variation: f32,
    energy: f32,
    density: f32,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    drive: 0.72,
    groove: 0.55,
    octave: 0.50,
    variation: 0.30,
    energy: 0.85,
    density: 0.75,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

// 4 mesures x 16 pas en Hz — 100% notes d'accords Em -> C -> Am -> B
const RIFF_HZ: [[f32; 16]; 4] = [
    // Bar 0: Em (E2=82.41, G2=98.00, B2=123.47, E3=164.81) — chug Top Gun + accent 007
    [
        82.41, 82.41, 82.41, 82.41, 123.47, 82.41, 98.00, 82.41, 82.41, 82.41, 164.81, 82.41,
        123.47, 82.41, 98.00, 82.41,
    ],
    // Bar 1: C (C2=65.41, E2=82.41, G2=98.00, C3=130.81)
    [
        65.41, 65.41, 65.41, 65.41, 98.00, 65.41, 82.41, 65.41, 65.41, 65.41, 130.81, 65.41, 98.00,
        65.41, 82.41, 65.41,
    ],
    // Bar 2: Am (A1=55.00, E2=82.41, A2=110.00, C3=130.81)
    [
        55.00, 55.00, 110.00, 55.00, 82.41, 55.00, 110.00, 55.00, 55.00, 55.00, 130.81, 55.00,
        110.00, 55.00, 82.41, 55.00,
    ],
    // Bar 3: B (B1=61.74, D#2=77.78, F#2=92.50, B2=123.47) — tension dominante 007 -> retour sur Em
    [
        61.74, 61.74, 61.74, 61.74, 92.50, 61.74, 77.78, 61.74, 61.74, 61.74, 123.47, 61.74, 92.50,
        92.50, 77.78, 77.78,
    ],
];

// Pattern rythmique propre en croches/doubles-croches (0 = silence, 1 = note courte, 2 = accent)
const GATE_GRID: [u8; 16] = [2, 0, 1, 0, 2, 0, 1, 1, 2, 0, 2, 0, 2, 0, 1, 1];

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
            0 => st.drive = v,
            1 => st.groove = v,
            2 => st.octave = v,
            3 => st.variation = v,
            4 => st.energy = v,
            5 => st.density = v,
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
        let st = &*core::ptr::addr_of!(STATE);
        let sr = st.sample_rate as f64;
        let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
        let samples_per_step = (sr * 60.0 / safe_bpm) / 4.0;

        // Verrouillé en Mi mineur (seul un décalage d'octave propre est autorisé)
        let oct_mul = if st.octave > 0.80 { 2.0f32 } else { 1.0f32 };

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f64;
            let step_f = pos / samples_per_step;
            let total_steps = step_f as u64;
            let phase_in_step = (step_f - total_steps as f64) as f32;
            let s16 = (total_steps % 16) as usize;
            let bar = ((total_steps / 16) % 4) as usize;

            let pitch_hz = RIFF_HZ[bar][s16] * oct_mul;

            // Mode 16e continu si DRIVE > 0.65, sinon pattern croches/syncopes ultra-propre
            let g = if st.drive > 0.65 && (s16 & 1) == 1 {
                1
            } else {
                GATE_GRID[s16]
            };
            let gate_len = if g == 2 {
                0.72
            } else {
                0.45 + st.groove * 0.20
            };
            let lead_gate = if st.energy < 0.06 {
                0.0
            } else if g != 0 && phase_in_step < gate_len {
                1.0
            } else {
                0.0
            };

            // Batterie Combat Top Gun 80s : Kick solide 1 & 3 (+ syncope 10), Snare 2 & 4, Tom fill fin bar 3
            let is_crash = bar == 0 && s16 == 0;
            let is_tom = bar == 3 && (s16 >= 13);
            let is_kick = matches!(s16, 0 | 8 | 10) || (st.drive > 0.60 && s16 == 6);
            let is_snare = s16 == 4 || s16 == 12;
            let is_hat = (s16 & 1) == 0 || st.density > 0.45;

            let perc_bus = if phase_in_step < 0.22 {
                if is_crash {
                    1.15
                } else if is_tom {
                    0.52
                } else if is_kick {
                    1.00
                } else if is_snare {
                    0.80
                } else if is_hat {
                    0.40
                } else {
                    0.0
                }
            } else {
                0.0
            };

            OUTPUT_BUF[i] = lead_gate;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = pitch_hz;
            OUTPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i] =
                if (is_kick || is_crash) && phase_in_step < 0.22 {
                    1.0
                } else {
                    0.0
                };
            OUTPUT_BUF[3 * DEFAULT_BLOCK_SIZE + i] = perc_bus;
        }
    }
}
