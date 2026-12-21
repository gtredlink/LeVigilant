#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `fm-voice` (ABI v2) : Synthétiseur Multi-Moteurs 12 voix distinctes (param 8 = ENGINE).
//! - 0 : ACID 303 (PolyBLEP Saw/Square + 3-pole Diode Ladder + enveloppe filtre dédiée)
//! - 1 : REESE BASS (Sub sinus C1 + double saw désaccordée + LFO filtre)
//! - 2 : ARGENT / INDUS (Sub analogique mono propre + chainsaw stéréo PolyBLEP + overdrive multibande)
//! - 3 : DYSTOPIC BRASS (CS-80 / Prophet stéréo PolyBLEP + embouchure + filtres L/R)
//! - 4 : FM PLUCK (Modulation FM 2 opérateurs adoucie 2 pôles)
//! - 5 : BASS HOUSE WUB (Sub sinus massif + FM Growl Waveshaper + Wobble LFO sync BPM + Pitch Bounce)
//! - 6 : MOOG LADDER (Minimoog 3-Osc PolyBLEP + overdrive CP3 + 4-pole ladder)
//! - 7 : FM-1 MINI 4-OP (EP / Bell / Cathedral Organ drawbar)
//! - 8 : LUTE / HARP (KS) (Modélisation physique Karplus-Strong Jaffe-Smith + corps bois 220 Hz)
//! - 9 : HURDY / PIPE (Vielle / cornemuse PolyBLEP + bourdon quinte + formants anches)
//! - 10 : RHODES / WURLI (Suitcase Mk I feutre + préampli lampe + autopan stéréo)
//! - 11 : ANALOG STRINGS (Ensemble Solina/Juno PolyBLEP + chorus BBD tri-phasé)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct VoiceState {
    sample_rate: f32,
    ph1: f32,
    ph2: f32,
    ph3: f32,
    ph_lfo: f32,
    // Phase-locked analog sub-octave sine (-1 oct, 34..100 Hz) pour assise profonde
    sub_ph: f32,
    freq_smooth: f32,
    env: f32,
    f_env: f32,
    prev_gate: f32,
    lp1: f32,
    lp2: f32,
    lp3: f32,
    lp4: f32,
    reese_lp_r1: f32,
    reese_lp_r2: f32,
    reese_post_l: f32,
    reese_post_r: f32,
    ph4: f32,
    // États dédiés moteurs acoustiques / organiques (8=Lute/Harp KS, 9=Hurdy/Pipe, 10=Rhodes/Wurli, 11=Analog Strings)
    ks_pos: usize,
    ks_lp: f32,
    ks_rng: u32,
    str_ph3: f32,
    ep_trem: f32,
    body_bp1: f32,
    body_lp1: f32,

    p0_color: f32,
    p1_filter: f32,
    p2_decay: f32,
    p3_gain: f32,
    s_p0: f32,
    s_p1: f32,
    s_p2: f32,
    s_p3: f32,

    energy: f32,
    tension: f32,
    morph: f32,
    engine: usize,
}

