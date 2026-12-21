//! State-of-the-art musical preset library organized by Category & Sub-preset (Sillon-inspired).
//!
//! Each preset selects a distinct combination of:
//! - Harmonic/rhythmic style (`style_mode`: 0..=6)
//! - Lead/Bass synthesis engine (`lead_engine`)
//! - Drum kit (`drum_kit`: 0..=7)
//! - 16-step Kick / Snare / Hat bitmasks (editable live in the Drum Sequencer tab)
//! - BPM, Mix levels, Macros, FX space & optional dual-breathing stereo Drone.

pub const LEAD_ENGINES: [&str; 12] = [
    "ACID 303",
    "REESE BASS",
    "ARGENT / INDUS",
    "DYSTOPIC BRASS",
    "FM PLUCK",
    "BASS HOUSE WUB",
    "MOOG LADDER",
    "FM-1 MINI 4-OP",
    "LUTE / HARP (KS)",
    "HURDY / PIPE",
    "RHODES / WURLI",
    "ANALOG STRINGS",
];

pub const DRUM_KITS: [&str; 8] = [
    "909 TECHNO",
    "DNB BREAK",
    "INDUS / PUNCH",
    "DUB / TRIBAL",
    "808 SUB",
    "HARDTEK / GABBER",
    "LO-FI 12-BIT",
    "IDM GLITCH",
];

pub const STYLE_NAMES: [&str; 8] = [
    "DnB Cm9",
    "Phrygian Techno",
    "Rock Em-C-G-D",
    "Dub Cm-Bb-Ab",
    "Dystopic Lydian",
    "House Dm9",
    "Dark Drop-C",
    "Medieval D Dorian",
];

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum PresetCategory {
    AmbientDrone,
    CinemaOst,
    GamingRetro,
    WorldMedieval,
    LoFiChill,
    SynthwaveAnalog,
    DubAndBass,
    HouseAndBass,
    TechnoAcid,
    HardtekRave,
    DnbIdm,
    IndustrialEbm,
}

impl PresetCategory {
    pub const ALL: [Self; 12] = [
        Self::AmbientDrone,
        Self::CinemaOst,
        Self::GamingRetro,
        Self::WorldMedieval,
        Self::LoFiChill,
        Self::SynthwaveAnalog,
        Self::DubAndBass,
        Self::HouseAndBass,
        Self::TechnoAcid,
        Self::HardtekRave,
        Self::DnbIdm,
        Self::IndustrialEbm,
    ];

    pub fn default_sample_pack(self) -> usize {
        match self {
            Self::AmbientDrone => 7,                      // WORLD PERC
            Self::CinemaOst => 6,                         // ORCHESTRA
            Self::GamingRetro => 8,                       // CHIP 8-BIT
            Self::WorldMedieval => 2,                     // MEDIEVAL
            Self::LoFiChill | Self::SynthwaveAnalog => 1, // LO-FI 12B
            Self::DubAndBass => 5,                        // DUB
            Self::HouseAndBass | Self::TechnoAcid => 0,   // 808/909
            Self::HardtekRave | Self::IndustrialEbm => 9, // INDUSTRIAL
            Self::DnbIdm => 3,                            // DNB
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AmbientDrone => "AMBIENT / DRONE",
            Self::CinemaOst => "CINEMA / OST",
            Self::GamingRetro => "GAMING / RETRO",
            Self::WorldMedieval => "WORLD / MEDIEVAL",
            Self::LoFiChill => "LO-FI / CHILL",
            Self::SynthwaveAnalog => "SYNTHWAVE / ANALOG",
            Self::DubAndBass => "DUB & BASS",
            Self::HouseAndBass => "HOUSE & BASS",
            Self::TechnoAcid => "TECHNO & ACID",
            Self::HardtekRave => "HARDTEK & RAVE",
            Self::DnbIdm => "DNB & IDM",
            Self::IndustrialEbm => "INDUSTRIAL / EBM",
        }
    }
}

/// Default independent melodic clock divider for a preset (`0=1/4x, 1=1/2x, 2=1x, 3=2x`).
pub fn preset_default_melody_div(p: &MusicalPreset) -> usize {
    match p.category {
        PresetCategory::AmbientDrone => 0,
        PresetCategory::CinemaOst => {
            if p.name.contains("Noir")
                || p.name.contains("Battle")
                || p.name.contains("Thriller")
                || p.name.contains("Castle")
            {
                1
            } else {
                0
            }
        }
        PresetCategory::WorldMedieval => {
            if p.name.contains("Tibetan") {
                0
            } else {
                1
            }
        }
        PresetCategory::GamingRetro => {
            if p.name.contains("Dungeon") || p.name.contains("Ghibli") {
                1
            } else {
                2
            }
        }
        PresetCategory::LoFiChill | PresetCategory::DubAndBass => 1,
        PresetCategory::DnbIdm => {
            if p.name.contains("Neurofunk")
                || p.name.contains("Jungle")
                || p.name.contains("Glitch")
            {
                1
            } else {
                2
            }
        }
        PresetCategory::HardtekRave => {
            if p.name.contains("Tribe") || p.name.contains("Frenchcore") {
                1
            } else {
                2
            }
        }
        PresetCategory::SynthwaveAnalog => {
            if p.name.contains("G-Funk") || p.name.contains("Outrun") {
                1
            } else {
                2
            }
        }
        PresetCategory::IndustrialEbm => {
            if p.name.contains("EBM") || p.name.contains("Darksynth") {
                2
            } else {
                1
            }
        }
        _ => 2,
    }
}

/// Default Sillon-inspired stereo background drone `(mode, level)` for a preset.
/// Mode mapping: `0 = WARM SUB`, `1 = FIFTH`, `2 = SHIMMER`, `3 = DARK SUB`.
pub fn preset_default_drone(p: &MusicalPreset) -> Option<(usize, f32)> {
    match p.category {
        PresetCategory::AmbientDrone => {
            if p.name.contains("Amb Mist") {
                Some((2, 0.64))
            } else if p.name.contains("Abyss") || p.name.contains("Aurora") {
                Some((2, 0.68))
            } else if p.name.contains("Submerge") {
                Some((3, 0.66))
            } else if p.name.contains("Zen") {
                Some((1, 0.62))
            } else {
                Some((0, 0.64)) // Zero Gravity Sleep Warm Sub
            }
        }
        PresetCategory::CinemaOst => {
            if p.name.contains("Interstellar") {
                Some((1, 0.64))
            } else if p.name.contains("Drama") {
                Some((1, 0.54))
            } else if p.name.contains("Horror") {
                Some((3, 0.64))
            } else if p.name.contains("Noir") {
                Some((0, 0.38))
            } else if p.name.contains("Dunes") {
                Some((3, 0.62))
            } else if p.name.contains("Battle") {
                Some((1, 0.50))
            } else if p.name.contains("Melancholy") {
                Some((0, 0.36))
            } else if p.name.contains("Thriller") {
                Some((3, 0.48))
            } else if p.name.contains("Castle") {
                Some((2, 0.52))
            } else {
                Some((3, 0.54)) // Dystopic Sci-Fi
            }
        }
        PresetCategory::GamingRetro => {
            if p.name.contains("Dungeon") {
                Some((1, 0.58))
            } else if p.name.contains("Stealth") {
                Some((3, 0.42))
            } else if p.name.contains("Ghibli") {
                Some((2, 0.36))
            } else {
                None
            }
        }
        PresetCategory::WorldMedieval => {
            if p.name.contains("Viking") {
                Some((3, 0.54))
            } else if p.name.contains("Tibetan") {
                Some((1, 0.66))
            } else {
                Some((1, 0.48))
            }
        }
        PresetCategory::LoFiChill => {
            if p.name.contains("Trip-Hop") {
                Some((3, 0.34))
            } else if p.name.contains("Dusty") {
                Some((0, 0.24))
            } else {
                None
            }
        }
        PresetCategory::SynthwaveAnalog if p.name.contains("Berlin School") => Some((2, 0.46)),
        PresetCategory::IndustrialEbm => {
            if p.name.contains("EBM") || p.name.contains("Darksynth") {
                None
            } else {
                Some((3, 0.36))
            }
        }
        PresetCategory::DubAndBass => {
            if p.name.contains("One-Drop") {
                Some((0, 0.34))
            } else if p.name.contains("Dubstep") {
                Some((3, 0.26))
            } else {
                None
            }
        }
        PresetCategory::TechnoAcid if p.name.contains("Dub Techno") => Some((3, 0.34)),
        PresetCategory::DnbIdm if p.name.contains("Ambient Glitch") => Some((2, 0.48)),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug)]
