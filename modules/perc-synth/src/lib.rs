#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `perc-synth` (ABI v2) : "TOPGUN DRUM" — Kit Combat 80s (Gated Snare, Afterburner Kick, Radar Hats, Toms & Crash)
//! Décodage bus ch0 :
//! - > 1.08 : Crash Cymbal + Kick
//! - > 0.90 : Afterburner Kick
//! - > 0.72 : 80s Gated-Reverb Snare
//! - > 0.58 : Ghost Snare
//! - > 0.46 : Action Tom Fill (pitch descendant)
//! - > 0.30 : Tactical Radar Hi-Hat

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct CombatDrumState {
    sample_rate: f32,
    prev_trig: f32,
    kick_env: f32,
    kick_pitch_env: f32,
    kick_ph: f32,
    snare_env: f32,
    snare_gate_cnt: u32,
    snare_vel: f32,
    snare_ph: f32,
    hat_env: f32,
    hat_vel: f32,
    crash_env: f32,
    tom_env: f32,
    tom_ph: f32,
    tom_pitch: f32,
    hat_hp_prev: f32,
    snare_hp_prev: f32,
    rng: u32,

    kick_lvl: f32,
    snare_lvl: f32,
    hat_lvl: f32,
    punch: f32,
    energy: f32,
    kit: usize,
}

