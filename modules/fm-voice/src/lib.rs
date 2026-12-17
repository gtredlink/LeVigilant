#![no_std]

//! Module WASM `fm-voice` v2 (ABI v2) : synthé multi-voix chaud (Acid 303 / Pluck FM / Deep Sub)
//! avec filtre passe-bas résonant dédié et enveloppe de coupure.
//!
//! Entrées planaires :
//! - ch0 : Gate (front montant déclenche l'enveloppe)
//! - ch1 : Pitch CV [0.0..1.0] (harmonisé sur la progression d'accords)
//! - ch2 : Accent / Mod CV [0.0..1.0]
//!
//! Paramètres :
//! - P0 : VOICE (morph continu : 0.0 = Acid 303 Saw, 0.5 = Pluck FM cristallin, 1.0 = Deep Sub/Fold)
//! - P1 : FILTER (coupure & enveloppe filtre)
//! - P2 : DECAY (durée de note)
//! - P3 : GAIN (niveau de sortie)

use core::f32::consts::{PI, TAU};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct FmState {
    sample_rate: f32,
    car_phase: f32,
    mod_phase: f32,
    env: f32,
    flt_env: f32,
    prev_gate: f32,
    target_freq: f32,
    freq_hz: f32,
    // Filtre passe-bas résonant 2 pôles intégré (son analogique chaud)
    lp: f32,
    bp: f32,

    voice_mode: f32,
    filter: f32,
    decay: f32,
    gain: f32,
    macro_energy: f32,
    macro_tension: f32,
    macro_morph: f32,
}

static mut STATE: FmState = FmState {
    sample_rate: 48_000.0,
    car_phase: 0.0,
    mod_phase: 0.0,
    env: 0.0,
    flt_env: 0.0,
    prev_gate: 0.0,
    target_freq: 65.41,
    freq_hz: 65.41,
    lp: 0.0,
    bp: 0.0,
    voice_mode: 0.25,
    filter: 0.52,
    decay: 0.52,
    gain: 0.68,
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
        st.car_phase = 0.0;
        st.mod_phase = 0.0;
        st.env = 0.0;
        st.flt_env = 0.0;
        st.lp = 0.0;
        st.bp = 0.0;
        st.prev_gate = 0.0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.voice_mode = v,
            1 => st.filter = v,
            2 => st.decay = v,
            3 => st.gain = v,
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
pub extern "C" fn lv_process(block_size: u32, _sample_pos: u64, _bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        let sr = st.sample_rate;
        let amp_dec = 0.9982 + st.decay * 0.00165;
        let flt_dec = 0.9965 + st.decay * 0.0025;
        let voice = (st.voice_mode + st.macro_morph * 0.35).clamp(0.0, 1.0);
        let base_cut = (st.filter * 0.55 + st.macro_energy * 0.25).clamp(0.06, 0.82);
        let q = (0.72 - st.macro_tension * 0.42).clamp(0.22, 0.78);
        let gain = st.gain;

        for i in 0..n {
            let gate = INPUT_BUF[i];
            let pitch_cv = INPUT_BUF[DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);
            let accent = INPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i].clamp(0.0, 1.0);

            if gate > 0.5 && st.prev_gate <= 0.5 {
                st.env = 1.0;
                st.flt_env = 0.7 + 0.3 * accent;
                // C2 (65.41 Hz) .. C5 : registre chaud basse/lead
                st.target_freq = 65.41 * fast_pow2(pitch_cv * 3.0);
            }
            st.prev_gate = gate;

            // Léger portamento analogique (glide doux)
            st.freq_hz += (st.target_freq - st.freq_hz) * 0.015;

            let car_inc = TAU * st.freq_hz / sr;
            let mod_inc = car_inc * 2.0; // ratio harmonique musical (octave)

            // 3 moteurs timbraux morphables :
            // 1) Acid Saw + Sub-Square (chaud)
            let saw = (st.car_phase / PI) - 1.0;
            let sub = if st.car_phase < PI { 0.45 } else { -0.45 };
            let saw2 = ((st.car_phase * 1.008) % TAU) / PI - 1.0;
            let shimmer = fast_sin(st.car_phase * 2.0) * 0.25;
            let acid_sig = saw * 0.45 + saw2 * 0.40 + sub * 0.30 + shimmer;

            // 2) Pluck FM harmonique cristallin
            let fm_mod = fast_sin(st.mod_phase) * (2.6 * st.flt_env * (0.4 + 0.6 * accent));
            let fm_sig = fast_sin(st.car_phase + fm_mod);

            // 3) Deep Sub / Wavefold
            let fold_sig = fast_sin(fast_sin(st.car_phase) * (1.8 + st.flt_env * 2.2));

            let raw_osc = if voice < 0.5 {
                let t = voice * 2.0;
                acid_sig * (1.0 - t) + fm_sig * t
            } else {
                let t = (voice - 0.5) * 2.0;
                fm_sig * (1.0 - t) + fold_sig * t
            };

            // Filtre passe-bas résonant interne piloté par enveloppe de coupure
            let cut = (base_cut + st.flt_env * 0.52).clamp(0.05, 0.90);
            let f = (cut * cut * 0.80).clamp(0.01, 0.74);
            let hp = raw_osc - st.lp - q * st.bp;
            st.bp = (st.bp + f * hp).clamp(-2.5, 2.5);
            st.lp = (st.lp + f * st.bp).clamp(-2.5, 2.5);

            OUTPUT_BUF[i] = soft_clip(st.lp * st.env * gain * 1.45);

            st.env *= amp_dec;
            st.flt_env *= flt_dec;
            st.car_phase += car_inc;
            if st.car_phase >= TAU {
                st.car_phase -= TAU;
            }
            st.mod_phase += mod_inc;
            if st.mod_phase >= TAU {
                st.mod_phase -= TAU;
            }
        }
    }
}
