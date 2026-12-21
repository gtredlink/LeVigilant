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
//! - P8..P10 : Drone Level, Root (0..11), Interval (0..7)
//! - P11..P15 : FX Rack (Drive, Chorus, Crush, Pump, Stutter)
//! - P16..P31 : Moteur Dual-Drone Niagara/Sillon (Wave, Sub, Detune, Cutoff, Reso,
//!   LFO Rate, LFO Depth, Drift, X-Mod, Noise, Swell Depth, Swell Rate,
//!   Drone Drive, Delay Send, Reverb Send, Morph Time)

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

    // Générateur Dual-Drone stéréo (façon Niagara Drift / Sillon) :
    // 2 drones avec partenaire, sub-oscillateur, PolyBLEP, filtres SVF résonants croisés,
    // drift organique, cross-mod Lyra-8, bruit rose filtré, swell BPM, FX dédiés & morph fluide.
    drone_ph: [f32; 4],
    drone_sub_ph: f32,
    drone_lfo: f32,
    drone_lfo2: f32,
    drone_drift: f32,
    drone_drift2: f32,
    drone_noise_rng: u32,
    drone_pink: [f32; 3],
    drone_lp_l: f32,
    drone_bp_l: f32,
    drone_lp_r: f32,
    drone_bp_r: f32,
    drone_prev_d1: f32,
    drone_level: f32,
    drone_root: usize,
    drone_mode: usize,
    drone_wave: f32,
    drone_sub: f32,
    drone_detune: f32,
    drone_cutoff: f32,
    drone_reso: f32,
    drone_lfo_rate: f32,
    drone_lfo_depth: f32,
    drone_drift_amt: f32,
    drone_xmod: f32,
    drone_noise: f32,
    drone_swell_depth: f32,
    drone_swell_rate: f32,
    drone_drive: f32,
    drone_delay_send: f32,
    drone_rev_send: f32,
    drone_morph_time: f32,
    // États lissés / morphés du Dual-Drone (transitions sans clic sur Morph Time)
    drone_smooth: f32,
    sm_drone_root_hz: f32,
    sm_drone_ratios: [f32; 4],
    sm_drone_wave: f32,
    sm_drone_sub: f32,
    sm_drone_detune: f32,
    sm_drone_cutoff: f32,
    sm_drone_reso: f32,
    sm_drone_lfo_rate: f32,
    sm_drone_lfo_depth: f32,
    sm_drone_drift: f32,
    sm_drone_xmod: f32,
    sm_drone_noise: f32,
    sm_drone_swell_depth: f32,
    sm_drone_swell_rate: f32,
    sm_drone_drive: f32,
    sm_drone_dly_send: f32,
    sm_drone_rev_send: f32,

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
    drone_sub_ph: 0.11,
    drone_lfo: 0.0,
    drone_lfo2: 0.31,
    drone_drift: 0.0,
    drone_drift2: 0.43,
    drone_noise_rng: 0x9E37_79B9,
    drone_pink: [0.0; 3],
    drone_lp_l: 0.0,
    drone_bp_l: 0.0,
    drone_lp_r: 0.0,
    drone_bp_r: 0.0,
    drone_prev_d1: 0.0,
    drone_level: 0.0,
    drone_root: 0,
    drone_mode: 1,
    drone_wave: 0.45,
    drone_sub: 0.28,
    drone_detune: 0.32,
    drone_cutoff: 0.42,
    drone_reso: 0.22,
    drone_lfo_rate: 0.22,
    drone_lfo_depth: 0.48,
    drone_drift_amt: 0.28,
    drone_xmod: 0.08,
    drone_noise: 0.08,
    drone_swell_depth: 0.20,
    drone_swell_rate: 0.22,
    drone_drive: 0.08,
    drone_delay_send: 0.22,
    drone_rev_send: 0.62,
    drone_morph_time: 0.35,
    drone_smooth: 0.0,
    sm_drone_root_hz: 65.41,
    sm_drone_ratios: [1.0, 1.4983, 1.503, 2.002],
    sm_drone_wave: 0.45,
    sm_drone_sub: 0.28,
    sm_drone_detune: 0.32,
    sm_drone_cutoff: 0.42,
    sm_drone_reso: 0.22,
    sm_drone_lfo_rate: 0.22,
    sm_drone_lfo_depth: 0.48,
    sm_drone_drift: 0.28,
    sm_drone_xmod: 0.08,
    sm_drone_noise: 0.08,
    sm_drone_swell_depth: 0.20,
    sm_drone_swell_rate: 0.22,
    sm_drone_drive: 0.08,
    sm_drone_dly_send: 0.22,
    sm_drone_rev_send: 0.62,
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

