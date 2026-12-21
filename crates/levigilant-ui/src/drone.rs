//! Dedicated Dual-Drone synthesizer state, moods, automations, transitions & Niagara gestures.
//!
//! Inspired by Niagara Drift (Lyra-8 opposing breath, cross-mod, swell, morph transitions, gestures)
//! and Sillon (organic breathing harmonic bed). Pure Rust with zero audio-thread coupling.

use serde::{Deserialize, Serialize};

pub const DRONE_INTERVALS: [&str; 8] = [
    "SUB OCT", "FIFTH", "SHIMMER", "DARK 5TH", "MIN 3RD", "SUS4", "OCT+5TH", "UNISON",
];

pub const DRONE_GESTURE_NAMES: [&str; 4] = ["WEIGHT", "WASH", "SNARL", "SHIMMER"];

pub const DRONE_EVOLVE_TARGETS: [&str; 4] = ["CUT", "WAV", "XMD", "FX"];

pub const DRONE_KEY_NAMES: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

/// Full continuous & discrete parameter set for the `dub-space` Dual-Drone engine (`P8..P10`, `P16..P31`).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DroneParams {
    pub level: f32,
    pub interval: usize,
    pub wave: f32,
    pub sub: f32,
    pub detune: f32,
    pub cutoff: f32,
    pub reso: f32,
    pub lfo_rate: f32,
    pub lfo_depth: f32,
    pub drift: f32,
    pub xmod: f32,
    pub noise: f32,
    pub swell_depth: f32,
    pub swell_rate: f32,
    pub drive: f32,
    pub delay_send: f32,
    pub rev_send: f32,
    pub morph_time: f32,
    /// `None` = AUTO KEY (follows song root + transpose), `Some(0..11)` = manual chromatic root lock.
    pub manual_root: Option<usize>,
    /// Optional bass bias (`-1`, `0`, `+1`) affecting sub balance cleanly.
    pub octave_shift: i8,
}

impl Default for DroneParams {
    fn default() -> Self {
        DRONE_MOODS[0].params
    }
}

impl DroneParams {
    /// Converts a legacy `(mode, level)` preset hint into a curated full `DroneParams` patch.
    pub fn from_preset_default(mode: usize, level: f32) -> Self {
        let mut p = match mode {
            0 => DRONE_MOODS[7].params, // WARM SUB -> Tape Cloud / Sub Oct
            1 => DRONE_MOODS[0].params, // FIFTH -> Cathedral Fifth
            2 => DRONE_MOODS[1].params, // SHIMMER -> Abyss Shimmer
            _ => DRONE_MOODS[3].params, // DARK SUB -> Submerge Dark 5th
        };
        p.level = level.clamp(0.0, 1.0);
        p.manual_root = None;
        p
    }

    /// Morph glide duration in seconds (`0.08 s .. 6.0 s`), matching `dub-space`.
    pub fn morph_seconds(&self) -> f32 {
        0.08 + self.morph_time.clamp(0.0, 1.0).powi(2) * 5.92
    }

    /// Approximate opposing Ultra-LFO base frequency in Hz (`0.02 Hz .. 4.5 Hz`).
    pub fn lfo_hz(&self) -> f32 {
        0.02 * (self.lfo_rate.clamp(0.0, 1.0) * 7.81).exp2()
    }

    /// Approximate Swell length in beats (`64 beats .. 0.5 beat`).
    pub fn swell_beats(&self) -> f32 {
        64.0 * (-self.swell_rate.clamp(0.0, 1.0) * 7.0).exp2()
    }

    /// Effective chromatic root index `0..=11` given the active song root semitone.
    pub fn effective_root(&self, auto_root_semi: usize) -> usize {
        self.manual_root.unwrap_or(auto_root_semi) % 12
    }
}

#[derive(Copy, Clone, Debug)]
pub struct DroneMood {
    pub name: &'static str,
    pub hint: &'static str,
    pub params: DroneParams,
}

