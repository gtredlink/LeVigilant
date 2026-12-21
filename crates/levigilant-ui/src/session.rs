//! Complete session persistence (`sessions/*.json`), preset favorites (`favorites.json`),
//! and 1-click right-click MIDI Learn + M-VAVE FM-1 CC profile (`midi_learn.json`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::sound_lab::SceneSnapshot;

/// Full recallable session: active groove, multi-bar sequences, Scenes A-H, seed & mutation settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionData {
    pub name: String,
    pub seed: u64,
    #[serde(default)]
    pub preset_name: Option<String>,
    pub snapshot: SceneSnapshot,
    #[serde(default = "default_bars")]
    pub pattern_bars: usize,
    #[serde(default)]
    pub kick_bars: [u16; 4],
    #[serde(default)]
    pub snare_bars: [u16; 4],
    #[serde(default)]
    pub hat_bars: [u16; 4],
    #[serde(default)]
    pub sample_bars: [[u16; 4]; 4],
    #[serde(default)]
    pub melody_bars: [[u8; 16]; 4],
    #[serde(default = "default_scenes")]
    pub scenes: [Option<SceneSnapshot>; 8],
    #[serde(default = "default_gravity")]
    pub mutate_gravity: f32,
    #[serde(default)]
    pub auto_mutate_bars: u64,
}

fn default_bars() -> usize {
    1
}

fn default_gravity() -> f32 {
    0.60
}

fn default_scenes() -> [Option<SceneSnapshot>; 8] {
    [None, None, None, None, None, None, None, None]
}

pub fn sessions_dir() -> PathBuf {
    PathBuf::from("sessions")
}

fn sanitize_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "session".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

