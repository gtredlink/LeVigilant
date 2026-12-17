#![no_std]

//! Module WASM `clock-logic` (ABI v2) : compteur binaire & portes logiques génératives.
//!
//! Sorties planaires :
//! - ch0 : Main Gate (0.0 / 1.0)
//! - ch1 : Pitch CV normalisé [0.0..1.0] (gamme mineure / pentatonique générative)
//! - ch2 : Accent / Mod CV (enveloppe de modulation synchronisée)
//! - ch3 : Sub-Clock XOR Gate (0.0 / 1.0)
//!
//! Paramètres :
//! - P0 : DENSITY (densité de déclenchement des pas)
//! - P1 : PATTERN (masque logique binaire 0..15)
//! - P2 : GATE_LEN (durée de gate)
//! - P3 : MELODY (variation mélodique)
//! - P4..P7 : Macros Kernel (ENERGY, DENSITY, TENSION, MORPH)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct ClockState {
    sample_rate: f32,
    density: f32,
    pattern: f32,
    gate_len: f32,
    melody: f32,
    macro_energy: f32,
    macro_density: f32,
    macro_tension: f32,
    macro_morph: f32,
    mod_env: f32,
    last_step: u64,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    density: 0.65,
    pattern: 0.35,
    gate_len: 0.45,
    melody: 0.50,
    macro_energy: 0.50,
    macro_density: 0.50,
    macro_tension: 0.25,
    macro_morph: 0.00,
    mod_env: 0.0,
    last_step: u64::MAX,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

/// Gamme mineure naturelle en demi-tons sur 2 octaves (16 degrés).
const MINOR_SCALE: [u8; 16] = [0, 2, 3, 5, 7, 8, 10, 12, 14, 15, 17, 19, 20, 22, 24, 27];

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
        STATE.mod_env = 0.0;
        STATE.last_step = u64::MAX;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        match index {
            0 => STATE.density = v,
            1 => STATE.pattern = v,
            2 => STATE.gate_len = v,
            3 => STATE.melody = v,
            4 => STATE.macro_energy = v,
            5 => STATE.macro_density = v,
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
pub extern "C" fn lv_process(block_size: u32, sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let sr = STATE.sample_rate;
        let safe_bpm = bpm.clamp(30.0, 280.0);
        // 16th-note step length in samples
        let step_samples = (sr * 60.0 / safe_bpm) * 0.25;
        let eff_density = (STATE.density * 0.65 + STATE.macro_density * 0.35).clamp(0.05, 1.0);
        let pat_seed = ((STATE.pattern * 15.0) as u32) + 1;
        let mel_seed = ((STATE.melody * 15.0) as u32) + 3;
        let gate_duty = (0.12 + STATE.gate_len * 0.72).clamp(0.1, 0.9);
        let env_decay = 0.9992 - STATE.macro_energy * 0.0005;

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f32;
            let step_f = pos / step_samples;
            let step = step_f as u64;
            let phase_in_step = step_f - (step as f32);

            // Logique binaire sur le compteur de pas (façon CTRL COUNTER)
            let s32 = (step as u32) & 0x3F;
            let bit_hash = ((s32 ^ (s32 >> 2)).wrapping_mul(pat_seed) ^ (s32 << 1)) & 0x0F;
            let threshold = ((1.0 - eff_density) * 15.0) as u32;
            let step_active = (step == 0) || (bit_hash >= threshold);

            let gate = if step_active && phase_in_step < gate_duty {
                1.0
            } else {
                0.0
            };

            // Porte logique XOR secondaire pour la matrice de gates et contretemps
            let xor_active = ((s32 & 3) ^ ((s32 >> 2) & 3)) == (pat_seed & 3);
            let sub_gate = if xor_active && phase_in_step < 0.35 {
                1.0
            } else {
                0.0
            };

            // Pitch CV dérivé des bits du compteur + tension Kernel
            let note_idx = (((s32.wrapping_mul(mel_seed) ^ (s32 >> 1))
                + ((STATE.macro_tension * 7.0) as u32))
                & 0x0F) as usize;
            let semitones = MINOR_SCALE[note_idx] as f32;
            let pitch_cv = (semitones / 36.0).clamp(0.0, 1.0);

            // Enveloppe d'accent / modulation
            if step != STATE.last_step {
                STATE.last_step = step;
                if step_active {
                    let accent = if (s32 & 3) == 0 { 1.0 } else { 0.65 };
                    STATE.mod_env = (accent * (0.5 + 0.5 * STATE.macro_energy)).clamp(0.0, 1.0);
                }
            } else {
                STATE.mod_env *= env_decay;
            }

            OUTPUT_BUF[i] = gate;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = pitch_cv;
            OUTPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i] = STATE.mod_env;
            OUTPUT_BUF[3 * DEFAULT_BLOCK_SIZE + i] = sub_gate;
        }
    }
}