pub const DRONE_MOODS: [DroneMood; 8] = [
    DroneMood {
        name: "CATHEDRAL",
        hint: "Fifth organ-like breath, deep FDN hall",
        params: DroneParams {
            level: 0.58,
            interval: 1, // FIFTH
            wave: 0.48,
            sub: 0.30,
            detune: 0.34,
            cutoff: 0.44,
            reso: 0.22,
            lfo_rate: 0.18,
            lfo_depth: 0.48,
            drift: 0.28,
            xmod: 0.06,
            noise: 0.06,
            swell_depth: 0.22,
            swell_rate: 0.18,
            drive: 0.08,
            delay_send: 0.24,
            rev_send: 0.72,
            morph_time: 0.40,
            manual_root: None,
            octave_shift: 0,
        },
    },
    DroneMood {
        name: "ABYSS SHIM",
        hint: "Shimmer 9th mist with wide delay tails",
        params: DroneParams {
            level: 0.62,
            interval: 2, // SHIMMER
            wave: 0.34,
            sub: 0.18,
            detune: 0.56,
            cutoff: 0.62,
            reso: 0.26,
            lfo_rate: 0.24,
            lfo_depth: 0.55,
            drift: 0.36,
            xmod: 0.10,
            noise: 0.22,
            swell_depth: 0.34,
            swell_rate: 0.22,
            drive: 0.04,
            delay_send: 0.56,
            rev_send: 0.84,
            morph_time: 0.48,
            manual_root: None,
            octave_shift: 0,
        },
    },
    DroneMood {
        name: "LYRA BREATH",
        hint: "Opposing filter breath, drift & subtle cross-mod",
        params: DroneParams {
            level: 0.64,
            interval: 7, // UNISON
            wave: 0.58,
            sub: 0.36,
            detune: 0.46,
            cutoff: 0.42,
            reso: 0.38,
            lfo_rate: 0.14,
            lfo_depth: 0.76,
            drift: 0.52,
            xmod: 0.28,
            noise: 0.10,
            swell_depth: 0.42,
            swell_rate: 0.14,
            drive: 0.22,
            delay_send: 0.34,
            rev_send: 0.68,
            morph_time: 0.52,
            manual_root: None,
            octave_shift: 0,
        },
    },
    DroneMood {
        name: "SUBMERGE",
        hint: "Dark sub-fifth hull rumble & oceanic swell",
        params: DroneParams {
            level: 0.64,
            interval: 3, // DARK 5TH
            wave: 0.42,
            sub: 0.72,
            detune: 0.24,
            cutoff: 0.24,
            reso: 0.32,
            lfo_rate: 0.12,
            lfo_depth: 0.44,
            drift: 0.32,
            xmod: 0.14,
            noise: 0.16,
            swell_depth: 0.38,
            swell_rate: 0.16,
            drive: 0.16,
            delay_send: 0.18,
            rev_send: 0.58,
            morph_time: 0.45,
            manual_root: None,
            octave_shift: -1,
        },
    },
    DroneMood {
        name: "TANPURA ZEN",
        hint: "Meditative pure fifths with gentle harmonic sheen",
        params: DroneParams {
            level: 0.56,
            interval: 1, // FIFTH
            wave: 0.62,
            sub: 0.22,
            detune: 0.28,
            cutoff: 0.50,
            reso: 0.30,
            lfo_rate: 0.16,
            lfo_depth: 0.36,
            drift: 0.22,
            xmod: 0.04,
            noise: 0.04,
            swell_depth: 0.18,
            swell_rate: 0.12,
            drive: 0.06,
            delay_send: 0.28,
            rev_send: 0.66,
            morph_time: 0.42,
            manual_root: None,
            octave_shift: 0,
        },
    },
    DroneMood {
        name: "SOLAR DRIFT",
        hint: "Bright sus4 horizon with rhythmic stereo swell",
        params: DroneParams {
            level: 0.56,
            interval: 5, // SUS4
            wave: 0.38,
            sub: 0.20,
            detune: 0.48,
            cutoff: 0.66,
            reso: 0.18,
            lfo_rate: 0.26,
            lfo_depth: 0.46,
            drift: 0.30,
            xmod: 0.06,
            noise: 0.12,
            swell_depth: 0.48,
            swell_rate: 0.36,
            drive: 0.05,
            delay_send: 0.52,
            rev_send: 0.72,
            morph_time: 0.38,
            manual_root: None,
            octave_shift: 1,
        },
    },
    DroneMood {
        name: "SNARL CORE",
        hint: "Cross-modulated tape drive & resonant growl",
        params: DroneParams {
            level: 0.54,
            interval: 3, // DARK 5TH
            wave: 0.84,
            sub: 0.48,
            detune: 0.38,
            cutoff: 0.48,
            reso: 0.58,
            lfo_rate: 0.34,
            lfo_depth: 0.62,
            drift: 0.44,
            xmod: 0.62,
            noise: 0.14,
            swell_depth: 0.28,
            swell_rate: 0.42,
            drive: 0.64,
            delay_send: 0.32,
            rev_send: 0.46,
            morph_time: 0.26,
            manual_root: None,
            octave_shift: -1,
        },
    },
    DroneMood {
        name: "TAPE CLOUD",
        hint: "Soft sine/tri warmth wrapped in pink air mist",
        params: DroneParams {
            level: 0.54,
            interval: 0, // SUB OCT
            wave: 0.18,
            sub: 0.44,
            detune: 0.26,
            cutoff: 0.30,
            reso: 0.12,
            lfo_rate: 0.15,
            lfo_depth: 0.32,
            drift: 0.40,
            xmod: 0.02,
            noise: 0.28,
            swell_depth: 0.30,
            swell_rate: 0.20,
            drive: 0.10,
            delay_send: 0.20,
            rev_send: 0.62,
            morph_time: 0.46,
            manual_root: None,
            octave_shift: 0,
        },
    },
];

