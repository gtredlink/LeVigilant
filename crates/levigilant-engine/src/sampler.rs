//! Real-time safe 4-slot stereo WAV Sampler (zero allocations on the audio thread).
//!
//! WAV files are decoded on the UI/control thread into `SampleBuffer` (interleaved or planar f32)
//! and sent to `RealtimeCore` via `AudioCommand::LoadSample`. Replaced buffers are sent back
//! through a trash channel so no `Drop` ever occurs on the audio thread.

use std::fs;
use std::path::Path;

pub const MAX_SAMPLE_SLOTS: usize = 4;

/// Decoded stereo audio sample ready for lock-free RT playback.
#[derive(Clone, Debug)]
pub struct SampleBuffer {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
}

impl SampleBuffer {
    pub fn len(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Decodes a standard RIFF/WAVE file (PCM 16-bit, PCM 24-bit, or IEEE Float 32-bit, mono/stereo),
/// trims leading silence (up to 80 ms, keeping 2 ms lead-in) and auto-normalizes quiet acoustic
/// recordings to -0.5 dBFS for full studio headroom.
pub fn decode_wav_file(path: &Path) -> Result<SampleBuffer, String> {
    let bytes = fs::read(path).map_err(|e| format!("read error: {e}"))?;
    let mut buf = decode_wav_bytes(&bytes)?;
    let mut peak = 0.0f32;
    for (&l, &r) in buf.left.iter().zip(buf.right.iter()) {
        peak = peak.max(l.abs()).max(r.abs());
    }
    if peak > 0.0005 {
        let thr = peak * 0.04;
        let max_trim = ((buf.sample_rate as f32) * 0.08) as usize;
        let lead_in = ((buf.sample_rate as f32) * 0.002) as usize;
        if let Some(first_idx) = buf
            .left
            .iter()
            .zip(buf.right.iter())
            .position(|(&l, &r)| l.abs() >= thr || r.abs() >= thr)
        {
            let trim = first_idx.saturating_sub(lead_in).min(max_trim);
            if trim > 0 && trim < buf.len() {
                buf.left.drain(0..trim);
                buf.right.drain(0..trim);
            }
        }
        if peak < 0.92 {
            let norm = 0.94 / peak;
            for (l, r) in buf.left.iter_mut().zip(buf.right.iter_mut()) {
                *l = (*l * norm).clamp(-1.0, 1.0);
                *r = (*r * norm).clamp(-1.0, 1.0);
            }
        }
    }
    Ok(buf)
}

/// Decodes WAV bytes from memory (unit-testable without disk I/O).
pub fn decode_wav_bytes(data: &[u8]) -> Result<SampleBuffer, String> {
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".to_string());
    }

    let mut pos = 12usize;
    let mut audio_fmt = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 48_000u32;
    let mut bits_per_sample = 0u16;
    let mut pcm_slice: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        let body_start = pos + 8;
        let body_end = (body_start + size).min(data.len());

        if id == b"fmt " && body_end >= body_start + 16 {
            audio_fmt = u16::from_le_bytes([data[body_start], data[body_start + 1]]);
            channels = u16::from_le_bytes([data[body_start + 2], data[body_start + 3]]);
            sample_rate = u32::from_le_bytes([
                data[body_start + 4],
                data[body_start + 5],
                data[body_start + 6],
                data[body_start + 7],
            ]);
            bits_per_sample = u16::from_le_bytes([data[body_start + 14], data[body_start + 15]]);
        } else if id == b"data" {
            pcm_slice = Some(&data[body_start..body_end]);
            break;
        }

        pos = body_start + size + (size & 1);
    }

    let pcm = pcm_slice.ok_or_else(|| "Missing WAV 'data' chunk".to_string())?;
    if channels == 0 || channels > 2 {
        return Err(format!("Unsupported channel count: {channels}"));
    }

    let bytes_per_sample = (bits_per_sample / 8) as usize;
    if bytes_per_sample == 0 {
        return Err("Invalid bits_per_sample".to_string());
    }
    let frame_bytes = bytes_per_sample * channels as usize;
    let total_frames = (pcm.len() / frame_bytes).min(48_000 * 30); // Cap at 30s per slot

    let mut left = Vec::with_capacity(total_frames);
    let mut right = Vec::with_capacity(total_frames);

    for f in 0..total_frames {
        let base = f * frame_bytes;
        let read_ch = |ch: usize| -> f32 {
            let off = base + ch * bytes_per_sample;
            match (audio_fmt, bits_per_sample) {
                (1, 16) => {
                    let v = i16::from_le_bytes([pcm[off], pcm[off + 1]]);
                    (v as f32) / 32_768.0
                }
                (1, 24) => {
                    let b0 = pcm[off] as i32;
                    let b1 = (pcm[off + 1] as i32) << 8;
                    let b2 = ((pcm[off + 2] as i8) as i32) << 16;
                    ((b0 | b1 | b2) as f32) / 8_388_608.0
                }
                (3, 32) => f32::from_le_bytes([pcm[off], pcm[off + 1], pcm[off + 2], pcm[off + 3]]),
                _ => 0.0,
            }
        };
        let l = read_ch(0);
        let r = if channels == 2 { read_ch(1) } else { l };
        left.push(l);
        right.push(r);
    }

