#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `chord-pad` (ABI v2) : Moteur d'accords multi-styles (param 8 = HARMONY_MODE).
//! - 0 : Liquid DnB / Dub (Cm9 -> Fm9 -> Abmaj7 -> Gm7, velouté)
//! - 1 : Dark Techno (C Phrygien sombre)
//! - 2 : Rock Power Chords (Em5 -> C5 -> G5 -> D5, rythmique saturée style ampli rock !)
//! - 3 : Dub Chords (Cm -> Bb -> Ab -> G)
//! - 4 : Dystopic Sci-Fi (F Lydien cinématique large)
//! - 5 : House / Melodic (Dm9 -> Gm7 -> Bbmaj7 -> A7)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

// 7 styles x 4 mesures x 4 voix (Hz)
const HARMONIES: [[[f32; 4]; 4]; 7] = [
    // 0: Liquid DnB (Cm9 -> Fm9 -> Abmaj7 -> Gm7)
    [
        [130.81, 155.56, 196.00, 293.66],
        [174.61, 207.65, 261.63, 392.00],
        [207.65, 261.63, 311.13, 392.00],
        [196.00, 233.08, 293.66, 349.23],
    ],
    // 1: Dark Techno (C Phrygian)
    [
        [130.81, 138.59, 196.00, 261.63],
        [130.81, 155.56, 196.00, 277.18],
        [138.59, 196.00, 207.65, 261.63],
        [130.81, 155.56, 196.00, 233.08],
    ],
    // 2: Rock Power Chords (E5 -> C5 -> G5 -> D5)
    [
        [164.81, 246.94, 329.63, 493.88], // E3, B3, E4, B4
        [130.81, 196.00, 261.63, 392.00], // C3, G3, C4, G4
        [196.00, 293.66, 392.00, 246.94], // G3, D4, G4, B3
        [146.83, 220.00, 293.66, 440.00], // D3, A3, D4, A4
    ],
    // 3: Dub (Cm -> Bb -> Ab -> G)
    [
        [130.81, 155.56, 196.00, 233.08],
        [116.54, 146.83, 174.61, 233.08],
        [103.83, 130.81, 155.56, 207.65],
        [98.00, 116.54, 146.83, 196.00],
    ],
    // 4: Dystopic Sci-Fi (F Lydian cinématique)
    [
        [174.61, 220.00, 246.94, 329.63], // Fmaj7#11
        [196.00, 246.94, 293.66, 392.00], // G
        [220.00, 261.63, 329.63, 392.00], // Am7
        [174.61, 220.00, 261.63, 329.63], // Fmaj7
    ],
    // 5: House / Melodic (Dm9 -> Gm7 -> Bbmaj7 -> A7)
    [
        [146.83, 174.61, 220.00, 329.63],
        [196.00, 233.08, 293.66, 349.23],
        [233.08, 293.66, 349.23, 440.00],
        [220.00, 277.18, 329.63, 392.00],
    ],
    // 6: Metalcore Drop-C Power Chords (C5 -> Db5 -> Bb5 -> Ab5)
    [
        [130.81, 196.00, 261.63, 392.00],
        [138.59, 207.65, 277.18, 415.30],
        [116.54, 174.61, 233.08, 349.23],
        [103.83, 155.56, 207.65, 311.13],
    ],
];

struct PadState {
    sample_rate: f32,
    phases: [f32; 4],
    lfo_phase: f32,
    lp_l: f32,
    lp_r: f32,
    sc_env: f32,
    prev_kick: f32,

    level: f32,
    spread: f32,
    filter: f32,
    sidechain: f32,
    s_level: f32,
    s_filter: f32,
    energy: f32,
    morph: f32,
    harmony_mode: usize,
}

