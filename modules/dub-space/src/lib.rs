#![no_std]

//! Module WASM `dub-space` v2 (ABI v2) :
//! Filtre SVF stéréo + Delay Ping-Pong synchronisé au BPM + Reverb FDN stéréo (4 lignes).
//!
//! Entrées planaires :
//! - ch0 : Audio Left in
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
//! - P2 : DELAY MIX (ping-pong BPM)
//! - P3 : REVERB (espace FDN stéréo)
//! - P4..P7 : Macros Kernel (ENERGY ouvre le filtre, MORPH passe LP -> BP -> HP)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

const DELAY_LEN: usize = 32_768;
const DELAY_MASK: usize = DELAY_LEN - 1;
const CHORUS_LEN: usize = 2048;
const CHORUS_MASK: usize = CHORUS_LEN - 1;
const STUTTER_LEN: usize = 16_384;
const STUTTER_MASK: usize = STUTTER_LEN - 1;

// 4 lignes de retard premières pour une reverb FDN dense sans résonance métallique
const REV_LEN_0: usize = 1601;
const REV_LEN_1: usize = 1973;
const REV_LEN_2: usize = 2381;
const REV_LEN_3: usize = 2897;

const DRONE_ROOTS_HZ: [f32; 12] = [
    65.41,  // 0: C2
    69.30,  // 1: Db2
    73.42,  // 2: D2
    77.78,  // 3: Eb2
    82.41,  // 4: E2
    87.31,  // 5: F2
    92.50,  // 6: F#2
    98.00,  // 7: G2
    103.83, // 8: Ab2
    110.00, // 9: A2
    116.54, // 10: Bb2
    123.47, // 11: B2
];

struct DubState {
    sample_rate: f32,
    lp_l: f32,
    bp_l: f32,
    lp_r: f32,
    bp_r: f32,
    write_pos: usize,
    damp_l: f32,
    damp_r: f32,

    // Passe-haut 180 Hz sur le send Delay/Reverb + Sub-Bass Low-Shelf mono (< 105 Hz) + Widener M/S (< 140 Hz mono)
    send_hp_l: f32,
    send_hp_r: f32,
    sub_lp: f32,
    ms_low_l: f32,
    ms_low_r: f32,
    haas_pos: usize,
    rev_idx: [usize; 4],
    rev_damp: [f32; 4],

    // Générateur de Drone de fond stéréo (façon Sillon)
    drone_ph: [f32; 4],
    drone_lfo: f32,
    drone_lp_l: f32,
    drone_lp_r: f32,
    drone_level: f32,
    drone_smooth: f32,
    drone_root: usize,
    drone_mode: usize,

    // Rack FX étendu (Params 11..=15) : Drive, Stereo Chorus, Bitcrusher, Club Pump, Stutter
    fx_drive: f32,
    fx_chorus: f32,
    fx_crush: f32,
    fx_pump: f32,
    fx_stutter: f32,
    chorus_pos: usize,
    chorus_lfo: f32,
    crush_cnt: f32,
    crush_hold_l: f32,
    crush_hold_r: f32,
    stutter_wpos: usize,
    stutter_freeze_end: usize,
    stutter_pos: usize,
    stutter_slice_len: usize,
    stutter_mix: f32,
    stutter_active: bool,

    cutoff: f32,
    reso: f32,
    delay_mix: f32,
    reverb_mix: f32,
    macro_energy: f32,
    macro_morph: f32,

