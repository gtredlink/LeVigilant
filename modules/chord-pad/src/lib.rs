#![no_std]

//! Module WASM `chord-pad` v2 (ABI v2) : nappe polyphonique 4 voix veloutée (sinus + triangle)
//! avec LFO de filtre lent et sidechain ducking profond sur le kick.
//! Synchronisée sur la même progression d'accords que `clock-logic` (Cm9 -> Fm9 -> Abmaj7 -> Gm7).

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

const CHORD_VOICINGS: [[f32; 4]; 4] = [
    [0.0, 3.0, 7.0, 14.0],   // Cm9
    [5.0, 8.0, 12.0, 19.0],  // Fm9
    [8.0, 12.0, 15.0, 19.0], // Abmaj7
    [7.0, 10.0, 14.0, 17.0], // Gm7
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
    macro_energy: f32,
    macro_tension: f32,
    macro_morph: f32,
}

static mut STATE: PadState = PadState {
    sample_rate: 48_000.0,
    phases: [0.0; 4],
    lfo_phase: 0.0,
    lp_l: 0.0,
    lp_r: 0.0,
    sc_env: 0.0,
    prev_kick: 0.0,
    level: 0.44,
    spread: 0.50,
    filter: 0.44,
    sidechain: 0.78,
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
fn fast_tri(phase: f32) -> f32 {
    let p = phase / TAU; // 0..1
    let t = if p < 0.5 {
        p * 4.0 - 1.0
    } else {
        3.0 - p * 4.0
    };
    t
}

#[inline(always)]
fn fast_pow2(x: f32) -> f32 {
    let clamped = x.clamp(0.0, 4.0);
    let oct = clamped as u32;
    let frac = clamped - (oct as f32);
    let base = (1u32 << oct) as f32;
    base * (1.0 + frac * (0.6931 + 0.3069 * frac))
}

#[inline(always)]
fn soft_clip(x: f32) -> f32 {
    x / (1.0 + if x < 0.0 { -x } else { x })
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
        st.phases = [0.0, 0.9, 2.1, 3.7];
        st.lfo_phase = 0.0;
        st.lp_l = 0.0;
        st.lp_r = 0.0;
        st.sc_env = 0.0;
        st.prev_kick = 0.0;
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
pub extern "C" fn lv_process(block_size: u32, sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let safe_bpm = bpm.clamp(30.0, 280.0);
        let samples_per_chord = (sr * 60.0 / safe_bpm) * 8.0;
        let chord_idx = (((sample_pos as f32) / samples_per_chord) as usize) & 3;
        let voicing = CHORD_VOICINGS[chord_idx];

        let detune_cents = 0.0015 + st.spread * 0.008;
        let sc_depth = st.sidechain;
        let lvl = st.level * (0.55 + 0.45 * st.macro_energy);
        let morph = st.macro_morph;
        let lfo_inc = TAU * 0.18 / sr;

        let mut incs = [0.0f32; 4];
        for v in 0..4 {
            let detune = 1.0 + (v as f32 - 1.5) * detune_cents;
            let hz = 130.81 * fast_pow2(voicing[v] / 12.0) * detune; // C3
            incs[v] = TAU * hz / sr;
        }

        for i in 0..n {
            let kick_bus = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            if kick_bus > 0.75 && st.prev_kick <= 0.75 {
                st.sc_env = 1.0;
            }
            st.prev_kick = kick_bus;
            st.sc_env *= 0.99925;

            let lfo = 0.5 + 0.5 * fast_sin(st.lfo_phase);
            st.lfo_phase += lfo_inc;
            if st.lfo_phase >= TAU {
                st.lfo_phase -= TAU;
            }
            let lp_coeff = (0.012
                + (st.filter * 0.65 + lfo * 0.20 + st.macro_energy * 0.20).clamp(0.0, 1.0) * 0.16)
                .clamp(0.01, 0.24);

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let pans_l = [0.85, 0.35, 0.65, 0.20];
            let pans_r = [0.25, 0.75, 0.35, 0.85];

            for v in 0..4 {
                let ph = st.phases[v];
                let wave =
                    fast_sin(ph) * (0.60 - morph * 0.25) + fast_tri(ph) * (0.40 + morph * 0.25);
                sum_l += wave * pans_l[v];
                sum_r += wave * pans_r[v];

                st.phases[v] += incs[v];
                if st.phases[v] >= TAU {
                    st.phases[v] -= TAU;
                }
            }

            st.lp_l += (sum_l * 0.30 - st.lp_l) * lp_coeff;
            st.lp_r += (sum_r * 0.30 - st.lp_r) * lp_coeff;

            let duck = (1.0 - st.sc_env * sc_depth * 0.88).clamp(0.08, 1.0);
            OUTPUT_BUF[i] = soft_clip(st.lp_l * duck * lvl);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_clip(st.lp_r * duck * lvl);
        }
    }
}
