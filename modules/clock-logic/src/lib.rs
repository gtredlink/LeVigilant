#![no_std]

//! Module WASM `clock-logic` (ABI v2) : séquenceur génératif façon *Turing Machine*
//! avec registre 16 pas mutable, seed re-générable, 5 gammes musicales et portes logiques.
//!
//! Sorties planaires :
//! - ch0 : Main Synth Gate (0.0 / 1.0)
//! - ch1 : Pitch CV normalisé [0.0..1.0] (quantifié sur la gamme active)
//! - ch2 : Accent / Mod CV (enveloppe synchronisée)
//! - ch3 : Percussion Logic Bus (Kick > 0.75, XOR Hat/Glitch ~0.5)
//!
//! Paramètres :
//! - P0 : DENSITY (densité de notes du synthé)
//! - P1 : MUTATE (probabilité de mutation organique du registre à chaque boucle)
//! - P2 : SCALE (0=Mineure, 1=Phrygienne/Dark, 2=Dorienne, 3=Pentatonique, 4=IDM/Whole)
//! - P3 : SEED (changer cette valeur régénère immédiatement le registre 16 pas)
//! - P4..P7 : Macros Kernel (ENERGY, DENSITY, TENSION, MORPH)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

const SCALES: [[u8; 8]; 5] = [
    [0, 2, 3, 5, 7, 8, 10, 12],   // 0: Natural Minor
    [0, 1, 3, 5, 7, 8, 10, 12],   // 1: Phrygian (Dark/Techno)
    [0, 2, 3, 5, 7, 9, 10, 12],   // 2: Dorian (Deep/Dub)
    [0, 3, 5, 7, 10, 12, 15, 17], // 3: Minor Pentatonic
    [0, 2, 4, 6, 8, 10, 12, 14],  // 4: Whole-Tone / IDM
];

struct ClockState {
    sample_rate: f32,
    density: f32,
    mutate: f32,
    scale_param: f32,
    seed_param: f32,

    macro_energy: f32,
    macro_density: f32,
    macro_tension: f32,
    macro_morph: f32,

    rng: u32,
    note_reg: [u8; 16],
    gate_reg: [u8; 16],
    accent_reg: [u8; 16],
    mod_env: f32,
    last_step: u64,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    density: 0.65,
    mutate: 0.18,
    scale_param: 0.25,
    seed_param: 0.37,
    macro_energy: 0.50,
    macro_density: 0.50,
    macro_tension: 0.25,
    macro_morph: 0.00,
    rng: 0x5EED_CAFE,
    note_reg: [0, 3, 7, 5, 0, 10, 7, 3, 0, 5, 8, 7, 12, 7, 5, 3],
    gate_reg: [15, 4, 11, 7, 14, 3, 12, 8, 15, 5, 10, 6, 13, 4, 9, 11],
    accent_reg: [1, 0, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 0],
    mod_env: 0.0,
    last_step: u64::MAX,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

#[inline(always)]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = *state;
    if x == 0 {
        x = 0xA3C5_9AC3;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

fn reseed_registers(st: &mut ClockState, seed_val: f32) {
    let bits = (seed_val * 100_000.0) as u32;
    st.rng = bits.wrapping_mul(0x9E37_79B9) ^ 0x5EED_1234;
    for i in 0..16 {
        let r = xorshift32(&mut st.rng);
        st.note_reg[i] = (r & 0x0F) as u8;
        st.gate_reg[i] = ((r >> 4) & 0x0F) as u8;
        st.accent_reg[i] = if ((r >> 8) & 3) == 0 { 1 } else { 0 };
    }
    // Toujours garder le temps 0 ancré pour le groove
    st.gate_reg[0] = 15;
    st.accent_reg[0] = 1;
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
        st.mod_env = 0.0;
        st.last_step = u64::MAX;
        reseed_registers(st, st.seed_param);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.density = v,
            1 => st.mutate = v,
            2 => st.scale_param = v,
            3 => {
                if (v - st.seed_param).abs() > 0.001 {
                    st.seed_param = v;
                    reseed_registers(st, v);
                }
            }
            4 => st.macro_energy = v,
            5 => st.macro_density = v,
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
        let step_samples = (sr * 60.0 / safe_bpm) * 0.25; // 16th note

        let eff_density = (st.density * 0.6 + st.macro_density * 0.4).clamp(0.08, 1.0);
        let threshold = ((1.0 - eff_density) * 15.0) as u8;
        let scale_idx = ((st.scale_param * 4.99) as usize).min(SCALES.len() - 1);
        let scale = &SCALES[scale_idx];
        let env_decay = 0.9991 - st.macro_energy * 0.0005;

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f32;
            let step_f = pos / step_samples;
            let step = step_f as u64;
            let phase_in_step = step_f - (step as f32);
            let s16 = (step & 15) as usize;

            if step != st.last_step {
                st.last_step = step;

                // Mutation façon Turing Machine : probabilité de muter le pas courant
                let eff_mut = (st.mutate + st.macro_tension * 0.25).clamp(0.0, 1.0);
                if eff_mut > 0.01 && step > 0 {
                    let r = xorshift32(&mut st.rng);
                    let prob = (r & 0xFF) as f32 / 255.0;
                    if prob < eff_mut * 0.35 {
                        st.note_reg[s16] = ((r >> 8) & 0x0F) as u8;
                        st.gate_reg[s16] = ((r >> 12) & 0x0F) as u8;
                        st.accent_reg[s16] = if ((r >> 16) & 3) == 0 { 1 } else { 0 };
                    }
                }

                if st.gate_reg[s16] >= threshold {
                    let acc = if st.accent_reg[s16] != 0 { 1.0 } else { 0.62 };
                    st.mod_env = (acc * (0.45 + 0.55 * st.macro_energy)).clamp(0.0, 1.0);
                }
            } else {
                st.mod_env *= env_decay;
            }

            let step_active = st.gate_reg[s16] >= threshold;
            let gate_duty = (0.20 + st.macro_energy * 0.45).clamp(0.15, 0.80);
            let gate = if step_active && phase_in_step < gate_duty {
                1.0
            } else {
                0.0
            };

            // Pitch CV quantifié dans la gamme + octave selon tension
            let raw_deg = st.note_reg[s16] as usize;
            let oct_shift = if raw_deg >= 8 || st.macro_tension > 0.72 {
                12
            } else {
                0
            };
            let semitones = (scale[raw_deg & 7] as u32) + oct_shift;
            let pitch_cv = (semitones as f32 / 36.0).clamp(0.0, 1.0);

            // Canal 3 : Bus logique percussions (Kick sur 0/4/8/12 + syncope, Hat/Glitch XOR)
            let is_kick = (s16 & 3) == 0 || (st.macro_energy > 0.65 && s16 == 14);
            let is_hat = ((s16 ^ (s16 >> 1)) & 1) == 1 || (st.gate_reg[s16] & 1) == 1;
            let perc_bus = if is_kick && phase_in_step < 0.25 {
                1.0 // > 0.75 => Kick trigger
            } else if is_hat && phase_in_step < 0.20 {
                0.5 // 0.3..0.7 => Hat/Glitch trigger
            } else {
                0.0
            };

            OUTPUT_BUF[i] = gate;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = pitch_cv;
            OUTPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i] = st.mod_env;
            OUTPUT_BUF[3 * DEFAULT_BLOCK_SIZE + i] = perc_bus;
        }
    }
}
