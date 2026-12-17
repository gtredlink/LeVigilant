#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `clock-logic` (ABI v2) :
//! - Séquenceur 16 pas éditable en temps réel pour KICK / SNARE / HATS (params 8, 9, 10 en bitmasks 16-bit).
//! - 6 Styles harmoniques et rythmiques (param 11) :
//!   0 = DnB / Liquid (Cm9 -> Fm9 -> Abmaj7 -> Gm7)
//!   1 = Dark Techno (C Phrygien)
//!   2 = Rock / Post-Punk (Em -> C -> G -> D + Crash & Tom fills)
//!   3 = Dub / Bass (Cm -> Bb -> Ab -> G)
//!   4 = Dystopic Sci-Fi (F Lydien lent)
//!   5 = House / Acid (Dm9 -> Gm7 -> Bbmaj7 -> A7)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct ClockState {
    sample_rate: f32,
    groove: f32,
    swing: f32,
    octave: f32,
    seed: f32,
    energy: f32,
    density: f32,
    kick_mask: u16,
    snare_mask: u16,
    hat_mask: u16,
    style: usize,
    loop_len: usize,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    groove: 0.65,
    swing: 0.15,
    octave: 0.0,
    seed: 0.50,
    energy: 0.78,
    density: 0.72,
    // Default: Two-Step DnB (Kick 0,10 | Snare 4,12 | Hats all 16)
    kick_mask: (1 << 0) | (1 << 10),
    snare_mask: (1 << 4) | (1 << 12),
    hat_mask: 0xFFFF,
    style: 0,
    loop_len: 16,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

// 7 progressions de 4 mesures x 4 notes caractéristiques (en Hz)
const STYLE_NOTES: [[[f32; 4]; 4]; 7] = [
    // 0: DnB Liquid (Cm9 -> Fm9 -> Abmaj7 -> Gm7)
    [
        [32.70, 38.89, 49.00, 58.27], // C1, Eb1, G1, Bb1
        [43.65, 51.91, 65.41, 49.00], // F1, Ab1, C2, G1
        [51.91, 58.27, 65.41, 49.00], // Ab1, Bb1, C2, G1
        [49.00, 58.27, 43.65, 38.89], // G1, Bb1, F1, Eb1
    ],
    // 1: Dark Techno (C Phrygien hypnotique)
    [
        [65.41, 69.30, 65.41, 98.00], // C2, Db2, C2, G2
        [65.41, 69.30, 77.78, 69.30], // C2, Db2, Eb2, Db2
        [65.41, 98.00, 103.83, 98.00],
        [69.30, 65.41, 58.27, 65.41],
    ],
    // 2: Rock / Post-Punk (Em -> C -> G -> D, tessiture basse/guitare E2..D3)
    [
        [82.41, 82.41, 98.00, 123.47],  // E2, E2, G2, B2
        [65.41, 65.41, 98.00, 130.81],  // C2, C2, G2, C3
        [98.00, 98.00, 123.47, 146.83], // G2, G2, B2, D3
        [73.42, 73.42, 110.00, 146.83], // D2, D2, A2, D3
    ],
    // 3: Dub / Bass (Cm -> Bb -> Ab -> G)
    [
        [65.41, 77.78, 98.00, 65.41],
        [58.27, 73.42, 87.31, 58.27],
        [51.91, 65.41, 77.78, 51.91],
        [49.00, 58.27, 73.42, 65.41],
    ],
    // 4: Dystopic Sci-Fi (F Lydien lent, graves profonds)
    [
        [43.65, 65.41, 87.31, 98.00],   // F1, C2, F2, G2
        [49.00, 73.42, 98.00, 110.00],  // G1, D2, G2, A2
        [55.00, 82.41, 110.00, 123.47], // A1, E2, A2, B2
        [43.65, 65.41, 82.41, 65.41],   // F1, C2, E2, C2
    ],
    // 5: House / Acid (Dm9 -> Gm7 -> Bbmaj7 -> A7)
    [
        [73.42, 87.31, 110.00, 130.81],  // D2, F2, A2, C3
        [98.00, 116.54, 146.83, 130.81], // G2, Bb2, D3, C3
        [58.27, 87.31, 116.54, 110.00],  // Bb1, F2, Bb2, A2
        [55.00, 82.41, 110.00, 98.00],   // A1, E2, A2, G2
    ],
    // 6: Metalcore / Nu-Metal Drop-C (C1/Db1/Eb1/G1 chugs lourds & dissonants)
    [
        [65.41, 65.41, 69.30, 65.41], // C2, C2, Db2 (triton/Phrygien lourd), C2
        [65.41, 77.78, 69.30, 65.41], // C2, Eb2, Db2, C2
        [58.27, 58.27, 65.41, 69.30], // Bb1, Bb1, C2, Db2
        [61.74, 65.41, 51.91, 65.41], // B1 (tension), C2, Ab1, C2
    ],
];

