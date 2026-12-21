#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `chord-pad` (ABI v2) : Moteur d'accords multi-styles + transposition 12 demi-tons.
//! - Param 8 : `HARMONY_MODE` (0=DnB Cm9, 1=Techno Phrygian, 2=Rock Power Chords, 3=Dub, 4=Dystopic Lydian, 5=House Dm9, 6=Metal Drop-C, 7=Medieval D Dorian)
//! - Param 9 : `TRANSPOSE` (0..11 demi-tons, synchronisé avec le générateur de tonalité !)
//! - Param 10 : `METER_7_8` (>=0.5 => 3.5 temps / mesure)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

const SEMI_MUL: [f32; 12] = [
    1.0,
    1.059_463_1,
    1.122_462,
    1.189_207_1,
    1.259_921,
    1.334_839_8,
    1.414_213_5,
    1.498_307_1,
    1.587_401,
    1.681_792_8,
    1.781_797_4,
    1.887_748_6,
];

const HARMONIES: [[[f32; 4]; 4]; 8] = [
    // 0: Liquid DnB (Cm9 -> Fm9 -> Abmaj7 -> Gm7)
    [
        [130.81, 155.56, 196.00, 293.66],
        [174.61, 207.65, 261.63, 392.00],
        [207.65, 261.63, 311.13, 392.00],
        [196.00, 233.08, 293.66, 349.23],
    ],
    // 1: Dark Techno (C Phrygian : Cm -> Cm7 -> Dbmaj7 -> Cm7/sus, zero raw tritone clash)
    [
        [130.81, 196.00, 261.63, 311.13],
        [130.81, 155.56, 196.00, 233.08],
        [138.59, 174.61, 207.65, 261.63],
        [130.81, 196.00, 233.08, 311.13],
    ],
    // 2: Rock Power Chords (E5 -> C5 -> G5 -> D5)
    [
        [164.81, 246.94, 329.63, 493.88],
        [130.81, 196.00, 261.63, 392.00],
        [196.00, 293.66, 392.00, 246.94],
        [146.83, 220.00, 293.66, 440.00],
    ],
    // 3: Dub (Cm -> Bb -> Ab -> G)
    [
        [130.81, 155.56, 196.00, 233.08],
        [116.54, 146.83, 174.61, 233.08],
        [103.83, 130.81, 155.56, 207.65],
        [98.00, 116.54, 146.83, 196.00],
    ],
    // 4: Dystopic Sci-Fi (F Lydian cinématique : Fmaj7 -> G -> Am7 -> Fadd9)
    [
        [174.61, 220.00, 261.63, 329.63],
        [196.00, 246.94, 293.66, 392.00],
        [220.00, 261.63, 329.63, 392.00],
        [174.61, 220.00, 261.63, 392.00],
    ],
    // 5: House / Melodic / Funk / Lo-Fi (D Natural Minor : Dm9 -> Gm7 -> Bbmaj7 -> Am7)
    [
        [146.83, 174.61, 220.00, 329.63],
        [196.00, 233.08, 293.66, 349.23],
        [233.08, 293.66, 349.23, 440.00],
        [220.00, 261.63, 329.63, 392.00],
    ],
    // 6: Metal Drop-C Power Chords (C5 -> Db5 -> Bb5 -> Ab5)
    [
        [130.81, 196.00, 261.63, 392.00],
        [138.59, 207.65, 277.18, 415.30],
        [116.54, 174.61, 233.08, 349.23],
        [103.83, 155.56, 207.65, 311.13],
    ],
    // 7: Medieval D Dorian Open Fifths & Modal Triads (Dm5 -> C5 -> G -> Dm5)
    [
        [146.83, 220.00, 293.66, 349.23],
        [130.81, 196.00, 261.63, 329.63],
        [196.00, 246.94, 293.66, 392.00],
        [146.83, 220.00, 293.66, 440.00],
    ],
];

struct PadState {
    sample_rate: f32,
    phases: [f32; 4],
    phases_b: [f32; 4],
    cur_hz: [f32; 4],
    lfo_phase: f32,
    lp_l: f32,
    lp_l2: f32,
    lp_r: f32,
    lp_r2: f32,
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
    transpose_mul: f32,
    meter_7_8: bool,
}