static mut STATE: CombatDrumState = CombatDrumState {
    sample_rate: 48_000.0,
    prev_trig: 0.0,
    kick_env: 0.0,
    kick_pitch_env: 0.0,
    kick_ph: 0.0,
    snare_env: 0.0,
    snare_gate_cnt: 0,
    snare_vel: 1.0,
    snare_ph: 0.0,
    hat_env: 0.0,
    hat_vel: 0.6,
    crash_env: 0.0,
    tom_env: 0.0,
    tom_ph: 0.0,
    tom_pitch: 180.0,
    hat_hp_prev: 0.0,
    snare_hp_prev: 0.0,
    rng: 0x517C_C1B7,
    kick_lvl: 0.90,
    snare_lvl: 0.88,
    hat_lvl: 0.58,
    punch: 0.78,
    energy: 0.85,
    kit: 0,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

#[inline(always)]
fn next_noise(st: &mut CombatDrumState) -> f32 {
    let mut x = st.rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    st.rng = x;
    ((x >> 9) as f32 / 8_388_608.0) - 1.0
}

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
fn soft_clip(x: f32) -> f32 {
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
            0 => st.kick_lvl = v,
            1 => st.snare_lvl = v,
            2 => st.hat_lvl = v,
            3 => st.punch = v,
            4 => st.energy = v,
            8 => st.kit = ((v * 3.0 + 0.5) as usize).min(3),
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
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let gate_samples = (sr * (0.11 + st.punch * 0.08)) as u32;

        for i in 0..n {
            let trig = INPUT_BUF[i];
            let rising = trig > 0.25 && st.prev_trig <= 0.25;
            st.prev_trig = trig;

            if rising {
                if trig > 1.08 {
                    // Crash + Kick
                    st.crash_env = 1.0;
                    st.kick_env = 1.0;
                    st.kick_pitch_env = 1.0;
                    st.kick_ph = 0.0;
                } else if trig > 0.90 {
                    st.kick_env = 1.0;
                    st.kick_pitch_env = 1.0;
                    st.kick_ph = 0.0;
                } else if trig > 0.72 {
                    // Big 80s Gated Snare
                    st.snare_env = 1.0;
                    st.snare_vel = 1.0;
                    st.snare_gate_cnt = gate_samples;
                    st.snare_ph = 0.0;
                } else if trig > 0.58 {
                    // Ghost Snare
                    st.snare_env = 0.45;
                    st.snare_vel = 0.45;
                    st.snare_gate_cnt = gate_samples / 3;
                } else if trig > 0.46 {
                    // Descending Action Tom
                    st.tom_env = 1.0;
                    st.tom_ph = 0.0;
                    st.tom_pitch = if st.tom_pitch < 95.0 {
                        205.0
                    } else {
                        st.tom_pitch * 0.80
                    };
                } else {
                    // Tactical 16th Hi-Hat
                    st.hat_env = 1.0;
                    st.hat_vel = if (st.rng & 1) == 0 { 0.85 } else { 0.48 };
                }
            }

            // 1. Club / 808 / 909 Kick à double enveloppe (pitch punch rapide + vrai corps sub 42-52 Hz)
            let base_sub_hz = match st.kit {
                0 => 45.0, // 909 Techno : sub profond 45 Hz
                1 => 52.0, // DnB Break : punch serré 52 Hz
                2 => 54.0, // Rock Kit : grosse caisse tendue
                _ => 42.0, // Dub Perc : sub abyssal 42 Hz
            };
            let kick_hz =
                base_sub_hz + st.kick_pitch_env * st.kick_pitch_env * (165.0 + st.punch * 65.0);
            st.kick_ph += kick_hz / sr;
            if st.kick_ph >= 1.0 {
                st.kick_ph -= 1.0;
            }
            let kick_click = if st.kick_pitch_env > 0.82 {
                (st.kick_pitch_env - 0.82) * 3.8 * next_noise(st)
            } else {
                0.0
            };
            let kick_raw = (fast_sin(st.kick_ph * TAU) * st.kick_env * 1.28
                + fast_sin(st.kick_ph * TAU * 2.0) * st.kick_pitch_env * 0.24
                + kick_click * 0.30)
                * st.kick_lvl;
            let kick_s = soft_clip(kick_raw * 1.38);
            st.kick_pitch_env *= 0.9968;
            let kick_decay = match st.kit {
                1 | 2 => 0.99918, // DnB / Rock : tendu et percutant
                _ => 0.99945,     // Techno / Dub / House : vrai poids sub 808/909 (~240 ms)
            };
            st.kick_env *= kick_decay;

            // 2. 80s Gated-Reverb Snare (corps 195 Hz + burst bruit saturé coupé net par gate !)
            let n1 = next_noise(st);
            let hp_sn = n1 - st.snare_hp_prev * 0.78;
            st.snare_hp_prev = n1;
            st.snare_ph += (185.0 + st.snare_env * 55.0) / sr;
            if st.snare_ph >= 1.0 {
                st.snare_ph -= 1.0;
            }
            let sn_body = fast_sin(st.snare_ph * TAU) * st.snare_env * st.snare_env;
            let sn_gate = if st.snare_gate_cnt > 0 {
                st.snare_gate_cnt -= 1;
                1.0
            } else {
                0.0
            };
            let sn_noise =
                soft_clip(hp_sn * 1.9) * (st.snare_env * 0.65 + sn_gate * 0.42 * st.snare_vel);
            let snare_l = (sn_body * 0.55 + sn_noise * 0.78) * st.snare_lvl;
            let snare_r =
                (sn_body * 0.55 + (sn_noise * 0.72 - hp_sn * 0.14 * sn_gate)) * st.snare_lvl;
            st.snare_env *= if st.snare_gate_cnt > 0 {
                0.99935
            } else {
                0.9925
            };

            // 3. Tactical Radar Hi-Hats (stéréo métallique)
            let n2 = next_noise(st);
            let hp_hat = n2 - st.hat_hp_prev * 0.92;
            st.hat_hp_prev = n2;
            let hat_s = hp_hat * st.hat_env * st.hat_vel * st.hat_lvl * 0.52;
            st.hat_env *= 0.9945;

            // 4. Action Toms + Crash
            let tom_hz = st.tom_pitch * (0.65 + st.tom_env * 0.65);
            st.tom_ph += tom_hz / sr;
            if st.tom_ph >= 1.0 {
                st.tom_ph -= 1.0;
            }
            let tom_s = fast_sin(st.tom_ph * TAU) * st.tom_env * 0.65 * st.snare_lvl;
            st.tom_env *= 0.9988;

            let crash_s = hp_hat * st.crash_env * 0.42 * st.hat_lvl;
            st.crash_env *= 0.99972;

            let drive = 1.15 + st.punch * 0.55 + st.energy * 0.20;
            let out_l = soft_clip(
                (kick_s + snare_l + hat_s * 1.10 + tom_s * 1.15 + crash_s) * drive * 0.72,
            );
            let out_r = soft_clip(
                (kick_s + snare_r + hat_s * 0.85 + tom_s * 0.80 - crash_s * 0.95) * drive * 0.72,
            );

            OUTPUT_BUF[i] = out_l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out_r;
        }
    }
}