pub struct MusicalPreset {
    pub category: PresetCategory,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub bpm: f32,
    pub auto_arrange: bool,
    pub mute_drums: bool,
    pub meter_7_8: bool,
    pub style_mode: usize,
    pub lead_engine: usize,
    pub drum_kit: usize,
    pub kick_mask: u16,
    pub snare_mask: u16,
    pub hat_mask: u16,
    /// Track mix levels: `[Lead/Bass, Chords, Drums]`
    pub mix: [f32; 3],
    /// Global macros: `[Energy, Density, Tension, Morph]`
    pub macros: [f32; 4],
    /// Lead/Bass (N1) params: `[Color/Drive, Filter, Decay/Glide, Gain]`
    pub lead_params: [f32; 4],
    /// Chords (N2) params: `[Level, Spread, Filter, Sidechain]`
    pub chord_params: [f32; 4],
    /// FX Space (N4) params: `[Cutoff, Reso, DelayMix, ReverbMix]`
    pub fx_params: [f32; 4],
}

// Helper for readable 16-step bitmasks
const fn steps(s: &[u8]) -> u16 {
    let mut m = 0u16;
    let mut i = 0;
    while i < s.len() {
        m |= 1u16 << s[i];
        i += 1;
    }
    m
}

pub const PRESETS: &[MusicalPreset] = &[
    // ==================== AMBIENT / DRONE (6) ====================
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Amb Mist",
        subtitle: "58 BPM ethereal F Lydian bells, Sillon shimmer drone & vast mist reverb",
        bpm: 58.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 4,
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.22, 1.32, 0.00],
        macros: [0.34, 0.28, 0.24, 0.36],
        lead_params: [0.44, 0.56, 0.90, 0.92],
        chord_params: [0.88, 0.84, 0.58, 0.04],
        fx_params: [0.74, 0.20, 0.66, 0.90],
    },
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Deep Abyss Sonar",
        subtitle: "66 BPM underwater Lydian pings, shimmer drone & vast submarine echo",
        bpm: 66.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,  // F Lydian luminous abyss
        lead_engine: 7, // FM-1 Mini 4-Op
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.24, 1.32, 0.0],
        macros: [0.40, 0.32, 0.24, 0.50],
        lead_params: [0.10, 0.44, 0.84, 0.84],
        chord_params: [0.92, 0.80, 0.62, 0.12],
        fx_params: [0.78, 0.26, 0.64, 0.84],
    },
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Orbital Aurora",
        subtitle: "60 BPM weightless crystalline FM bells, Lydian shimmer drone & huge tail",
        bpm: 60.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,  // F Lydian
        lead_engine: 4, // FM Pluck / Bell
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.14, 1.28, 0.0],
        macros: [0.34, 0.28, 0.22, 0.36],
        lead_params: [0.65, 0.54, 0.88, 0.92],
        chord_params: [0.92, 0.80, 0.64, 0.04],
        fx_params: [0.70, 0.18, 0.68, 0.90],
    },
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Submerge Dark Sub",
        subtitle: "54 BPM deep underwater Cm Moog sub, slow dark fifth drone & warm hall",
        bpm: 54.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 6,
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.02, 1.12, 0.00],
        macros: [0.32, 0.24, 0.38, 0.30],
        lead_params: [0.34, 0.32, 0.90, 0.86],
        chord_params: [0.80, 0.82, 0.42, 0.04],
        fx_params: [0.62, 0.24, 0.58, 0.88],
    },
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Temple Zen Drone",
        subtitle: "62 BPM meditative Dm plucked bells, sparse deep gong & Sillon fifth drone",
        bpm: 62.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
        lead_engine: 4,
        drum_kit: 3,
        kick_mask: steps(&[0]),
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.04, 1.06, 0.72],
        macros: [0.36, 0.26, 0.22, 0.32],
        lead_params: [0.42, 0.54, 0.88, 0.86],
        chord_params: [0.82, 0.82, 0.54, 0.06],
        fx_params: [0.72, 0.18, 0.62, 0.88],
    },
    MusicalPreset {
        category: PresetCategory::AmbientDrone,
        name: "Zero Gravity Sleep",
        subtitle: "50 BPM weightless F Lydian analog strings, warm sub drone & endless space",
        bpm: 50.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 11, // ANALOG STRINGS
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.68, 1.18, 0.00],
        macros: [0.28, 0.20, 0.20, 0.34],
        lead_params: [0.32, 0.28, 0.96, 0.72],
        chord_params: [0.86, 0.86, 0.52, 0.04],
        fx_params: [0.64, 0.14, 0.68, 0.94],
    },
    // ==================== CINEMA / OST (5) ====================
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Dystopic Sci-Fi",
        subtitle: "Slow analog brass swells, F Lydian pads, dark sub drone & massive hall",
        bpm: 70.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,  // Dystopic Lydian
        lead_engine: 3, // Dystopic Brass
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.76, 0.88, 0.0],
        macros: [0.42, 0.32, 0.48, 0.46],
        lead_params: [0.58, 0.46, 0.88, 0.88],
        chord_params: [0.80, 0.82, 0.58, 0.04],
        fx_params: [0.72, 0.20, 0.54, 0.88],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Interstellar",
        subtitle: "64 BPM cathedral organ arpeggios, Cm9 vast chords & Sillon fifth drone",
        bpm: 64.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 0,  // Cm9 epic cathedral
        lead_engine: 7, // FM-1 Cathedral Organ (algo 2)
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.74, 0.96, 0.0],
        macros: [0.46, 0.40, 0.36, 0.48],
        lead_params: [0.58, 0.42, 0.88, 0.70],
        chord_params: [0.80, 0.84, 0.58, 0.06],
        fx_params: [0.76, 0.22, 0.56, 0.88],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Drama Pulse",
        subtitle: "68 BPM sweeping Cm9 analog strings, sparse cinema booms & fifth drone",
        bpm: 68.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 11, // ANALOG STRINGS
        drum_kit: 3,
        kick_mask: steps(&[0, 8]),
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.90, 0.94, 0.78],
        macros: [0.48, 0.36, 0.46, 0.44],
        lead_params: [0.56, 0.48, 0.86, 0.88],
        chord_params: [0.82, 0.82, 0.58, 0.16],
        fx_params: [0.74, 0.20, 0.52, 0.84],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Horror Tension",
        subtitle: "62 BPM eerie Phrygian brass, sparse cavernous booms & dark sub drone",
        bpm: 62.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian dark tension
        lead_engine: 3, // Dark Brass swells
        drum_kit: 3,    // Deep low boom
        kick_mask: steps(&[0]),
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.92, 0.94, 0.86],
        macros: [0.44, 0.26, 0.80, 0.62],
        lead_params: [0.76, 0.28, 0.92, 0.84],
        chord_params: [0.64, 0.86, 0.34, 0.04],
        fx_params: [0.54, 0.34, 0.52, 0.90],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Noir Midnight",
        subtitle: "74 BPM smoky Dm9 Rhodes electric piano, brushed groove & warm sub drone",
        bpm: 74.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
        lead_engine: 10, // RHODES / WURLI
        drum_kit: 6,
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [1.22, 1.14, 0.72],
        macros: [0.46, 0.46, 0.34, 0.38],
        lead_params: [0.22, 0.62, 0.80, 0.94],
        chord_params: [0.74, 0.72, 0.54, 0.42],
        fx_params: [0.78, 0.20, 0.46, 0.68],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Desert Dunes",
        subtitle: "72 BPM Phrygian bowed tagelharpa, vast gran cassa, gong & dark sub drone",
        bpm: 72.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // C Phrygian desert
        lead_engine: 9, // PolyBLEP Hurdy / Tagelharpa
        drum_kit: 3,
        kick_mask: steps(&[0]),
        snare_mask: steps(&[8]),
        hat_mask: 0,
        mix: [0.76, 0.74, 0.72],
        macros: [0.46, 0.30, 0.56, 0.44],
        lead_params: [0.56, 0.42, 0.86, 0.80],
        chord_params: [0.72, 0.80, 0.44, 0.08],
        fx_params: [0.70, 0.18, 0.48, 0.86],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Epic Battle",
        subtitle: "96 BPM heroic D Dorian stereo brass, orchestral timpani, clash cymbal & fifth drone",
        bpm: 96.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 7,  // Heroic D Dorian
        lead_engine: 3, // Wide Stereo CS-80 Brass
        drum_kit: 3,
        kick_mask: steps(&[0, 6, 8, 12]),
        snare_mask: steps(&[4, 10, 14]),
        hat_mask: 0,
        mix: [0.84, 0.82, 0.82],
        macros: [0.72, 0.46, 0.58, 0.42],
        lead_params: [0.62, 0.54, 0.82, 0.86],
        chord_params: [0.76, 0.82, 0.56, 0.14],
        fx_params: [0.80, 0.20, 0.34, 0.76],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Melancholy Piano",
        subtitle: "66 BPM intimate Dm9 felt Rhodes keys, lush Juno pad & warm sub drone",
        bpm: 66.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 5,   // Tender Dm9
        lead_engine: 10, // Fender Suitcase Rhodes Mk I
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.96, 0.88, 0.0],
        macros: [0.36, 0.28, 0.22, 0.34],
        lead_params: [0.16, 0.46, 0.86, 0.90],
        chord_params: [0.78, 0.82, 0.48, 0.04],
        fx_params: [0.72, 0.16, 0.44, 0.86],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Cyber Thriller",
        subtitle: "104 BPM tense Phrygian Moog ladder pulse, crisp 909 beats & dark drone",
        bpm: 104.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // C Phrygian tension
        lead_engine: 6, // Minimoog Ladder
        drum_kit: 0,    // Tight 909
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.86, 0.62, 0.86],
        macros: [0.66, 0.54, 0.68, 0.44],
        lead_params: [0.62, 0.42, 0.58, 0.88],
        chord_params: [0.56, 0.72, 0.44, 0.48],
        fx_params: [0.78, 0.26, 0.46, 0.66],
    },
    MusicalPreset {
        category: PresetCategory::CinemaOst,
        name: "Cine Fantasy Castle",
        subtitle: "76 BPM enchanted D Dorian Karplus harp, tubular bell D3 & shimmer drone",
        bpm: 76.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 7,  // Fairy D Dorian
        lead_engine: 8, // Karplus-Strong Lute / Harp
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.02, 0.86, 0.0],
        macros: [0.42, 0.38, 0.26, 0.38],
        lead_params: [0.40, 0.64, 0.86, 0.90],
        chord_params: [0.78, 0.84, 0.54, 0.04],
        fx_params: [0.78, 0.16, 0.52, 0.88],
    },
    // ==================== GAMING / RETRO (5) ====================
    MusicalPreset {
        category: PresetCategory::GamingRetro,
        name: "Arcade Boss 140",
        subtitle: "140 BPM fierce Phrygian chiptune-acid boss battle & tight glitch drums",
        bpm: 140.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian boss battle
        lead_engine: 0, // Biting square/saw chip-acid
        drum_kit: 7,    // Crisp glitch/8-bit perc
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [1.06, 0.58, 1.12],
        macros: [0.90, 0.82, 0.74, 0.58],
        lead_params: [0.88, 0.78, 0.40, 0.90],
        chord_params: [0.46, 0.54, 0.56, 0.62],
        fx_params: [0.90, 0.30, 0.26, 0.24],
    },
    MusicalPreset {
        category: PresetCategory::GamingRetro,
        name: "Retro 8-Bit Quest",
        subtitle: "124 BPM heroic Dm chip-FM adventure arp, crisp pulse beat & 8-bit grit",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm adventurous
        lead_engine: 7, // FM-1 crisp chip melody
        drum_kit: 7,    // 8-bit/glitch perc
        kick_mask: steps(&[0, 6, 8, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.02, 0.66, 1.04],
        macros: [0.78, 0.76, 0.46, 0.44],
        lead_params: [0.64, 0.74, 0.42, 0.90],
        chord_params: [0.58, 0.58, 0.62, 0.48],
        fx_params: [0.88, 0.22, 0.32, 0.32],
    },
    MusicalPreset {
        category: PresetCategory::GamingRetro,
        name: "Dungeon Synth Crypt",
        subtitle: "72 BPM dark fantasy D Dorian Karplus lute/harp, frame drum & fifth drone",
        bpm: 72.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 7,  // Medieval D Dorian
        lead_engine: 8, // LUTE / HARP (KS)
        drum_kit: 3,    // Frame drum
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[12]),
        hat_mask: 0,
        mix: [1.34, 1.12, 1.02],
        macros: [0.46, 0.44, 0.42, 0.32],
        lead_params: [0.48, 0.68, 0.78, 0.92],
        chord_params: [0.72, 0.64, 0.48, 0.04],
        fx_params: [0.78, 0.20, 0.44, 0.74],
    },
    MusicalPreset {
        category: PresetCategory::GamingRetro,
        name: "Cyber Stealth 112",
        subtitle: "112 BPM tense tactical Phrygian Reese bass, micro-glitch & dark drone",
        bpm: 112.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian dark stealth
        lead_engine: 1, // Reese bass
        drum_kit: 7,    // Micro-glitch perc
        kick_mask: steps(&[0, 6, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 5, 6, 10, 13, 14]),
        mix: [0.84, 0.50, 0.92],
        macros: [0.68, 0.68, 0.64, 0.50],
        lead_params: [0.56, 0.44, 0.68, 0.88],
        chord_params: [0.48, 0.62, 0.46, 0.62],
        fx_params: [0.80, 0.32, 0.44, 0.52],
    },
    MusicalPreset {
        category: PresetCategory::GamingRetro,
        name: "Ghibli Music Box",
        subtitle: "78 BPM tender F Lydian FM-1 music box, soft brush pulse & shimmer drone",
        bpm: 78.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 7,
        drum_kit: 3,
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.32, 1.28, 0.78],
        macros: [0.44, 0.48, 0.22, 0.36],
        lead_params: [0.12, 0.46, 0.82, 0.92],
        chord_params: [0.78, 0.74, 0.60, 0.32],
        fx_params: [0.80, 0.18, 0.44, 0.72],
    },
    // ==================== WORLD / MEDIEVAL (4) ====================
    MusicalPreset {
        category: PresetCategory::WorldMedieval,
        name: "Medieval War Tavern",
        subtitle: "96 BPM authentic D Dorian Karplus lute, medieval drums & fifth drone",
        bpm: 96.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 7,  // Medieval D Dorian
        lead_engine: 8, // LUTE / HARP (KS)
        drum_kit: 3,
        kick_mask: steps(&[0, 3, 8, 11]),
        snare_mask: steps(&[4, 12, 14]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.10, 0.66, 0.74],
        macros: [0.60, 0.48, 0.40, 0.36],
        lead_params: [0.46, 0.62, 0.74, 0.92],
        chord_params: [0.48, 0.56, 0.46, 0.04],
        fx_params: [0.84, 0.12, 0.24, 0.62],
    },
    MusicalPreset {
        category: PresetCategory::WorldMedieval,
        name: "Bardic Harp & Drum",
        subtitle: "100 BPM 7/8 Saltarello D Dorian Karplus harp, medieval drum & modal fifths",
        bpm: 100.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: true,
        style_mode: 7,  // Medieval D Dorian
        lead_engine: 8, // LUTE / HARP (KS)
        drum_kit: 3,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[6, 10]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12]),
        mix: [1.12, 0.68, 0.72],
        macros: [0.54, 0.44, 0.34, 0.32],
        lead_params: [0.38, 0.68, 0.80, 0.90],
        chord_params: [0.52, 0.58, 0.48, 0.04],
        fx_params: [0.82, 0.14, 0.28, 0.64],
    },
    MusicalPreset {
        category: PresetCategory::WorldMedieval,
        name: "Viking Nordic Ritual",
        subtitle: "86 BPM D Dorian hurdy-gurdy / tagelharpa, war drum & dark fifth drone",
        bpm: 86.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 7,  // Medieval D Dorian
        lead_engine: 9, // HURDY / PIPE
        drum_kit: 3,
        kick_mask: steps(&[0, 4, 8, 11]),
        snare_mask: steps(&[6, 12]),
        hat_mask: steps(&[0, 2, 4, 8, 10, 12]),
        mix: [0.76, 0.56, 0.72],
        macros: [0.64, 0.42, 0.48, 0.38],
        lead_params: [0.54, 0.44, 0.82, 0.76],
        chord_params: [0.46, 0.54, 0.42, 0.04],
        fx_params: [0.78, 0.18, 0.32, 0.66],
    },
    MusicalPreset {
        category: PresetCategory::WorldMedieval,
        name: "Tibetan Bowl Drone",
        subtitle: "54 BPM resonant Cm singing bells, sparse temple gong & fifth tanpura drone",
        bpm: 54.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 4,
        drum_kit: 3,
        kick_mask: steps(&[0]),
        snare_mask: 0,
        hat_mask: 0,
        mix: [1.02, 1.08, 0.70],
        macros: [0.34, 0.24, 0.26, 0.34],
        lead_params: [0.58, 0.48, 0.92, 0.86],
        chord_params: [0.80, 0.80, 0.48, 0.04],
        fx_params: [0.68, 0.24, 0.64, 0.90],
    },
    // ==================== LO-FI / CHILL (4) ====================
    MusicalPreset {
        category: PresetCategory::LoFiChill,
        name: "Lo-Fi 12-Bit Dusty",
        subtitle: "MPC60 12-bit boom-bap kit, warm Moog sub & dusty chords",
        bpm: 88.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 jazzy
        lead_engine: 6, // Moog Ladder warm sub
        drum_kit: 6,    // LO-FI 12-BIT
        kick_mask: steps(&[0, 7, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.92, 0.86, 0.62],
        macros: [0.56, 0.58, 0.28, 0.34],
        lead_params: [0.36, 0.56, 0.62, 0.90],
        chord_params: [0.76, 0.64, 0.60, 0.62],
        fx_params: [0.84, 0.20, 0.30, 0.44],
    },
    MusicalPreset {
        category: PresetCategory::LoFiChill,
        name: "Midnight Rhodes 12-Bit",
        subtitle: "Swung MPC60 drums, warm Rhodes/Wurli EP & deep vinyl warmth",
        bpm: 84.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,   // Dm9 soulful
        lead_engine: 10, // RHODES / WURLI
        drum_kit: 6,     // LO-FI 12-BIT
        kick_mask: steps(&[0, 9, 10]),
        snare_mask: steps(&[4, 12, 15]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.28, 1.24, 0.74],
        macros: [0.58, 0.54, 0.22, 0.40],
        lead_params: [0.28, 0.64, 0.70, 0.94],
        chord_params: [0.76, 0.70, 0.54, 0.58],
        fx_params: [0.74, 0.20, 0.38, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::LoFiChill,
        name: "Jazzhop 90s Vinyl",
        subtitle: "92 BPM golden-era MPC60 groove, mellow FM pluck & smoky chords",
        bpm: 92.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 4, // Warm Pluck
        drum_kit: 6,    // LO-FI 12-BIT
        kick_mask: steps(&[0, 3, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.26, 1.22, 0.76],
        macros: [0.60, 0.56, 0.24, 0.38],
        lead_params: [0.32, 0.60, 0.58, 0.94],
        chord_params: [0.78, 0.68, 0.56, 0.54],
        fx_params: [0.76, 0.20, 0.36, 0.54],
    },
    MusicalPreset {
        category: PresetCategory::LoFiChill,
        name: "Downtempo Trip-Hop",
        subtitle: "78 BPM dusty Bristol break, warm stereo Reese sub & dark sub drone",
        bpm: 78.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 1,
        drum_kit: 6,
        kick_mask: steps(&[0, 7, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.94, 0.84, 0.68],
        macros: [0.56, 0.54, 0.38, 0.42],
        lead_params: [0.34, 0.44, 0.82, 0.88],
        chord_params: [0.70, 0.70, 0.52, 0.48],
        fx_params: [0.76, 0.20, 0.48, 0.60],
    },
    // ==================== SYNTHWAVE / ANALOG (6) ====================
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "Outrun 80s Drive",
        subtitle: "108 BPM nostalgic Synthwave: sweeping CS-80 stereo brass, gated LinnDrum & Juno pads",
        bpm: 108.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 nostalgic neon synthwave
        lead_engine: 3, // Wide Stereo CS-80 Brass
        drum_kit: 0,    // 909 / LinnDrum
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.92, 0.66, 0.88],
        macros: [0.76, 0.68, 0.40, 0.44],
        lead_params: [0.58, 0.68, 0.72, 0.90],
        chord_params: [0.68, 0.78, 0.64, 0.68],
        fx_params: [0.88, 0.24, 0.44, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "Italo Disco Octave Moog",
        subtitle: "124 BPM Moroder/Bobby O driving 16th octave Minimoog bassline & crisp 909 clap",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 driving Italo disco
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,    // 909 punch
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.96, 0.56, 0.92],
        macros: [0.84, 0.78, 0.48, 0.42],
        lead_params: [0.74, 0.60, 0.38, 0.92],
        chord_params: [0.60, 0.64, 0.62, 0.68],
        fx_params: [0.90, 0.28, 0.38, 0.42],
    },
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "Berlin School Moog Seq",
        subtitle: "118 BPM Tangerine Dream cosmic ping-pong resonant sequence, sparse pulse & shimmer drone",
        bpm: 118.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,  // F Lydian cosmic sequence
        lead_engine: 0, // PolyBLEP 303/SH-101 resonant liquid sequencer
        drum_kit: 4,    // Sparse 808 deep pulse
        kick_mask: steps(&[0, 8]),
        snare_mask: 0,
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.96, 0.72, 0.42],
        macros: [0.64, 0.74, 0.58, 0.56],
        lead_params: [0.58, 0.66, 0.52, 0.90],
        chord_params: [0.72, 0.80, 0.58, 0.22],
        fx_params: [0.86, 0.46, 0.68, 0.76],
    },
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "P-Funk Moog Boogie",
        subtitle: "106 BPM Parliament/Bootsy rubbery Minimoog slap bass & funky 808 bounce",
        bpm: 106.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 funky Dorian
        lead_engine: 6, // MOOG LADDER
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 6, 8, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14, 15]),
        mix: [0.98, 0.46, 0.88],
        macros: [0.74, 0.72, 0.54, 0.42],
        lead_params: [0.78, 0.38, 0.48, 0.94],
        chord_params: [0.50, 0.56, 0.54, 0.58],
        fx_params: [0.88, 0.18, 0.24, 0.28],
    },
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "G-Funk West Coast Moog",
        subtitle: "94 BPM Dr. Dre deep gliding Minimoog sub-bass & laid-back West Coast clap",
        bpm: 94.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Cm West Coast minor
        lead_engine: 6, // MOOG LADDER
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 7, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.98, 0.52, 0.86],
        macros: [0.64, 0.56, 0.34, 0.38],
        lead_params: [0.62, 0.32, 0.76, 0.96],
        chord_params: [0.56, 0.62, 0.50, 0.52],
        fx_params: [0.82, 0.22, 0.34, 0.42],
    },
    MusicalPreset {
        category: PresetCategory::SynthwaveAnalog,
        name: "FM-1 Electric Keys",
        subtitle: "4-Operator DX/FM-1 tine bell & warm electric piano groove",
        bpm: 114.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 jazzy
        lead_engine: 7, // FM-1 MINI 4-OP (Algo 1 EP)
        drum_kit: 3,    // Soft perc
        kick_mask: steps(&[0, 6, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.94, 0.66, 0.82],
        macros: [0.60, 0.56, 0.24, 0.30],
        lead_params: [0.10, 0.54, 0.76, 0.88], // Algo 1 = EP / Bell
        chord_params: [0.62, 0.60, 0.58, 0.40],
        fx_params: [0.84, 0.18, 0.42, 0.54],
    },
    // ==================== DUB & BASS (4) ====================
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "Deep Roots One-Drop",
        subtitle: "76 BPM authentic Jamaican One Drop (kick+rim on beat 3), Moog sub & tape echo",
        bpm: 76.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Cm warm dub
        lead_engine: 6, // MOOG LADDER
        drum_kit: 3,    // Dub Perc (roots kick + woody rimshot)
        kick_mask: steps(&[8]),
        snare_mask: steps(&[8]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [1.04, 0.68, 0.96],
        macros: [0.58, 0.46, 0.20, 0.32],
        lead_params: [0.36, 0.40, 0.74, 0.94],
        chord_params: [0.64, 0.64, 0.52, 0.48],
        fx_params: [0.86, 0.22, 0.64, 0.58],
    },
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "UK Steppers",
        subtitle: "Sound-system 4/4 roots kick, crisp rimshot & heavy bass",
        bpm: 138.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 1, // Reese Sub
        drum_kit: 3,    // Dub Perc
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[1, 2, 5, 6, 9, 10, 13, 14]),
        mix: [0.80, 0.58, 0.94],
        macros: [0.78, 0.68, 0.46, 0.52],
        lead_params: [0.34, 0.38, 0.72, 0.88],
        chord_params: [0.58, 0.58, 0.54, 0.68],
        fx_params: [0.76, 0.28, 0.56, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "UK Dubstep 140",
        subtitle: "140 BPM true half-time (snare on beat 3), dark Phrygian wub & deep sub space",
        bpm: 140.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark C Phrygian
        lead_engine: 5, // Bass House / Dubstep Wub
        drum_kit: 3,    // Dub / heavy snare
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[8]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.92, 0.44, 0.92],
        macros: [0.82, 0.64, 0.58, 0.24], // morph=0.24 -> heavy half-time wobble
        lead_params: [0.78, 0.48, 0.72, 0.94],
        chord_params: [0.46, 0.58, 0.44, 0.72],
        fx_params: [0.84, 0.30, 0.46, 0.48],
    },
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "Trap / Phonk 808",
        subtitle: "142 BPM half-time 808 sub bounce, dark FM-1 cowbell motif & rapid hats",
        bpm: 142.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark C Phrygian
        lead_engine: 7, // FM-1 metallic cowbell/bell
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 6, 10]),
        snare_mask: steps(&[8]),
        hat_mask: 0xFFFF,
        mix: [0.86, 0.42, 0.94],
        macros: [0.80, 0.76, 0.66, 0.48],
        lead_params: [0.58, 0.64, 0.46, 0.90],
        chord_params: [0.38, 0.52, 0.44, 0.72],
        fx_params: [0.86, 0.26, 0.34, 0.36],
    },
    // ==================== HOUSE & BASS (6) ====================
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "Night Bass Wub",
        subtitle: "Massive sub + rubbery harmonic FM triplet wub, dry 4/4 kick & crisp clap",
        bpm: 126.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // C Phrygian dark club bass
        lead_engine: 5, // BASS HOUSE WUB
        drum_kit: 0,    // 909 punchy club kit
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14, 15]),
        mix: [0.90, 0.26, 0.92],
        macros: [0.84, 0.66, 0.44, 0.48], // morph=0.48 -> triplet bounce!
        lead_params: [0.60, 0.56, 0.64, 0.94],
        chord_params: [0.30, 0.48, 0.44, 0.85],
        fx_params: [0.84, 0.18, 0.14, 0.18],
    },
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "Dirty G-House",
        subtitle: "Warm overdriven FM growl, minimal offbeat groove & heavy low-end",
        bpm: 125.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm groovy club
        lead_engine: 5, // BASS HOUSE WUB
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 5, 6, 10, 14]),
        mix: [0.90, 0.22, 0.90],
        macros: [0.84, 0.62, 0.52, 0.24], // half-time heavy womp
        lead_params: [0.74, 0.48, 0.68, 0.94],
        chord_params: [0.24, 0.45, 0.36, 0.88],
        fx_params: [0.82, 0.20, 0.14, 0.16],
    },
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "UK Garage 2-Step",
        subtitle: "132 BPM swung 2-step UKG shuffle, classic FM-1 organ bass & soulful Dm9 chords",
        bpm: 132.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Soulful Dm9
        lead_engine: 7, // FM-1 Solid Organ Bass (Algo 2)
        drum_kit: 1,    // Snappy tight 2-step break kit
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 3, 6, 10, 11, 14]),
        mix: [1.06, 0.84, 1.06],
        macros: [0.72, 0.62, 0.32, 0.40],
        lead_params: [0.36, 0.56, 0.48, 0.92],
        chord_params: [0.72, 0.64, 0.60, 0.48],
        fx_params: [0.84, 0.14, 0.28, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "Deep House",
        subtitle: "Velvet Dm9 chords, warm FM pluck bass & classic offbeat hat",
        bpm: 122.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // House Dm9
        lead_engine: 4, // FM Pluck
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.66, 0.74, 0.86],
        macros: [0.62, 0.58, 0.26, 0.40],
        lead_params: [0.22, 0.42, 0.54, 0.80],
        chord_params: [0.72, 0.56, 0.64, 0.64],
        fx_params: [0.78, 0.26, 0.38, 0.50],
    },
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "Afro Tech",
        subtitle: "Driving syncopated Cm tribal percussion, deep bass & warm chords",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Cm tribal harmonic variety
        lead_engine: 1, // Warm Sub
        drum_kit: 3,    // Dub/Perc
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[3, 6, 10, 14]),
        hat_mask: 0xFFFF,
        mix: [0.68, 0.62, 0.94],
        macros: [0.74, 0.74, 0.42, 0.52],
        lead_params: [0.28, 0.44, 0.58, 0.80],
        chord_params: [0.64, 0.58, 0.60, 0.64],
        fx_params: [0.80, 0.30, 0.36, 0.44],
    },
    MusicalPreset {
        category: PresetCategory::HouseAndBass,
        name: "Melodic Sunset House",
        subtitle: "Soaring F Lydian brass lead, wide sunset chords & 909 pulse",
        bpm: 126.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,  // F Lydian uplifting
        lead_engine: 3, // Dystopic Brass
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.74, 0.70, 0.88],
        macros: [0.74, 0.66, 0.50, 0.54],
        lead_params: [0.54, 0.62, 0.66, 0.84],
        chord_params: [0.68, 0.64, 0.68, 0.64],
        fx_params: [0.84, 0.34, 0.46, 0.60],
    },
    // ==================== TECHNO & ACID (6) ====================
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "Berlin Warehouse",
        subtitle: "Pounding 909 4/4, dark Phrygian acid stabs & industrial room",
        bpm: 134.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian Techno
        lead_engine: 0, // Acid 303
        drum_kit: 0,    // 909 Techno
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.88, 0.42, 1.04],
        macros: [0.88, 0.76, 0.66, 0.52],
        lead_params: [0.20, 0.62, 0.44, 0.88],
        chord_params: [0.40, 0.52, 0.42, 0.76],
        fx_params: [0.90, 0.40, 0.24, 0.30],
    },
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "Dub Techno Chords",
        subtitle: "120 BPM Basic Channel deep filtered Cm chords, ping-pong echo & dark drone",
        bpm: 120.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Dub minor
        lead_engine: 4, // FM Pluck
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.66, 0.82, 0.94],
        macros: [0.58, 0.50, 0.30, 0.42],
        lead_params: [0.30, 0.44, 0.54, 0.74],
        chord_params: [0.68, 0.62, 0.52, 0.68],
        fx_params: [0.76, 0.34, 0.68, 0.70],
    },
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "Melodic Techno Moog",
        subtitle: "130 BPM Bodzin-style thick rolling Minimoog bass, wide pads & pounding 909",
        bpm: 130.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark C Phrygian
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,    // 909 TECHNO
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14, 15]),
        mix: [0.92, 0.58, 0.92],
        macros: [0.84, 0.74, 0.58, 0.48],
        lead_params: [0.84, 0.50, 0.56, 0.92],
        chord_params: [0.58, 0.68, 0.58, 0.74],
        fx_params: [0.86, 0.36, 0.48, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "303 Acid Rave",
        subtitle: "Squelchy 303 saw line, resonant sweep & pounding 909",
        bpm: 138.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Acid/House
        lead_engine: 0, // Acid 303
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.92, 0.48, 1.00],
        macros: [0.92, 0.84, 0.74, 0.66],
        lead_params: [0.12, 0.84, 0.42, 0.88],
        chord_params: [0.48, 0.52, 0.54, 0.70],
        fx_params: [0.92, 0.72, 0.40, 0.38],
    },
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "Psytrance Rolling 142",
        subtitle: "142 BPM hypnotic 4/4 kick, tight rolling 16th Phrygian acid & dry pump",
        bpm: 142.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian psytrance
        lead_engine: 0, // Tight rolling 16th acid/bass
        drum_kit: 0,    // Punchy 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.90, 0.38, 0.96],
        macros: [0.88, 0.86, 0.68, 0.56],
        lead_params: [0.34, 0.76, 0.34, 0.90],
        chord_params: [0.40, 0.58, 0.52, 0.78],
        fx_params: [0.90, 0.48, 0.38, 0.28],
    },
    MusicalPreset {
        category: PresetCategory::TechnoAcid,
        name: "Schranz Peak 148",
        subtitle: "148 BPM relentless saturated Schranz kick, dark FM-1 bleeps & industrial drive",
        bpm: 148.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian
        lead_engine: 7, // FM-1 Metallic Techno
        drum_kit: 5,    // Saturated Hardtek/Schranz kick
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.76, 0.34, 0.88],
        macros: [0.90, 0.82, 0.72, 0.54],
        lead_params: [0.68, 0.62, 0.40, 0.88],
        chord_params: [0.34, 0.48, 0.46, 0.82],
        fx_params: [0.90, 0.36, 0.24, 0.22],
    },
    // ==================== HARDTEK & RAVE (3) ====================
    MusicalPreset {
        category: PresetCategory::HardtekRave,
        name: "90s Breakbeat Rave",
        subtitle: "144 BPM Prodigy/Altern-8 breakbeat energy, euphoric stabs & 303 bite",
        bpm: 144.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 rave
        lead_engine: 0, // Acid 303
        drum_kit: 1,    // Breakbeat kit
        kick_mask: steps(&[0, 2, 10]),
        snare_mask: steps(&[4, 12, 15]),
        hat_mask: 0xAAAA,
        mix: [1.26, 1.08, 1.32],
        macros: [0.92, 0.86, 0.64, 0.58],
        lead_params: [0.46, 0.76, 0.48, 0.94],
        chord_params: [0.70, 0.66, 0.72, 0.72],
        fx_params: [0.90, 0.48, 0.36, 0.42],
    },
    MusicalPreset {
        category: PresetCategory::HardtekRave,
        name: "Tribe Tekno 176",
        subtitle: "Pounding 176 BPM Tribe kick, offbeat Reese/tribal bass & rave pump",
        bpm: 176.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian
        lead_engine: 1, // Reese / Tribal offbeat bass (distinct from Acidcore 303!)
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12, 15]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.82, 0.36, 0.90],
        macros: [0.92, 0.84, 0.76, 0.50],
        lead_params: [0.78, 0.66, 0.48, 0.92],
        chord_params: [0.36, 0.48, 0.50, 0.86],
        fx_params: [0.92, 0.38, 0.22, 0.22],
    },
    MusicalPreset {
        category: PresetCategory::HardtekRave,
        name: "Frenchcore 192",
        subtitle: "192 BPM authentic Frenchcore offbeat kick-bass & relentless hardcore stab",
        bpm: 192.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,  // Dark Drop-C
        lead_engine: 1, // Reese / Hardcore Bass
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.82, 0.38, 0.88],
        macros: [0.94, 0.88, 0.82, 0.56],
        lead_params: [0.86, 0.72, 0.50, 0.94],
        chord_params: [0.40, 0.50, 0.54, 0.88],
        fx_params: [0.92, 0.36, 0.18, 0.18],
    },
    // ==================== DNB & IDM (6) ====================
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "Liquid DnB",
        subtitle: "Rolling stereo Reese sub, warm Cm9 chords & smooth two-step",
        bpm: 174.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 1, // Reese Bass
        drum_kit: 1,    // DnB Break
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.80, 0.56, 0.86],
        macros: [0.76, 0.68, 0.28, 0.42],
        lead_params: [0.30, 0.44, 0.80, 0.90],
        chord_params: [0.62, 0.58, 0.60, 0.52],
        fx_params: [0.84, 0.14, 0.22, 0.36],
    },
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "Neurofunk",
        subtitle: "Warm rolling C Phrygian Reese, tight two-step breakbeat & punchy sub",
        bpm: 176.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark C Phrygian
        lead_engine: 1, // Band-limited Stereo Reese Bass
        drum_kit: 1,    // Smooth tight DnB Break
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14, 15]),
        mix: [0.86, 0.22, 0.88],
        macros: [0.86, 0.72, 0.58, 0.54],
        lead_params: [0.58, 0.52, 0.78, 0.92],
        chord_params: [0.34, 0.64, 0.42, 0.74],
        fx_params: [0.82, 0.18, 0.10, 0.16],
    },
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "Dark Jungle",
        subtitle: "Syncopated jungle break, deep sub & dubby space",
        bpm: 170.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3, // Dub minor
        lead_engine: 1,
        drum_kit: 1,
        kick_mask: steps(&[0, 2, 10]),
        snare_mask: steps(&[4, 9, 12, 15]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.88, 0.54, 0.96],
        macros: [0.80, 0.72, 0.46, 0.46],
        lead_params: [0.36, 0.38, 0.84, 0.90],
        chord_params: [0.46, 0.62, 0.46, 0.60],
        fx_params: [0.78, 0.18, 0.36, 0.40],
    },
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "Soulful Roller 174",
        subtitle: "174 BPM rolling liquid break, soulful Rhodes keys & warm sub bass",
        bpm: 174.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,   // Cm9 soulful
        lead_engine: 10, // RHODES / WURLI
        drum_kit: 1,     // DNB BREAK
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.28, 1.12, 1.28],
        macros: [0.76, 0.74, 0.42, 0.48],
        lead_params: [0.24, 0.54, 0.68, 0.92],
        chord_params: [0.76, 0.70, 0.66, 0.68],
        fx_params: [0.86, 0.18, 0.42, 0.52],
    },
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "IDM Broken 7/8",
        subtitle: "Odd 7/8 crystalline FM-1 melody, chopped breakbeat & glitch",
        bpm: 138.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: true,
        style_mode: 4,  // Dystopic Lydian
        lead_engine: 7, // FM-1 Mini 4-Op
        drum_kit: 7,    // IDM GLITCH
        kick_mask: steps(&[0, 5, 9, 13]),
        snare_mask: steps(&[3, 7, 11]),
        hat_mask: steps(&[0, 1, 3, 5, 6, 8, 10, 12, 13]),
        mix: [1.08, 0.84, 1.16],
        macros: [0.76, 0.82, 0.64, 0.58],
        lead_params: [0.62, 0.70, 0.44, 0.94],
        chord_params: [0.72, 0.72, 0.62, 0.52],
        fx_params: [0.84, 0.36, 0.52, 0.60],
    },
    MusicalPreset {
        category: PresetCategory::DnbIdm,
        name: "Ambient Glitch Acid",
        subtitle: "Liquid 303 braindance, micro-syncopated percussion & wide FDN",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 0, // Acid 303 liquid
        drum_kit: 7,    // IDM GLITCH
        kick_mask: steps(&[0, 6, 11]),
        snare_mask: steps(&[4, 9, 14]),
        hat_mask: steps(&[1, 3, 6, 7, 10, 13, 15]),
        mix: [1.30, 1.16, 1.32],
        macros: [0.72, 0.74, 0.52, 0.62],
        lead_params: [0.56, 0.64, 0.58, 0.84],
        chord_params: [0.70, 0.74, 0.62, 0.48],
        fx_params: [0.82, 0.38, 0.58, 0.72],
    },
    // ==================== INDUSTRIAL / EBM (6) ====================
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "Gesaffelstein Midtempo",
        subtitle: "104 BPM cold midtempo industrial: Argent chainsaw bass, heavy stomp & dark sub drone",
        bpm: 104.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian dark tension
        lead_engine: 2, // ARGENT / INDUS
        drum_kit: 0,    // 909 punch
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.98, 0.54, 0.92],
        macros: [0.86, 0.72, 0.66, 0.48],
        lead_params: [0.76, 0.64, 0.46, 0.92],
        chord_params: [0.52, 0.68, 0.50, 0.62],
        fx_params: [0.88, 0.24, 0.34, 0.46],
    },
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "EBM Body Sequence",
        subtitle: "124 BPM classic Belgian EBM: driving 16th octave Moog sequence & metallic 909 clap",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian EBM
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14, 15]),
        mix: [0.96, 0.48, 0.94],
        macros: [0.88, 0.78, 0.64, 0.44],
        lead_params: [0.80, 0.64, 0.34, 0.94],
        chord_params: [0.46, 0.56, 0.58, 0.68],
        fx_params: [0.90, 0.26, 0.30, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "Darksynth Turbo",
        subtitle: "132 BPM Carpenter Brut / Perturbator overdrive: ripping Argent arp & gated LinnDrum",
        bpm: 132.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 dark arcade drive
        lead_engine: 2, // ARGENT / INDUS
        drum_kit: 0,    // 909 / LinnDrum
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.94, 0.64, 0.92],
        macros: [0.92, 0.82, 0.70, 0.52],
        lead_params: [0.82, 0.74, 0.42, 0.92],
        chord_params: [0.64, 0.74, 0.66, 0.68],
        fx_params: [0.90, 0.26, 0.36, 0.44],
    },
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "Argent Cyber Grind",
        subtitle: "128 BPM DOOM-style multiband chainsaw synth, syncopated Gabber kick & sub grind",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,  // Dark Drop-C
        lead_engine: 2, // ARGENT / INDUS
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 3, 6, 8, 11, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.02, 0.44, 0.88],
        macros: [0.96, 0.84, 0.82, 0.50],
        lead_params: [0.92, 0.70, 0.44, 0.94],
        chord_params: [0.44, 0.60, 0.54, 0.58],
        fx_params: [0.90, 0.20, 0.24, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "NIN Industrial Dirge",
        subtitle: "98 BPM brooding mechanical 303 diode grind, halftime 808 stomp & dark atmosphere",
        bpm: 98.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Cm brooding minor
        lead_engine: 0, // ACID 303 diode ladder
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 6, 8, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.96, 0.58, 0.90],
        macros: [0.78, 0.66, 0.72, 0.54],
        lead_params: [0.82, 0.58, 0.56, 0.90],
        chord_params: [0.58, 0.70, 0.48, 0.44],
        fx_params: [0.84, 0.34, 0.44, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::IndustrialEbm,
        name: "Berlin Industrial Techno",
        subtitle: "138 BPM warehouse Reese bass, pounding Gabber kick, metallic hats & cavern reverb",
        bpm: 138.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian warehouse
        lead_engine: 1, // REESE BASS
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.94, 0.48, 0.92],
        macros: [0.92, 0.78, 0.74, 0.56],
        lead_params: [0.76, 0.56, 0.52, 0.90],
        chord_params: [0.46, 0.64, 0.46, 0.74],
        fx_params: [0.86, 0.28, 0.42, 0.52],
    },
];