#[inline(always)]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return 0.0;
    }
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

#[inline(always)]
fn drone_interval_ratios(mode: usize, det_amt: f32) -> [f32; 4] {
    let spread = det_amt * 0.020; // 0..~35 cents de battement
    match mode {
        0 => [0.5, 1.0, 1.0 + spread * 0.7, 2.0 + spread * 0.35], // Sub Oct (Warm Sub)
        1 => [1.0, 1.4983, 1.4983 + spread, 2.0 + spread * 0.4],  // Fifth (Cathedral / Tanpura)
        2 => [1.0, 1.4983, 2.0 + spread * 0.5, 2.2449 + spread * 0.6], // Shimmer 9th
        3 => [0.5, 0.7491, 1.0 + spread * 0.5, 1.4983 - spread * 0.4], // Dark Sub-5th
        4 => [1.0, 1.1892, 1.4983 + spread * 0.4, 2.0 - spread * 0.3], // Minor 3rd
        5 => [1.0, 1.3348, 1.4983 + spread * 0.5, 2.0 + spread * 0.4], // Sus4
        6 => [0.5, 1.0 + spread * 0.35, 1.4983, 2.9966 - spread * 0.3], // Oct+5th
        _ => [1.0, 1.0 + spread, 1.0 - spread, 2.0 + spread * 0.45], // Unison Choir
    }
}

#[inline(always)]
fn fast_exp2_pos(x: f32) -> f32 {
    // Approximation rapide et monotone de 2^x pour x dans [0..6] (coupure SVF / LFO)
    let xc = x.clamp(-2.0, 8.0);
    let xi = xc as i32;
    let xf = xc - xi as f32;
    let frac = 1.0 + xf * (core::f32::consts::LN_2 + xf * (0.240_226 + xf * 0.055_504));
    let mut base = 1.0f32;
    if xi >= 0 {
        for _ in 0..xi {
            base *= 2.0;
        }
    } else {
        for _ in 0..(-xi) {
            base *= 0.5;
        }
    }
    base * frac
}

#[inline(always)]
fn drone_osc_sample(p: f32, dt: f32, wave: f32) -> f32 {
    let sin_w = fast_sin(p * TAU);
    let tri_w = if p < 0.5 {
        p * 4.0 - 1.0
    } else {
        3.0 - p * 4.0
    };
    let mut saw = p * 2.0 - 1.0;
    saw -= poly_blep(p, dt);
    let pw = 0.32;
    let mut pulse = if p < pw { 1.0 } else { -1.0 };
    pulse += poly_blep(p, dt);
    let mut p2 = p + (1.0 - pw);
    if p2 >= 1.0 {
        p2 -= 1.0;
    }
    pulse -= poly_blep(p2, dt);

    let w = wave.clamp(0.0, 1.0) * 3.0;
    if w < 1.0 {
        sin_w * (1.0 - w) + tri_w * w
    } else if w < 2.0 {
        let k = w - 1.0;
        tri_w * (1.0 - k) + saw * k
    } else {
        let k = w - 2.0;
        saw * (1.0 - k) + pulse * 0.72 * k
    }
}

