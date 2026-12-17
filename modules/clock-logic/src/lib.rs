#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `clock-logic` (ABI v2) : Mode "007 SUSPENSE / TOP GUN COMBAT"
//! - Ostinato espionnage 007 (Em -> Em(maj7) -> Em7 -> C/B7b9) + chug 16e Top Gun
//! - Rythmique combat 80s : Kick syncopé, Gated Snare sur 2 & 4, Crash mesure 0, Tom fill mesure 3

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct ClockState {
    sample_rate: f32,
    drive: f32,
    suspense: f32,
    octave: f32,
    seed: f32,
    energy: f32,
    density: f32,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    drive: 0.78,
    suspense: 0.65,
    octave: 0.45,
    seed: 0.25,
    energy: 0.85,
    density: 0.80,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

// 4 mesures x 16 pas en Hz : Em -> Em(maj7) -> Em7 -> B7b9/C (cliché chromatique 007 + pulse Top Gun)
const RIFF_HZ: [[f32; 16]; 4] = [
    // Bar 0: Em — vamp 007 iconique (E - E - F# - F# - G - G - F# - E)
    [
        82.41, 82.41, 92.50, 92.50, 98.00, 98.00, 92.50, 82.41, 82.41, 82.41, 98.00, 98.00, 123.47,
        110.00, 98.00, 92.50,
    ],
    // Bar 1: Em(maj7) — montée chromatique tension espionnage (B -> C -> C# -> D#)
    [
        82.41, 82.41, 123.47, 82.41, 130.81, 82.41, 138.59, 82.41, 155.56, 82.41, 138.59, 130.81,
        123.47, 98.00, 92.50, 82.41,
    ],
    // Bar 2: Em7 — poursuite aérienne Top Gun (octaves E2/E3 + descente héroïque)
    [
        82.41, 164.81, 82.41, 82.41, 146.83, 82.41, 130.81, 82.41, 123.47, 82.41, 146.83, 82.41,
        164.81, 146.83, 130.81, 123.47,
    ],
    // Bar 3: C -> B7b9 — suspense dramatique avant résolution sur Em
    [
        65.41, 65.41, 130.81, 65.41, 98.00, 98.00, 123.47, 65.41, 61.74, 61.74, 77.78, 92.50,
        110.00, 123.47, 155.56, 123.47,
    ],
];

// Accent / Gate pattern (0 = repos, 1 = note courte staccato, 2 = accent fort)
const GATE_GRID: [[u8; 16]; 4] = [
    [2, 0, 1, 1, 2, 0, 1, 1, 2, 0, 1, 1, 2, 1, 1, 1],
    [2, 1, 2, 1, 2, 1, 2, 1, 2, 0, 1, 1, 2, 1, 1, 0],
    [2, 1, 1, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1],
    [2, 1, 2, 1, 2, 0, 2, 1, 2, 1, 2, 2, 2, 2, 2, 1],
];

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
            1 => st.suspense = v,
            2 => st.octave = v,
            3 => st.seed = v,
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

        let oct_mul = if st.octave > 0.72 {
            2.0f32
        } else if st.octave < 0.22 {
            0.5f32
        } else {
            1.0f32
        };

        // Variation mineure de tension chromatique selon SEED
        let transpose = if st.seed > 0.75 {
            1.059463f32 // +1 demi-ton (Fm)
        } else if st.seed < 0.20 {
            0.890899f32 // -2 demi-tons (Dm)
        } else {
            1.0f32 // Em (007 classique)
        };

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f64;
            let step_f = pos / samples_per_step;
            let total_steps = step_f as u64;
            let phase_in_step = (step_f - total_steps as f64) as f32;
            let s16 = (total_steps % 16) as usize;
            let bar = ((total_steps / 16) % 4) as usize;

            let mut pitch_hz = RIFF_HZ[bar][s16] * oct_mul * transpose;
            // Accent octave haute sur certains temps forts quand SUSPENSE est poussé
            if st.suspense > 0.6 && bar == 2 && (s16 == 4 || s16 == 12) {
                pitch_hz *= 2.0;
            }

            let g = GATE_GRID[bar][s16];
            let gate_len = if g == 2 { 0.78 } else { 0.42 + st.drive * 0.30 };
            let lead_gate = if st.energy < 0.06 {
                0.0
            } else if g != 0 && phase_in_step < gate_len {
                1.0
            } else {
                0.0
            };

            // Rythmique Top Gun / Action Chase (Kick puissant, Gated Snare 4 & 12, Crash bar 0, Tom fill bar 3)
            let is_crash = bar == 0 && s16 == 0;
            let is_tom = bar == 3 && (s16 >= 12);
            let is_kick = matches!(s16, 0 | 6 | 8 | 10)
                || (st.drive > 0.55 && s16 == 14)
                || (st.density > 0.70 && bar == 2 && s16 == 3);
            let is_snare = s16 == 4 || s16 == 12;
            let is_ghost = (s16 == 7 || s16 == 15) && st.density > 0.50;
            let is_hat = (s16 & 1) == 0 || st.density > 0.35;

            let perc_bus = if phase_in_step < 0.22 {
                if is_crash {
                    1.15
                } else if is_tom {
                    0.52
                } else if is_kick {
                    1.00
                } else if is_snare {
                    0.80
                } else if is_ghost {
                    0.65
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
