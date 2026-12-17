#![no_std]

//! Module WASM `clock-logic` v3 (ABI v2) : séquenceur harmonique Euclidien + Swing + Turing Machine.
//!
//! Synchronisé harmoniquement avec `chord-pad` (même progression de 4 accords sur 8 mesures) :
//! les notes générées tombent sur les degrés de l'accord courant (fondamentale, 3ce, 5te, 7e, 9e)
//! pour garantir un résultat toujours musical et cohérent.
//!
//! Sorties planaires :
//! - ch0 : Main Synth Gate (motifs Euclidiens + swing)
//! - ch1 : Pitch CV normalisé [0.0..1.0] (harmonisé sur l'accord courant)
//! - ch2 : Accent / Mod CV (enveloppe synchronisée)
//! - ch3 : Percussion Logic Bus (Kick > 0.75, Hat/Glitch 0.35..0.65)
//!
//! Paramètres :
//! - P0 : DENSITY (densité Euclidienne du riff)
//! - P1 : MUTATE (probabilité de dérive organique du motif)
//! - P2 : SWING / GROOVE (swing + choix de progression d'accords)
//! - P3 : SEED (changer cette valeur régénère un nouveau riff musical)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

/// Progression harmonique synchronisée avec `chord-pad` (4 accords × 5 notes jouables en demi-tons)
/// Cm9 -> Fm9 -> Abmaj7 -> Gm7
const CHORD_TONES: [[u8; 5]; 4] = [
    [0, 3, 7, 10, 14],   // Cm9  (C, Eb, G, Bb, D)
    [5, 8, 12, 15, 19],  // Fm9  (F, Ab, C, Eb, G)
    [8, 12, 15, 19, 22], // Abmaj7 (Ab, C, Eb, G, Bb)
    [7, 10, 14, 17, 19], // Gm7  (G, Bb, D, F, G)
];

/// Motifs Euclidiens classiques sur 16 pas (bitmask)
const EUCLIDEAN_MASKS: [u16; 6] = [
    0b1000_1000_1000_1000, // 4/16 (pulse minimal)
    0b1001_0010_0100_1000, // 5/16 (cinquillo / afro-dub)
    0b1010_0101_0010_1001, // 7/16 (groove syncopé)
    0b1010_1001_1010_1001, // 9/16 (driving techno)
    0b1011_0101_1011_0101, // 11/16 (dense IDM)
    0b1110_1101_1110_1101, // 13/16 (peak energy)
];

struct ClockState {
    sample_rate: f32,
    density: f32,
    mutate: f32,
    swing: f32,
    seed_param: f32,

    macro_energy: f32,
    macro_density: f32,
    macro_tension: f32,
    macro_morph: f32,

