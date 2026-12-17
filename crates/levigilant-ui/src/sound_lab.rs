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

    /// Perturb `val` by `±amount * 0.65`, clamped to `[0.05, 0.98]`.
    pub fn jitter(&mut self, val: f32, amount: f32) -> f32 {
        let delta = (self.next_f32() * 2.0 - 1.0) * amount * 0.65;
        (val + delta).clamp(0.05, 0.98)
    }
}
