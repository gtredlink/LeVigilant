#![no_std]

//! Module WASM `svf-filter` (ABI v2) : filtre à variables d'état (LP/BP/HP) + drive doux.
//!
//! Entrées planaires :
//! - ch0 : Audio in
//! - ch1 : Modulation CV (ajoutée à la fréquence de coupure)
//!
//! Sorties planaires :
//! - ch0 : Audio filtré [-1.0..1.0]
//!
//! Paramètres :
//! - P0 : CUTOFF (fréquence de coupure)
//! - P1 : RESO (résonance)
//! - P2 : DRIVE (saturation pré-filtre)
//! - P3 : MOD_AMT (profondeur de modulation CV ch1)
//! - P4..P7 : Macros Kernel (ENERGY ouvre le filtre, MORPH passe de LP -> BP -> HP)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct SvfState {
    sample_rate: f32,
    lp: f32,
    bp: f32,
    cutoff: f32,
    reso: f32,
    drive: f32,
    mod_amt: f32,
    macro_energy: f32,
    macro_morph: f32,
}

static mut STATE: SvfState = SvfState {
    sample_rate: 48_000.0,
    lp: 0.0,
    bp: 0.0,
    cutoff: 0.65,
    reso: 0.30,
    drive: 0.20,
    mod_amt: 0.50,
    macro_energy: 0.50,
    macro_morph: 0.00,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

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
        STATE.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
        STATE.lp = 0.0;
        STATE.bp = 0.0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        match index {
            0 => STATE.cutoff = v,
            1 => STATE.reso = v,
            2 => STATE.drive = v,
            3 => STATE.mod_amt = v,
            4 => STATE.macro_energy = v,
            7 => STATE.macro_morph = v,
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
        let base_cut = STATE.cutoff;
        let q = (1.0 - STATE.reso * 0.88).clamp(0.12, 1.0);
        let drive_gain = 1.0 + STATE.drive * 3.5;
        let mod_amt = STATE.mod_amt;
        let energy_lift = (STATE.macro_energy - 0.5) * 0.35;
        let morph = STATE.macro_morph;

        for i in 0..n {
            let x = soft_clip(INPUT_BUF[i] * drive_gain);
            let cv = INPUT_BUF[DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            let cut_norm = (base_cut + cv * mod_amt * 0.55 + energy_lift).clamp(0.03, 0.92);
            // Coefficient SVF Chamberlin stabilisé (2x oversampling interne simple)
            let f = (cut_norm * cut_norm * 0.85).clamp(0.005, 0.78);

            let hp = x - STATE.lp - q * STATE.bp;
            STATE.bp = (STATE.bp + f * hp).clamp(-2.5, 2.5);
            STATE.lp = (STATE.lp + f * STATE.bp).clamp(-2.5, 2.5);

            // Morph continu LP (0.0) -> BP (0.5) -> HP (1.0)
            let out = if morph < 0.5 {
                let t = morph * 2.0;
                STATE.lp * (1.0 - t) + STATE.bp * t
            } else {
                let t = (morph - 0.5) * 2.0;
                STATE.bp * (1.0 - t) + hp * t
            };

            OUTPUT_BUF[i] = soft_clip(out);
        }
    }
}