    rng: u32,
    deg_reg: [u8; 16],    // 0..4 index dans l'accord courant
    oct_reg: [u8; 16],    // 0 ou 1 octave
    accent_reg: [u8; 16], // 0 ou 1
    mod_env: f32,
    last_step: u64,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    density: 0.55,
    mutate: 0.14,
    swing: 0.28,
    seed_param: 0.37,
    macro_energy: 0.50,
    macro_density: 0.50,
    macro_tension: 0.25,
    macro_morph: 0.00,
    rng: 0x5EED_CAFE,
    deg_reg: [0, 0, 2, 1, 0, 3, 2, 4, 0, 2, 1, 3, 0, 4, 2, 1],
    oct_reg: [0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1],
    accent_reg: [1, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 1, 0],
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

fn reseed_musical_riff(st: &mut ClockState, seed_val: f32) {
    let bits = (seed_val * 100_000.0) as u32;
    st.rng = bits.wrapping_mul(0x9E37_79B9) ^ 0x5EED_7777;
    for i in 0..16 {
        let r = xorshift32(&mut st.rng);
        // Temps forts (0, 4, 8, 12) ancrés sur la fondamentale (0) ou quinte (2)
        if (i & 3) == 0 {
            st.deg_reg[i] = if (r & 3) == 0 { 2 } else { 0 };
            st.oct_reg[i] = 0;
            st.accent_reg[i] = 1;
        } else {
            st.deg_reg[i] = (r % 5) as u8;
            st.oct_reg[i] = if ((r >> 4) & 3) == 0 { 1 } else { 0 };
            st.accent_reg[i] = if ((r >> 6) & 3) == 0 { 1 } else { 0 };
        }
    }
    st.deg_reg[0] = 0;
    st.oct_reg[0] = 0;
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
        reseed_musical_riff(st, st.seed_param);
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
            2 => st.swing = v,
            3 => {
                if (v - st.seed_param).abs() > 0.001 {
                    st.seed_param = v;
                    reseed_musical_riff(st, v);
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
        let beat_samples = sr * 60.0 / safe_bpm;
        let step_samples = beat_samples * 0.25; // 16th note
        let samples_per_chord = beat_samples * 8.0; // 2 mesures par accord (synchronisé chord-pad)

        let eff_density = (st.density * 0.55 + st.macro_density * 0.45).clamp(0.0, 1.0);
        let mask_idx = ((eff_density * 5.99) as usize).min(EUCLIDEAN_MASKS.len() - 1);
        let euclid_mask = EUCLIDEAN_MASKS[mask_idx];
        let swing_delay = st.swing * 0.22; // léger swing sur les 16e impaires
        let env_decay = 0.9990 - st.macro_energy * 0.0004;

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f32;
            let raw_step_f = pos / step_samples;
            let raw_step = raw_step_f as u64;
            let mut phase_in_step = raw_step_f - (raw_step as f32);

            // Application d'un vrai swing musical sur les pas impairs (1, 3, 5...)
            let step = if (raw_step & 1) == 1 && phase_in_step < swing_delay {
                raw_step.saturating_sub(1)
            } else {
                if (raw_step & 1) == 1 {
                    phase_in_step =
                        ((phase_in_step - swing_delay) / (1.0 - swing_delay)).clamp(0.0, 1.0);
                }
                raw_step
            };

            let s16 = (step & 15) as usize;
            let chord_idx = ((pos / samples_per_chord) as usize) & 3;
            let chord = &CHORD_TONES[chord_idx];
            let step_active = ((euclid_mask >> (15 - s16)) & 1) == 1;

            if step != st.last_step {
                st.last_step = step;

                // Mutation douce (Turing Machine) uniquement sur les contretemps pour garder le groove stable
                let eff_mut = (st.mutate + st.macro_tension * 0.20).clamp(0.0, 1.0);
                if eff_mut > 0.02 && step > 0 && (s16 & 3) != 0 {
                    let r = xorshift32(&mut st.rng);
                    if ((r & 0xFF) as f32 / 255.0) < eff_mut * 0.22 {
                        st.deg_reg[s16] = ((r >> 8) % 5) as u8;
                        st.oct_reg[s16] = if ((r >> 12) & 3) == 0 { 1 } else { 0 };
                    }
                }

                if step_active {
                    let acc = if st.accent_reg[s16] != 0 { 1.0 } else { 0.60 };
                    st.mod_env = (acc * (0.45 + 0.55 * st.macro_energy)).clamp(0.0, 1.0);
                }
            } else {
                st.mod_env *= env_decay;
            }

            let gate_duty = (0.28 + st.macro_energy * 0.38).clamp(0.20, 0.72);
            let gate = if step_active && phase_in_step < gate_duty {
                1.0
            } else {
                0.0
            };

            // Note harmonisée sur l'accord courant
            let deg = (st.deg_reg[s16] as usize).min(4);
            let oct = (st.oct_reg[s16] as u32) * 12;
            let semitones = (chord[deg] as u32) + oct;
            let pitch_cv = (semitones as f32 / 36.0).clamp(0.0, 1.0);

            // Bus logique percussions : Kick 4/4 (0, 4, 8, 12) + ghost kick si énergie haute, Hats sur off-beats
            let is_kick = (s16 & 3) == 0 || (st.macro_energy > 0.78 && s16 == 14);
            let is_hat = (s16 & 1) == 1 || (s16 == 2) || (s16 == 10);
            let perc_bus = if is_kick && phase_in_step < 0.22 {
                1.0
            } else if is_hat && phase_in_step < 0.18 {
                0.5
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