static mut STATE: PadState = PadState {
    sample_rate: 48_000.0,
    phases: [0.0, 0.25, 0.5, 0.75],
    phases_b: [0.13, 0.37, 0.61, 0.89],
    cur_hz: [130.81, 155.56, 196.00, 293.66],
    lfo_phase: 0.0,
    lp_l: 0.0,
    lp_l2: 0.0,
    lp_r: 0.0,
    lp_r2: 0.0,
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
    transpose_mul: 1.0,
    meter_7_8: false,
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
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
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
            8 => st.harmony_mode = ((v * 7.0 + 0.5) as usize).min(7),
            9 => {
                let semi = ((v * 11.0 + 0.5) as usize).min(11);
                let m = SEMI_MUL[semi];
                st.transpose_mul = if semi >= 7 { m * 0.5 } else { m };
            }
            10 => st.meter_7_8 = v >= 0.5,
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
        let beats_per_bar = if st.meter_7_8 { 3.5 } else { 4.0 };
        let samples_per_bar = (sr as f64 * 60.0 / safe_bpm as f64) * beats_per_bar;
        let samples_per_8th = (sr as f64 * 60.0 / safe_bpm as f64) * 0.5;
        let mode = st.harmony_mode;
        let is_rock = mode == 2 || mode == 6;

        for i in 0..n {
            st.s_level += (st.level - st.s_level) * 0.0008;
            st.s_filter += (st.filter - st.s_filter) * 0.0008;

            let pos = (sample_pos + i as u64) as f64;
            let bar = ((pos / samples_per_bar) as usize) & 3;
            let chord = HARMONIES[mode][bar];

            let kick = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            if kick > 0.5 && st.prev_kick <= 0.5 {
                st.sc_env = 1.0;
            }
            st.prev_kick = kick;
            st.sc_env *= 0.9992;

            st.lfo_phase += 0.22 / sr;
            if st.lfo_phase >= 1.0 {
                st.lfo_phase -= 1.0;
            }
            let lfo_l = 0.5 + 0.5 * fast_sin(st.lfo_phase * TAU);
            let lfo_r = 0.5 + 0.5 * fast_sin((st.lfo_phase + 0.25) * TAU);

            let rock_env = if is_rock {
                let eighth_phase = ((pos / samples_per_8th) % 1.0) as f32;
                (1.0 - eighth_phase * 0.72).clamp(0.25, 1.0)
            } else {
                1.0
            };

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let is_medieval = mode == 7;

            for v in 0..4 {
                let target_f = chord[v] * st.transpose_mul;
                st.cur_hz[v] += (target_f - st.cur_hz[v]) * 0.003;
                let vf = v as f32 - 1.5;
                let det_a = 1.0 + vf * (0.0018 + st.spread * 0.0045);
                let det_b = 1.0 - vf * (0.0022 + st.spread * 0.0052) + 0.0028;
                let dt_a = ((st.cur_hz[v] * det_a) / sr).clamp(0.0001, 0.45);
                let dt_b = ((st.cur_hz[v] * det_b) / sr).clamp(0.0001, 0.45);
                st.phases[v] += dt_a;
                if st.phases[v] >= 1.0 {
                    st.phases[v] -= 1.0;
                }
                st.phases_b[v] += dt_b;
                if st.phases_b[v] >= 1.0 {
                    st.phases_b[v] -= 1.0;
                }
                let pa = st.phases[v];
                let pb = st.phases_b[v];

                let (osc_a, osc_b) = if is_rock {
                    let sa = (pa * 2.0 - 1.0) - poly_blep(pa, dt_a);
                    let sb = (pb * 2.0 - 1.0) - poly_blep(pb, dt_b);
                    (soft_sat(sa * 2.0), soft_sat(sb * 2.0))
                } else if is_medieval {
                    let sin_a = fast_sin(pa * TAU);
                    let tri_a = if pa < 0.5 {
                        pa * 4.0 - 1.0
                    } else {
                        3.0 - pa * 4.0
                    };
                    let sin_b = fast_sin(pb * TAU);
                    let tri_b = if pb < 0.5 {
                        pb * 4.0 - 1.0
                    } else {
                        3.0 - pb * 4.0
                    };
                    (sin_a * 0.62 + tri_a * 0.38, sin_b * 0.62 + tri_b * 0.38)
                } else {
                    // Lush 8-osc Juno-106 / Prophet-6 blend (zero aliasing)
                    let saw_w = 0.16 + st.morph * 0.24;
                    let sin_a = fast_sin(pa * TAU);
                    let tri_a = if pa < 0.5 {
                        pa * 4.0 - 1.0
                    } else {
                        3.0 - pa * 4.0
                    };
                    let saw_a = (pa * 2.0 - 1.0) - poly_blep(pa, dt_a);
                    let sin_b = fast_sin(pb * TAU);
                    let tri_b = if pb < 0.5 {
                        pb * 4.0 - 1.0
                    } else {
                        3.0 - pb * 4.0
                    };
                    let saw_b = (pb * 2.0 - 1.0) - poly_blep(pb, dt_b);
                    (
                        sin_a * 0.38 + tri_a * 0.30 + saw_a * saw_w,
                        sin_b * 0.38 + tri_b * 0.30 + saw_b * saw_w,
                    )
                };

                let pan = 0.2 + (v as f32) * 0.2;
                sum_l += osc_a * (1.0 - pan) + osc_b * 0.35;
                sum_r += osc_b * pan + osc_a * 0.35;
            }

            let (cut_l, cut_r) = if is_rock {
                let c = 450.0 + st.s_filter * 2400.0;
                (c, c)
            } else {
                (
                    240.0
                        + (st.s_filter * 0.68 + lfo_l * 0.22 + st.energy * 0.18).clamp(0.0, 1.0)
                            * 2100.0,
                    240.0
                        + (st.s_filter * 0.68 + lfo_r * 0.22 + st.energy * 0.18).clamp(0.0, 1.0)
                            * 2100.0,
                )
            };
            let fc_l = (TAU * cut_l / sr).clamp(0.01, 0.55);
            let fc_r = (TAU * cut_r / sr).clamp(0.01, 0.55);
            st.lp_l += fc_l * (sum_l * 0.34 - st.lp_l);
            st.lp_l2 += fc_l * (st.lp_l - st.lp_l2);
            st.lp_r += fc_r * (sum_r * 0.34 - st.lp_r);
            st.lp_r2 += fc_r * (st.lp_r - st.lp_r2);

            let duck = 1.0 - st.sc_env * st.sidechain * 0.72;
            let gain = st.s_level * duck * rock_env * (0.6 + st.energy * 0.45);
            OUTPUT_BUF[i] = soft_sat(st.lp_l2 * gain);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_sat(st.lp_r2 * gain);
        }
    }
}
