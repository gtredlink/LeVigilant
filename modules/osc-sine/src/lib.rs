#![no_std]

//! Premier module WASM exemple pour LeVigilant : oscillateur sinusoïdal RT-safe.
//! Compile avec : `cargo build -p osc-sine --target wasm32-unknown-unknown --release`

use core::f32::consts::TAU;
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct OscState {
    sample_rate: f32,
    phase: f32,
    freq_hz: f32,
    gain: f32,
}

static mut STATE: OscState = OscState {
    sample_rate: 48_000.0,
    phase: 0.0,
    freq_hz: 220.0,
    gain: 0.25,
};

static mut INPUT_BUF: [f32; DEFAULT_BLOCK_SIZE] = [0.0; DEFAULT_BLOCK_SIZE];
static mut OUTPUT_BUF: [f32; DEFAULT_BLOCK_SIZE] = [0.0; DEFAULT_BLOCK_SIZE];

/// Approximation polynomiale rapide de sin(x) sur [0, TAU] (sans libm).
#[inline(always)]
fn fast_sin(phase_rad: f32) -> f32 {
    let x = phase_rad - core::f32::consts::PI;
    const B: f32 = 4.0 / core::f32::consts::PI;
    const C: f32 = -4.0 / (core::f32::consts::PI * core::f32::consts::PI);
    const P: f32 = 0.225;
    let y = B * x + C * x * if x < 0.0 { -x } else { x };
    -(P * (y * if y < 0.0 { -y } else { y } - y) + y)
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_init(sample_rate: f32, _block_size: u32) {
    unsafe {
        STATE.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
        STATE.phase = 0.0;
    }
}

/// Param 0 : fréquence (55 Hz .. 1760 Hz, échelle quadratique)
/// Param 1 : gain (0.0 .. 1.0)
#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        match index {
            0 => STATE.freq_hz = 55.0 + v * v * 1705.0,
            1 => STATE.gain = v,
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
        let inc = TAU * STATE.freq_hz / STATE.sample_rate;
        let mut phase = STATE.phase;
        let gain = STATE.gain;

        for i in 0..n {
            OUTPUT_BUF[i] = fast_sin(phase) * gain;
            phase += inc;
            if phase >= TAU {
                phase -= TAU;
            }
        }
        STATE.phase = phase;
    }
}