/// Automations, smooth scene transitions, and Niagara momentary/latched performance gestures.
#[derive(Clone, Debug)]
pub struct DroneAutoState {
    /// Harmonic interval wander interval in bars (`0=OFF`, `2`, `4`, `8`).
    pub wander_bars: u64,
    /// Multi-LFO parameter evolution automation.
    pub evolve_enabled: bool,
    pub evolve_depth: f32,
    pub evolve_speed: f32,
    pub evolve_phase: f32,
    /// `[CUTOFF, WAVE, XMOD, FX/SPACE]`
    pub evolve_targets: [bool; 4],
    /// Auto-morph smoothly between stored scenes `S1..S4` (or curated moods) every N bars (`0=OFF`, `4`, `8`, `16`).
    pub auto_morph_bars: u64,
    /// 4 user-storable drone scenes for smooth morphing transitions.
    pub scenes: [Option<DroneParams>; 4],
    pub active_scene: Option<usize>,
    pub scene_store_mode: bool,
    /// Niagara momentary/latched performance gestures: `[WEIGHT, WASH, SNARL, SHIMMER]`.
    pub gestures_latched: [bool; 4],
    pub gestures_held: [bool; 4],
    /// Last wander step index to step smoothly across musical intervals.
    wander_step: usize,
    /// Last auto-morph target index.
    morph_cursor: usize,
}

impl Default for DroneAutoState {
    fn default() -> Self {
        Self {
            wander_bars: 0,
            evolve_enabled: false,
            evolve_depth: 0.35,
            evolve_speed: 0.22,
            evolve_phase: 0.0,
            evolve_targets: [true, true, false, true],
            auto_morph_bars: 0,
            scenes: [None; 4],
            active_scene: None,
            scene_store_mode: false,
            gestures_latched: [false; 4],
            gestures_held: [false; 4],
            wander_step: 0,
            morph_cursor: 0,
        }
    }
}

impl DroneAutoState {
    pub fn gesture_active(&self, idx: usize) -> bool {
        idx < 4 && (self.gestures_latched[idx] || self.gestures_held[idx])
    }

