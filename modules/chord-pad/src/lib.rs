#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `chord-pad` (ABI v2) : "007 BRASS" — Cuivres & Cordes Suspense James Bond / Top Gun
//! - Progression chromatique 007 sur 4 mesures :
//!   Bar 0 : Em        (E3, B3, E4, G4)
//!   Bar 1 : Em(maj7)  (E3, B3, D#4, G4) — tension chromatique iconique
//!   Bar 2 : Em7       (E3, B3, D4, G4)  — tension poursuite aérienne
//!   Bar 3 : B7b9/C    (C3, B3, D#4, F#4) — suspense dramatique avant résolution
//! - Stabs de cuivres synchronisés sur les temps forts (pas 0, 6, 12) + nappe cordes large

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

const BOND_CHORDS: [[f32; 4]; 4] = [
    [164.81, 246.94, 329.63, 392.00], // Em       (E3, B3, E4, G4)
    [164.81, 246.94, 311.13, 392.00], // Em(maj7) (E3, B3, D#4, G4)
    [164.81, 246.94, 293.66, 392.00], // Em7      (E3, B3, D4, G4)
    [130.81, 246.94, 311.13, 369.99], // C/B7b9   (C3, B3, D#4, F#4)
];

struct BrassState {
    sample_rate: f32,
    phases_a: [f32; 4],
    phases_b: [f32; 4],
    lfo_phase: f32,
    lp1_l: f32,
    lp2_l: f32,
    lp1_r: f32,
    lp2_r: f32,
    sc_env: f32,
    prev_kick: f32,
    stab_env: f32,
    last_step: u64,

    level: f32,
    brass: f32,
    filter: f32,
    sidechain: f32,
    s_level: f32,
    s_filter: f32,
    energy: f32,
    tension: f32,
    morph: f32,
}

static mut STATE: BrassState = BrassState {
    sample_rate: 48_000.0,
    phases_a: [0.0, 0.25, 0.5, 0.75],
    phases_b: [0.12, 0.37, 0.62, 0.87],
    lfo_phase: 0.0,
    lp1_l: 0.0,
    lp2_l: 0.0,
    lp1_r: 0.0,
    lp2_r: 0.0,
    sc_env: 0.0,
    prev_kick: 0.0,
    stab_env: 0.0,
    last_step: u64::MAX,
    level: 0.62,
    brass: 0.72,
    filter: 0.62,
    sidechain: 0.52,
    s_level: 0.62,
    s_filter: 0.62,
    energy: 0.85,
    tension: 0.65,
    morph: 0.35,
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
            1 => st.brass = v,
            2 => st.filter = v,
            3 => st.sidechain = v,
            4 => st.energy = v,
            6 => st.tension = v,
            7 => st.morph = v,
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
        let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
        let samples_per_step = (sr as f64 * 60.0 / safe_bpm) / 4.0;

        for i in 0..n {
            st.s_level += (st.level - st.s_level) * 0.0008;
            st.s_filter += (st.filter - st.s_filter) * 0.0008;

            let pos = (sample_pos + i as u64) as f64;
            let total_steps = (pos / samples_per_step) as u64;
            let s16 = (total_steps % 16) as usize;
            let bar = ((total_steps / 16) % 4) as usize;

            // Déclenchement des Stabs de Cuivres 007 (temps 1, contretemps 6, accent 12 en mesure 3)
            if total_steps != st.last_step {
                st.last_step = total_steps;
                if s16 == 0 || s16 == 6 || (bar == 3 && (s16 == 8 || s16 == 12)) {
                    st.stab_env = 1.0;
                }
            }
            st.stab_env *= 0.99935;

            // Sidechain sur le kick (ch1)
            let kick = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            if kick > 0.5 && st.prev_kick <= 0.5 {
                st.sc_env = 1.0;
            }
            st.prev_kick = kick;
            st.sc_env *= 0.9991;

            // Vibrato cinématique lent
            st.lfo_phase += 4.6 / sr;
            if st.lfo_phase >= 1.0 {
                st.lfo_phase -= 1.0;
            }
            let vib = 1.0 + fast_sin(st.lfo_phase * TAU) * (0.0018 + st.tension * 0.0022);

            let chord = BOND_CHORDS[bar];
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in 0..4 {
                let f = chord[v] * vib;
                let det = 0.0035 + st.brass * 0.0045;
                st.phases_a[v] += (f * (1.0 + det)) / sr;
                st.phases_b[v] += (f * (1.0 - det)) / sr;
                if st.phases_a[v] >= 1.0 {
                    st.phases_a[v] -= 1.0;
                }
                if st.phases_b[v] >= 1.0 {
                    st.phases_b[v] -= 1.0;
                }

                // Double Saw cuivrée façon Yamaha CS-80 / Prophet Brass
                let saw_a = st.phases_a[v] * 2.0 - 1.0;
                let saw_b = st.phases_b[v] * 2.0 - 1.0;
                let sig = (saw_a + saw_b) * 0.5;

                let pan = 0.18 + (v as f32) * 0.21;
                sum_l += sig * (1.0 - pan);
                sum_r += sig * pan;
            }

            // Ouverture de filtre cuivrée sur les stabs + swell suspense
            let brass_flare = st.stab_env * (0.35 + st.brass * 0.55);
            let cut_hz = 260.0
                + (st.s_filter * 0.50 + brass_flare + st.energy * 0.18).clamp(0.0, 1.15) * 3200.0;
            let fc = (TAU * cut_hz / sr).clamp(0.012, 0.72);
            let reso = (0.18 + st.tension * 0.25).clamp(0.0, 0.55);

            let fb_l = (sum_l * 0.34 - st.lp2_l * reso * 1.4).clamp(-2.0, 2.0);
            st.lp1_l += fc * (fb_l - st.lp1_l);
            st.lp2_l += fc * (st.lp1_l - st.lp2_l);

            let fb_r = (sum_r * 0.34 - st.lp2_r * reso * 1.4).clamp(-2.0, 2.0);
            st.lp1_r += fc * (fb_r - st.lp1_r);
            st.lp2_r += fc * (st.lp1_r - st.lp2_r);

            let duck = 1.0 - st.sc_env * st.sidechain * 0.62;
            let stab_boost = 0.62 + st.stab_env * 0.55;
            let gain = st.s_level * duck * stab_boost * (0.65 + st.energy * 0.40);

            OUTPUT_BUF[i] = soft_sat(st.lp2_l * gain * 1.35);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_sat(st.lp2_r * gain * 1.35);
        }
    }
}