#[inline(always)]
fn xorshift32(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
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
        st.drone_lp_l = 0.0;
        st.drone_bp_l = 0.0;
        st.drone_lp_r = 0.0;
        st.drone_bp_r = 0.0;
        st.drone_prev_d1 = 0.0;
        st.drone_pink = [0.0; 3];
        st.sm_drone_root_hz = DRONE_ROOTS_HZ[st.drone_root];
        st.sm_drone_ratios = drone_interval_ratios(st.drone_mode, st.drone_detune);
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
            10 => st.drone_mode = ((v * 7.0 + 0.5) as usize).min(7),
            11 => st.fx_drive = v,
            12 => st.fx_chorus = v,
            13 => st.fx_crush = v,
            14 => st.fx_pump = v,
            15 => st.fx_stutter = v,
            16 => st.drone_wave = v,
            17 => st.drone_sub = v,
            18 => st.drone_detune = v,
            19 => st.drone_cutoff = v,
            20 => st.drone_reso = v,
            21 => st.drone_lfo_rate = v,
            22 => st.drone_lfo_depth = v,
            23 => st.drone_drift_amt = v,
            24 => st.drone_xmod = v,
            25 => st.drone_noise = v,
            26 => st.drone_swell_depth = v,
            27 => st.drone_swell_rate = v,
            28 => st.drone_drive = v,
            29 => st.drone_delay_send = v,
            30 => st.drone_rev_send = v,
            31 => st.drone_morph_time = v,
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

            let q = (1.0 - st.sm_reso * 0.68).clamp(0.32, 1.0);
            let energy_lift = (st.sm_energy - 0.5) * 0.30;
            let morph = st.sm_morph;
            let dly_wet = st.sm_delay_mix;
            let dly_fb = (0.35 + st.sm_delay_mix * 0.45).clamp(0.20, 0.78);
            let rev_wet = st.sm_reverb_mix * 0.65;
            let rev_fb = (0.45 + st.sm_reverb_mix * 0.42).clamp(0.35, 0.87);

            let in_l = INPUT_BUF[i];
            let in_r = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let cv = INPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            let cut_norm = (st.sm_cutoff + cv * 0.24 + energy_lift).clamp(0.14, 0.96);
            let f = (cut_norm * cut_norm * 0.92).clamp(0.020, 0.88);
            // SVF Stéréo Mastering suréchantillonné 2x (inconditionnellement stable, zéro sifflement aigu près de Nyquist!)
            let f_half = (f * 0.5).clamp(0.010, 0.42);

            for _ in 0..2 {
                let hp_l = in_l - st.lp_l - q * st.bp_l;
                st.bp_l = (st.bp_l + f_half * hp_l).clamp(-2.5, 2.5);
                st.lp_l = (st.lp_l + f_half * st.bp_l).clamp(-2.5, 2.5);

                let hp_r = in_r - st.lp_r - q * st.bp_r;
                st.bp_r = (st.bp_r + f_half * hp_r).clamp(-2.5, 2.5);
                st.lp_r = (st.lp_r + f_half * st.bp_r).clamp(-2.5, 2.5);
            }
            let air_l = st.bp_l * (morph * 0.06);
            let filt_l = st.lp_l + air_l;
            let air_r = st.bp_r * (morph * 0.06);
            let filt_r = st.lp_r + air_r;

            // 2. Filtre passe-haut (~180 Hz) sur le send Delay/Reverb :
            // le bas du spectre (Kick + Sub) reste sec, tendu et centré !
            st.send_hp_l += (filt_l - st.send_hp_l) * 0.024;
            st.send_hp_r += (filt_r - st.send_hp_r) * 0.024;
            let wet_src_l = filt_l - st.send_hp_l;
            let wet_src_r = filt_r - st.send_hp_r;

            // 3. Dual-Drone organique stéréo (Niagara Drift / Sillon) :
            //    4 oscillateurs PolyBLEP (Drone I + partenaire, Drone II + partenaire),
            //    Sub-oscillateur -1 oct, Cross-Mod Lyra-8, Bruit rose filtré,
            //    2 filtres SVF résonants croisés avec respiration opposée,
            //    Swell BPM, Saturation Tape dédiée, et envois Delay / Reverb indépendants.
            //    Morph Time (P31) : 0.08 s .. 6.0 s pour des transitions sans clic.
            let morph_sec = 0.08 + st.drone_morph_time * st.drone_morph_time * 5.92;
            let dm_a = (1.0 / (morph_sec * st.sample_rate)).clamp(0.000_003, 0.0025);
            let dlvl_a =
                (1.0 / ((0.10 + morph_sec * 0.45) * st.sample_rate)).clamp(0.000_01, 0.0025);
            st.drone_smooth += (st.drone_level - st.drone_smooth) * dlvl_a;

            let target_root_hz = DRONE_ROOTS_HZ[st.drone_root];
            st.sm_drone_root_hz += (target_root_hz - st.sm_drone_root_hz) * dm_a;
            let target_ratios = drone_interval_ratios(st.drone_mode, st.sm_drone_detune);
            for (k, &tr) in target_ratios.iter().enumerate() {
                st.sm_drone_ratios[k] += (tr - st.sm_drone_ratios[k]) * dm_a;
            }
            st.sm_drone_wave += (st.drone_wave - st.sm_drone_wave) * dm_a;
            st.sm_drone_sub += (st.drone_sub - st.sm_drone_sub) * dm_a;
            st.sm_drone_detune += (st.drone_detune - st.sm_drone_detune) * dm_a;
            st.sm_drone_cutoff += (st.drone_cutoff - st.sm_drone_cutoff) * dm_a;
            st.sm_drone_reso += (st.drone_reso - st.sm_drone_reso) * dm_a;
            st.sm_drone_lfo_rate += (st.drone_lfo_rate - st.sm_drone_lfo_rate) * dm_a;
            st.sm_drone_lfo_depth += (st.drone_lfo_depth - st.sm_drone_lfo_depth) * dm_a;
            st.sm_drone_drift += (st.drone_drift_amt - st.sm_drone_drift) * dm_a;
            st.sm_drone_xmod += (st.drone_xmod - st.sm_drone_xmod) * dm_a;
            st.sm_drone_noise += (st.drone_noise - st.sm_drone_noise) * dm_a;
            st.sm_drone_swell_depth += (st.drone_swell_depth - st.sm_drone_swell_depth) * dm_a;
            st.sm_drone_swell_rate += (st.drone_swell_rate - st.sm_drone_swell_rate) * dm_a;
            st.sm_drone_drive += (st.drone_drive - st.sm_drone_drive) * dm_a;
            st.sm_drone_dly_send += (st.drone_delay_send - st.sm_drone_dly_send) * dm_a;
            st.sm_drone_rev_send += (st.drone_rev_send - st.sm_drone_rev_send) * dm_a;

            let (drone_l, drone_r, d_dly_send, d_rev_send) = if st.drone_smooth > 1e-4 {
                let sr = st.sample_rate;
                let root = st.sm_drone_root_hz;

                // Drift organique lent + usure de bande (2 oscillateurs incommensurables)
                st.drone_drift += (0.023 + st.sm_drone_drift * 0.095) / sr;
                if st.drone_drift >= 1.0 {
                    st.drone_drift -= 1.0;
                }
                st.drone_drift2 += (0.041 + st.sm_drone_drift * 0.17) / sr;
                if st.drone_drift2 >= 1.0 {
                    st.drone_drift2 -= 1.0;
                }
                let d_amt = st.sm_drone_drift * 0.011;
                let d1 = fast_sin(st.drone_drift * TAU) * d_amt;
                let d2 = fast_sin(st.drone_drift2 * TAU) * d_amt * 0.72;

                // Cross-Mod FM subtil (Drone I -> hauteur de Drone II, esprit Lyra-8)
                let xmod_fm = st.drone_prev_d1 * st.sm_drone_xmod * 0.065;

                let det = st.sm_drone_detune * 0.008;
                let freqs = [
                    root * st.sm_drone_ratios[0] * (1.0 + d1),
                    root * st.sm_drone_ratios[1] * (1.0 - d2 + det * 0.6),
                    root * st.sm_drone_ratios[2] * (1.0 + d2 + xmod_fm - det * 0.5),
                    root * st.sm_drone_ratios[3] * (1.0 - d1 + xmod_fm * 0.6 + det * 0.8),
                ];

                let mut v_sig = [0.0f32; 4];
                for v in 0..4 {
                    let dt = (freqs[v] / sr).clamp(0.000_05, 0.25);
                    st.drone_ph[v] += dt;
                    if st.drone_ph[v] >= 1.0 {
                        st.drone_ph[v] -= 1.0;
                    }
                    // Légère différence de timbre entre Drone I et Drone II
                    let w_v =
                        (st.sm_drone_wave + if v >= 2 { 0.08 } else { -0.04 }).clamp(0.0, 1.0);
                    v_sig[v] = drone_osc_sample(st.drone_ph[v], dt, w_v);
                }

                // Sub-oscillateur -1 octave chaleureux (sine + triangle)
                let sub_dt = ((root * 0.5) / sr).clamp(0.000_05, 0.12);
                st.drone_sub_ph += sub_dt;
                if st.drone_sub_ph >= 1.0 {
                    st.drone_sub_ph -= 1.0;
                }
                let sub_sin = fast_sin(st.drone_sub_ph * TAU);
                let sub_tri = if st.drone_sub_ph < 0.5 {
                    st.drone_sub_ph * 4.0 - 1.0
                } else {
                    3.0 - st.drone_sub_ph * 4.0
                };
                let sub_sig = (sub_sin * 0.72 + sub_tri * 0.28) * st.sm_drone_sub * 0.58;

                // Bruit rose / brume filtrée 3 pôles (xorshift32 LFSR sans allocation)
                let white = xorshift32(&mut st.drone_noise_rng);
                st.drone_pink[0] = 0.997_65 * st.drone_pink[0] + white * 0.099_046;
                st.drone_pink[1] = 0.963_00 * st.drone_pink[1] + white * 0.296_516;
                st.drone_pink[2] = 0.570_00 * st.drone_pink[2] + white * 1.052_691;
                let pink =
                    (st.drone_pink[0] + st.drone_pink[1] + st.drone_pink[2] + white * 0.1848)
                        * 0.11
                        * st.sm_drone_noise;

                // Stéréo Drone I (gauche+centre) / Drone II (droite+centre)
                let width = 0.22 + st.sm_drone_detune * 0.50;
                let d1_mix = (v_sig[0] * 0.56 + v_sig[1] * 0.44) * 0.46;
                let d2_mix = (v_sig[2] * 0.56 + v_sig[3] * 0.44) * 0.46;
                st.drone_prev_d1 = d1_mix;
                let mut dl =
                    d1_mix * (0.5 + width * 0.5) + d2_mix * (0.5 - width * 0.5) + sub_sig + pink;
                let mut dr = d2_mix * (0.5 + width * 0.5) + d1_mix * (0.5 - width * 0.5) + sub_sig
                    - pink * 0.85;

                // Double Ultra-LFO opposé (0.02 Hz .. 4.5 Hz, respiration asynchrone Niagara/Lyra)
                let lfo_hz = 0.02 * fast_exp2_pos(st.sm_drone_lfo_rate * 7.81);
                st.drone_lfo += lfo_hz / sr;
                if st.drone_lfo >= 1.0 {
                    st.drone_lfo -= 1.0;
                }
                st.drone_lfo2 += (lfo_hz * 0.64) / sr;
                if st.drone_lfo2 >= 1.0 {
                    st.drone_lfo2 -= 1.0;
                }
                let lfo_val_l = fast_sin(st.drone_lfo * TAU);
                let lfo_val_r = -fast_sin(st.drone_lfo2 * TAU);

                // Coupure SVF exponentielle 130 Hz .. 4800 Hz + respiration opposée + drift + cross-mod filtre
                let base_cut_hz = 130.0 * fast_exp2_pos(st.sm_drone_cutoff * 5.20);
                let mod_l = fast_exp2_pos(lfo_val_l * st.sm_drone_lfo_depth * 1.45 + d1 * 20.0);
                let mod_r = fast_exp2_pos(
                    lfo_val_r * st.sm_drone_lfo_depth * 1.45 - d2 * 20.0
                        + st.drone_prev_d1 * st.sm_drone_xmod * 1.35,
                );
                let fc_l = (base_cut_hz * mod_l).clamp(85.0, 7200.0);
                let fc_r = (base_cut_hz * mod_r).clamp(85.0, 7200.0);

                // Filtres SVF 2x suréchantillonnés avec soft-clip bandpass (résonance chantante stable)
                let f_l = (PI * fc_l / sr).clamp(0.005, 0.42);
                let f_r = (PI * fc_r / sr).clamp(0.005, 0.42);
                let dq = (1.15 - st.sm_drone_reso * 0.90).clamp(0.22, 1.15);
                for _ in 0..2 {
                    let hp_l = dl - st.drone_lp_l - dq * st.drone_bp_l;
                    st.drone_bp_l = soft_clip((st.drone_bp_l + f_l * hp_l) * 0.92) * 1.08;
                    st.drone_lp_l = (st.drone_lp_l + f_l * st.drone_bp_l).clamp(-2.5, 2.5);

                    let hp_r = dr - st.drone_lp_r - dq * st.drone_bp_r;
                    st.drone_bp_r = soft_clip((st.drone_bp_r + f_r * hp_r) * 0.92) * 1.08;
                    st.drone_lp_r = (st.drone_lp_r + f_r * st.drone_bp_r).clamp(-2.5, 2.5);
                }
                dl = st.drone_lp_l;
                dr = st.drone_lp_r;

                // Saturation Tape dédiée du Drone (avec compensation de gain)
                if st.sm_drone_drive > 0.005 {
                    let drv = 1.0 + st.sm_drone_drive * 3.8;
                    let comp = 1.0 / (1.0 + st.sm_drone_drive * 0.55);
                    dl = soft_clip(dl * drv) * comp;
                    dr = soft_clip(dr * drv) * comp;
                }

                // Niagara Swell : respiration d'amplitude synchronisée au BPM (16 mesures -> 1/2 temps)
                let swell_beats = 64.0 * fast_exp2_pos(-st.sm_drone_swell_rate * 7.0);
                let swell_samples = (beat_samples * swell_beats).max(128.0);
                let swell_phase = (((sample_pos + i as u64) as f32) / swell_samples) % 1.0;
                let swell_env =
                    1.0 - st.sm_drone_swell_depth * 0.425 * (1.0 + fast_sin(swell_phase * TAU));

                // Ducking léger sur Club Pump pour coller au kick des morceaux club
                let drone_duck = if st.sm_pump > 0.05 {
                    let bp = (((sample_pos + i as u64) as f32) / beat_samples) % 1.0;
                    let curve = (bp * 2.2).clamp(0.0, 1.0);
                    1.0 - st.sm_pump * 0.45 * (1.0 - curve * curve)
                } else {
                    1.0
                };
                let g = st.drone_smooth * 0.95 * swell_env * drone_duck;
                (dl * g, dr * g, st.sm_drone_dly_send, st.sm_drone_rev_send)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };

            // Delay Ping-Pong BPM alimenté par le master passe-haut + send Delay dédié du Drone
            let read_l = (st.write_pos.wrapping_sub(dly_l_samples)) & DELAY_MASK;
            let read_r = (st.write_pos.wrapping_sub(dly_r_samples)) & DELAY_MASK;
            let tap_l = DELAY_L[read_l];
            let tap_r = DELAY_R[read_r];

            st.damp_l += (tap_r - st.damp_l) * 0.30;
            st.damp_r += (tap_l - st.damp_r) * 0.30;

            DELAY_L[st.write_pos] =
                soft_clip(wet_src_l + drone_l * d_dly_send + st.damp_l * dly_fb);
            DELAY_R[st.write_pos] =
                soft_clip(wet_src_r + drone_r * d_dly_send + st.damp_r * dly_fb);
            st.write_pos = (st.write_pos + 1) & DELAY_MASK;

            let post_dly_l = filt_l + tap_l * dly_wet;
            let post_dly_r = filt_r + tap_r * dly_wet;

            // 4. Reverb FDN 4 lignes (alimentée par le send passe-haut + queue de delay + send Reverb dédié du Drone)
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

            let rev_in_l = (wet_src_l + tap_l * 0.4 + drone_l * d_rev_send) * 0.32;
            let rev_in_r = (wet_src_r + tap_r * 0.4 + drone_r * d_rev_send) * 0.32;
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
            let sub_warm = soft_clip(st.sub_lp * 1.22) * 0.22;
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