    /// Computes live modulated parameters = base + Auto-Evolve multi-LFO offsets + active Gestures.
    pub fn effective_params(&self, base: &DroneParams) -> DroneParams {
        let mut out = *base;

        // Octave bias nudges sub presence cleanly without jumping pitch mid-note
        match out.octave_shift.cmp(&0) {
            std::cmp::Ordering::Less => out.sub = (out.sub + 0.22).clamp(0.0, 1.0),
            std::cmp::Ordering::Greater => out.sub = (out.sub - 0.16).clamp(0.0, 1.0),
            std::cmp::Ordering::Equal => {}
        }

        // Auto-Evolve: 4 incommensurate slow sine modulators
        if self.evolve_enabled && self.evolve_depth > 0.01 {
            let d = self.evolve_depth.clamp(0.0, 1.0);
            let p = self.evolve_phase;
            let s0 = (p * std::f32::consts::TAU).sin();
            let s1 = (p * std::f32::consts::TAU * 0.618 + 1.1).sin();
            let s2 = (p * std::f32::consts::TAU * 1.414 + 2.3).sin();
            let s3 = (p * std::f32::consts::TAU * 0.414 + 0.5).sin();
            if self.evolve_targets[0] {
                out.cutoff = (out.cutoff + s0 * 0.22 * d).clamp(0.06, 0.98);
            }
            if self.evolve_targets[1] {
                out.wave = (out.wave + s1 * 0.20 * d).clamp(0.0, 1.0);
            }
            if self.evolve_targets[2] {
                out.xmod = (out.xmod + s2 * 0.24 * d).clamp(0.0, 1.0);
            }
            if self.evolve_targets[3] {
                out.delay_send = (out.delay_send + s3 * 0.22 * d).clamp(0.0, 1.0);
                out.rev_send = (out.rev_send + s0 * 0.18 * d).clamp(0.0, 1.0);
                out.lfo_depth = (out.lfo_depth + s2 * 0.14 * d).clamp(0.0, 1.0);
            }
        }

        // Niagara Gesture 0: WEIGHT (heavy sub + low warm hull)
        if self.gesture_active(0) {
            out.sub = (out.sub + 0.42).clamp(0.0, 1.0);
            out.cutoff = (out.cutoff - 0.18).clamp(0.08, 0.98);
            out.drive = (out.drive + 0.18).clamp(0.0, 1.0);
            out.level = (out.level + 0.12).clamp(0.0, 1.0);
        }
        // Niagara Gesture 1: WASH (huge delay + cathedral reverb cloud)
        if self.gesture_active(1) {
            out.delay_send = (out.delay_send + 0.48).clamp(0.0, 1.0);
            out.rev_send = (out.rev_send + 0.42).clamp(0.0, 1.0);
            out.noise = (out.noise + 0.18).clamp(0.0, 1.0);
            out.cutoff = (out.cutoff + 0.10).clamp(0.08, 0.98);
        }
        // Niagara Gesture 2: SNARL (cross-mod Lyra growl + resonant tape drive)
        if self.gesture_active(2) {
            out.xmod = (out.xmod + 0.48).clamp(0.0, 1.0);
            out.drive = (out.drive + 0.50).clamp(0.0, 1.0);
            out.reso = (out.reso + 0.34).clamp(0.0, 0.94);
            out.wave = (out.wave + 0.25).clamp(0.0, 1.0);
        }
        // Niagara Gesture 3: SHIMMER (airy brightness + wide detune + ethereal swell)
        if self.gesture_active(3) {
            out.cutoff = (out.cutoff + 0.30).clamp(0.08, 0.98);
            out.detune = (out.detune + 0.28).clamp(0.0, 1.0);
            out.rev_send = (out.rev_send + 0.28).clamp(0.0, 1.0);
            out.swell_depth = (out.swell_depth + 0.20).clamp(0.0, 1.0);
        }

        out
    }

    /// Walks to the next musically consonant drone interval (for bar-synced `WANDER` automation).
    pub fn next_wander_interval(&mut self, current: usize) -> usize {
        const CYCLE: [usize; 6] = [1, 2, 5, 0, 4, 6]; // FIFTH -> SHIMMER -> SUS4 -> SUB OCT -> MIN 3RD -> OCT+5TH
        self.wander_step = (self.wander_step + 1) % CYCLE.len();
        let next = CYCLE[self.wander_step];
        if next == current {
            CYCLE[(self.wander_step + 1) % CYCLE.len()]
        } else {
            next
        }
    }