    Ok(SampleBuffer {
        left,
        right,
        sample_rate,
    })
}

/// Real-time polyphonic 4-slot sample player with optional Studio Drum Bus Punch (zero allocations).
pub struct SamplerCore {
    slots: [Option<Box<SampleBuffer>>; MAX_SAMPLE_SLOTS],
    play_pos: [f64; MAX_SAMPLE_SLOTS],
    playing: [bool; MAX_SAMPLE_SLOTS],
    gain: [f32; MAX_SAMPLE_SLOTS],
    master_gain: f32,
    punch_drive: f32,
    bus_env: f32,
}

impl Default for SamplerCore {
    fn default() -> Self {
        Self::new()
    }
}

impl SamplerCore {
    pub fn new() -> Self {
        Self {
            slots: core::array::from_fn(|_| None),
            play_pos: [0.0; MAX_SAMPLE_SLOTS],
            playing: [false; MAX_SAMPLE_SLOTS],
            gain: [0.85; MAX_SAMPLE_SLOTS],
            master_gain: 0.85,
            punch_drive: 0.0,
            bus_env: 0.0,
        }
    }

    /// Replaces a slot's sample buffer and returns the old one so it can be dropped off-RT.
    pub fn load_slot(&mut self, slot: usize, buf: Box<SampleBuffer>) -> Option<Box<SampleBuffer>> {
        if slot >= MAX_SAMPLE_SLOTS {
            return Some(buf);
        }
        self.playing[slot] = false;
        self.play_pos[slot] = 0.0;
        self.slots[slot].replace(buf)
    }

    pub fn trigger(&mut self, slot: usize, gain: f32) {
        if slot < MAX_SAMPLE_SLOTS && self.slots[slot].is_some() {
            self.play_pos[slot] = 0.0;
            self.playing[slot] = true;
            self.gain[slot] = gain.clamp(0.0, 1.5);
        }
    }

    pub fn set_master_gain(&mut self, gain: f32) {
        self.master_gain = gain.clamp(0.0, 1.5);
    }

    pub fn set_punch_drive(&mut self, drive: f32) {
        self.punch_drive = drive.clamp(0.0, 1.0);
    }

    /// Mixes all active sample slots additively into stereo `out_l` / `out_r` with studio drum-bus punch.
    pub fn render_add(&mut self, out_l: &mut [f32], out_r: &mut [f32], host_sr: f32) {
        let n = out_l.len().min(out_r.len()).min(256);
        if self.master_gain < 1e-4 {
            return;
        }
        let mut any_active = false;
        for s in 0..MAX_SAMPLE_SLOTS {
            if self.playing[s] && self.slots[s].is_some() {
                any_active = true;
                break;
            }
        }
        if !any_active {
            return;
        }

        let mut shell_l = [0.0f32; 256];
        let mut shell_r = [0.0f32; 256];
        let mut cym_l = [0.0f32; 256];
        let mut cym_r = [0.0f32; 256];
        // Subtle natural studio kit panorama when Drum Bus Punch is active (Kick/Snare center, Hat L, Crash/China R)
        const PAN_L: [f32; MAX_SAMPLE_SLOTS] = [1.0, 1.0, 1.08, 0.84];
        const PAN_R: [f32; MAX_SAMPLE_SLOTS] = [1.0, 1.0, 0.88, 1.14];
        let use_pan = self.punch_drive > 0.12;

        for s in 0..MAX_SAMPLE_SLOTS {
            if !self.playing[s] {
                continue;
            }
            let Some(buf) = self.slots[s].as_ref() else {
                self.playing[s] = false;
                continue;
            };
            let len = buf.len();
            if len == 0 {
                self.playing[s] = false;
                continue;
            }
            let ratio = (buf.sample_rate as f64) / (host_sr.max(8_000.0) as f64);
            let gl = self.gain[s] * if use_pan { PAN_L[s] } else { 1.0 };
            let gr = self.gain[s] * if use_pan { PAN_R[s] } else { 1.0 };
            let mut pos = self.play_pos[s];
            // Slots 0-1 (Kick/Snare shells) go into the punch bus; Slots 2-3 (Hats/Crash) stay clean so cymbals NEVER pump!
            let (dst_l, dst_r) = if s < 2 || !use_pan {
                (&mut shell_l, &mut shell_r)
            } else {
                (&mut cym_l, &mut cym_r)
            };

            for i in 0..n {
                let idx = pos as usize;
                if idx >= len {
                    self.playing[s] = false;
                    break;
                }
                let frac = (pos - idx as f64) as f32;
                let next = (idx + 1).min(len - 1);
                let l = buf.left[idx] + (buf.left[next] - buf.left[idx]) * frac;
                let r = buf.right[idx] + (buf.right[next] - buf.right[idx]) * frac;
                dst_l[i] += l * gl;
                dst_r[i] += r * gr;
                pos += ratio;
            }
            self.play_pos[s] = pos;
        }

        let master = self.master_gain;
        let punch = self.punch_drive;
        for i in 0..n {
            let mut sl = shell_l[i];
            let mut sr = shell_r[i];
            if punch > 0.02 {
                // Parallel Studio Drum Bus Compressor + API/Tape Saturation on Kick/Snare shells ONLY!
                let lvl = sl.abs().max(sr.abs());
                let coeff = if lvl > self.bus_env { 0.06 } else { 0.0009 };
                self.bus_env += (lvl - self.bus_env) * coeff;
                let comp_boost = (1.0 + punch * 1.85) / (1.0 + self.bus_env * (1.2 + punch * 2.2));
                let driven_l = sl * comp_boost;
                let driven_r = sr * comp_boost;
                let sat_l =
                    driven_l * (27.0 + driven_l * driven_l) / (27.0 + 9.0 * driven_l * driven_l);
                let sat_r =
                    driven_r * (27.0 + driven_r * driven_r) / (27.0 + 9.0 * driven_r * driven_r);
                sl = sl * (1.0 - punch * 0.65) + sat_l * (punch * 1.18);
                sr = sr * (1.0 - punch * 0.65) + sat_r * (punch * 1.18);
            }
            // Add clean, uncompressed overheads/cymbals at balanced studio level
            sl += cym_l[i] * 0.50;
            sr += cym_r[i] * 0.50;
            // Gentle safety glue when loud hits stack simultaneously
            let soft = |x: f32| {
                let x2 = x * x;
                x * (27.0 + x2) / (27.0 + 9.0 * x2)
            };
            out_l[i] += soft(sl * master * 0.92);
            out_r[i] += soft(sr * master * 0.92);
        }
    }
}