pub fn presets_in_category(
    category: PresetCategory,
) -> impl Iterator<Item = (usize, &'static MusicalPreset)> {
    PRESETS
        .iter()
        .enumerate()
        .filter(move |(_, p)| p.category == category)
}

#[cfg(test)]
mod mastering_audit {
    use super::*;
    use levigilant_abi::{DEFAULT_BLOCK_SIZE, MAX_PARAMS};
    use levigilant_engine::{
        AudioCommand, HotReloadCoordinator, NodeId, NodeWatchSpec, PatchCable, RealtimeCore,
    };
    use rtrb::RingBuffer;
    use std::io::Write;
    use std::path::PathBuf;

    fn cable(
        from_node: NodeId,
        from_ch: usize,
        to_node: NodeId,
        to_ch: usize,
        gain: f32,
    ) -> PatchCable {
        PatchCable {
            from_node: from_node.0 as usize,
            from_ch,
            to_node: to_node.0 as usize,
            to_ch,
            gain,
        }
    }

    fn write_wav_16bit_stereo(path: &std::path::Path, sr: u32, left: &[f32], right: &[f32]) {
        let n = left.len().min(right.len());
        let data_bytes = (n * 4) as u32;
        let mut f = std::fs::File::create(path).expect("create wav");
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
        f.write_all(&2u16.to_le_bytes()).unwrap(); // Stereo
        f.write_all(&sr.to_le_bytes()).unwrap();
        f.write_all(&(sr * 4).to_le_bytes()).unwrap();
        f.write_all(&4u16.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_bytes.to_le_bytes()).unwrap();
        for i in 0..n {
            let l = (left[i].clamp(-1.0, 1.0) * 32767.0) as i16;
            let r = (right[i].clamp(-1.0, 1.0) * 32767.0) as i16;
            f.write_all(&l.to_le_bytes()).unwrap();
            f.write_all(&r.to_le_bytes()).unwrap();
        }
    }