static mut STATE: PadState = PadState {
    sample_rate: 48_000.0,
    phases: [0.0, 0.25, 0.5, 0.75],
    lfo_phase: 0.0,
    lp_l: 0.0,
    lp_r: 0.0,
    sc_env: 0.0,
    prev_kick: 0.0,
    level: 0.52,
    spread: 0.55,
    filter: 0.55,
    sidechain: 0.55,
    s_level: 0.52,
    s_filter: 0.55,
    energy: 0.70,
    morph: 0.35,
    harmony_mode: 0,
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
            0 => st.level = v,
            1 => st.spread = v,
            2 => st.filter = v,
            3 => st.sidechain = v,
            4 => st.energy = v,
            7 => st.morph = v,
            8 => st.harmony_mode = ((v * 6.0 + 0.5) as usize).min(6),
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
        let safe_bpm = bpm.clamp(40.0, 240.0);
        let samples_per_bar = (sr as f64 * 60.0 / safe_bpm as f64) * 4.0;
        let samples_per_8th = (sr as f64 * 60.0 / safe_bpm as f64) * 0.5;
        let mode = st.harmony_mode;
        let is_rock = mode == 2 || mode == 6;

        for i in 0..n {
            st.s_level += (st.level - st.s_level) * 0.0008;
            st.s_filter += (st.filter - st.s_filter) * 0.0008;

            let pos = (sample_pos + i as u64) as f64;
            let bar = ((pos / samples_per_bar) as usize) & 3;
            let chord = HARMONIES[mode][bar];

            // Sidechain sur le kick (ch1)
            let kick = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            if kick > 0.5 && st.prev_kick <= 0.5 {
                st.sc_env = 1.0;
            }
            st.prev_kick = kick;
            st.sc_env *= 0.9992;

            // LFO lent
            st.lfo_phase += 0.22 / sr;
            if st.lfo_phase >= 1.0 {
                st.lfo_phase -= 1.0;
            }
            let lfo = 0.5 + 0.5 * fast_sin(st.lfo_phase * TAU);

            // Pulse rythmique 8e pour Power Chords Rock
            let rock_env = if is_rock {
                let eighth_phase = ((pos / samples_per_8th) % 1.0) as f32;
                (1.0 - eighth_phase * 0.72).clamp(0.25, 1.0)
            } else {
                1.0
            };

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in 0..4 {
                let det = 1.0 + (v as f32 - 1.5) * (0.002 + st.spread * 0.005);
                st.phases[v] += (chord[v] * det) / sr;
                if st.phases[v] >= 1.0 {
                    st.phases[v] -= 1.0;
                }
                let p = st.phases[v];

                let sig = if is_rock {
                    // Power chord crunch : saw saturée façon guitare rythmique
                    soft_sat((p * 2.0 - 1.0) * 2.4)
                } else {
                    // Nappe veloutée sinus + triangle doux
                    let sin_v = fast_sin(p * TAU);
                    let tri_v = if p < 0.5 {
                        p * 4.0 - 1.0
                    } else {
                        3.0 - p * 4.0
                    };
                    sin_v * (0.65 - st.morph * 0.3) + tri_v * (0.35 + st.morph * 0.3)
                };

                let pan = 0.2 + (v as f32) * 0.2;
                sum_l += sig * (1.0 - pan);
                sum_r += sig * pan;
            }

            let cut_hz = if is_rock {
                450.0 + st.s_filter * 2400.0
            } else {
                240.0 + (st.s_filter * 0.7 + lfo * 0.25 + st.energy * 0.2).clamp(0.0, 1.0) * 2200.0
            };
            let fc = (TAU * cut_hz / sr).clamp(0.01, 0.65);
            st.lp_l += fc * (sum_l * 0.38 - st.lp_l);
            st.lp_r += fc * (sum_r * 0.38 - st.lp_r);

            let duck = 1.0 - st.sc_env * st.sidechain * 0.72;
            let gain = st.s_level * duck * rock_env * (0.6 + st.energy * 0.45);
            OUTPUT_BUF[i] = soft_sat(st.lp_l * gain);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_sat(st.lp_r * gain);
        }
    }
}
