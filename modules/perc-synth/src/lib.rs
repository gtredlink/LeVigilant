#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `perc-synth` (ABI v2) : Boîte à rythmes 4 Kits distincts (param 8 = KIT_MODE).
//! - 0 : 909 TECHNO (Kick rond 50 Hz, Clap/Snare 909, Hats métalliques)
//! - 1 : DNB BREAK (Kick sec 56 Hz, Snare claquante 205 Hz + ghost snares, shuffle hats)
//! - 2 : ROCK / POST-PUNK KIT (Kick acoustique boisé, Caisse claire timbre, Crash cymbale & Toms !)
//! - 3 : DUB PERCUSSION (Kick profond roots, Rimshot sec boisé, Shaker dub)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct DrumState {
    sample_rate: f32,
    prev_trig: f32,
    kick_env: f32,
    kick_ph: f32,
    snare_env: f32,
    snare_vel: f32,
    snare_ph: f32,
    hat_env: f32,
    hat_vel: f32,
    crash_env: f32,
    tom_env: f32,
    tom_ph: f32,
    hat_hp_prev: f32,
    snare_hp_prev: f32,
    rng: u32,

    kick_lvl: f32,
    snare_lvl: f32,
    hat_lvl: f32,
    punch: f32,
    energy: f32,
    density: f32,
    kit_mode: usize,
}

static mut STATE: DrumState = DrumState {
    sample_rate: 48_000.0,
    prev_trig: 0.0,
    kick_env: 0.0,
    kick_ph: 0.0,
    snare_env: 0.0,
    snare_vel: 1.0,
    snare_ph: 0.0,
    hat_env: 0.0,
    hat_vel: 0.5,
    crash_env: 0.0,
    tom_env: 0.0,
    tom_ph: 0.0,
    hat_hp_prev: 0.0,
    snare_hp_prev: 0.0,
    rng: 0x517C_C1B7,
    kick_lvl: 0.90,
    snare_lvl: 0.90,
    hat_lvl: 0.65,
    punch: 0.75,
    energy: 0.75,
    density: 0.70,
    kit_mode: 1,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

#[inline(always)]
fn next_noise(st: &mut DrumState) -> f32 {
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
            5 => st.density = v,
            8 => st.kit_mode = ((v * 3.0 + 0.5) as usize).min(3),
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
        let kit = st.kit_mode;

        // Caractéristiques acoustiques propres à chaque kit
        let (kick_base, kick_sweep, kick_dec) = match kit {
            0 => (48.0, 145.0, 0.99942), // 909 Techno : gros kick profond
            1 => (56.0, 125.0, 0.99908), // DnB Break : court & percutant
            2 => (62.0, 95.0, 0.99918),  // Rock : boisé & punchy
            _ => (44.0, 110.0, 0.99952), // Dub : subby roots
        };
        let (snare_base, snare_dec) = match kit {
            0 => (175.0, 0.99930), // 909
            1 => (210.0, 0.99918), // DnB crack
            2 => (165.0, 0.99945), // Rock snare organique
            _ => (340.0, 0.99820), // Dub rimshot sec
        };
        let hat_dec = match kit {
            2 => 0.9984, // Rock open/semi-open hat
            3 => 0.9978, // Dub shaker
            _ => 0.9968 + st.density * 0.0010,
        };

        for i in 0..n {
            let trig = INPUT_BUF[i];
            if trig > 0.25 && st.prev_trig <= 0.25 {
                if trig > 1.08 {
                    // Kick + Crash (Rock bar 0 beat 1)
                    st.kick_env = 1.0;
                    st.kick_ph = 0.0;
                    st.crash_env = 1.0;
                } else if trig > 0.90 {
                    // Kick
                    st.kick_env = 1.0;
                    st.kick_ph = 0.0;
                } else if trig > 0.72 {
                    // Main Snare
                    st.snare_env = 1.0;
                    st.snare_vel = 1.0;
                    st.snare_ph = 0.0;
                    st.hat_env = 0.55;
                    st.hat_vel = 0.55;
                } else if trig > 0.58 {
                    // Ghost Snare
                    st.snare_env = 0.75;
                    st.snare_vel = 0.36;
                    st.snare_ph = 0.0;
                    st.hat_env = 0.85;
                    st.hat_vel = 0.70;
                } else if trig > 0.46 {
                    // Rock Tom Fill
                    st.tom_env = 1.0;
                    st.tom_ph = 0.0;
                } else {
                    // Hat / Shaker
                    st.hat_env = 1.0;
                    st.hat_vel = 0.55 + st.energy * 0.35;
                }
            }
            st.prev_trig = trig;

            // --- KICK ---
            let k_hz = kick_base + kick_sweep * (st.kick_env * st.kick_env * st.kick_env);
            st.kick_ph += k_hz / sr;
            if st.kick_ph >= 1.0 {
                st.kick_ph -= 1.0;
            }
            let beater = if st.kick_env > 0.90 {
                next_noise(st) * if kit == 2 { 0.55 } else { 0.32 }
            } else {
                0.0
            };
            let kick = (fast_sin(st.kick_ph * TAU) * st.kick_env + beater)
                * st.kick_lvl
                * (1.05 + st.punch * 0.5);
            st.kick_env *= kick_dec;

            // --- SNARE / RIMSHOT ---
            let s_hz = snare_base + 55.0 * (st.snare_env * st.snare_env);
            st.snare_ph += s_hz / sr;
            if st.snare_ph >= 1.0 {
                st.snare_ph -= 1.0;
            }
            let raw_n = next_noise(st);
            let s_hp = raw_n - st.snare_hp_prev * 0.72;
            st.snare_hp_prev = raw_n;
            let body_w = if kit == 3 { 0.85 } else { 0.60 };
            let noise_w = if kit == 3 { 0.25 } else { 0.88 };
            let snare = (fast_sin(st.snare_ph * TAU) * st.snare_env * st.snare_env * body_w
                + s_hp * st.snare_env * noise_w)
                * st.snare_vel
                * st.snare_lvl;
            st.snare_env *= snare_dec;

            // --- TOM FILL (Rock) ---
            let t_hz = 95.0 + 75.0 * (st.tom_env * st.tom_env);
            st.tom_ph += t_hz / sr;
            if st.tom_ph >= 1.0 {
                st.tom_ph -= 1.0;
            }
            let tom = fast_sin(st.tom_ph * TAU) * st.tom_env * st.snare_lvl * 0.85;
            st.tom_env *= 0.99935;

            // --- HATS & CRASH CYMBAL ---
            let n2 = next_noise(st);
            let h_hp = n2 - st.hat_hp_prev * 0.86;
            st.hat_hp_prev = n2;
            let hat = h_hp * st.hat_env * st.hat_env * st.hat_vel * st.hat_lvl * 0.44;
            st.hat_env *= hat_dec;

            let crash = h_hp * st.crash_env * st.crash_env * st.hat_lvl * 0.55;
            st.crash_env *= 0.99982; // Longue queue de cymbale crash

            let l = soft_clip((kick + snare * 1.04 + tom * 1.15 + hat * 0.85 + crash * 0.9) * 0.78);
            let r = soft_clip((kick + snare * 0.96 + tom * 0.85 + hat * 1.15 + crash * 1.1) * 0.78);

            OUTPUT_BUF[i] = l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = r;
        }
    }
}