pub const SAMPLE_PACK_NAMES: [&str; 10] = [
    "808/909",
    "LO-FI 12B",
    "MEDIEVAL",
    "DNB",
    "RAVE",
    "DUB",
    "ORCHESTRA",
    "WORLD PERC",
    "CHIP 8-BIT",
    "INDUSTRIAL",
];

fn xorshift_noise(rng: &mut u32) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    ((*rng >> 9) as f32 / 8_388_608.0) - 1.0
}

fn synth_mono_buf(sample_rate: u32, samples: Vec<f32>) -> SampleBuffer {
    SampleBuffer {
        right: samples.clone(),
        left: samples,
        sample_rate,
    }
}

fn synth_karplus_chord(
    sr: f32,
    freqs: &[f32],
    dur_s: f32,
    damp: f32,
    seed: u32,
) -> (Vec<f32>, Vec<f32>) {
    let n = (sr * dur_s) as usize;
    let mut out_l = vec![0.0f32; n];
    let mut out_r = vec![0.0f32; n];
    let mut rng = seed;
    for (voice_i, &hz) in freqs.iter().enumerate() {
        let len = ((sr / hz.max(40.0)) as usize).clamp(16, 4096);
        let mut ring = vec![0.0f32; len];
        for s in &mut ring {
            *s = xorshift_noise(&mut rng) * 0.65;
        }
        let mut idx = 0usize;
        let pan = if freqs.len() <= 1 {
            0.5
        } else {
            0.2 + 0.6 * (voice_i as f32 / (freqs.len() - 1) as f32)
        };
        for i in 0..n {
            let next = (idx + 1) % len;
            let avg = 0.5 * (ring[idx] + ring[next]) * damp;
            ring[idx] = avg;
            idx = next;
            let env = (1.0 - i as f32 / n as f32).powf(0.6);
            out_l[i] += avg * env * (1.0 - pan);
            out_r[i] += avg * env * pan;
        }
    }
    let scale = 1.4 / (freqs.len().max(1) as f32).sqrt();
    for i in 0..n {
        out_l[i] = (out_l[i] * scale).clamp(-0.95, 0.95);
        out_r[i] = (out_r[i] * scale).clamp(-0.95, 0.95);
    }
    (out_l, out_r)
}