// Pattern de déclenchement mélodique par style (16 pas : 0 = silence/hold, 1..4 = index note + 1)
const MELODY_GRID: [[u8; 16]; 7] = [
    // 0: DnB rolling bass
    [1, 0, 0, 1, 0, 0, 2, 0, 1, 0, 3, 0, 0, 2, 0, 4],
    // 1: Dark Techno 16th hypnotic
    [1, 0, 1, 2, 0, 1, 0, 3, 1, 0, 2, 0, 1, 4, 0, 2],
    // 2: Rock driving 8th / post-punk riff
    [1, 0, 1, 0, 2, 0, 3, 1, 1, 0, 1, 0, 4, 0, 3, 2],
    // 3: Dub sparse offbeat
    [1, 0, 0, 2, 0, 0, 1, 0, 0, 0, 3, 0, 0, 4, 0, 0],
    // 4: Dystopic Sci-Fi sustained slow notes
    [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0],
    // 5: House / 303 Acid bouncy
    [1, 0, 2, 1, 0, 3, 0, 2, 1, 0, 4, 0, 2, 0, 3, 4],
    // 6: Metalcore syncopated palm-mute chugs (0-0-0 rest 0-0 rest 1-0-0-0)
    [1, 1, 1, 0, 2, 0, 1, 1, 0, 3, 1, 1, 0, 4, 2, 0],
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
            0 => st.groove = v,
            1 => st.swing = v,
            2 => st.octave = v,
            3 => st.seed = v,
            4 => st.energy = v,
            5 => st.density = v,
            8 => st.kick_mask = (v * 65535.0 + 0.5) as u16,
            9 => st.snare_mask = (v * 65535.0 + 0.5) as u16,
            10 => st.hat_mask = (v * 65535.0 + 0.5) as u16,
            11 => st.style = ((v * 6.0 + 0.5) as usize).min(6),
            12 => st.loop_len = if v > 0.5 { 14 } else { 16 }, // 14 = 7/8 (Korn/Tool), 16 = 4/4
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
        let oct_mul = if st.octave > 0.65 {
            2.0f32
        } else if st.octave < 0.2 {
            0.5f32
        } else {
            1.0f32
        };
        let seed_shift = ((st.seed * 7.0) as usize) & 3;
        let style = st.style;

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f64;
            let step_f = pos / samples_per_step;
            let total_steps = step_f as u64;
            let phase_in_step = (step_f - total_steps as f64) as f32;
            let loop_len = st.loop_len.clamp(8, 16) as u64;
            let s16 = (total_steps % loop_len) as usize;
            let bar = ((total_steps / loop_len) % 4) as usize;

            // Mélodie / Basse / Riff
            let grid_val = MELODY_GRID[style][s16];
            let mut note_slot = 0usize;
            let mut is_trig = false;
            for k in (0..=s16).rev() {
                let gv = MELODY_GRID[style][k];
                if gv != 0 {
                    note_slot = ((gv as usize - 1) + seed_shift) & 3;
                    if k == s16 {
                        is_trig = true;
                    }
                    break;
                }
            }
            let pitch_hz = STYLE_NOTES[style][bar][note_slot] * oct_mul;

            // Enveloppe Gate adaptée au style :
            // - DnB (0) & Sci-Fi (4) : legato/sustain avec micro-retrig
            // - Rock (2), Techno (1), House (5) : attaques nettes sur chaque note
            let lead_gate = if st.energy < 0.08 {
                0.0
            } else if style == 0 || style == 4 {
                if is_trig && phase_in_step < 0.08 {
                    0.0
                } else {
                    1.0
                }
            } else if grid_val != 0 && phase_in_step < (0.55 + st.groove * 0.35) {
                1.0
            } else {
                0.0
            };

            // Séquenceur percussions 16 pas (piloté par les bitmasks KICK / SNARE / HATS)
            let bit = 1u16 << s16;
            let is_kick = (st.kick_mask & bit) != 0;
            let is_snare = (st.snare_mask & bit) != 0;
            let is_hat = (st.hat_mask & bit) != 0;

            // Crash sur le temps 1 mesure 0 (style Rock/Metal) & Fill de toms fin de mesure 3
            let is_rock_crash = (style == 2 || style == 6) && bar == 0 && s16 == 0;
            let is_rock_tom = (style == 2 || style == 6)
                && bar == 3
                && (s16 == 12 || s16 == 13 || s16 == 14 || s16 == 15);
            let is_ghost = style == 0 && (s16 == 7 || s16 == 9 || s16 == 15) && st.density > 0.45;

            // Encodage bus percussions (ch3) :
            // 1.00 = Kick (+ crash si rock bar 0 step 0 -> 1.15)
            // 0.80 = Snare
            // 0.65 = Ghost Snare / Tom fill (0.52 = Tom)
            // 0.40 = Hat
            let perc_bus = if phase_in_step < 0.22 {
                if is_rock_crash {
                    1.15
                } else if is_rock_tom {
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
            OUTPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i] = if is_kick && phase_in_step < 0.22 {
                1.0
            } else {
                0.0
            };
            OUTPUT_BUF[3 * DEFAULT_BLOCK_SIZE + i] = perc_bus;
        }
    }
}