    // États lissés anti-clic (BREAK -> DROP, changements de presets & Rack FX)
    sm_cutoff: f32,
    sm_reso: f32,
    sm_delay_mix: f32,
    sm_reverb_mix: f32,
    sm_energy: f32,
    sm_morph: f32,
    sm_drive: f32,
    sm_chorus: f32,
    sm_crush: f32,
    sm_pump: f32,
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
    send_hp_l: 0.0,
    send_hp_r: 0.0,
    sub_lp: 0.0,
    ms_low_l: 0.0,
    ms_low_r: 0.0,
    haas_pos: 0,
    rev_idx: [0; 4],
    rev_damp: [0.0; 4],
    drone_ph: [0.0, 0.19, 0.47, 0.73],
    drone_lfo: 0.0,
    drone_lp_l: 0.0,
    drone_lp_r: 0.0,
    drone_level: 0.0,
    drone_smooth: 0.0,
    drone_root: 0,
    drone_mode: 1,
    fx_drive: 0.0,
    fx_chorus: 0.0,
    fx_crush: 0.0,
    fx_pump: 0.0,
    fx_stutter: 0.0,
    chorus_pos: 0,
    chorus_lfo: 0.0,
    crush_cnt: 0.0,
    crush_hold_l: 0.0,
    crush_hold_r: 0.0,
    stutter_wpos: 0,
    stutter_freeze_end: 0,
    stutter_pos: 0,
    stutter_slice_len: 4096,
    stutter_mix: 0.0,
    stutter_active: false,
    cutoff: 0.72,
    reso: 0.30,
    delay_mix: 0.34,
    reverb_mix: 0.42,
    macro_energy: 0.50,
    macro_morph: 0.00,
    sm_cutoff: 0.72,
    sm_reso: 0.30,
    sm_delay_mix: 0.34,
    sm_reverb_mix: 0.42,
    sm_energy: 0.50,
    sm_morph: 0.00,
    sm_drive: 0.0,
    sm_chorus: 0.0,
    sm_crush: 0.0,
    sm_pump: 0.0,
};