/// Generates one of 6 built-in, 100% GPLv3 studio sample packs (0..6) with zero binary bloat.
pub fn build_sample_pack(
    pack_idx: usize,
    sample_rate: u32,
) -> [(&'static str, SampleBuffer); MAX_SAMPLE_SLOTS] {
    let sr = sample_rate.max(8_000) as f32;
    let tau = core::f32::consts::TAU;
    let mut rng = 0x1337_5A11u32 ^ ((pack_idx as u32).wrapping_mul(0x9E37_79B9));

    match pack_idx % SAMPLE_PACK_NAMES.len() {
        0 => build_builtin_sample_pack(sample_rate),
        // 1: LO-FI 12-BIT (K.O. II / MPC dusty vibe)
        1 => {
            let quant12 = |x: f32| ((x * 24.0).round() / 24.0).clamp(-0.95, 0.95);
            // S1: Dusty 12b Kick
            let n1 = (sr * 0.28) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (50.0 + 135.0 * (1.0 - t).powi(5)) / sr;
                let s = ((ph * tau).sin() * 1.35).tanh() * (1.0 - t).powf(1.6);
                l1.push(quant12(s * 0.92));
            }
            // S2: Vinyl Crunch Snare
            let n2 = (sr * 0.20) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            let mut lp = 0.0f32;
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let wn = xorshift_noise(&mut rng);
                lp += (wn - lp) * 0.25;
                let body = (i as f32 * 185.0 * tau / sr).sin() * (1.0 - t).powi(4);
                let s = quant12((lp * 0.8 + body * 0.65) * (1.0 - t).powi(2));
                l2.push(s * 0.9);
                r2.push(s * 0.85);
            }
            // S3: Lo-Fi Hat
            let n3 = (sr * 0.11) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut prev = 0.0f32;
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                let wn = xorshift_noise(&mut rng);
                let hp = wn - prev * 0.88;
                prev = wn;
                l3.push(quant12(hp * (1.0 - t).powi(3) * 0.72));
            }
            // S4: Warm Rhodes Chop (Cm9 12-bit)
            let n4 = (sr * 0.42) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            let freqs = [261.63f32, 311.13, 392.0, 466.16, 587.33];
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let env = (t * 35.0).min(1.0) * (1.0 - t).powf(1.5);
                let mut sl = 0.0f32;
                let mut sr_v = 0.0f32;
                for (k, &f) in freqs.iter().enumerate() {
                    let tine = (i as f32 * f * 3.0 * tau / sr).sin() * (1.0 - t).powi(5) * 0.25;
                    let tone = (i as f32 * f * tau / sr).sin() + tine;
                    if k % 2 == 0 {
                        sl += tone;
                    } else {
                        sr_v += tone;
                    }
                }
                l4.push(quant12((sl * 0.34 + sr_v * 0.18) * env));
                r4.push(quant12((sr_v * 0.34 + sl * 0.18) * env));
            }
            [
                ("12b Dusty Kick", synth_mono_buf(sample_rate, l1)),
                (
                    "Vinyl Snare",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                ("Lo-Fi Hat", synth_mono_buf(sample_rate, l3)),
                (
                    "Rhodes Chop",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 2: MEDIEVAL / FOLK (deep organic Bodhran, Tapan/Davul, soft Tambourine & War Horn)
        2 => {
            // S1: Bodhran / War Drum (52 Hz resonant skin, Bessel 1.59x mode, 132 Hz wooden shell, soft mallet)
            let n1 = (sr * 0.58) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut r1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            let mut ph_shell = 0.0f32;
            let mut mallet_lp = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                let t_sec = i as f32 / sr;
                let env_sub = (1.0 - t).powf(1.55) * (t_sec * 420.0).min(1.0);
                let env_shell = (1.0 - t).powf(3.2) * (t_sec * 600.0).min(1.0);
                ph += (52.0 + 58.0 * (1.0 - t).powi(7)) / sr;
                ph_shell += (132.0 + 30.0 * (1.0 - t).powi(6)) / sr;
                let skin = (ph * tau).sin() * 0.90 + (ph * tau * 1.59).sin() * 0.26 * env_shell;
                let wood_l = (ph_shell * tau).sin() * 0.26 * env_shell;
                let wood_r = (ph_shell * tau + 0.38).sin() * 0.26 * env_shell;
                let wn = xorshift_noise(&mut rng);
                mallet_lp += (wn - mallet_lp) * 0.14;
                let mallet_env = (-t_sec / 0.011).exp();
                let mallet = mallet_lp * mallet_env * 0.58;
                l1.push(((skin + wood_l + mallet) * env_sub * 1.25).tanh() * 0.92);
                r1.push(((skin + wood_r + mallet * 0.94) * env_sub * 1.25).tanh() * 0.92);
            }
            // S2: Tapan / Davul (double-headed medieval snare: warm 148->112 Hz body + soft gut snare + rim wood)
            let n2 = (sr * 0.34) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            let mut ph2 = 0.0f32;
            let mut hp_prev = 0.0f32;
            let mut lp_sn = 0.0f32;
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let t_sec = i as f32 / sr;
                let env_b = (1.0 - t).powf(2.4) * (t_sec * 650.0).min(1.0);
                let env_g = (1.0 - t).powf(3.6) * (t_sec * 900.0).min(1.0);
                ph2 += (112.0 + 36.0 * (1.0 - t).powi(5)) / sr;
                let body = (ph2 * tau).sin() * 0.72 * env_b;
                let rim = (ph2 * tau * 2.41 + 0.2).sin() * 0.22 * (-t_sec / 0.018).exp();
                let wn = xorshift_noise(&mut rng);
                let hp = wn - hp_prev * 0.86;
                hp_prev = wn;
                lp_sn += (hp - lp_sn) * 0.24; // Soft gut-wire band (~900..2800 Hz)
                let gut_l = lp_sn * env_g * 0.52;
                let gut_r = (lp_sn * 0.88 + rim * 0.4) * env_g * 0.52;
                l2.push(((body + rim + gut_l) * 1.18).tanh() * 0.86);
                r2.push(((body * 0.96 + rim * 0.85 + gut_r) * 1.18).tanh() * 0.86);
            }
            // S3: Soft Tambourine (airy wide stereo jingles, non-fatiguing)
            let n3 = (sr * 0.22) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut r3 = Vec::with_capacity(n3);
            let mut prev = 0.0f32;
            let mut lp_j = 0.0f32;
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                let wn = xorshift_noise(&mut rng);
                let hp = wn - prev * 0.90;
                prev = wn;
                lp_j += (hp - lp_j) * 0.46;
                let ring = (i as f32 * 3920.0 * tau / sr).sin() * 0.24
                    + (i as f32 * 5620.0 * tau / sr).sin() * 0.20;
                let env = (1.0 - t).powf(2.5);
                l3.push((lp_j * 0.62 + ring * 0.34) * env * 0.56);
                r3.push((-lp_j * 0.58 + ring * 0.36) * env * 0.56);
            }
            // S4: Medieval Brass War Horn (D2 + A2 resonant fifth)
            let n4 = (sr * 0.65) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            let mut lp = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let env = (t * 8.0).min(1.0) * (1.0 - t).powf(1.2);
                let saw1 = ((i as f32 * 146.83 / sr) % 1.0) * 2.0 - 1.0;
                let saw2 = ((i as f32 * 220.0 / sr) % 1.0) * 2.0 - 1.0;
                lp += ((saw1 * 0.65 + saw2 * 0.45) - lp) * (0.04 + env * 0.10);
                l4.push((lp * 1.4).tanh() * env * 0.80);
                r4.push((lp * 1.35).tanh() * env * 0.78);
            }
            [
                (
                    "Bodhran / War Drum",
                    SampleBuffer {
                        left: l1,
                        right: r1,
                        sample_rate,
                    },
                ),
                (
                    "Tapan / Davul",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                (
                    "Tambourine",
                    SampleBuffer {
                        left: l3,
                        right: r3,
                        sample_rate,
                    },
                ),
                (
                    "War Horn",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 3: DNB / JUNGLE
        3 => {
            let n1 = (sr * 0.22) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (56.0 + 185.0 * (1.0 - t).powi(7)) / sr;
                l1.push(((ph * tau).sin() * 1.4).tanh() * (1.0 - t).powf(1.7) * 0.94);
            }
            let n2 = (sr * 0.17) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let body = (i as f32 * 215.0 * tau / sr).sin() * (1.0 - t).powi(4);
                let wire = xorshift_noise(&mut rng) * (1.0 - t).powi(2);
                let s = ((body * 0.75 + wire * 0.65) * 1.3).tanh() * 0.88;
                l2.push(s);
                r2.push(s * 0.92);
            }
            let n3 = (sr * 0.36) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut r3 = Vec::with_capacity(n3);
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                let fm = (i as f32 * 1840.0 * tau / sr
                    + (i as f32 * 3190.0 * tau / sr).sin() * 2.2)
                    .sin();
                let env = (1.0 - t).powf(2.4);
                l3.push(fm * env * 0.55);
                r3.push(-fm * env * 0.52);
            }
            let n4 = (sr * 0.45) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            let mut lp = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let s1 = ((i as f32 * 55.0 / sr) % 1.0) * 2.0 - 1.0;
                let s2 = ((i as f32 * 55.55 / sr) % 1.0) * 2.0 - 1.0;
                let s3 = ((i as f32 * 54.45 / sr) % 1.0) * 2.0 - 1.0;
                lp += ((s1 + s2 + s3) * 0.33 - lp) * (0.04 + (1.0 - t) * 0.14);
                let env = (1.0 - t).powf(1.2);
                l4.push((lp * 1.8).tanh() * env * 0.85);
                r4.push(((lp + (s2 - s3) * 0.18) * 1.8).tanh() * env * 0.85);
            }
            [
                ("Tight Sub Kick", synth_mono_buf(sample_rate, l1)),
                (
                    "Break Snare",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                (
                    "Jungle Ride",
                    SampleBuffer {
                        left: l3,
                        right: r3,
                        sample_rate,
                    },
                ),
                (
                    "Reese Stab",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 4: ACID / RAVE
        4 => {
            let n1 = (sr * 0.34) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (46.0 + 210.0 * (1.0 - t).powi(6)) / sr;
                l1.push(((ph * tau).sin() * 2.8).tanh() * (1.0 - t).powf(1.2) * 0.94);
            }
            let n2 = (sr * 0.36) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            let freqs = [220.0f32, 261.63, 329.63, 440.0];
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let env = (1.0 - t).powf(1.8);
                let mut sl = 0.0f32;
                let mut sr_v = 0.0f32;
                for (k, &f) in freqs.iter().enumerate() {
                    let s = ((i as f32 * f / sr) % 1.0) * 2.0 - 1.0;
                    if k % 2 == 0 {
                        sl += s;
                    } else {
                        sr_v += s;
                    }
                }
                l2.push((sl * 0.45 + sr_v * 0.25).tanh() * env * 0.82);
                r2.push((sr_v * 0.45 + sl * 0.25).tanh() * env * 0.82);
            }
            let n3 = (sr * 0.22) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut ph3 = 0.0f32;
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                ph3 += (90.0 + 1800.0 * (1.0 - t).powi(4)) / sr;
                l3.push((ph3 * tau).sin() * (1.0 - t).powf(1.4) * 0.85);
            }
            let n4 = (sr * 0.28) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let s = (i as f32 * 520.0 * tau / sr).sin() * 0.6
                    + (i as f32 * 1350.0 * tau / sr).sin() * 0.4;
                let env = (1.0 - t).powf(1.6);
                l4.push(s * env * 0.78);
                r4.push(s * env * 0.78);
            }
            [
                ("Hardcore Kick", synth_mono_buf(sample_rate, l1)),
                (
                    "Rave Stab",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                ("Acid Zap", synth_mono_buf(sample_rate, l3)),
                (
                    "Formant Hit",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 5: DUB / REGGAE
        5 => {
            // S1: Classic Dub Siren
            let n1 = (sr * 0.65) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                let lfo = (i as f32 * 6.5 * tau / sr).sin();
                ph += (520.0 + lfo * 240.0) / sr;
                let sq = if (ph * tau).sin() >= 0.0 { 0.65 } else { -0.65 };
                l1.push(sq * (1.0 - t).powf(1.1) * 0.68);
            }
            // S2: Spring Rimshot
            let n2 = (sr * 0.14) as usize;
            let mut l2 = Vec::with_capacity(n2);
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let s = (i as f32 * 440.0 * tau / sr).sin() * 0.55
                    + (i as f32 * 1680.0 * tau / sr).sin() * 0.45
                    + xorshift_noise(&mut rng) * 0.25;
                l2.push((s * 1.4).tanh() * (1.0 - t).powi(4) * 0.85);
            }
            // S3: Dub Skank Organ Chord
            let (l3, r3) =
                synth_karplus_chord(sr, &[261.63, 311.13, 392.0], 0.28, 0.985, 0xD0B0_0420);
            // S4: Abyss 38 Hz Sub Drop
            let n4 = (sr * 0.60) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut ph4 = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                ph4 += (38.0 + 75.0 * (1.0 - t).powi(4)) / sr;
                l4.push(((ph4 * tau).sin() * 1.25).tanh() * (1.0 - t).powf(1.1) * 0.94);
            }
            [
                ("Abyss Sub Drop", synth_mono_buf(sample_rate, l4)),
                ("Spring Rimshot", synth_mono_buf(sample_rate, l2)),
                (
                    "Dub Skank",
                    SampleBuffer {
                        left: l3,
                        right: r3,
                        sample_rate,
                    },
                ),
                ("Dub Siren", synth_mono_buf(sample_rate, l1)),
            ]
        }
        // 6: ORCHESTRA (Cinema / Symphonic)
        6 => {
            // S1: Timpani Boom (92 -> 62 Hz kettle drum)
            let n1 = (sr * 0.65) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (62.0 + 30.0 * (1.0 - t).powi(5)) / sr;
                let s = (ph * tau).sin() * 0.85 + (ph * tau * 1.50).sin() * 0.24;
                l1.push((s * 1.2).tanh() * (1.0 - t).powf(1.3) * 0.92);
            }
            // S2: Concert Snare
            let n2 = (sr * 0.24) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let wn = xorshift_noise(&mut rng);
                let body = (i as f32 * 210.0 * tau / sr).sin() * (1.0 - t).powi(5);
                let env = (1.0 - t).powf(1.8);
                l2.push((wn * 0.55 + body * 0.55) * env * 0.84);
                r2.push((-wn * 0.50 + body * 0.55) * env * 0.84);
            }
            // S3: Harp Gliss (Karplus-Strong F Lydian)
            let (l3, r3) = synth_karplus_chord(
                sr,
                &[174.61, 220.0, 261.63, 329.63, 392.0],
                0.78,
                0.995,
                0x00CC_5700,
            );
            // S4: Cello Accent (D2 + A2 bowed swell)
            let n4 = (sr * 0.72) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            let mut lp = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let env = (t * 7.0).min(1.0) * (1.0 - t).powf(1.2);
                let s1 = ((i as f32 * 73.42 / sr) % 1.0) * 2.0 - 1.0;
                let s2 = ((i as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0;
                lp += ((s1 * 0.65 + s2 * 0.40) - lp) * (0.04 + env * 0.08);
                l4.push((lp * 1.4).tanh() * env * 0.85);
                r4.push((lp * 1.32).tanh() * env * 0.82);
            }
            [
                ("Timpani Boom", synth_mono_buf(sample_rate, l1)),
                (
                    "Concert Snare",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                (
                    "Harp Gliss",
                    SampleBuffer {
                        left: l3,
                        right: r3,
                        sample_rate,
                    },
                ),
                (
                    "Cello Accent",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 7: WORLD PERC (Ambient / Ritual / Zen)
        7 => {
            // S1: Taiko Drum (58 Hz ceremonial boom + rim knock)
            let n1 = (sr * 0.56) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (58.0 + 62.0 * (1.0 - t).powi(6)) / sr;
                let rim = xorshift_noise(&mut rng) * (1.0 - t).powi(22) * 0.42;
                let body = (ph * tau).sin() * 0.90 + (ph * tau * 1.62).sin() * 0.22;
                l1.push(((body + rim) * (1.0 - t).powf(1.3) * 1.25).tanh() * 0.92);
            }
            // S2: Wood Clave (sharp 2.4 kHz resonant wood click)
            let n2 = (sr * 0.09) as usize;
            let mut l2 = Vec::with_capacity(n2);
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let s = (i as f32 * 2420.0 * tau / sr).sin() * 0.72
                    + (i as f32 * 3180.0 * tau / sr).sin() * 0.32;
                l2.push(s * (1.0 - t).powi(6) * 0.85);
            }
            // S3: Kalimba Pluck
            let (l3, r3) =
                synth_karplus_chord(sr, &[293.66, 440.0, 587.33], 0.48, 0.992, 0xCA11_B400);
            // S4: Singing Bowl (inharmonic Tibetan bronze bell)
            let n4 = (sr * 0.95) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut r4 = Vec::with_capacity(n4);
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let env = (t * 24.0).min(1.0) * (1.0 - t).powf(1.25);
                let tf = i as f32 * tau / sr;
                let sl = (tf * 293.66).sin() * 0.55
                    + (tf * 814.0).sin() * 0.28
                    + (tf * 1492.0).sin() * 0.14;
                let sr_v = (tf * 295.1).sin() * 0.55
                    + (tf * 819.0).sin() * 0.28
                    + (tf * 1501.0).sin() * 0.14;
                l4.push(sl * env * 0.72);
                r4.push(sr_v * env * 0.72);
            }
            [
                ("Taiko Drum", synth_mono_buf(sample_rate, l1)),
                ("Wood Clave", synth_mono_buf(sample_rate, l2)),
                (
                    "Kalimba Pluck",
                    SampleBuffer {
                        left: l3,
                        right: r3,
                        sample_rate,
                    },
                ),
                (
                    "Singing Bowl",
                    SampleBuffer {
                        left: l4,
                        right: r4,
                        sample_rate,
                    },
                ),
            ]
        }
        // 8: CHIP 8-BIT (Gaming / Retro)
        8 => {
            let quant4 = |x: f32| ((x * 8.0).round() / 8.0).clamp(-0.95, 0.95);
            let n1 = (sr * 0.18) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                let qstep = (t * 10.0).floor() / 10.0;
                ph += (55.0 + 210.0 * (1.0 - qstep).powi(3)) / sr;
                let p = ph % 1.0;
                let tri = if p < 0.5 {
                    p * 4.0 - 1.0
                } else {
                    3.0 - p * 4.0
                };
                l1.push(quant4(tri * (1.0 - t).powf(1.4) * 0.9));
            }
            let n2 = (sr * 0.14) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut hold = 0.0f32;
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                if i % 6 == 0 {
                    hold = xorshift_noise(&mut rng);
                }
                l2.push(quant4(hold * (1.0 - t).powi(2) * 0.8));
            }
            let n3 = (sr * 0.24) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut ph3 = 0.0f32;
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                let f = if t < 0.30 { 987.77 } else { 1318.51 };
                ph3 += f / sr;
                let sq = if (ph3 % 1.0) < 0.5 { 0.55 } else { -0.55 };
                l3.push(quant4(sq * (1.0 - t).powf(1.1)));
            }
            let n4 = (sr * 0.26) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut ph4 = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                let q = (t * 8.0).floor() / 8.0;
                ph4 += (680.0 - q * 480.0).max(120.0) / sr;
                let sq = if (ph4 % 1.0) < 0.25 { 0.65 } else { -0.45 };
                l4.push(quant4(sq * (1.0 - t).powf(1.2)));
            }
            [
                ("NES Tri Kick", synth_mono_buf(sample_rate, l1)),
                ("LFSR Snare", synth_mono_buf(sample_rate, l2)),
                ("Coin Arp", synth_mono_buf(sample_rate, l3)),
                ("GameBoy Zap", synth_mono_buf(sample_rate, l4)),
            ]
        }
        // 9: INDUSTRIAL (Hardtek / Rave / Schranz)
        _ => {
            // S1: Gabber Hard Kick
            let n1 = (sr * 0.36) as usize;
            let mut l1 = Vec::with_capacity(n1);
            let mut ph = 0.0f32;
            for i in 0..n1 {
                let t = i as f32 / n1 as f32;
                ph += (48.0 + 240.0 * (1.0 - t).powi(6)) / sr;
                let drv = (ph * tau).sin() * 4.2;
                l1.push(drv.clamp(-1.0, 1.0) * (1.0 - t).powf(1.1) * 0.90);
            }
            // S2: Anvil Clang (metallic FM ring)
            let n2 = (sr * 0.34) as usize;
            let mut l2 = Vec::with_capacity(n2);
            let mut r2 = Vec::with_capacity(n2);
            for i in 0..n2 {
                let t = i as f32 / n2 as f32;
                let tf = i as f32 * tau / sr;
                let mod_s = (tf * 1190.0).sin() * 3.4 * (1.0 - t).powi(2);
                let s = (tf * 430.0 + mod_s).sin() * (1.0 - t).powf(2.0) * 0.80;
                l2.push(s);
                r2.push((tf * 436.0 + mod_s).sin() * (1.0 - t).powf(2.0) * 0.80);
            }
            // S3: Steam Hiss
            let n3 = (sr * 0.28) as usize;
            let mut l3 = Vec::with_capacity(n3);
            let mut prev = 0.0f32;
            for i in 0..n3 {
                let t = i as f32 / n3 as f32;
                let wn = xorshift_noise(&mut rng);
                let hp = wn - prev * 0.82;
                prev = wn;
                l3.push(hp * (1.0 - t).powf(1.6) * 0.72);
            }
            // S4: Cavernous Sub Impact
            let n4 = (sr * 0.70) as usize;
            let mut l4 = Vec::with_capacity(n4);
            let mut ph4 = 0.0f32;
            for i in 0..n4 {
                let t = i as f32 / n4 as f32;
                ph4 += (36.0 + 96.0 * (1.0 - t).powi(4)) / sr;
                l4.push(((ph4 * tau).sin() * 2.2).tanh() * (1.0 - t).powf(1.2) * 0.94);
            }
            [
                ("Gabber Kick", synth_mono_buf(sample_rate, l1)),
                (
                    "Anvil Clang",
                    SampleBuffer {
                        left: l2,
                        right: r2,
                        sample_rate,
                    },
                ),
                ("Steam Hiss", synth_mono_buf(sample_rate, l3)),
                ("Sub Impact", synth_mono_buf(sample_rate, l4)),
            ]
        }
    }
}