    /// Picks the next transition target for `AUTO-MORPH`: cycles stored custom scenes `S1..S4`
    /// if at least 2 exist, otherwise glides smoothly through curated moods.
    pub fn next_morph_target(
        &mut self,
        current_mood_idx: usize,
    ) -> (Option<usize>, usize, DroneParams) {
        let filled: Vec<usize> = self
            .scenes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|_| i))
            .collect();
        if filled.len() >= 2 {
            self.morph_cursor = (self.morph_cursor + 1) % filled.len();
            let slot = filled[self.morph_cursor];
            self.active_scene = Some(slot);
            (Some(slot), current_mood_idx, self.scenes[slot].unwrap())
        } else {
            let next_m = (current_mood_idx + 1) % DRONE_MOODS.len();
            (None, next_m, DRONE_MOODS[next_m].params)
        }
    }
}

/// Generates a fresh, musically coherent Dual-Drone patch from a 64-bit seed.
pub fn random_musical_drone(seed: u64, keep_level: f32) -> DroneParams {
    let mut z = seed ^ 0xA5A5_5A5A_1234_5678;
    let mut next_f = || -> f32 {
        z = z
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((z >> 40) as f32) / ((1u64 << 24) as f32)
    };
    let intervals = [0usize, 1, 2, 3, 4, 5, 6, 7];
    let iv = intervals[((next_f() * intervals.len() as f32) as usize).min(intervals.len() - 1)];
    DroneParams {
        level: keep_level.clamp(0.32, 0.85),
        interval: iv,
        wave: 0.16 + next_f() * 0.68,
        sub: 0.14 + next_f() * 0.56,
        detune: 0.18 + next_f() * 0.48,
        cutoff: 0.24 + next_f() * 0.48,
        reso: 0.10 + next_f() * 0.42,
        lfo_rate: 0.10 + next_f() * 0.28,
        lfo_depth: 0.28 + next_f() * 0.48,
        drift: 0.18 + next_f() * 0.44,
        xmod: next_f() * next_f() * 0.52,
        noise: next_f() * 0.28,
        swell_depth: 0.14 + next_f() * 0.42,
        swell_rate: 0.12 + next_f() * 0.34,
        drive: next_f() * next_f() * 0.48,
        delay_send: 0.16 + next_f() * 0.50,
        rev_send: 0.44 + next_f() * 0.44,
        morph_time: 0.30 + next_f() * 0.35,
        manual_root: None,
        octave_shift: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_params_applies_gestures_and_clamps() {
        let base = DRONE_MOODS[0].params;
        let mut auto = DroneAutoState {
            evolve_enabled: true,
            evolve_depth: 1.0,
            evolve_phase: 0.25,
            ..Default::default()
        };
        auto.gestures_latched[1] = true; // WASH
        auto.gestures_held[2] = true; // SNARL

        let eff = auto.effective_params(&base);
        assert!(eff.rev_send >= base.rev_send && eff.rev_send <= 1.0);
        assert!(eff.delay_send >= base.delay_send && eff.delay_send <= 1.0);
        assert!(eff.drive > base.drive && eff.drive <= 1.0);
        assert!(eff.xmod > base.xmod && eff.xmod <= 1.0);
        assert!((0.0..=1.0).contains(&eff.cutoff));
        assert!((0.0..=1.0).contains(&eff.wave));
    }

    #[test]
    fn legacy_mode_maps_cleanly_to_curated_moods() {
        let p0 = DroneParams::from_preset_default(0, 0.55);
        assert_eq!(p0.interval, 0);
        assert!((p0.level - 0.55).abs() < 1e-5);

        let p1 = DroneParams::from_preset_default(1, 0.62);
        assert_eq!(p1.interval, 1);

        let p2 = DroneParams::from_preset_default(2, 0.68);
        assert_eq!(p2.interval, 2);

        let p3 = DroneParams::from_preset_default(3, 0.44);
        assert_eq!(p3.interval, 3);
        assert!(p3.sub > 0.5);
    }

    #[test]
    fn auto_morph_cycles_scenes_or_moods() {
        let mut auto = DroneAutoState::default();
        let (slot, next_mood, _) = auto.next_morph_target(0);
        assert!(slot.is_none());
        assert_eq!(next_mood, 1);

        auto.scenes[0] = Some(DRONE_MOODS[2].params);
        auto.scenes[2] = Some(DRONE_MOODS[6].params);
        let (s1, _, p1) = auto.next_morph_target(1);
        assert_eq!(s1, Some(2));
        assert_eq!(p1.interval, DRONE_MOODS[6].params.interval);
    }
}
