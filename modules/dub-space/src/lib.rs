#![no_std]

//! Module WASM `dub-space` (ABI v2) : Filtre SVF stéréo + Delay Ping-Pong synchronisé au BPM.
//!
//! Entrées planaires :
//! - ch0 : Audio Left in (somme synthé + percussions)
//! - ch1 : Audio Right in
//! - ch2 : Mod CV (modulation de coupure depuis `clock-logic`)
//!
//! Sorties planaires :
//! - ch0 : Master Left
//! - ch1 : Master Right
//!
//! Paramètres :
//! - P0 : CUTOFF
//! - P1 : RESO
//! - P2 : DELAY MIX (espace dub ping-pong)
//! - P3 : FEEDBACK (traîne & réinjection filtrée)
//! - P4..P7 : Macros Kernel (ENERGY ouvre le filtre, MORPH passe LP -> BP -> HP)

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

/// 32768 samples (~682 ms à 48 kHz) par canal, taille puissance de 2 pour masquage rapide.
const DELAY_LEN: usize = 32_768;
const DELAY_MASK: usize = DELAY_LEN - 1;

struct DubState {
    sample_rate: f32,
    // SVF L/R
    lp_l: f32,
    bp_l: f32,
    lp_r: f32,
    bp_r: f32,
    // Delay ping-pong write head & damping
    write_pos: usize,
    damp_l: f32,
    damp_r: f32,

    cutoff: f32,
    reso: f32,
    delay_mix: f32,
    feedback: f32,
    macro_energy: f32,
    macro_morph: f32,
}

static mut STATE: DubState = DubState {
    sample_rate: 48_000.0,
    lp_l: 0.0,
    bp_l: 0.0,
    lp_r: 0.0,
    bp_r: 0.0,
    write_pos: 0,
    damp_l: 0.0,
    damp_r: 0.0,
    cutoff: 0.68,
    reso: 0.32,
    delay_mix: 0.36,
    feedback: 0.48,
    macro_energy: 0.50,
    macro_morph: 0.00,
};

static mut DELAY_L: [f32; DELAY_LEN] = [0.0; DELAY_LEN];
static mut DELAY_R: [f32; DELAY_LEN] = [0.0; DELAY_LEN];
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
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        st.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
        st.lp_l = 0.0;
        st.bp_l = 0.0;
        st.lp_r = 0.0;
        st.bp_r = 0.0;
        st.damp_l = 0.0;
        st.damp_r = 0.0;
        st.write_pos = 0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.cutoff = v,
            1 => st.reso = v,
            2 => st.delay_mix = v,
            3 => st.feedback = v,
            4 => st.macro_energy = v,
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
pub extern "C" fn lv_process(block_size: u32, _sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let safe_bpm = bpm.clamp(40.0, 260.0);
        let beat_samples = st.sample_rate * 60.0 / safe_bpm;

        // Ping-pong asymétrique synchronisé BPM : L = 3/16 (croche pointée), R = 1/2 temps (croche)
        let dly_l_samples = ((beat_samples * 0.75) as usize).clamp(64, DELAY_LEN - 2);
        let dly_r_samples = ((beat_samples * 0.50) as usize).clamp(64, DELAY_LEN - 2);

        let q = (1.0 - st.reso * 0.86).clamp(0.14, 1.0);
        let energy_lift = (st.macro_energy - 0.5) * 0.32;
        let morph = st.macro_morph;
        let wet = st.delay_mix;
        let fb = (st.feedback * 0.82).clamp(0.0, 0.84);

        for i in 0..n {
            let in_l = INPUT_BUF[i];
            let in_r = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let cv = INPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            let cut_norm = (st.cutoff + cv * 0.35 + energy_lift).clamp(0.05, 0.94);
            let f = (cut_norm * cut_norm * 0.85).clamp(0.008, 0.78);

            // SVF Left
            let hp_l = in_l - st.lp_l - q * st.bp_l;
            st.bp_l = (st.bp_l + f * hp_l).clamp(-2.5, 2.5);
            st.lp_l = (st.lp_l + f * st.bp_l).clamp(-2.5, 2.5);
            let filt_l = if morph < 0.5 {
                let t = morph * 2.0;
                st.lp_l * (1.0 - t) + st.bp_l * t
            } else {
                let t = (morph - 0.5) * 2.0;
                st.bp_l * (1.0 - t) + hp_l * t
            };

            // SVF Right
            let hp_r = in_r - st.lp_r - q * st.bp_r;
            st.bp_r = (st.bp_r + f * hp_r).clamp(-2.5, 2.5);
            st.lp_r = (st.lp_r + f * st.bp_r).clamp(-2.5, 2.5);
            let filt_r = if morph < 0.5 {
                let t = morph * 2.0;
                st.lp_r * (1.0 - t) + st.bp_r * t
            } else {
                let t = (morph - 0.5) * 2.0;
                st.bp_r * (1.0 - t) + hp_r * t
            };

            // Lecture Ping-Pong Delay
            let read_l = (st.write_pos.wrapping_sub(dly_l_samples)) & DELAY_MASK;
            let read_r = (st.write_pos.wrapping_sub(dly_r_samples)) & DELAY_MASK;
            let tap_l = DELAY_L[read_l];
            let tap_r = DELAY_R[read_r];

            // Léger filtre passe-bas "tape" dans la boucle de feedback croisée L <-> R
            st.damp_l += (tap_r - st.damp_l) * 0.32;
            st.damp_r += (tap_l - st.damp_r) * 0.32;

            DELAY_L[st.write_pos] = soft_clip(filt_l + st.damp_l * fb);
            DELAY_R[st.write_pos] = soft_clip(filt_r + st.damp_r * fb);
            st.write_pos = (st.write_pos + 1) & DELAY_MASK;

            OUTPUT_BUF[i] = soft_clip(filt_l + tap_l * wet);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = soft_clip(filt_r + tap_r * wet);
        }
    }
}