static mut STATE: VoiceState = VoiceState {
    sample_rate: 48_000.0,
    ph1: 0.0,
    ph2: 0.0,
    ph3: 0.0,
    ph_lfo: 0.0,
    sub_ph: 0.0,
    freq_smooth: 65.41,
    env: 0.0,
    f_env: 0.0,
    prev_gate: 0.0,
    lp1: 0.0,
    lp2: 0.0,
    lp3: 0.0,
    lp4: 0.0,
    reese_lp_r1: 0.0,
    reese_lp_r2: 0.0,
    reese_post_l: 0.0,
    reese_post_r: 0.0,
    ph4: 0.0,
    ks_pos: 0,
    ks_lp: 0.0,
    ks_rng: 0xCAFE_BABE,
    str_ph3: 0.31,
    ep_trem: 0.0,
    body_bp1: 0.0,
    body_lp1: 0.0,
    p0_color: 0.74,
    p1_filter: 0.62,
    p2_decay: 0.66,
    p3_gain: 0.96,
    s_p0: 0.74,
    s_p1: 0.62,
    s_p2: 0.66,
    s_p3: 0.96,
    energy: 0.85,
    tension: 0.50,
    morph: 0.48,
    engine: 5, // Bass House Wub prêt par défaut
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut KS_BUF: [f32; 1024] = [0.0; 1024];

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
fn poly_blep(t: f32, dt: f32) -> f32 {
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
            0 => st.p0_color = v,
            1 => st.p1_filter = v,
            2 => st.p2_decay = v,
            3 => st.p3_gain = v,
            4 => st.energy = v,
            6 => st.tension = v,
            7 => st.morph = v,
            8 => st.engine = ((v * 11.0 + 0.5) as usize).min(11),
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
        let sr = st.sample_rate;
        let engine = st.engine;
        let beat_hz = bpm.clamp(60.0, 220.0) / 60.0;

        for i in 0..n {
            st.s_p0 += (st.p0_color - st.s_p0) * 0.001;
            st.s_p1 += (st.p1_filter - st.s_p1) * 0.001;
            st.s_p2 += (st.p2_decay - st.s_p2) * 0.001;
            st.s_p3 += (st.p3_gain - st.s_p3) * 0.001;

            let gate = INPUT_BUF[i];
            let rising = gate > 0.5 && st.prev_gate <= 0.5;
            st.prev_gate = gate;

            let raw_hz = INPUT_BUF[DEFAULT_BLOCK_SIZE + i];
            let target_hz = if raw_hz > 20.0 {
                raw_hz.clamp(28.0, 880.0)
            } else {
                65.41
            };

            let glide_c = if engine == 11 {
                0.00035
            } else if engine == 1 || engine == 3 {
                0.0012 + (1.0 - st.s_p2) * 0.006
            } else {
                0.025
            };
            st.freq_smooth += (target_hz - st.freq_smooth) * glide_c;

            let mut stereo_r_override: Option<f32> = None;
            let sample = match engine {
                // ===== 0: ACID 303 (PolyBLEP Saw/Sq + Diode 3-pole Ladder + dedicated f_env) =====
                0 => {
                    if rising {
                        st.env = 1.0;
                        st.f_env = 1.0;
                    } else {
                        let dec = 0.9988 + st.s_p2 * 0.00105;
                        st.env *= dec;
                        let f_dec = 0.9968 + st.s_p2 * 0.0022;
                        st.f_env *= f_dec;
                    }
                    let dt = (st.freq_smooth / sr).clamp(0.0001, 0.45);
                    st.ph1 += dt;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let saw = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt);
                    let mut sq = if st.ph1 < 0.5 { 0.85 } else { -0.85 };
                    sq += poly_blep(st.ph1, dt) * 0.85;
                    sq -= poly_blep((st.ph1 + 0.5) % 1.0, dt) * 0.85;
                    let osc = saw * (1.0 - st.s_p0) + sq * st.s_p0;

                    let f_c = st.f_env * st.f_env;
                    let cut_hz = 135.0
                        + (st.s_p1 * 0.46 + f_c * 0.62 + st.energy * 0.22).clamp(0.0, 1.0) * 3400.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.012, 0.72);
                    let reso = (0.28 + st.tension * 0.34 + st.s_p1 * 0.14).clamp(0.0, 0.74);
                    let fb_raw = (osc - st.lp3 * reso * 2.65).clamp(-2.5, 2.5);
                    let fb = soft_sat(fb_raw + 0.12 * fb_raw * fb_raw);
                    st.lp1 += fc * (fb - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    st.lp3 += fc * (st.lp2 - st.lp3);
                    soft_sat(st.lp3 * 1.95) * st.env
                }

                // ===== 1: REESE DNB BASS (PolyBLEP Stereo Twin-Saw + Smooth 2-Pole Formant + Post-Sat Smoother) =====
                1 => {
                    let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                    let rate = if target_e > st.env { 0.012 } else { 0.0014 };
                    st.env += (target_e - st.env) * rate;

                    // Garde la fondamentale dans la vraie zone basse DnB (42..140 Hz)
                    let mut base_hz = st.freq_smooth;
                    while base_hz > 140.0 {
                        base_hz *= 0.5;
                    }
                    while base_hz < 42.0 {
                        base_hz *= 2.0;
                    }

                    // Sub sinus mono centré et tendu
                    st.ph1 += base_hz / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let sub = fast_sin(st.ph1 * TAU);

                    // Double saw PolyBLEP (zéro aliasing!) désaccordée à la fondamentale (zéro bourdonnement strident!)
                    let det = 0.005 + st.s_p0 * 0.011 + st.morph * 0.005;
                    let dt2 = (base_hz * (1.0 + det)) / sr;
                    let dt3 = (base_hz * (1.0 - det)) / sr;
                    st.ph2 += dt2;
                    st.ph3 += dt3;
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    let saw_l = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let saw_r = (st.ph3 * 2.0 - 1.0) - poly_blep(st.ph3, dt3);
                    let mix_l = saw_l * 0.65 + saw_r * 0.35;
                    let mix_r = saw_r * 0.65 + saw_l * 0.35;

                    // LFO lent stéréo déphasé (respiration organique rolling, jamais criard)
                    st.ph_lfo += (0.35 + st.tension * 1.1) / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let lfo_l = 0.5 + 0.5 * fast_sin(st.ph_lfo * TAU);
                    let lfo_r = 0.5 + 0.5 * fast_sin((st.ph_lfo + 0.18) * TAU);

                    // Fenêtre fréquentielle musicale (160..1080 Hz) : zéro fizz aigu 3-8 kHz!
                    let cut_l = 160.0
                        + (st.s_p1 * 0.55 + st.energy * 0.18 + lfo_l * 0.27).clamp(0.0, 1.0)
                            * 920.0;
                    let cut_r = 160.0
                        + (st.s_p1 * 0.55 + st.energy * 0.18 + lfo_r * 0.27).clamp(0.0, 1.0)
                            * 920.0;
                    let fc_l = (TAU * cut_l / sr).clamp(0.01, 0.34);
                    let fc_r = (TAU * cut_r / sr).clamp(0.01, 0.34);
                    let reso = (st.tension * 0.22 + st.s_p0 * 0.12).clamp(0.0, 0.34);

                    let fb_l = mix_l - soft_sat(st.lp2 * reso * 0.85);
                    st.lp1 += fc_l * (fb_l - st.lp1);
                    st.lp2 += fc_l * (st.lp1 - st.lp2);

                    let fb_r = mix_r - soft_sat(st.reese_lp_r2 * reso * 0.85);
                    st.reese_lp_r1 += fc_r * (fb_r - st.reese_lp_r1);
                    st.reese_lp_r2 += fc_r * (st.reese_lp_r1 - st.reese_lp_r2);

                    // Saturation chaude mid-bass + lisseur post-sat (~2.2 kHz)
                    let drv = 1.2 + st.s_p0 * 1.1;
                    let raw_l = soft_sat(st.lp2 * drv);
                    let raw_r = soft_sat(st.reese_lp_r2 * drv);
                    st.reese_post_l += (raw_l - st.reese_post_l) * 0.28;
                    st.reese_post_r += (raw_r - st.reese_post_r) * 0.28;

                    let mid_amt = 0.34 + st.s_p0 * 0.34;
                    let r_out = (sub * 0.78 + st.reese_post_r * mid_amt) * st.env;
                    stereo_r_override = Some(r_out);
                    (sub * 0.78 + st.reese_post_l * mid_amt) * st.env
                }

                // ===== 2: ARGENT / INDUS (Multiband Analog Chainsaw & Sub-Grind Synth) =====
                2 => {
                    let f = st.freq_smooth.clamp(38.0, 440.0);
                    if rising {
                        st.env = 1.0;
                        st.f_env = 1.0;
                    } else if gate < 0.22 {
                        st.env *= 0.992;
                        st.f_env *= 0.991;
                    } else {
                        st.env *= 0.9992 + st.s_p2 * 0.00055;
                        st.f_env *= 0.9965 + st.s_p2 * 0.0028;
                    }

                    // 1. Clean Mono Analog Sub (untouched by overdrive for tight club/industrial weight)
                    st.sub_ph += (f / sr).clamp(0.0001, 0.45);
                    if st.sub_ph >= 1.0 {
                        st.sub_ph -= 1.0;
                    }
                    let sub =
                        fast_sin(st.sub_ph * TAU) * 0.72 + fast_sin(st.sub_ph * TAU * 2.0) * 0.16;

                    // 2. Twin Detuned PolyBLEP Saw + PWM Sub-Square + Octave Harmonic Layer
                    let det = 0.004 + st.s_p0 * 0.008;
                    let dt1 = (f * (1.0 - det) / sr).clamp(0.0001, 0.45);
                    let dt2 = (f * (1.0 + det) / sr).clamp(0.0001, 0.45);
                    let dt3 = (f * 2.002 / sr).clamp(0.0001, 0.45);
                    st.ph1 += dt1;
                    st.ph2 += dt2;
                    st.ph3 += dt3;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    st.ph_lfo += (0.55 + st.tension * 1.1) / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let pw = 0.42 + fast_sin(st.ph_lfo * TAU) * 0.14;
                    let saw_l = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let saw_r = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let oct_saw = (st.ph3 * 2.0 - 1.0) - poly_blep(st.ph3, dt3);
                    let sq_base = if st.ph1 < pw { 1.0 } else { -1.0 };
                    let sq_sub = sq_base + poly_blep(st.ph1, dt1)
                        - poly_blep((st.ph1 + 1.0 - pw) % 1.0, dt1);

                    let raw_l = saw_l * 0.54 + saw_r * 0.14 + sq_sub * 0.24 + oct_saw * 0.18;
                    let raw_r = saw_r * 0.54 + saw_l * 0.14 + sq_sub * 0.24 + oct_saw * 0.18;

                    // 3. Percussive Resonant L/R 2-Pole Low-Pass Filters
                    let cut_hz =
                        (320.0 + st.s_p1 * 2400.0 + st.f_env * (1100.0 + st.s_p0 * 2400.0))
                            .clamp(180.0, 7200.0);
                    let fc = (TAU * cut_hz / sr).clamp(0.02, 0.62);
                    let reso = 0.24 + st.tension * 0.34;
                    let fb_l = (raw_l - st.lp2 * reso).clamp(-2.5, 2.5);
                    st.lp1 += fc * (fb_l - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    let fb_r = (raw_r - st.reese_lp_r2 * reso).clamp(-2.5, 2.5);
                    st.reese_lp_r1 += fc * (fb_r - st.reese_lp_r1);
                    st.reese_lp_r2 += fc * (st.reese_lp_r1 - st.reese_lp_r2);

                    // 4. Multiband Chainsaw Overdrive (> ~160 Hz split only, keeps sub clean)
                    let hp_c = (TAU * 160.0 / sr).clamp(0.008, 0.10);
                    st.lp3 += hp_c * (st.lp2 - st.lp3);
                    st.lp4 += hp_c * (st.reese_lp_r2 - st.lp4);
                    let hi_l = st.lp2 - st.lp3;
                    let hi_r = st.reese_lp_r2 - st.lp4;

                    let drv_g = 2.2 + st.s_p0 * 4.8;
                    let fold_g = 1.8 + st.s_p0 * 2.8;
                    let fold_w = 0.28 * st.s_p0;
                    let sat_l = soft_sat(hi_l * drv_g + 0.12) + fast_sin(hi_l * fold_g) * fold_w;
                    let sat_r = soft_sat(hi_r * drv_g + 0.12) + fast_sin(hi_r * fold_g) * fold_w;

                    // 5. Smooth dark rolloff (zero harsh fizz)
                    let post_hz = (2200.0 + st.s_p1 * 3200.0).clamp(1600.0, 6200.0);
                    let post_c = (TAU * post_hz / sr).clamp(0.15, 0.62);
                    st.reese_post_l += post_c * (sat_l - st.reese_post_l);
                    st.reese_post_r += post_c * (sat_r - st.reese_post_r);

                    let out_l = soft_sat(sub * 0.62 + st.reese_post_l * 0.56) * st.env;
                    let out_r = soft_sat(sub * 0.62 + st.reese_post_r * 0.56) * st.env;
                    stereo_r_override = Some(out_r);
                    out_l
                }

                // ===== 3: DYSTOPIC BRASS (Wide Stereo CS-80 / Prophet PolyBLEP) =====
                3 => {
                    let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                    let rate = if target_e > st.env { 0.0032 } else { 0.0006 };
                    st.env += (target_e - st.env) * rate;

                    st.ph_lfo += 0.22 / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let drift = fast_sin(st.ph_lfo * TAU) * 0.004;
                    let scoop = 1.0 - (1.0 - st.env) * 0.007;

                    let f = st.freq_smooth * 2.0 * (1.0 + drift) * scoop;
                    let det = 0.004 + st.s_p0 * 0.010;
                    let dt1 = (f / sr).clamp(0.0001, 0.45);
                    let dt2 = ((f * (1.0 + det)) / sr).clamp(0.0001, 0.45);
                    let dt3 = ((f * (1.0 - det)) / sr).clamp(0.0001, 0.45);
                    st.ph1 += dt1;
                    st.ph2 += dt2;
                    st.ph3 += dt3;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    let osc1 = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let osc2 = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let osc3 = (st.ph3 * 2.0 - 1.0) - poly_blep(st.ph3, dt3);
                    let raw_l = osc1 * 0.36 + osc2 * 0.48 + osc3 * 0.16;
                    let raw_r = osc1 * 0.36 + osc3 * 0.48 + osc2 * 0.16;
                    let cut_hz = 180.0 + (st.s_p1 * 0.45 + st.env * 0.55).clamp(0.0, 1.0) * 1850.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.01, 0.55);
                    st.lp1 += fc * (raw_l - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    st.reese_lp_r1 += fc * (raw_r - st.reese_lp_r1);
                    st.reese_lp_r2 += fc * (st.reese_lp_r1 - st.reese_lp_r2);
                    stereo_r_override = Some(soft_sat(st.reese_lp_r2 * 1.62) * st.env);
                    soft_sat(st.lp2 * 1.62) * st.env
                }

                // ===== 4: FM PLUCK / BELL (silky warm low-passed FM) =====
                4 => {
                    if rising {
                        st.env = 1.0;
                    } else {
                        st.env *= 0.99945 + st.s_p2 * 0.00045;
                    }
                    let f = st.freq_smooth * 2.0;
                    let mod_ratio = 2.0 + (st.s_p0 * 3.0) as u32 as f32;
                    st.ph1 += f / sr;
                    st.ph2 += (f * mod_ratio) / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }

                    let env2 = st.env * st.env;
                    let fm_index = (0.20 + st.s_p1 * 1.65) * env2;
                    let m = fast_sin(st.ph2 * TAU) * fm_index;
                    let carrier = fast_sin(st.ph1 * TAU + m);
                    let raw = carrier * 0.72 + fast_sin(st.ph1 * TAU) * 0.28;
                    let cut_hz = 420.0 + (st.s_p1 * 0.75 + st.env * 0.25).clamp(0.0, 1.0) * 3200.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.015, 0.52);
                    st.lp1 += fc * (raw - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    soft_sat(st.lp2 * 1.12) * st.env * 0.90
                }

                // ===== 5: BASS HOUSE WUB / DIRTY FM GROWL (Sub Sinus mono + FM harmonique + PolyBLEP Saw + Smooth LP) =====
                5 => {
                    if rising {
                        st.env = 1.0;
                        st.ph_lfo = 0.0; // Bounce rythmique verrouillé sur chaque note
                    } else {
                        let dec = 0.9991 + st.s_p2 * 0.0007;
                        st.env *= dec;
                    }

                    // Fondamentale verrouillée dans la vraie zone basse club (42..120 Hz)
                    let mut base_hz = st.freq_smooth;
                    while base_hz > 120.0 {
                        base_hz *= 0.5;
                    }
                    while base_hz < 42.0 {
                        base_hz *= 2.0;
                    }

                    let wub_mul = if st.morph > 0.68 {
                        4.0
                    } else if st.morph > 0.35 {
                        3.0 // Triolets rebondissants Bass House !
                    } else {
                        2.0
                    };
                    st.ph_lfo += (beat_hz * wub_mul) / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let wub = 0.5 - 0.5 * fast_sin(st.ph_lfo * TAU);

                    // Pitch-drop élastique court (~35 ms) sur l'attaque ("rubber bounce")
                    let e2 = st.env * st.env;
                    let e4 = e2 * e2;
                    let mid_hz =
                        (base_hz * (1.0 + e4 * (0.12 + st.s_p0 * 0.14))).clamp(45.0, 220.0);

                    // Sub sinus mono centré et rond
                    st.ph1 += base_hz / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    let sub = fast_sin(st.ph1 * TAU);

                    // FM à ratio entier harmonique (1x ou 2x, zéro ratio inharmonique 2.5x criard!)
                    // + saw PolyBLEP pour du corps analogique chaud
                    let mod_ratio = if st.s_p0 > 0.65 { 2.0 } else { 1.0 };
                    let dt2 = mid_hz / sr;
                    st.ph2 += dt2;
                    st.ph3 += (mid_hz * mod_ratio) / sr;
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    let fm_depth = (0.55 + st.s_p0 * 1.75) * (0.28 + wub * 0.72) * st.env;
                    let mod_sig = fast_sin(st.ph3 * TAU) * fm_depth;
                    let fm_carrier = fast_sin(st.ph2 * TAU + mod_sig);
                    let saw = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let body = fm_carrier * 0.55 + saw * 0.45;

                    // Filtre 2 pôles chaud dans la vraie fenêtre Bass House (120..1250 Hz, zéro fizz aigu)
                    let cut_hz = 120.0
                        + (st.s_p1 * 0.40 + wub * 0.42 + st.energy * 0.18).clamp(0.0, 1.0) * 1130.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.012, 0.36);
                    let reso = (0.16 + st.tension * 0.22).clamp(0.0, 0.38);
                    let fb = body - soft_sat(st.lp2 * reso * 0.90);
                    st.lp1 += fc * (fb - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);

                    // Saturation chaude unique + lisseur post-sat (~2.4 kHz)
                    let growl = soft_sat(st.lp2 * (1.35 + st.s_p0 * 0.75));
                    st.reese_post_l += (growl - st.reese_post_l) * 0.30;

                    soft_sat(
                        (sub * 0.80 + st.reese_post_l * (0.50 + st.s_p0 * 0.26))
                            * (0.20 + 0.80 * st.env),
                    )
                }

                // ===== 6: MOOG LADDER (Minimoog Model D 3-Osc PolyBLEP + CP3 Overdrive + 24dB Ladder + Filter Contour) =====
                6 => {
                    if rising {
                        st.env = 1.0;
                        st.f_env = 1.0;
                    } else if gate > 0.5 {
                        let dec = 0.99945 + st.s_p2 * 0.00042;
                        st.env = (st.env * dec).max(0.42);
                        let f_dec = 0.9980 + st.s_p2 * 0.0014;
                        st.f_env *= f_dec;
                    } else {
                        st.env *= 0.9982 + st.s_p2 * 0.0014;
                        st.f_env *= 0.9974;
                    }

                    // Légère dérive analogique chaude (0.18 Hz) + glide onctueux Minimoog
                    st.ph_lfo += 0.18 / sr;
                    if st.ph_lfo >= 1.0 {
                        st.ph_lfo -= 1.0;
                    }
                    let drift = fast_sin(st.ph_lfo * TAU) * 0.0018;

                    let f1 = (st.freq_smooth * (1.0 + drift)).clamp(28.0, 960.0);
                    let f2 = f1 * (1.0055 + st.morph * 0.009); // Osc 2 fat detuned saw
                    let f3 = (f1 * 0.5).clamp(24.0, 480.0); // Osc 3 sub-octave square/triangle

                    let dt1 = f1 / sr;
                    let dt2 = f2 / sr;
                    let dt3 = f3 / sr;
                    st.ph1 += dt1;
                    st.ph2 += dt2;
                    st.ph3 += dt3;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }

                    // Oscillateurs PolyBLEP (zéro aliasing métallique)
                    let osc1 = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let osc2 = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let mut osc3 = if st.ph3 < 0.5 { 1.0 } else { -1.0 };
                    osc3 += poly_blep(st.ph3, dt3);
                    osc3 -= poly_blep((st.ph3 + 0.5) % 1.0, dt3);

                    // Mixeur CP3 Minimoog à saturation asymétrique chaude (harmoniques paires analogiques!)
                    let drive = 1.15 + st.s_p0 * 2.65;
                    let sum_osc = osc1 * 0.44 + osc2 * 0.38 + osc3 * (0.34 + st.s_p0 * 0.36);
                    let mix = soft_sat((sum_osc + 0.14 * sum_osc * sum_osc) * drive);

                    // Vrai Filtre Transistor Ladder 4-pôles (24 dB/oct) avec Contour Filtre dédié (slap "BWAOW" Moog!)
                    let env_contour = st.f_env * st.f_env;
                    let cut_hz = 68.0
                        + (st.s_p1 * 0.44 + env_contour * 0.62 + st.energy * 0.18).clamp(0.0, 1.0)
                            * 4200.0;
                    let g = (TAU * cut_hz / sr).clamp(0.008, 0.72);
                    let k_res = (st.tension * 1.85 + st.s_p0 * 0.45).clamp(0.0, 2.35);

                    let fb_in = soft_sat(mix - k_res * st.lp4);
                    st.lp1 += g * (fb_in - st.lp1);
                    st.lp2 += g * (st.lp1 - st.lp2);
                    st.lp3 += g * (st.lp2 - st.lp3);
                    st.lp4 += g * (st.lp3 - st.lp4);

                    soft_sat(st.lp4 * 1.55) * st.env
                }

                // ===== 7: FM-1 MINI (4-Operator Warm DX/FM-1 Synth + Cathedral Organ) =====
                7 => {
                    let algo = ((st.s_p0 * 3.99) as usize).min(3);
                    if algo == 2 {
                        // Smooth sustaining organ envelope when gate is held
                        let target_e = if gate > 0.5 { 1.0 } else { 0.0 };
                        let rate = if gate > 0.5 {
                            0.0022
                        } else {
                            0.00035 + (1.0 - st.s_p2) * 0.0010
                        };
                        st.env += (target_e - st.env) * rate;
                    } else if rising {
                        st.env = 1.0;
                    } else {
                        let dec = 0.9989 + st.s_p2 * 0.00095;
                        st.env *= dec;
                    }

                    let f = (st.freq_smooth * 2.0).clamp(40.0, 1200.0);
                    let (r1, r2, r3, r4) = match algo {
                        0 => (1.0, 1.0, 1.0, 7.0), // Algo 1 : Warm Electric Piano / Bell (DX / FM-1)
                        1 => (0.5, 1.0, 2.0, 3.0), // Algo 2 : Solid FM Bass (4-op cascade)
                        2 => (0.5, 1.0, 2.0, 3.0), // Algo 3 : Warm FM Cathedral Organ / Pad
                        _ => (1.0, 2.0, 3.0, 4.0), // Algo 4 : Soft Glassy Pluck / Koto
                    };

                    st.ph1 += (f * r1) / sr;
                    st.ph2 += (f * r2) / sr;
                    st.ph3 += (f * r3) / sr;
                    st.ph4 += (f * r4) / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    if st.ph4 >= 1.0 {
                        st.ph4 -= 1.0;
                    }

                    let env2 = st.env * st.env;
                    let idx = (0.18 + st.s_p1 * 1.55 + st.energy * 0.35) * env2;
                    let idx_fast = idx * st.env;

                    let sig = match algo {
                        0 => {
                            // (Op4 -> Op3) soft tine + (Op2 -> Op1) warm body
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 0.42;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * 0.32;
                            let op2 = fast_sin(st.ph2 * TAU) * idx * 0.72;
                            let op1 = fast_sin(st.ph1 * TAU + op2) * 0.74;
                            op1 + op3
                        }
                        1 => {
                            // Cascade 4-op Solid FM Bass
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 0.65;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * idx * 0.75;
                            let op2 = fast_sin(st.ph2 * TAU + op3) * idx * 0.72;
                            fast_sin(st.ph1 * TAU + op2)
                        }
                        2 => {
                            // Warm Cathedral Organ drawbars (16', 8', 4', 2-2/3' with gentle FM breath)
                            let m = fast_sin(st.ph4 * TAU) * idx * 0.22;
                            fast_sin(st.ph1 * TAU) * 0.42
                                + fast_sin(st.ph2 * TAU) * 0.36
                                + fast_sin(st.ph3 * TAU + m) * 0.22
                                + fast_sin(st.ph4 * TAU) * 0.12
                        }
                        _ => {
                            // Soft Glassy Pluck / Koto
                            let op4 = fast_sin(st.ph4 * TAU) * idx_fast * 0.90;
                            let op3 = fast_sin(st.ph3 * TAU + op4) * idx_fast * 0.65;
                            let op2 = fast_sin(st.ph2 * TAU) * idx * 0.45;
                            fast_sin(st.ph1 * TAU + op3 + op2)
                        }
                    };

                    // Warm 2-pole low-pass smoothing (eliminates harsh upper FM aliasing)
                    let cut_hz = 380.0 + (st.s_p1 * 0.72 + st.env * 0.28).clamp(0.0, 1.0) * 3400.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.015, 0.54);
                    st.lp1 += fc * (sig - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    soft_sat(st.lp2 * 1.18) * st.env
                }

                // ===== 8: LUTE / HARP (Karplus-Strong physical-modeling plucked string) =====
                8 => {
                    let mut f = st.freq_smooth;
                    while f < 146.83 {
                        f *= 2.0;
                    }
                    while f > 620.0 {
                        f *= 0.5;
                    }
                    let delay_len = (sr / f).clamp(32.0, 1000.0);
                    if rising {
                        st.env = 1.0;
                        st.ks_lp = 0.0;
                        let init_n = (delay_len as usize).clamp(32, 1020);
                        let pluck_off = (init_n / 5).max(3);
                        let mut prev_x = 0.0f32;
                        let mut sum_dc = 0.0f32;
                        for k in 1..=init_n {
                            let mut x = st.ks_rng;
                            x ^= x << 13;
                            x ^= x >> 17;
                            x ^= x << 5;
                            st.ks_rng = x;
                            let wn = ((x as i32) as f32) * (1.0 / 2_147_483_648.0);
                            // Band-shaped plectrum burst blended with warm triangle string shape
                            prev_x += (wn - prev_x) * (0.24 + st.s_p1 * 0.48);
                            let ph = (k - 1) as f32 / init_n as f32;
                            let tri = if ph < 0.5 {
                                ph * 4.0 - 1.0
                            } else {
                                3.0 - ph * 4.0
                            };
                            let sample = (prev_x * 0.68 + tri * 0.32).clamp(-1.0, 1.0);
                            // Write backwards so ks_pos - delay_len reads the fresh pluck immediately
                            let dst = (st.ks_pos + 1024 - k) & 1023;
                            KS_BUF[dst] = sample;
                            sum_dc += sample;
                        }
                        let dc = sum_dc / (init_n as f32);
                        // Remove DC offset and apply Jaffe-Smith pluck-position comb (~20% from bridge)
                        for k in 1..=init_n {
                            let idx = (st.ks_pos + 1024 - k) & 1023;
                            KS_BUF[idx] -= dc;
                        }
                        for k in 1..=(init_n.saturating_sub(pluck_off)) {
                            let idx = (st.ks_pos + 1024 - k) & 1023;
                            let ref_idx = (st.ks_pos + 1024 - (k + pluck_off)) & 1023;
                            let c = (KS_BUF[idx] - 0.55 * KS_BUF[ref_idx]).clamp(-1.0, 1.0);
                            KS_BUF[idx] = c;
                        }
                    } else {
                        st.env *= 0.99972 + st.s_p2 * 0.00022;
                    }

                    let mut rpos_f = st.ks_pos as f32 - delay_len;
                    while rpos_f < 0.0 {
                        rpos_f += 1024.0;
                    }
                    while rpos_f >= 1024.0 {
                        rpos_f -= 1024.0;
                    }
                    let ri0 = rpos_f as usize & 1023;
                    let ri1 = (ri0 + 1) & 1023;
                    let frac = rpos_f - (rpos_f as usize as f32);
                    let delayed = KS_BUF[ri0] + (KS_BUF[ri1] - KS_BUF[ri0]) * frac;
                    let damp = (0.990 + st.s_p2 * 0.0082).clamp(0.96, 0.9982);
                    let bright = 0.30 + st.s_p1 * 0.44;
                    st.ks_lp += (delayed - st.ks_lp) * bright;
                    let next_s = ((st.ks_lp + delayed) * 0.5 * damp).clamp(-1.1, 1.1);
                    KS_BUF[st.ks_pos & 1023] = next_s;
                    st.ks_pos = (st.ks_pos + 1) & 1023;

                    // Wooden lute body resonance (220 Hz air cavity + subtle top-plate warmth)
                    let f_body = (TAU * 220.0 / sr).clamp(0.01, 0.24);
                    let hp_b = next_s - st.body_lp1 - 0.54 * st.body_bp1;
                    st.body_bp1 = (st.body_bp1 + f_body * hp_b).clamp(-2.0, 2.0);
                    st.body_lp1 = (st.body_lp1 + f_body * st.body_bp1).clamp(-2.0, 2.0);
                    let body = (st.body_bp1 * 0.72 + st.body_lp1 * 0.28) * (0.30 + st.s_p0 * 0.45);

                    soft_sat((next_s * 0.95 + body) * 1.25) * (0.32 + st.env * 0.68)
                }

                // ===== 9: HURDY-GURDY / CELTIC PIPE / TAGELHARPA =====
                9 => {
                    let mut f = st.freq_smooth;
                    while f < 146.83 {
                        f *= 2.0;
                    }
                    while f > 587.33 {
                        f *= 0.5;
                    }
                    let target_env = if gate > 0.5 { 1.0 } else { 0.0 };
                    let env_rate = if gate > 0.5 {
                        0.0018
                    } else {
                        0.00045 + (1.0 - st.s_p2) * 0.0010
                    };
                    st.env += (target_env - st.env) * env_rate;
                    st.ep_trem += 4.8 / sr;
                    if st.ep_trem >= 1.0 {
                        st.ep_trem -= 1.0;
                    }
                    let vib = 1.0 + fast_sin(st.ep_trem * TAU) * (0.0055 * st.env);
                    let dt1 = ((f * vib) / sr).clamp(0.0001, 0.45);
                    let dt2 = ((f * 0.5) / sr).clamp(0.0001, 0.45);
                    let dt3 = ((f * 0.7491) / sr).clamp(0.0001, 0.45);
                    st.ph1 += dt1;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    // Open-5th PolyBLEP bourdon strings / wheel drone
                    st.ph2 += dt2;
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    st.ph3 += dt3;
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    let chanter = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let bourdon_lo = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let bourdon_5th = (st.ph3 * 2.0 - 1.0) - poly_blep(st.ph3, dt3);
                    let drone_b =
                        (bourdon_lo * 0.56 + bourdon_5th * 0.44) * (0.16 + st.s_p0 * 0.36);

                    // Subtle filtered rosin bow-hair grit
                    let mut x = st.ks_rng;
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    st.ks_rng = x;
                    let wn = ((x as i32) as f32) * (1.0 / 2_147_483_648.0);
                    st.ks_lp += (wn - st.ks_lp) * 0.16;
                    let bow_grit = st.ks_lp * 0.06 * st.env;

                    let raw = chanter * 0.75 + drone_b + bow_grit;

                    // Warm wooden double-formant SVF (~520..1470 Hz)
                    let form_hz = 520.0 + st.s_p1 * 950.0;
                    let f_fm = (TAU * form_hz / sr).clamp(0.03, 0.48);
                    let hp_f = raw - st.body_lp1 - 0.56 * st.body_bp1;
                    st.body_bp1 = (st.body_bp1 + f_fm * hp_f).clamp(-2.5, 2.5);
                    st.body_lp1 = (st.body_lp1 + f_fm * st.body_bp1).clamp(-2.5, 2.5);
                    let reed = st.body_lp1 * 0.70 + st.body_bp1 * 0.34;
                    soft_sat(reed * 1.28) * st.env
                }

                // ===== 10: RHODES / WURLI (Fender Suitcase Mk I + felt hammer + stereo autopan) =====
                10 => {
                    let mut f = st.freq_smooth;
                    while f < 130.81 {
                        f *= 2.0;
                    }
                    while f > 523.25 {
                        f *= 0.5;
                    }
                    if rising {
                        st.env = 1.0;
                        st.f_env = 1.0;
                    } else {
                        st.env *= 0.99958 + st.s_p2 * 0.00036;
                        st.f_env *= 0.9982;
                    }
                    st.ph1 += f / sr;
                    st.ph2 += (f * 2.0) / sr;
                    st.ph3 += (f * 7.012) / sr; // Slightly detuned crystalline tine overtone
                    st.ep_trem += 3.8 / sr;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.ph3 >= 1.0 {
                        st.ph3 -= 1.0;
                    }
                    if st.ep_trem >= 1.0 {
                        st.ep_trem -= 1.0;
                    }

                    // Short felt-hammer thump on attack
                    let mut x = st.ks_rng;
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    st.ks_rng = x;
                    let wn = ((x as i32) as f32) * (1.0 / 2_147_483_648.0);
                    st.ks_lp += (wn - st.ks_lp) * 0.14;
                    let f2 = st.f_env * st.f_env;
                    let hammer = st.ks_lp * (f2 * f2) * 0.22;

                    let tine = fast_sin(st.ph3 * TAU) * f2 * (0.14 + st.s_p1 * 0.28);
                    let body = fast_sin(st.ph1 * TAU)
                        + fast_sin(st.ph2 * TAU) * (0.14 + st.s_p0 * 0.22)
                        + fast_sin(st.ph1 * TAU * 3.0) * (0.08 * st.s_p0);
                    let pre = (body + tine + hammer) * (1.0 + st.s_p0 * 0.72);
                    let warm = soft_sat(pre + 0.10 * pre * pre) * st.env;
                    // True Suitcase stereo autopan
                    let lfo_p = fast_sin(st.ep_trem * TAU);
                    let pan_l = 0.89 + 0.11 * lfo_p;
                    let pan_r = 0.89 - 0.11 * lfo_p;
                    stereo_r_override = Some(warm * pan_r);
                    warm * pan_l
                }

                // ===== 11: ANALOG STRINGS (PolyBLEP Solina / Juno-60 Ensemble + Cello sub) =====
                11 => {
                    let mut f = st.freq_smooth;
                    while f < 110.0 {
                        f *= 2.0;
                    }
                    while f > 440.0 {
                        f *= 0.5;
                    }
                    let target_env = if gate > 0.5 { 1.0 } else { 0.0 };
                    let rate = if gate > 0.5 {
                        0.000045 + (1.0 - st.s_p2) * 0.00025
                    } else {
                        0.000025 + (1.0 - st.s_p2) * 0.00012
                    };
                    st.env += (target_env - st.env) * rate;
                    st.ep_trem += 0.62 / sr;
                    if st.ep_trem >= 1.0 {
                        st.ep_trem -= 1.0;
                    }
                    let v_amt = 0.0028 + st.s_p0 * 0.0038;
                    let v1 = fast_sin(st.ep_trem * TAU) * v_amt;
                    let v2 = fast_sin((st.ep_trem + 0.333) * TAU) * v_amt;
                    let v3 = fast_sin((st.ep_trem + 0.667) * TAU) * v_amt;
                    let dt1 = ((f * (1.0 + v1)) / sr).clamp(0.0001, 0.45);
                    let dt2 = ((f * (1.0046 + v2)) / sr).clamp(0.0001, 0.45);
                    let dt3 = ((f * (0.9954 + v3)) / sr).clamp(0.0001, 0.45);
                    st.ph1 += dt1;
                    st.ph2 += dt2;
                    st.str_ph3 += dt3;
                    if st.ph1 >= 1.0 {
                        st.ph1 -= 1.0;
                    }
                    if st.ph2 >= 1.0 {
                        st.ph2 -= 1.0;
                    }
                    if st.str_ph3 >= 1.0 {
                        st.str_ph3 -= 1.0;
                    }

                    let s1 = (st.ph1 * 2.0 - 1.0) - poly_blep(st.ph1, dt1);
                    let s2 = (st.ph2 * 2.0 - 1.0) - poly_blep(st.ph2, dt2);
                    let s3 = (st.str_ph3 * 2.0 - 1.0) - poly_blep(st.str_ph3, dt3);
                    let cello = fast_sin(st.sub_ph * TAU) * 0.24;
                    let mix_l = (s1 * 0.36 + s2 * 0.44 + s3 * 0.20) * 0.80 + cello;
                    let mix_r = (s1 * 0.36 + s3 * 0.44 + s2 * 0.20) * 0.80 + cello;
                    let cut_hz = 340.0 + st.s_p1 * 3400.0;
                    let fc = (TAU * cut_hz / sr).clamp(0.015, 0.52);
                    st.lp1 += fc * (mix_l - st.lp1);
                    st.lp2 += fc * (st.lp1 - st.lp2);
                    st.reese_lp_r1 += fc * (mix_r - st.reese_lp_r1);
                    st.reese_lp_r2 += fc * (st.reese_lp_r1 - st.reese_lp_r2);
                    stereo_r_override = Some(soft_sat(st.reese_lp_r2 * 1.12) * st.env);
                    soft_sat(st.lp2 * 1.12) * st.env
                }
                _ => 0.0,
            };

            // Sous-oscillateur sinusoïdal analogique (-1 octave, 34..105 Hz) pour une vraie profondeur sub
            let mut sub_hz = st.freq_smooth * 0.5;
            while sub_hz > 105.0 {
                sub_hz *= 0.5;
            }
            if sub_hz < 34.0 {
                sub_hz *= 2.0;
            }
            st.sub_ph += sub_hz / sr;
            if st.sub_ph >= 1.0 {
                st.sub_ph -= 1.0;
            }
            let sub_weight = match engine {
                6 => 0.42,         // Moog Ladder : sub massif
                0 | 3 | 7 => 0.30, // Acid 303, Dystopic Brass, FM-1
                1 | 5 => 0.18, // Reese & Bass House Wub : possèdent déjà leur sub sinus mono dédié
                2 | 8 => 0.0, // Argent / Indus (own clean mono sub) & Lute/Harp KS: zéro boue sub synthé!
                9 => 0.12,    // Hurdy / Pipe : léger bourdon grave
                10 => 0.16,   // Rhodes / Wurli
                11 => 0.22,   // Analog Strings
                _ => 0.20,    // FM Pluck : assise contrôlée
            };
            let sub_sig = fast_sin(st.sub_ph * TAU) * st.env * sub_weight;

            // Calibrage mastering inter-moteurs (RMS homogène ~ -11..-8 dBFS + Crest Factor punchy)
            let engine_trim = match engine {
                1 => 0.58,  // Reese Bass (très dense)
                2 => 0.86,  // Argent / Indus Multiband Chainsaw Synth
                5 => 0.68,  // Bass House Wub
                3 => 0.78,  // Dystopic Brass
                8 => 1.08,  // Lute / Harp (KS) acoustic pluck
                9 => 0.84,  // Hurdy / Pipe
                10 => 0.96, // Rhodes / Wurli
                11 => 0.88, // Analog Strings
                _ => 0.92,  // Acid 303, FM Pluck, Moog Ladder, FM-1
            };
            let out_l = soft_sat((sample + sub_sig) * st.s_p3 * engine_trim);
            let out_r = if let Some(sr_v) = stereo_r_override {
                soft_sat((sr_v + sub_sig) * st.s_p3 * engine_trim)
            } else {
                out_l
            };
            OUTPUT_BUF[i] = out_l;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = out_r;
        }
    }
}
