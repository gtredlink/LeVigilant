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
    snare_lp: f32,
    hat_lp: f32,
    hat_ph: [f32; 3],
    sub_rumble_lp: f32,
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
    snare_lp: 0.0,
    hat_lp: 0.0,
    hat_ph: [0.0; 3],
    sub_rumble_lp: 0.0,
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
            8 => st.kit = ((v * 7.0 + 0.5) as usize).min(7),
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

            // 1. Kick multi-kits (8 kits distincts : vraie assise basse 50-58 Hz + 2e harmonique psychoacoustique 100-115 Hz !)
            let (base_sub_hz, pitch_span, kick_decay, kick_drive) = match st.kit {
                0 => (52.0, 175.0, 0.99956, 1.55), // 0: 909 TECHNO : gros corps 52 Hz + punch
                1 => (64.0, 185.0, 0.99905, 1.50), // 1: DNB BREAK : punch serré 64 Hz (laisse respirer le sub Reese)
                2 => (54.0, 235.0, 0.99888, 2.35), // 2: METAL / ROCK KIT : trigger-kick claque + double-pédale chirurgicale
                3 => (48.0, 135.0, 0.99962, 1.45), // 3: DUB / TRIBAL : sub lourd 48 Hz
                4 => (46.0, 115.0, 0.99976, 1.35), // 4: 808 SUB : longue traîne 46 Hz
                5 => (52.0, 245.0, 0.99960, 3.80), // 5: HARDTEK / GABBER : kick tribe massif
                6 => (54.0, 145.0, 0.99940, 1.60), // 6: LO-FI 12-BIT : chaud & rond
                _ => (62.0, 260.0, 0.99930, 1.65), // 7: IDM GLITCH
            };
            let kick_hz = base_sub_hz
                + st.kick_pitch_env * st.kick_pitch_env * (pitch_span + st.punch * 65.0);
            st.kick_ph += kick_hz / sr;
            if st.kick_ph >= 1.0 {
                st.kick_ph -= 1.0;
            }
            let kick_click = if st.kick_pitch_env > 0.78 {
                let click_mul = if st.kit == 2 { 6.2 } else { 3.8 };
                (st.kick_pitch_env - 0.78) * click_mul * next_noise(st)
            } else {
                0.0
            };
            let kick_osc = if st.kit == 7 {
                fast_sin(
                    st.kick_ph * TAU + fast_sin(st.kick_ph * TAU * 3.17) * st.kick_pitch_env * 2.4,
                )
            } else {
                fast_sin(st.kick_ph * TAU)
            };
            // Enveloppe « sustainée » de corps Kick (reste pleine sur les 1res 80 ms comme un kick compressé club !)
            let body_env = (st.kick_env * 1.45).min(1.0);
            let punch_raw = (kick_osc * st.kick_pitch_env * 0.95
                + fast_sin(st.kick_ph * TAU * 2.0) * st.kick_pitch_env * 0.34
                + kick_click * 0.30)
                * st.kick_lvl;
            let kick_attack = soft_clip(punch_raw * kick_drive);
            let sub_gain = match st.kit {
                0 => 1.18, // 909 TECHNO
                3 => 1.24, // DUB / TRIBAL
                4 => 1.28, // 808 SUB
                5 => 1.22, // HARDTEK / GABBER
                1 => 1.04, // DNB BREAK
                7 => 1.12, // IDM GLITCH
                _ => 1.00,
            };
            // Fondamentale 48-56 Hz + 2e harmonique chaude (96-112 Hz, effet MaxxBass) pour sentir la basse sur TOUTE écoute !
            let pure_sub = (fast_sin(st.kick_ph * TAU) * 0.82
                + fast_sin(st.kick_ph * TAU * 2.0) * 0.28)
                * body_env
                * st.kick_lvl
                * sub_gain;
            // Techno Sub-Rumble (~65 Hz) sur les kits électroniques/sub
            let rumble_amt = match st.kit {
                0 | 3 | 4 | 5 => 0.34,
                _ => 0.14,
            };
            st.sub_rumble_lp += (pure_sub - st.sub_rumble_lp) * 0.0095;
            let mut kick_s = kick_attack * 0.65 + pure_sub * 0.96 + st.sub_rumble_lp * rumble_amt;
            if st.kit == 6 {
                // Quantification 12-bit Lo-Fi
                kick_s = ((kick_s * 18.0) as i32 as f32) / 18.0;
            }
            st.kick_pitch_env *= if st.kit == 5 { 0.9974 } else { 0.9968 };
            st.kick_env *= kick_decay;

            // 2. Snare adaptée au kit (80s Gated, Amen DnB, Woody Rim Dub, 808 Snap, Hardtek, Lo-Fi, IDM FM)
            let n1 = next_noise(st);
            let sn_hp_coef = match st.kit {
                6 => 0.42, // Lo-Fi : snare plus mate/chaude
                3 => 0.65, // Dub : rimshot boisé
                _ => 0.78,
            };
            let hp_sn = n1 - st.snare_hp_prev * sn_hp_coef;
            st.snare_hp_prev = n1;
            let sn_pitch = match st.kit {
                1 => 208.0, // DnB Amen / 2-step boisé et percutant
                2 => 228.0, // Metal Piccolo / Brass Crack (Joey Jordison / Metalcore!)
                3 => 360.0, // Dub Rimshot
                4 => 175.0, // 808 Snare
                5 => 210.0, // Hardtek
                6 => 165.0, // Lo-Fi dusty
                7 => 420.0, // IDM digital
                _ => 185.0, // 909
            };
            st.snare_ph += (sn_pitch + st.snare_env * 65.0) / sr;
            if st.snare_ph >= 1.0 {
                st.snare_ph -= 1.0;
            }
            let sn_body = if st.kit == 7 {
                fast_sin(st.snare_ph * TAU + fast_sin(st.snare_ph * TAU * 2.71) * 3.0)
                    * st.snare_env
            } else if st.kit == 2 {
                // Caisse claire métal : corps 228 Hz + harmonique fût acier 1.68x (crack tranchant!)
                (fast_sin(st.snare_ph * TAU) * 0.75 + fast_sin(st.snare_ph * TAU * 1.68) * 0.42)
                    * st.snare_env
                    * st.snare_env
            } else if st.kit == 1 {
                fast_sin(st.snare_ph * TAU) * st.snare_env * st.snare_env * 1.24
            } else {
                (fast_sin(st.snare_ph * TAU) + fast_sin(st.snare_ph * TAU * 1.52) * 0.20)
                    * st.snare_env
                    * st.snare_env
            };
            let sn_gate = if st.snare_gate_cnt > 0 {
                st.snare_gate_cnt -= 1;
                1.0
            } else {
                0.0
            };
            let sn_noise_gain = match st.kit {
                1 => 0.62, // DnB snare propre et sans sifflement aigu
                2 => 1.24, // Metalcore / Nu-Metal snare wire explosive
                3 => 0.42, // Dub rimshot plus tonal
                5 => 1.05, // Hardtek agressif
                _ => 0.78,
            };
            st.snare_lp += (hp_sn - st.snare_lp) * 0.36;
            let sn_n_src = if st.kit == 1 { st.snare_lp } else { hp_sn };
            let sn_noise =
                soft_clip(sn_n_src * 1.8) * (st.snare_env * 0.65 + sn_gate * 0.38 * st.snare_vel);
            let mut snare_l = (sn_body * 0.58 + sn_noise * sn_noise_gain) * st.snare_lvl;
            let mut snare_r = (sn_body * 0.58
                + (sn_noise * (sn_noise_gain * 0.92) - sn_n_src * 0.14 * sn_gate))
                * st.snare_lvl;
            if st.kit == 6 {
                snare_l = ((snare_l * 16.0) as i32 as f32) / 16.0;
                snare_r = ((snare_r * 16.0) as i32 as f32) / 16.0;
            }
            st.snare_env *= if st.kit == 3 {
                0.9910 // Court et sec (Rim Dub)
            } else if st.kit == 1 {
                0.9912 // DnB crack serré
            } else if st.kit == 7 {
                0.9942 // IDM glitch percussif avec plus de corps
            } else if st.snare_gate_cnt > 0 {
                0.99935
            } else {
                0.9925
            };

            // 3. Hi-Hats adaptés au kit (shimmer métallique 808/909 + bruit filtré)
            let n2 = next_noise(st);
            let hp_hat = n2 - st.hat_hp_prev * if st.kit == 6 { 0.75 } else { 0.92 };
            st.hat_hp_prev = n2;
            st.hat_lp += (hp_hat - st.hat_lp) * 0.42;
            let hat_src = if st.kit == 1 { st.hat_lp } else { hp_hat };
            const HAT_FREQS: [f32; 3] = [3170.0, 4630.0, 6890.0];
            for k in 0..3 {
                st.hat_ph[k] += HAT_FREQS[k] / sr;
                if st.hat_ph[k] >= 1.0 {
                    st.hat_ph[k] -= 1.0;
                }
            }
            let ring_m = (fast_sin(st.hat_ph[0] * TAU) * fast_sin(st.hat_ph[1] * TAU)
                + fast_sin(st.hat_ph[2] * TAU) * 0.6)
                * 0.5;
            let metal_amt = match st.kit {
                0 | 4 => 0.38,         // 909 / 808 true metallic shimmer
                1 | 3 | 5 | 7 => 0.22, // DnB / Dub / Hardtek / IDM
                _ => 0.12,             // Lo-Fi / Rock
            };
            let hat_blend = hat_src * 0.72 + ring_m * metal_amt;
            let hat_scale = match st.kit {
                1 => 0.44, // DnB hats doux et précis (zéro aigu criard à 174 BPM)
                2 => 0.26, // Metal dosé
                _ => 0.78,
            };
            let mut hat_s = hat_blend * st.hat_env * st.hat_vel * st.hat_lvl * hat_scale;
            if st.kit == 6 {
                hat_s = ((hat_s * 14.0) as i32 as f32) / 14.0;
            }
            st.hat_env *= match st.kit {
                7 => 0.9860, // IDM micro-glitch ultra-court
                1 => 0.9915, // DnB shaker/hat serré
                4 => 0.9958, // 808 hat légèrement plus long
                _ => 0.9956,
            };

            // 4. Action Toms + Crash
            let tom_hz = st.tom_pitch * (0.65 + st.tom_env * 0.65);
            st.tom_ph += tom_hz / sr;
            if st.tom_ph >= 1.0 {
                st.tom_ph -= 1.0;
            }
            let tom_s = fast_sin(st.tom_ph * TAU) * st.tom_env * 0.65 * st.snare_lvl;
            st.tom_env *= 0.9988;

            let crash_metal = if st.kit == 2 {
                // Cymbale China / Crash dosée finement (ne couvre jamais guitares ni batterie acoustique)
                let ring =
                    fast_sin(st.snare_ph * TAU * 2.41) * fast_sin(st.snare_ph * TAU * 3.73) * 0.32;
                (hp_hat * 0.85 + ring) * st.crash_env * 0.22 * st.hat_lvl
            } else {
                hp_hat * st.crash_env * 0.42 * st.hat_lvl
            };
            let crash_s = crash_metal;
            st.crash_env *= if st.kit == 2 { 0.99976 } else { 0.99972 };

            // Mix final haute dynamique : laisse passer le 45 Hz sans l'écraser jusqu'à 0.85, puis soft-knee au-delà
            let knee = |x: f32| -> f32 {
                let ax = if x < 0.0 { -x } else { x };
                if ax <= 0.85 {
                    x
                } else {
                    let s = if x < 0.0 { -1.0 } else { 1.0 };
                    let over = ax - 0.85;
                    s * (0.85 + 0.14 * (over / (0.14 + over)))
                }
            };
            let top_drive = 1.0 + st.punch * 0.35 + st.energy * 0.15;
            let top_l = (snare_l + hat_s * 1.05 + tom_s * 1.10 + crash_s) * top_drive * 0.68;
            let top_r = (snare_r + hat_s * 0.85 + tom_s * 0.80 - crash_s * 0.92) * top_drive * 0.68;
            let out_l = knee(kick_s + top_l);
            let out_r = knee(kick_s + top_r);

            OUTPUT_BUF[i] = out_l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out_r;
        }
    }
}
