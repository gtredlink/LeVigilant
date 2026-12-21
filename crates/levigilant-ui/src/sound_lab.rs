//! Sound Lab (create, edit, save, load & delete custom user presets in JSON)
//! and Scene Snapshots (Scenes A-H + Undo history + Per-Track Mutation).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Complete snapshot of the live musical instrument state.
/// Used for Scenes A-H, Undo history, and persistent Sound Lab user presets.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub bpm: f32,
    pub auto_arrange: bool,
    pub kick_mask: u16,
    pub snare_mask: u16,
    pub hat_mask: u16,
    pub meter_7_8: bool,
    pub lead_engine: usize,
    pub drum_kit: usize,
    pub style_mode: usize,
    pub track_levels: [f32; 3],
    pub node_muted: [bool; 5],
    /// 5 nodes x 4 primary params
    pub node_params: [[f32; 4]; 5],
    /// 4 global macros (Energy, Density, Tension, Morph)
    pub macros: [f32; 4],
    /// Optional background stereo drone (Sillon-inspired)
    #[serde(default)]
    pub drone_enabled: bool,
    #[serde(default = "default_drone_level")]
    pub drone_level: f32,
    #[serde(default)]
    pub drone_mode: usize,
    /// Arpeggiator algorithm (0=OFF, 1..=8)
    #[serde(default)]
    pub arp_mode: usize,
    /// Independent melodic / arp clock divider (0=1/4x, 1=1/2x, 2=1x, 3=2x)
    #[serde(default = "default_melody_div")]
    pub melody_div: usize,
    /// Extended FX Rack: [Drive, Chorus, Crush, Pump]
    #[serde(default)]
    pub fx_rack: [f32; 4],
    /// Global harmonic transposition (-5..=+6 semitones)
    #[serde(default)]
    pub key_transpose: i8,
    /// Recorded / generated 16-step melody notes (0 = rest, 24..=96 = MIDI)
    #[serde(default)]
    pub user_melody: [u8; 16],
    /// Parallel WAV Sampler step masks (S1..S4)
    #[serde(default)]
    pub sample_masks: [u16; 4],
}

fn default_melody_div() -> usize {
    2
}

fn default_drone_level() -> f32 {
    0.42
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserSound {
    pub name: String,
    pub category: String,
    pub snapshot: SceneSnapshot,
}

pub fn user_presets_path() -> PathBuf {
    PathBuf::from("user_presets.json")
}

pub fn load_user_sounds() -> Vec<UserSound> {
    let path = user_presets_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_user_sounds(sounds: &[UserSound]) -> Result<(), String> {
    let path = user_presets_path();
    let json = serde_json::to_string_pretty(sounds).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())
}

/// Fast deterministic xorshift64 helper for musical per-track mutation.
pub struct MutateRng(u64);

impl MutateRng {
    pub fn from_clock(salt: u64) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0xCAFE_BABE, |d| d.as_nanos() as u64);
        Self(nanos ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Deterministic RNG initialized from a reproducible 6-digit seed.
    pub fn from_seed(seed: u64) -> Self {
        Self((seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA076_1D64_78BD_642F) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform float in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / 16_777_216.0
    }
}

/// Computes a Bjorklund / Euclidean rhythm bitmask of `hits` evenly distributed across `len` steps
/// (8..=16), rotated by `rot` steps.
pub fn euclidean_mask(hits: u8, len: u8, rot: u8) -> u16 {
    let steps = (len as usize).clamp(1, 16);
    let k = (hits as usize).min(steps);
    if k == 0 {
        return 0;
    }
    let mut mask = 0u16;
    for i in 0..steps {
        // Bresenham / Euclidean pulse distribution: fires whenever floor(i*k/n) advances
        if (i * k) % steps < k {
            let pos = (i + rot as usize) % steps;
            mask |= 1u16 << pos;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euclidean_mask_produces_classic_rhythms() {
        // E(4, 16) = steps 0, 4, 8, 12
        assert_eq!(
            euclidean_mask(4, 16, 0),
            (1 << 0) | (1 << 4) | (1 << 8) | (1 << 12)
        );
        // E(4, 16) rotated by +2 = offbeats 2, 6, 10, 14
        assert_eq!(
            euclidean_mask(4, 16, 2),
            (1 << 2) | (1 << 6) | (1 << 10) | (1 << 14)
        );
        // E(5, 16) has exactly 5 hits
        assert_eq!(euclidean_mask(5, 16, 0).count_ones(), 5);
        // E(0, 16) = 0
        assert_eq!(euclidean_mask(0, 16, 0), 0);
        // E(7, 14) in 7/8 has 7 hits
        assert_eq!(euclidean_mask(7, 14, 0).count_ones(), 7);
    }
}