static mut DELAY_L: [f32; DELAY_LEN] = [0.0; DELAY_LEN];
static mut DELAY_R: [f32; DELAY_LEN] = [0.0; DELAY_LEN];
static mut CHORUS_L: [f32; CHORUS_LEN] = [0.0; CHORUS_LEN];
static mut CHORUS_R: [f32; CHORUS_LEN] = [0.0; CHORUS_LEN];
static mut STUTTER_L: [f32; STUTTER_LEN] = [0.0; STUTTER_LEN];
static mut STUTTER_R: [f32; STUTTER_LEN] = [0.0; STUTTER_LEN];
static mut HAAS_R: [f32; 32] = [0.0; 32];
static mut REV_0: [f32; REV_LEN_0] = [0.0; REV_LEN_0];
static mut REV_1: [f32; REV_LEN_1] = [0.0; REV_LEN_1];
static mut REV_2: [f32; REV_LEN_2] = [0.0; REV_LEN_2];
static mut REV_3: [f32; REV_LEN_3] = [0.0; REV_LEN_3];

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
        st.send_hp_l = 0.0;
        st.send_hp_r = 0.0;
        st.write_pos = 0;
        st.rev_idx = [0; 4];
        st.rev_damp = [0.0; 4];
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
            3 => st.reverb_mix = v,
            4 => st.macro_energy = v,
            7 => st.macro_morph = v,
            8 => st.drone_level = v,
            9 => st.drone_root = ((v * 11.0 + 0.5) as usize).min(11),
            10 => st.drone_mode = ((v * 3.0 + 0.5) as usize).min(3),
            11 => st.fx_drive = v,
            12 => st.fx_chorus = v,
            13 => st.fx_crush = v,
            14 => st.fx_pump = v,
            15 => st.fx_stutter = v,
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
        let safe_bpm = bpm.clamp(40.0, 260.0);
        let beat_samples = st.sample_rate * 60.0 / safe_bpm;
        // Lissage anti-clic (~10 ms) sur tous les paramètres & FX
        let sm_a = (1.0 / (0.010 * st.sample_rate)).clamp(0.0005, 0.01);
        // Rampe d'entrée/sortie Stutter (~8 ms) pour éviter tout craquement au BREAK -> DROP
        let stut_ramp = (1.0 / (0.008 * st.sample_rate)).clamp(0.001, 0.02);

        let dly_l_samples = ((beat_samples * 0.75) as usize).clamp(64, DELAY_LEN - 2);
        let dly_r_samples = ((beat_samples * 0.50) as usize).clamp(64, DELAY_LEN - 2);

        for i in 0..n {
            st.sm_cutoff += (st.cutoff - st.sm_cutoff) * sm_a;
            st.sm_reso += (st.reso - st.sm_reso) * sm_a;
            st.sm_delay_mix += (st.delay_mix - st.sm_delay_mix) * sm_a;
            st.sm_reverb_mix += (st.reverb_mix - st.sm_reverb_mix) * sm_a;
            st.sm_energy += (st.macro_energy - st.sm_energy) * sm_a;
            st.sm_morph += (st.macro_morph - st.sm_morph) * sm_a;
            st.sm_drive += (st.fx_drive - st.sm_drive) * sm_a;
            st.sm_chorus += (st.fx_chorus - st.sm_chorus) * sm_a;
            st.sm_crush += (st.fx_crush - st.sm_crush) * sm_a;
            st.sm_pump += (st.fx_pump - st.sm_pump) * sm_a;

            let q = (1.0 - st.sm_reso * 0.85).clamp(0.15, 1.0);
            let energy_lift = (st.sm_energy - 0.5) * 0.30;
            let morph = st.sm_morph;
            let dly_wet = st.sm_delay_mix;
            let dly_fb = (0.35 + st.sm_delay_mix * 0.45).clamp(0.20, 0.78);
            let rev_wet = st.sm_reverb_mix * 0.65;
            let rev_fb = (0.45 + st.sm_reverb_mix * 0.42).clamp(0.35, 0.87);

            let in_l = INPUT_BUF[i];
            let in_r = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let cv = INPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            let cut_norm = (st.sm_cutoff + cv * 0.32 + energy_lift).clamp(0.06, 0.94);
            let f = (cut_norm * cut_norm * 0.85).clamp(0.008, 0.78);

            // 1. SVF Stéréo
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

            // 2. Filtre passe-haut (~180 Hz) sur le send Delay/Reverb :
            // le bas du spectre (Kick + Sub) reste sec, tendu et centré !
            st.send_hp_l += (filt_l - st.send_hp_l) * 0.024;
            st.send_hp_r += (filt_r - st.send_hp_r) * 0.024;
            let wet_src_l = filt_l - st.send_hp_l;
            let wet_src_r = filt_r - st.send_hp_r;

            // Delay Ping-Pong BPM uniquement sur le signal filtré passe-haut
            let read_l = (st.write_pos.wrapping_sub(dly_l_samples)) & DELAY_MASK;
            let read_r = (st.write_pos.wrapping_sub(dly_r_samples)) & DELAY_MASK;
            let tap_l = DELAY_L[read_l];
            let tap_r = DELAY_R[read_r];

            st.damp_l += (tap_r - st.damp_l) * 0.30;
            st.damp_r += (tap_l - st.damp_r) * 0.30;

            DELAY_L[st.write_pos] = soft_clip(wet_src_l + st.damp_l * dly_fb);
            DELAY_R[st.write_pos] = soft_clip(wet_src_r + st.damp_r * dly_fb);
            st.write_pos = (st.write_pos + 1) & DELAY_MASK;

            let post_dly_l = filt_l + tap_l * dly_wet;
            let post_dly_r = filt_r + tap_r * dly_wet;

            // 3. Reverb FDN 4 lignes (alimentée par le send passe-haut + queue de delay)
            let d0 = REV_0[st.rev_idx[0]];
            let d1 = REV_1[st.rev_idx[1]];
            let d2 = REV_2[st.rev_idx[2]];
            let d3 = REV_3[st.rev_idx[3]];

            st.rev_damp[0] += (d0 - st.rev_damp[0]) * 0.40;
            st.rev_damp[1] += (d1 - st.rev_damp[1]) * 0.38;
            st.rev_damp[2] += (d2 - st.rev_damp[2]) * 0.36;
            st.rev_damp[3] += (d3 - st.rev_damp[3]) * 0.34;

            let a = st.rev_damp[0];
            let b = st.rev_damp[1];
            let c = st.rev_damp[2];
            let d = st.rev_damp[3];

            let fb0 = 0.5 * (a + b + c + d) * rev_fb;
            let fb1 = 0.5 * (a - b + c - d) * rev_fb;
            let fb2 = 0.5 * (a + b - c - d) * rev_fb;
            let fb3 = 0.5 * (a - b - c + d) * rev_fb;

            // 4. Drone de fond organique stéréo (façon Sillon) — lissage doux 200 ms anti-clic
            st.drone_smooth += (st.drone_level - st.drone_smooth) * 0.00025;
            let (drone_l, drone_r) = if st.drone_smooth > 1e-4 {
                let sr = st.sample_rate;
                let root = DRONE_ROOTS_HZ[st.drone_root];
                let (r0, r1, r2, r3, cut_hz) = match st.drone_mode {
                    0 => (root * 0.5, root, root * 1.003, root * 2.0, 420.0), // Warm Sub
                    1 => (root, root * 1.498, root * 1.503, root * 2.0, 780.0), // Fifth Drone
                    2 => (root, root * 1.498, root * 2.004, root * 2.245, 1350.0), // Shimmer 9th
                    _ => (root * 0.5, root * 0.749, root * 1.002, root * 1.498, 320.0), // Dark Sub-5th
                };
                let freqs = [r0, r1, r2, r3];
                let mut dl = 0.0f32;
                let mut dr = 0.0f32;
                for v in 0..4 {
                    st.drone_ph[v] += freqs[v] / sr;
                    if st.drone_ph[v] >= 1.0 {
                        st.drone_ph[v] -= 1.0;
                    }
                    let p = st.drone_ph[v];
                    let s = fast_sin(p * TAU) * 0.7
                        + (if p < 0.5 {
                            p * 4.0 - 1.0
                        } else {
                            3.0 - p * 4.0
                        }) * 0.3;
                    let pan = 0.25 + (v as f32) * 0.16;
                    dl += s * (1.0 - pan);
                    dr += s * pan;
                }
                st.drone_lfo += 0.09 / sr;
                if st.drone_lfo >= 1.0 {
                    st.drone_lfo -= 1.0;
                }
                let lfo = 0.65 + 0.35 * fast_sin(st.drone_lfo * TAU);
                let fc = (TAU * (cut_hz * lfo) / sr).clamp(0.008, 0.45);
                st.drone_lp_l += fc * (dl * 0.26 - st.drone_lp_l);
                st.drone_lp_r += fc * (dr * 0.26 - st.drone_lp_r);
                let g = st.drone_smooth * 0.58;
                (st.drone_lp_l * g, st.drone_lp_r * g)
            } else {
                (0.0, 0.0)
            };

            let rev_in_l = (wet_src_l + tap_l * 0.4 + drone_l * 0.45) * 0.32;
            let rev_in_r = (wet_src_r + tap_r * 0.4 + drone_r * 0.45) * 0.32;
            REV_0[st.rev_idx[0]] = soft_clip(fb0 + rev_in_l);
            REV_1[st.rev_idx[1]] = soft_clip(fb1 + rev_in_r);
            REV_2[st.rev_idx[2]] = soft_clip(fb2 + rev_in_l);
            REV_3[st.rev_idx[3]] = soft_clip(fb3 - rev_in_r);

            st.rev_idx[0] = (st.rev_idx[0] + 1) % REV_LEN_0;
            st.rev_idx[1] = (st.rev_idx[1] + 1) % REV_LEN_1;
            st.rev_idx[2] = (st.rev_idx[2] + 1) % REV_LEN_2;
            st.rev_idx[3] = (st.rev_idx[3] + 1) % REV_LEN_3;

            let rev_out_l = (d0 + d2) * 0.5;
            let rev_out_r = (d1 + d3) * 0.5;

            let mut out_l = post_dly_l + rev_out_l * rev_wet + drone_l;
            let mut out_r = post_dly_r + rev_out_r * rev_wet + drone_r;

            // 4b. Sub-Bass Low-Shelf Mono (< 105 Hz, style Pultec) : assise profonde et tendue au centre
            let mono_dry = 0.5 * (filt_l + filt_r);
            st.sub_lp += (mono_dry - st.sub_lp) * 0.0135;
            let sub_warm = soft_clip(st.sub_lp * 1.45) * 0.44;
            out_l += sub_warm;
            out_r += sub_warm;

            // 5. Rack FX Stéréo étendu (Drive, Stereo BBD Chorus interpolé, Lo-Fi Crush, Club Pump, Stutter sans clic)
            if st.sm_drive > 0.002 {
                let d = 1.0 + st.sm_drive * 3.2;
                out_l = soft_clip(out_l * d) * (1.0 / (1.0 + st.sm_drive * 0.35));
                out_r = soft_clip(out_r * d) * (1.0 / (1.0 + st.sm_drive * 0.35));
            }

            CHORUS_L[st.chorus_pos] = out_l;
            CHORUS_R[st.chorus_pos] = out_r;
            if st.sm_chorus > 0.002 {
                st.chorus_lfo += 0.55 / st.sample_rate;
                if st.chorus_lfo >= 1.0 {
                    st.chorus_lfo -= 1.0;
                }
                let lfo_l = fast_sin(st.chorus_lfo * TAU);
                let lfo_r = fast_sin((st.chorus_lfo + 0.25) * TAU);
                let off_lf = 420.0 + lfo_l * 180.0;
                let off_rf = 480.0 + lfo_r * 180.0;
                let il = off_lf as usize;
                let fl = off_lf - il as f32;
                let ir = off_rf as usize;
                let fr = off_rf - ir as f32;
                let cl0 = CHORUS_L[st.chorus_pos.wrapping_sub(il) & CHORUS_MASK];
                let cl1 = CHORUS_L[st.chorus_pos.wrapping_sub(il + 1) & CHORUS_MASK];
                let cr0 = CHORUS_R[st.chorus_pos.wrapping_sub(ir) & CHORUS_MASK];
                let cr1 = CHORUS_R[st.chorus_pos.wrapping_sub(ir + 1) & CHORUS_MASK];
                let cl = cl0 + (cl1 - cl0) * fl;
                let cr = cr0 + (cr1 - cr0) * fr;
                let w = st.sm_chorus * 0.55;
                out_l = out_l * (1.0 - w * 0.4) + cl * w;
                out_r = out_r * (1.0 - w * 0.4) + cr * w;
            }
            st.chorus_pos = (st.chorus_pos + 1) & CHORUS_MASK;

            if st.sm_crush > 0.002 {
                let hold_len = 1.0 + st.sm_crush * 14.0;
                st.crush_cnt += 1.0;
                if st.crush_cnt >= hold_len {
                    st.crush_cnt = 0.0;
                    let steps = 4.0 + (1.0 - st.sm_crush) * 48.0;
                    st.crush_hold_l = ((out_l * steps) as i32 as f32) / steps;
                    st.crush_hold_r = ((out_r * steps) as i32 as f32) / steps;
                }
                let w = st.sm_crush.clamp(0.0, 0.85);
                out_l = out_l * (1.0 - w) + st.crush_hold_l * w;
                out_r = out_r * (1.0 - w) + st.crush_hold_r * w;
            }

            if st.sm_pump > 0.002 {
                let beat_phase = (((sample_pos + i as u64) as f32) / beat_samples) % 1.0;
                let curve = (beat_phase * 2.2).clamp(0.0, 1.0);
                let duck = 1.0 - st.sm_pump * 0.72 * (1.0 - curve * curve);
                out_l *= duck;
                out_r *= duck;
            }

            // Stutter sans clic : fondu enchaîné (8 ms) à l'entrée/sortie + crossfade (192 spl) à chaque boucle
            let want_stutter = st.fx_stutter > 0.25;
            if want_stutter {
                let div = if st.fx_stutter > 0.7 { 4.0 } else { 2.0 };
                let target_slice = ((beat_samples / div) as usize).clamp(512, STUTTER_LEN - 256);
                if !st.stutter_active {
                    st.stutter_active = true;
                    if st.stutter_mix <= 0.001 {
                        st.stutter_freeze_end = st.stutter_wpos;
                        st.stutter_slice_len = target_slice;
                        st.stutter_pos = 0;
                    }
                } else if st.stutter_pos == 0 {
                    st.stutter_slice_len = target_slice;
                }
                st.stutter_mix = (st.stutter_mix + stut_ramp).min(1.0);
            } else {
                st.stutter_active = false;
                st.stutter_mix = (st.stutter_mix - stut_ramp).max(0.0);
            }

            if st.stutter_mix > 0.001 {
                let slice_len = st.stutter_slice_len.clamp(512, STUTTER_LEN - 256);
                let fade = 192usize.min(slice_len / 4);
                let start = st.stutter_freeze_end.wrapping_sub(slice_len) & STUTTER_MASK;
                let idx = (start + st.stutter_pos) & STUTTER_MASK;
                let mut sl = STUTTER_L[idx];
                let mut sr = STUTTER_R[idx];
                if st.stutter_pos >= slice_len - fade {
                    let k = st.stutter_pos - (slice_len - fade);
                    let t = k as f32 / fade as f32;
                    let pre_idx = start.wrapping_sub(fade).wrapping_add(k) & STUTTER_MASK;
                    sl = sl * (1.0 - t) + STUTTER_L[pre_idx] * t;
                    sr = sr * (1.0 - t) + STUTTER_R[pre_idx] * t;
                }
                st.stutter_pos += 1;
                if st.stutter_pos >= slice_len {
                    st.stutter_pos = 0;
                }
                let m = st.stutter_mix;
                out_l = out_l * (1.0 - m) + sl * m;
                out_r = out_r * (1.0 - m) + sr * m;
            } else {
                STUTTER_L[st.stutter_wpos] = out_l;
                STUTTER_R[st.stutter_wpos] = out_r;
                st.stutter_wpos = (st.stutter_wpos + 1) & STUTTER_MASK;
            }

            // 6. Élargisseur de scène sonore Mastering (Mid/Side + Micro-Haas > 140 Hz, Basses < 140 Hz 100 % mono centrées !)
            st.ms_low_l += (out_l - st.ms_low_l) * 0.018;
            st.ms_low_r += (out_r - st.ms_low_r) * 0.018;
            let low_mono = 0.5 * (st.ms_low_l + st.ms_low_r);
            let hi_l = out_l - st.ms_low_l;
            let hi_r = out_r - st.ms_low_r;

            // Léger micro-décalage Haas (~0.31 ms) sur 26% des hauts-médiums pour aérer les synthés mono sans effet de peigne
            HAAS_R[st.haas_pos] = hi_r;
            let hi_r_haas = hi_r * 0.74 + HAAS_R[st.haas_pos.wrapping_sub(15) & 31] * 0.26;
            st.haas_pos = (st.haas_pos + 1) & 31;

            // Matrice Mid/Side : élargit le Side (×1.52) sur le haut du spectre uniquement
            let mid = 0.5 * (hi_l + hi_r_haas);
            let side = 0.5 * (hi_l - hi_r_haas) * 1.52;
            let wide_l = low_mono + mid + side;
            let wide_r = low_mono + mid - side;

            // Limiteur soft-knee transparent jusqu'à 0.85 (préserve toute l'assise sub-basse)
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
            OUTPUT_BUF[i] = knee(wide_l);
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = knee(wide_r);
        }
    }
}