/// Generates a ready-to-play 4-slot stereo sample pack (Sub Impact, Club Clap, Chord Stab, Riser Crash).
pub fn build_builtin_sample_pack(
    sample_rate: u32,
) -> [(&'static str, SampleBuffer); MAX_SAMPLE_SLOTS] {
    let sr = sample_rate.max(8_000) as f32;
    let tau = core::f32::consts::TAU;

    // S1: 808 Sub Drop Impact (0.45 s)
    let n1 = (sr * 0.45) as usize;
    let mut l1 = Vec::with_capacity(n1);
    let mut ph = 0.0f32;
    for i in 0..n1 {
        let t = i as f32 / n1 as f32;
        let hz = 42.0 + 130.0 * (1.0 - t).powi(5);
        ph += hz / sr;
        let env = (1.0 - t).powf(1.4);
        l1.push((ph * tau).sin() * env * 0.92);
    }

    // S2: Layered Stereo Club Clap (0.22 s)
    let n2 = (sr * 0.22) as usize;
    let mut l2 = Vec::with_capacity(n2);
    let mut r2 = Vec::with_capacity(n2);
    let mut rng = 0x1234_5678u32;
    for i in 0..n2 {
        let t = i as f32 / n2 as f32;
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let wn = ((rng >> 9) as f32 / 8_388_608.0) - 1.0;
        let burst = if t < 0.04 || (t > 0.05 && t < 0.085) || (t > 0.095 && t < 0.13) {
            1.0
        } else {
            (1.0 - t).powi(3)
        };
        l2.push(wn * burst * 0.85);
        r2.push(-wn * burst * 0.80);
    }

    // S3: Minor 9th Club Stab (0.35 s)
    let n3 = (sr * 0.35) as usize;
    let mut l3 = Vec::with_capacity(n3);
    let mut r3 = Vec::with_capacity(n3);
    let freqs = [261.63f32, 311.13, 392.0, 587.33];
    for i in 0..n3 {
        let t = i as f32 / n3 as f32;
        let env = (1.0 - t).powi(2);
        let mut sl = 0.0f32;
        let mut sr_v = 0.0f32;
        for (k, &f) in freqs.iter().enumerate() {
            let s = (i as f32 * f * tau / sr).sin() * 0.65
                + ((i as f32 * f * 1.003 / sr) % 1.0 * 2.0 - 1.0) * 0.35;
            if k % 2 == 0 {
                sl += s;
            } else {
                sr_v += s;
            }
        }
        l3.push((sl * 0.42 + sr_v * 0.25) * env);
        r3.push((sr_v * 0.42 + sl * 0.25) * env);
    }

    // S4: Bright Airy Crash / Sweep (0.70 s)
    let n4 = (sr * 0.70) as usize;
    let mut l4 = Vec::with_capacity(n4);
    let mut r4 = Vec::with_capacity(n4);
    let mut prev = 0.0f32;
    for i in 0..n4 {
        let t = i as f32 / n4 as f32;
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let wn = ((rng >> 9) as f32 / 8_388_608.0) - 1.0;
        let hp = wn - prev * 0.85;
        prev = wn;
        let env = (1.0 - t).powi(2);
        l4.push(hp * env * 0.55);
        r4.push(-hp * env * 0.55);
    }

    [
        (
            "808 Sub Drop",
            SampleBuffer {
                right: l1.clone(),
                left: l1,
                sample_rate,
            },
        ),
        (
            "Club Clap",
            SampleBuffer {
                left: l2,
                right: r2,
                sample_rate,
            },
        ),
        (
            "Cm9 Stab",
            SampleBuffer {
                left: l3,
                right: r3,
                sample_rate,
            },
        ),
        (
            "Air Crash",
            SampleBuffer {
                left: l4,
                right: r4,
                sample_rate,
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_valid_16bit_mono_wav_and_plays_rt() {
        // Minimal 4-sample 16-bit mono WAV @ 48 kHz
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 8).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&96_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&8u32.to_le_bytes());
        for s in [16384i16, -16384, 8192, 0] {
            wav.extend_from_slice(&s.to_le_bytes());
        }

        let buf = decode_wav_bytes(&wav).expect("should decode wav");
        assert_eq!(buf.len(), 4);
        assert!((buf.left[0] - 0.5).abs() < 0.001);

        let mut sampler = SamplerCore::new();
        assert!(sampler.load_slot(0, Box::new(buf)).is_none());
        sampler.trigger(0, 1.0);
        let mut l = [0.0f32; 4];
        let mut r = [0.0f32; 4];
        sampler.render_add(&mut l, &mut r, 48_000.0);
        assert!(l[0] > 0.3 && r[0] > 0.3);
    }
}
