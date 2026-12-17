#![no_std]

//! Module WASM `perc-synth` (ABI v2) : moteur percussif génératif stéréo (Kick FM + Hats/Glitch).
//!
//! Entrées planaires :
//! - ch0 : Bus logique percussions depuis `clock-logic` ch3 (>0.75 = Kick, 0.3..0.7 = Hat/Glitch)
//! - ch1 : Accent CV depuis `clock-logic` ch2
//!
//! Sorties planaires :
//! - ch0 : Audio Left
//! - ch1 : Audio Right (légère largeur stéréo sur les hats/glitchs)
//!
//! Paramètres :
//! - P0 : KICK LVL
//! - P1 : KICK DECAY
//! - P2 : GLITCH / HAT LVL
//! - P3 : PUNCH / TONE
//! - P4..P7 : Macros Kernel (ENERGY, DENSITY, TENSION, MORPH)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct PercState {
    sample_rate: f32,
    kick_phase: f32,
    kick_env: f32,
    kick_pitch_env: f32,
    hat_env: f32,
    hat_phase: f32,
    prev_trig: f32,
    noise_rng: u32,
    hp_prev: f32,

    kick_lvl: f32,
    kick_decay: f32,
    hat_lvl: f32,
    punch: f32,
    macro_energy: f32,
    macro_tension: f32,
    macro_morph: f32,
}

static mut STATE: PercState = PercState {
    sample_rate: 48_000.0,
    kick_phase: 0.0,
    kick_env: 0.0,
    kick_pitch_env: 0.0,
    hat_env: 0.0,
    hat_phase: 0.0,
    prev_trig: 0.0,
    noise_rng: 0x1337_BEEF,
    hp_prev: 0.0,
    kick_lvl: 0.72,
    kick_decay: 0.45,
    hat_lvl: 0.42,
    punch: 0.55,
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
fn soft_clip(x: f32) -> f32 {
    x / (1.0 + if x < 0.0 { -x } else { x })
}

#[inline(always)]
fn white_noise(rng: &mut u32) -> f32 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    ((x as i32) as f32) * (1.0 / 2_147_483_648.0)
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
        st.kick_env = 0.0;
        st.hat_env = 0.0;
        st.prev_trig = 0.0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.kick_lvl = v,
            1 => st.kick_decay = v,
            2 => st.hat_lvl = v,
            3 => st.punch = v,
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
pub extern "C" fn lv_process(block_size: u32, _sample_pos: u64, _bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let kick_dec = 0.9988 + st.kick_decay * 0.00105;
        let pitch_dec = 0.9935;
        let hat_dec = 0.9945 + st.macro_morph * 0.0042;
        let kick_drive = 1.1 + st.punch * 2.2 + st.macro_energy * 0.8;
        let kick_lvl = st.kick_lvl * (0.65 + 0.35 * st.macro_energy);
        let hat_lvl = st.hat_lvl * (0.55 + 0.45 * st.macro_energy);
        let metal_freq = 3200.0 + st.macro_tension * 4200.0;

        for i in 0..n {
            let trig = INPUT_BUF[i];
            let accent = INPUT_BUF[DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            // Détection de front montant Kick vs Hat/Glitch
            if trig > 0.75 && st.prev_trig <= 0.75 {
                st.kick_env = 1.0;
                st.kick_pitch_env = 1.0;
                st.kick_phase = 0.0;
            } else if trig > 0.30 && trig <= 0.75 && st.prev_trig <= 0.30 {
                st.hat_env = 0.7 + 0.3 * accent;
            }
            st.prev_trig = trig;

            // 1. Kick FM punchy (48 Hz base + sweep pitch 220 Hz)
            let k_freq = 48.0 + st.kick_pitch_env * st.kick_pitch_env * (140.0 + st.punch * 180.0);
            st.kick_phase += TAU * k_freq / sr;
            if st.kick_phase >= TAU {
                st.kick_phase -= TAU;
            }
            let kick_sig = soft_clip(fast_sin(st.kick_phase) * kick_drive) * st.kick_env * kick_lvl;
            st.kick_env *= kick_dec;
            st.kick_pitch_env *= pitch_dec;

            // 2. Hi-Hat / Glitch métallique (bruit filtré passe-haut + FM inharmonique)
            let raw_n = white_noise(&mut st.noise_rng);
            let hp_n = raw_n - st.hp_prev * 0.88;
            st.hp_prev = raw_n;

            st.hat_phase += TAU * metal_freq / sr;
            if st.hat_phase >= TAU {
                st.hat_phase -= TAU;
            }
            let metal = fast_sin(st.hat_phase + hp_n * 3.5);
            let hat_sig = (hp_n * 0.65 + metal * 0.35) * st.hat_env * hat_lvl;
            st.hat_env *= hat_dec;

            // Sortie stéréo : Kick centré, Hat/Glitch légèrement décalé en stéréo
            let out_l = soft_clip(kick_sig + hat_sig * 0.85);
            let out_r = soft_clip(kick_sig - hat_sig * 0.85);

            OUTPUT_BUF[i] = out_l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out_r;
        }
    }
}