#[allow(dead_code)]
pub fn list_sessions() -> Vec<SessionData> {
    let dir = sessions_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(sess) = serde_json::from_str::<SessionData>(&text)
        {
            out.push(sess);
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

pub fn save_session(session: &SessionData) -> Result<PathBuf, String> {
    let dir = sessions_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", sanitize_filename(&session.name)));
    let json = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path)
}

#[allow(dead_code)]
pub fn delete_session(name: &str) -> Result<(), String> {
    let path = sessions_dir().join(format!("{}.json", sanitize_filename(name)));
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FavoritesData {
    preset_names: Vec<String>,
}

pub fn favorites_path() -> PathBuf {
    PathBuf::from("favorites.json")
}

pub fn load_favorites() -> Vec<String> {
    let Ok(text) = fs::read_to_string(favorites_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<FavoritesData>(&text)
        .map(|d| d.preset_names)
        .unwrap_or_default()
}

pub fn save_favorites(names: &[String]) -> Result<(), String> {
    let data = FavoritesData {
        preset_names: names.to_vec(),
    };
    let json = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    fs::write(favorites_path(), json).map_err(|e| e.to_string())
}

/// Bindable continuous parameter target for 1-click right-click MIDI Learn.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MidiLearnTarget {
    DirectKnob(usize),
    ShiftKnob(usize),
    Macro(usize),
    DjFilter,
    DroneLevel,
    MutateAmount,
    FxRack(usize),
}

impl MidiLearnTarget {
    pub fn label(self) -> String {
        match self {
            Self::DirectKnob(i) => format!("K{}", i + 1),
            Self::ShiftKnob(i) => format!("SEL+K{}", i + 5),
            Self::Macro(i) => format!("E{}", i + 5),
            Self::DjFilter => "DJ FLT".to_string(),
            Self::DroneLevel => "DRONE".to_string(),
            Self::MutateAmount => "MUT%".to_string(),
            Self::FxRack(i) => format!("FX{}", i + 1),
        }
    }
}

/// Persistent MIDI CC -> Target map with built-in M-VAVE FM-1 default profile.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MidiLearnMap {
    pub bindings: Vec<(u8, MidiLearnTarget)>,
}

pub fn midi_learn_path() -> PathBuf {
    PathBuf::from("midi_learn.json")
}

impl MidiLearnMap {
    /// Default CC layout matching M-VAVE FM-1 & common 8-knob MIDI controllers.
    pub fn fm1_default() -> Self {
        let mut bindings = Vec::new();
        for i in 0..4 {
            bindings.push((1 + i as u8, MidiLearnTarget::DirectKnob(i)));
            bindings.push((16 + i as u8, MidiLearnTarget::DirectKnob(i)));
            bindings.push((70 + i as u8, MidiLearnTarget::DirectKnob(i)));
            bindings.push((5 + i as u8, MidiLearnTarget::Macro(i)));
            bindings.push((20 + i as u8, MidiLearnTarget::Macro(i)));
            bindings.push((74 + i as u8, MidiLearnTarget::Macro(i)));
            bindings.push((24 + i as u8, MidiLearnTarget::ShiftKnob(i)));
        }
        bindings.push((14, MidiLearnTarget::DjFilter));
        bindings.push((15, MidiLearnTarget::DroneLevel));
        Self { bindings }
    }

    pub fn bind(&mut self, cc: u8, target: MidiLearnTarget) {
        self.bindings.retain(|&(c, t)| c != cc && t != target);
        self.bindings.push((cc, target));
        self.bindings.sort_by_key(|&(c, _)| c);
    }

    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    pub fn get(&self, cc: u8) -> Option<MidiLearnTarget> {
        self.bindings
            .iter()
            .find(|&&(c, _)| c == cc)
            .map(|&(_, t)| t)
    }

    pub fn cc_for_target(&self, target: MidiLearnTarget) -> Option<u8> {
        self.bindings
            .iter()
            .find(|&&(_, t)| t == target)
            .map(|&(c, _)| c)
    }

    pub fn load_midi_learn() -> Self {
        let Ok(text) = fs::read_to_string(midi_learn_path()) else {
            return Self::fm1_default();
        };
        serde_json::from_str::<Self>(&text).unwrap_or_else(|_| Self::fm1_default())
    }

    pub fn save_midi_learn(&self) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(midi_learn_path(), json).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_json_roundtrip() {
        let snap = SceneSnapshot {
            bpm: 128.0,
            auto_arrange: true,
            kick_mask: 0x1111,
            snare_mask: 0x1010,
            hat_mask: 0x4444,
            meter_7_8: false,
            lead_engine: 6,
            drum_kit: 0,
            style_mode: 1,
            track_levels: [0.9, 0.5, 0.95],
            node_muted: [false; 5],
            node_params: [[0.5; 4]; 5],
            macros: [0.7, 0.6, 0.5, 0.4],
            drone_enabled: true,
            drone_level: 0.48,
            drone_mode: 2,
            arp_mode: 1,
            melody_div: 1,
            fx_rack: [0.2, 0.1, 0.0, 0.3],
            key_transpose: -2,
            user_melody: [60; 16],
            sample_masks: [0; 4],
        };
        let sess = SessionData {
            name: "Night Test".to_string(),
            seed: 48219,
            preset_name: Some("Berlin Warehouse".to_string()),
            snapshot: snap,
            pattern_bars: 4,
            kick_bars: [0x1111; 4],
            snare_bars: [0x1010; 4],
            hat_bars: [0x4444; 4],
            sample_bars: [[0; 4]; 4],
            melody_bars: [[60; 16]; 4],
            scenes: default_scenes(),
            mutate_gravity: 0.65,
            auto_mutate_bars: 8,
        };
        let json = serde_json::to_string(&sess).expect("serialize");
        let back: SessionData = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.name, "Night Test");
        assert_eq!(back.seed, 48219);
        assert_eq!(back.pattern_bars, 4);
        assert_eq!(back.auto_mutate_bars, 8);
    }

    #[test]
    fn midi_learn_fm1_default_and_rebind() {
        let mut map = MidiLearnMap::fm1_default();
        assert_eq!(map.get(1), Some(MidiLearnTarget::DirectKnob(0)));
        assert_eq!(map.get(14), Some(MidiLearnTarget::DjFilter));
        map.bind(42, MidiLearnTarget::DjFilter);
        assert_eq!(map.get(14), None);
        assert_eq!(map.get(42), Some(MidiLearnTarget::DjFilter));
        assert_eq!(map.cc_for_target(MidiLearnTarget::DjFilter), Some(42));
    }
}
