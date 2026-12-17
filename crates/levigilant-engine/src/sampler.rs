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

/// Decodes a standard RIFF/WAVE file (PCM 16-bit, PCM 24-bit, or IEEE Float 32-bit, mono/stereo).
pub fn decode_wav_file(path: &Path) -> Result<SampleBuffer, String> {
    let bytes = fs::read(path).map_err(|e| format!("read error: {e}"))?;
    decode_wav_bytes(&bytes)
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

/// Real-time polyphonic 4-slot sample player (zero allocations during `render_add`).
pub struct SamplerCore {
    slots: [Option<Box<SampleBuffer>>; MAX_SAMPLE_SLOTS],
    play_pos: [f64; MAX_SAMPLE_SLOTS],
    playing: [bool; MAX_SAMPLE_SLOTS],
    gain: [f32; MAX_SAMPLE_SLOTS],
    master_gain: f32,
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

    /// Mixes all active sample slots additively into stereo `out_l` / `out_r`.
    pub fn render_add(&mut self, out_l: &mut [f32], out_r: &mut [f32], host_sr: f32) {
        let n = out_l.len().min(out_r.len());
        let master = self.master_gain;
        if master < 1e-4 {
            return;
        }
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
            let g = self.gain[s] * master;
            let mut pos = self.play_pos[s];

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
                out_l[i] += l * g;
                out_r[i] += r * g;
                pos += ratio;
            }
            self.play_pos[s] = pos;
        }
    }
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