    #[test]
    #[ignore]
    fn render_mastering_audit_wavs() {
        let out_dir = PathBuf::from("/tmp/levigilant_audit");
        let _ = std::fs::create_dir_all(&out_dir);
        let wasm_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release");
        let sr = 48_000u32;
        let render_secs = 3;
        let total_frames = (sr as usize) * render_secs;

        let mut p_clock_init = [0.0; MAX_PARAMS];
        p_clock_init[0] = 0.65;
        p_clock_init[1] = 0.15;
        p_clock_init[2] = 0.30;
        p_clock_init[3] = 0.40;
        let mut p_perc_init = [0.0; MAX_PARAMS];
        p_perc_init[0] = 0.88;
        p_perc_init[1] = 0.68;
        p_perc_init[2] = 0.52;
        p_perc_init[3] = 0.72;
        let specs = vec![
            NodeWatchSpec {
                node: NodeId(0),
                package_name: "clock-logic".to_string(),
                wasm_path: wasm_dir.join("clock_logic.wasm"),
                initial_params: p_clock_init,
            },
            NodeWatchSpec {
                node: NodeId(1),
                package_name: "fm-voice".to_string(),
                wasm_path: wasm_dir.join("fm_voice.wasm"),
                initial_params: [0.0; MAX_PARAMS],
            },
            NodeWatchSpec {
                node: NodeId(2),
                package_name: "chord-pad".to_string(),
                wasm_path: wasm_dir.join("chord_pad.wasm"),
                initial_params: [0.0; MAX_PARAMS],
            },
            NodeWatchSpec {
                node: NodeId(3),
                package_name: "perc-synth".to_string(),
                wasm_path: wasm_dir.join("perc_synth.wasm"),
                initial_params: p_perc_init,
            },
            NodeWatchSpec {
                node: NodeId(4),
                package_name: "dub-space".to_string(),
                wasm_path: wasm_dir.join("dub_space.wasm"),
                initial_params: [0.0; MAX_PARAMS],
            },
        ];

        for (idx, p) in PRESETS.iter().enumerate() {
            let (mut cmd_tx, cmd_rx) = RingBuffer::new(256);
            let (telem_tx, _telem_rx) = RingBuffer::new(64);
            let (trash_tx, _trash_rx) = RingBuffer::new(16);

            let mut core = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, 64);
            core.set_sample_rate(sr as f32);
            let mut coord =
                HotReloadCoordinator::new(specs.clone(), sr as f32, DEFAULT_BLOCK_SIZE).unwrap();
            let evs = coord.load_all(&mut cmd_tx);
            if idx == 0 {
                println!("load_all events: {evs:?}");
            }

            let _ = cmd_tx.push(AudioCommand::SetOutputNode(NodeId(4)));
            for c in [
                cable(NodeId(1), 0, NodeId(4), 0, p.mix[0]),
                cable(NodeId(1), 1, NodeId(4), 1, p.mix[0]),
                cable(NodeId(2), 0, NodeId(4), 0, p.mix[1]),
                cable(NodeId(2), 1, NodeId(4), 1, p.mix[1]),
                cable(NodeId(3), 0, NodeId(4), 0, p.mix[2]),
                cable(NodeId(3), 1, NodeId(4), 1, p.mix[2]),
            ] {
                let _ = cmd_tx.push(AudioCommand::SetCable(c));
            }
            let _ = cmd_tx.push(AudioCommand::SetPlaying(true));
            let _ = cmd_tx.push(AudioCommand::SetBpm(p.bpm));
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 8,
                value: p.kick_mask as f32 / 65535.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 9,
                value: p.snare_mask as f32 / 65535.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 10,
                value: p.hat_mask as f32 / 65535.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 11,
                value: p.style_mode as f32 / 7.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 12,
                value: if p.meter_7_8 { 1.0 } else { 0.0 },
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 16,
                value: preset_default_melody_div(p) as f32 / 3.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(1),
                index: 8,
                value: p.lead_engine as f32 / 11.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(2),
                index: 8,
                value: p.style_mode as f32 / 7.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(2),
                index: 10,
                value: if p.meter_7_8 { 1.0 } else { 0.0 },
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(3),
                index: 8,
                value: p.drum_kit as f32 / 7.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeMuted {
                node: NodeId(3),
                muted: p.mute_drums,
            });
            for (i, &v) in p.macros.iter().enumerate() {
                let _ = cmd_tx.push(AudioCommand::SetMacro {
                    index: i as u8,
                    value: v,
                });
            }
            for (i, &v) in p.lead_params.iter().enumerate() {
                let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                    node: NodeId(1),
                    index: i as u32,
                    value: v,
                });
            }
            for (i, &v) in p.chord_params.iter().enumerate() {
                let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                    node: NodeId(2),
                    index: i as u32,
                    value: v,
                });
            }
            for (i, &v) in p.fx_params.iter().enumerate() {
                let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                    node: NodeId(4),
                    index: i as u32,
                    value: v,
                });
            }
            if let Some((d_mode, d_lvl)) = preset_default_drone(p) {
                let dp = crate::drone::DroneParams::from_preset_default(d_mode, d_lvl);
                let base_semi: i32 = match p.style_mode {
                    2 => 4,
                    4 => 5,
                    5 | 7 => 2,
                    _ => 0,
                };
                for (index, value) in [
                    (8u32, dp.level),
                    (9, base_semi as f32 / 11.0),
                    (10, dp.interval.min(7) as f32 / 7.0),
                    (16, dp.wave),
                    (17, dp.sub),
                    (18, dp.detune),
                    (19, dp.cutoff),
                    (20, dp.reso),
                    (21, dp.lfo_rate),
                    (22, dp.lfo_depth),
                    (23, dp.drift),
                    (24, dp.xmod),
                    (25, dp.noise),
                    (26, dp.swell_depth),
                    (27, dp.swell_rate),
                    (28, dp.drive),
                    (29, dp.delay_send),
                    (30, dp.rev_send),
                    (31, dp.morph_time),
                ] {
                    let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                        node: NodeId(4),
                        index,
                        value,
                    });
                }
            }

            let mut out_l = vec![0.0f32; total_frames];
            let mut out_r = vec![0.0f32; total_frames];
            let mut off = 0;
            while off < total_frames {
                let chunk = (total_frames - off).min(DEFAULT_BLOCK_SIZE);
                core.render_stereo_block(
                    &mut out_l[off..off + chunk],
                    &mut out_r[off..off + chunk],
                );
                off += chunk;
            }

            let safe_name = p.name.replace([' ', '/', '&'], "_");
            let wav_path = out_dir.join(format!("{idx:02}_{safe_name}.wav"));
            write_wav_16bit_stereo(&wav_path, sr, &out_l, &out_r);
            println!("Rendered {}", wav_path.display());
        }
    }
}
