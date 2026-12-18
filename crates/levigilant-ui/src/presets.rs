//! State-of-the-art musical preset library organized by Category & Sub-preset.
//!
//! Each preset selects a distinct combination of:
//! - Harmonic/rhythmic style (`style_mode`: 0..=5)
//! - Lead/Bass synthesis engine (`lead_engine`: Acid 303, Reese Bass, Karplus Rock Guitar, Dystopic Brass, FM Pluck)
//! - Drum kit (`drum_kit`: 909 Techno, DnB Break, Rock Acoustic Kit, Dub Percussion)
//! - 16-step Kick / Snare / Hat bitmasks (editable live in the Drum Sequencer tab)
//! - BPM, Mix levels, Macros & FX space.

pub const LEAD_ENGINES: [&str; 8] = [
    "ACID 303",
    "REESE BASS",
    "ROCK GUITAR",
    "DYSTOPIC BRASS",
    "FM PLUCK",
    "BASS HOUSE WUB",
    "MOOG LADDER",
    "FM-1 MINI 4-OP",
];

pub const DRUM_KITS: [&str; 8] = [
    "909 TECHNO",
    "DNB BREAK",
    "ROCK KIT",
    "DUB / TRIBAL",
    "808 SUB",
    "HARDTEK / GABBER",
    "LO-FI 12-BIT",
    "IDM GLITCH",
];

pub const STYLE_NAMES: [&str; 7] = [
    "DnB Cm9",
    "Phrygian Techno",
    "Rock Em-C-G-D",
    "Dub Cm-Bb-Ab",
    "Dystopic Lydian",
    "House Dm9",
    "Metal Drop-C",
];

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum PresetCategory {
    Techno,
    HardtekTribe,
    AcidRave,
    BassHouse,
    EdmFestival,
    HouseGroove,
    DrumAndBass,
    IdmGlitch,
    LoFiBoomBap,
    DubAndBass,
    AnalogFm1,
    SciFiAmbient,
    MedievalFolk,
    RockPostPunk,
    MetalCore,
}

impl PresetCategory {
    pub const ALL: [Self; 15] = [
        Self::Techno,
        Self::HardtekTribe,
        Self::AcidRave,
        Self::BassHouse,
        Self::EdmFestival,
        Self::HouseGroove,
        Self::DrumAndBass,
        Self::IdmGlitch,
        Self::LoFiBoomBap,
        Self::DubAndBass,
        Self::AnalogFm1,
        Self::SciFiAmbient,
        Self::MedievalFolk,
        Self::RockPostPunk,
        Self::MetalCore,
    ];

    pub fn default_sample_pack(self) -> usize {
        match self {
            Self::Techno
            | Self::BassHouse
            | Self::EdmFestival
            | Self::HouseGroove
            | Self::RockPostPunk
            | Self::MetalCore => 0, // 808/909
            Self::LoFiBoomBap | Self::AnalogFm1 => 1, // LO-FI 12B
            Self::MedievalFolk => 2,                  // MEDIEVAL
            Self::DrumAndBass | Self::IdmGlitch => 3, // DNB
            Self::HardtekTribe | Self::AcidRave => 4, // RAVE
            Self::DubAndBass | Self::SciFiAmbient => 5, // DUB
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Techno => "TECHNO",
            Self::HardtekTribe => "HARDTEK / TRIBE",
            Self::AcidRave => "ACID & RAVE",
            Self::BassHouse => "BASS HOUSE",
            Self::EdmFestival => "EDM / FESTIVAL",
            Self::HouseGroove => "HOUSE & GROOVE",
            Self::DrumAndBass => "DRUM & BASS",
            Self::IdmGlitch => "IDM / GLITCH",
            Self::LoFiBoomBap => "LO-FI / BOOM-BAP",
            Self::DubAndBass => "DUB & BASS",
            Self::AnalogFm1 => "ANALOG / FM-1",
            Self::SciFiAmbient => "SCI-FI / AMBIENT",
            Self::MedievalFolk => "MEDIEVAL / FOLK",
            Self::RockPostPunk => "ROCK / POST-PUNK",
            Self::MetalCore => "METAL / CORE",
        }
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
    // ==================== BASS HOUSE / NIGHT BASS ====================
    MusicalPreset {
        category: PresetCategory::BassHouse,
        name: "Night Bass Wub",
        subtitle: "Massive sub + rubbery FM triplet wub, dry 4/4 club kick & crisp clap",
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
        mix: [1.04, 0.24, 1.06],
        macros: [0.88, 0.72, 0.56, 0.48], // morph=0.48 -> triplet bounce!
        lead_params: [0.74, 0.62, 0.66, 0.96],
        chord_params: [0.30, 0.48, 0.44, 0.85],
        fx_params: [0.92, 0.24, 0.14, 0.20],
    },
    MusicalPreset {
        category: PresetCategory::BassHouse,
        name: "Dirty G-House",
        subtitle: "Filthy overdriven FM growl, minimal offbeat groove & heavy low-end",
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
        mix: [1.06, 0.20, 1.02],
        macros: [0.90, 0.68, 0.70, 0.24], // half-time heavy womp
        lead_params: [0.90, 0.54, 0.72, 0.98],
        chord_params: [0.24, 0.45, 0.36, 0.88],
        fx_params: [0.88, 0.34, 0.16, 0.18],
    },
    MusicalPreset {
        category: PresetCategory::BassHouse,
        name: "UK Bassline Bounce",
        subtitle: "Fast 1/8 wobbling FM bassline, high-energy club drums & tight room",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm
        lead_engine: 5, // BASS HOUSE WUB
        drum_kit: 1,    // Crisp snappy break kit
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 3, 6, 10, 11, 14, 15]),
        mix: [1.02, 0.30, 1.06],
        macros: [0.94, 0.80, 0.64, 0.78], // morph=0.78 -> fast 1/8 wub!
        lead_params: [0.82, 0.72, 0.58, 0.96],
        chord_params: [0.36, 0.54, 0.52, 0.82],
        fx_params: [0.94, 0.28, 0.18, 0.22],
    },
    // ==================== ANALOG / FM-1 ====================
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
        name: "Minimoog Fat Bass",
        subtitle: "3-Osc PolyBLEP analog stack + CP3 overdrive + 24dB Transistor Ladder",
        bpm: 118.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Cm warm
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.96, 0.42, 0.88],
        macros: [0.76, 0.64, 0.46, 0.35],
        lead_params: [0.68, 0.44, 0.64, 0.92],
        chord_params: [0.46, 0.54, 0.48, 0.60],
        fx_params: [0.86, 0.24, 0.28, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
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
        category: PresetCategory::AnalogFm1,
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
        category: PresetCategory::AnalogFm1,
        name: "Italo Disco Octave Moog",
        subtitle: "122 BPM Moroder/Kavinsky driving 16th octave Minimoog bassline & LinnDrum",
        bpm: 122.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 driving synthwave/Italo
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,    // 909 / Linn punch
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.96, 0.58, 0.90],
        macros: [0.82, 0.76, 0.48, 0.44],
        lead_params: [0.74, 0.58, 0.42, 0.92],
        chord_params: [0.62, 0.66, 0.62, 0.66],
        fx_params: [0.88, 0.32, 0.42, 0.46],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
        name: "Electro Funk Moog 808",
        subtitle: "126 BPM Kraftwerk/Zapp fat Minimoog bassline, crispy TR-808 & syncopated groove",
        bpm: 126.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark Electro Phrygian
        lead_engine: 6, // MOOG LADDER
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 6, 10, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.96, 0.42, 0.92],
        macros: [0.80, 0.76, 0.52, 0.46],
        lead_params: [0.80, 0.52, 0.46, 0.92],
        chord_params: [0.44, 0.52, 0.52, 0.64],
        fx_params: [0.88, 0.28, 0.32, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
        name: "Berlin School Moog Seq",
        subtitle: "128 BPM Tangerine Dream hypnotic resonant Minimoog sequence & dub echo",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,  // Lydian cosmic sequence
        lead_engine: 6, // MOOG LADDER
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.94, 0.64, 0.76],
        macros: [0.72, 0.78, 0.62, 0.52],
        lead_params: [0.72, 0.62, 0.44, 0.90],
        chord_params: [0.68, 0.74, 0.56, 0.46],
        fx_params: [0.86, 0.48, 0.64, 0.66],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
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
        mix: [0.96, 0.60, 0.94],
        macros: [0.84, 0.74, 0.58, 0.48],
        lead_params: [0.84, 0.50, 0.56, 0.94],
        chord_params: [0.60, 0.68, 0.58, 0.74],
        fx_params: [0.86, 0.36, 0.48, 0.56],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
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
        mix: [0.84, 0.56, 0.72],
        macros: [0.60, 0.56, 0.24, 0.30],
        lead_params: [0.10, 0.54, 0.76, 0.88], // Algo 1 = EP / Bell
        chord_params: [0.62, 0.60, 0.58, 0.40],
        fx_params: [0.84, 0.18, 0.42, 0.54],
    },
    MusicalPreset {
        category: PresetCategory::AnalogFm1,
        name: "FM-1 Solid Bass",
        subtitle: "4-Op cascaded punchy FM bassline with tight 909 house pulse",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
        lead_engine: 7, // FM-1 MINI 4-OP (Algo 2 Solid Bass)
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.92, 0.48, 0.90],
        macros: [0.78, 0.70, 0.36, 0.42],
        lead_params: [0.36, 0.68, 0.52, 0.92], // Algo 2 = 4-Op Solid FM Bass
        chord_params: [0.54, 0.52, 0.58, 0.62],
        fx_params: [0.88, 0.22, 0.26, 0.30],
    },
    // ==================== DRUM & BASS ====================
    MusicalPreset {
        category: PresetCategory::DrumAndBass,
        name: "Liquid DnB",
        subtitle: "Rolling Reese sub, warm Cm9 chords & crisp two-step",
        bpm: 174.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 1, // Reese Bass
        drum_kit: 1,    // DnB Break
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.84, 0.56, 0.98],
        macros: [0.78, 0.74, 0.32, 0.45],
        lead_params: [0.46, 0.48, 0.74, 0.88],
        chord_params: [0.62, 0.58, 0.60, 0.52],
        fx_params: [0.88, 0.20, 0.18, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::DrumAndBass,
        name: "Neurofunk",
        subtitle: "Snarling overdriven Reese, surgical dry breakbeat",
        bpm: 176.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 1, // Reese Bass
        drum_kit: 1,    // DnB Break
        kick_mask: steps(&[0, 7, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 3, 4, 6, 8, 10, 11, 12, 14, 15]),
        mix: [0.96, 0.26, 1.06],
        macros: [0.94, 0.86, 0.80, 0.76],
        lead_params: [0.88, 0.76, 0.68, 0.94],
        chord_params: [0.34, 0.64, 0.42, 0.74],
        fx_params: [0.92, 0.44, 0.12, 0.18],
    },
    MusicalPreset {
        category: PresetCategory::DrumAndBass,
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
        hat_mask: 0xAAAA,
        mix: [0.86, 0.48, 1.00],
        macros: [0.84, 0.80, 0.62, 0.54],
        lead_params: [0.52, 0.38, 0.82, 0.90],
        chord_params: [0.46, 0.62, 0.46, 0.60],
        fx_params: [0.78, 0.30, 0.40, 0.44],
    },
    // ==================== METAL / METALCORE ====================
    MusicalPreset {
        category: PresetCategory::MetalCore,
        name: "Nu-Metal Break 186",
        subtitle: "Slipknot Eyeless energy: 186 BPM frantic breakbeat snare, double-kick & 5150 Drop-C",
        bpm: 186.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,  // Metal Drop-C
        lead_engine: 2, // 5150 / Mesa V30 Double-Tracked Metal Guitar
        drum_kit: 2,    // Metal Trigger Kit + AVL-Metal Studio Bus
        kick_mask: steps(&[0, 1, 2, 6, 8, 10, 11]),
        snare_mask: steps(&[4, 7, 9, 12, 14, 15]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.00, 0.0, 0.56],
        macros: [0.98, 0.94, 0.88, 0.52],
        lead_params: [0.96, 0.78, 0.46, 0.96],
        chord_params: [0.0, 0.40, 0.72, 0.10],
        fx_params: [0.95, 0.04, 0.02, 0.10],
    },
    MusicalPreset {
        category: PresetCategory::MetalCore,
        name: "Metalcore Breakdown",
        subtitle: "136 BPM crushing halftime snare on 3, djent double-kick bursts & Drop-C 5150 chugs",
        bpm: 136.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,  // Metal Drop-C
        lead_engine: 2, // 5150 / Mesa V30 Double-Tracked Metal Guitar
        drum_kit: 2,    // Metal Trigger Kit + AVL-Metal Studio Bus
        kick_mask: steps(&[0, 1, 2, 5, 6, 10, 11, 14]),
        snare_mask: steps(&[8]),
        hat_mask: steps(&[0, 4, 8, 12]),
        mix: [1.00, 0.0, 0.58],
        macros: [0.98, 0.90, 0.86, 0.50],
        lead_params: [0.98, 0.76, 0.52, 0.98],
        chord_params: [0.0, 0.42, 0.78, 0.10],
        fx_params: [0.94, 0.04, 0.02, 0.12],
    },
    MusicalPreset {
        category: PresetCategory::MetalCore,
        name: "Djent Polyrhythm 142",
        subtitle: "142 BPM Meshuggah/Gojira 3-over-4 syncopated low chugs & crushing backbeat",
        bpm: 142.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,
        lead_engine: 2,
        drum_kit: 2,
        kick_mask: steps(&[0, 1, 3, 4, 6, 7, 9, 10, 12, 14]),
        snare_mask: steps(&[8]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.00, 0.0, 0.56],
        macros: [0.96, 0.88, 0.84, 0.48],
        lead_params: [0.96, 0.82, 0.42, 0.98],
        chord_params: [0.0, 0.40, 0.76, 0.10],
        fx_params: [0.95, 0.04, 0.02, 0.10],
    },
    MusicalPreset {
        category: PresetCategory::MetalCore,
        name: "7/8 Nu-Metal Groove",
        subtitle: "118 BPM odd 7/8 (14-step) Korn-style bouncing groove & heavy Drop-C chugs",
        bpm: 118.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: true, // 14 pas = 7/8 !
        style_mode: 6,
        lead_engine: 2, // 5150 / Mesa V30 Double-Tracked Metal Guitar
        drum_kit: 2,    // Metal Trigger Kit + AVL-Metal Studio Bus
        kick_mask: steps(&[0, 2, 6, 8, 10]),
        snare_mask: steps(&[4, 11]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12]),
        mix: [1.00, 0.0, 0.56],
        macros: [0.94, 0.84, 0.80, 0.48],
        lead_params: [0.94, 0.72, 0.56, 0.96],
        chord_params: [0.0, 0.46, 0.72, 0.12],
        fx_params: [0.94, 0.04, 0.02, 0.12],
    },
    MusicalPreset {
        category: PresetCategory::MetalCore,
        name: "Double-Kick Thrash",
        subtitle: "164 BPM relentless 16th double-pedal, razor thrash gallop & tight dry kit",
        bpm: 164.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,
        lead_engine: 2,
        drum_kit: 2,
        kick_mask: 0xFFFF, // Full 16th double-kick!
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [1.00, 0.0, 0.58],
        macros: [0.98, 0.92, 0.88, 0.54],
        lead_params: [0.98, 0.84, 0.44, 0.98],
        chord_params: [0.0, 0.40, 0.80, 0.10],
        fx_params: [0.96, 0.03, 0.02, 0.10],
    },
    // ==================== ROCK / POST-PUNK ====================
    MusicalPreset {
        category: PresetCategory::RockPostPunk,
        name: "Post-Punk Drive",
        subtitle: "Karplus-Strong overdriven guitar, Em-C-G-D power chords & rock kit",
        bpm: 136.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 2,  // Rock Em-C-G-D + Crash & Toms
        lead_engine: 2, // Karplus-Strong Rock Guitar
        drum_kit: 2,    // Rock Kit
        kick_mask: steps(&[0, 6, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.92, 0.42, 0.22],
        macros: [0.86, 0.72, 0.54, 0.40],
        lead_params: [0.68, 0.72, 0.64, 0.92],
        chord_params: [0.48, 0.45, 0.74, 0.25],
        fx_params: [0.90, 0.18, 0.12, 0.22],
    },
    MusicalPreset {
        category: PresetCategory::RockPostPunk,
        name: "Indie Fuzz Riff",
        subtitle: "Gritty tube fuzz riff, bouncy garage groove & tight room",
        bpm: 122.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 2,
        lead_engine: 2, // Rock Guitar
        drum_kit: 2,    // Rock Kit
        kick_mask: steps(&[0, 3, 8, 11]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.96, 0.54, 0.92],
        macros: [0.82, 0.66, 0.48, 0.36],
        lead_params: [0.84, 0.62, 0.72, 0.94],
        chord_params: [0.56, 0.40, 0.66, 0.20],
        fx_params: [0.86, 0.22, 0.20, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::RockPostPunk,
        name: "Electro-Rock Anthem",
        subtitle: "Punchy 4/4 kick, crunchy guitar & wide synth-rock power chords",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 2,
        lead_engine: 2, // Rock Guitar
        drum_kit: 0,    // 909 hybrid punch
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.88, 0.68, 0.98],
        macros: [0.90, 0.78, 0.60, 0.50],
        lead_params: [0.76, 0.78, 0.60, 0.90],
        chord_params: [0.68, 0.58, 0.78, 0.55],
        fx_params: [0.92, 0.24, 0.24, 0.32],
    },
    // ==================== TECHNO ====================
    MusicalPreset {
        category: PresetCategory::Techno,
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
        mix: [0.74, 0.34, 1.04],
        macros: [0.88, 0.76, 0.66, 0.52],
        lead_params: [0.20, 0.58, 0.44, 0.84],
        chord_params: [0.38, 0.52, 0.36, 0.76],
        fx_params: [0.80, 0.44, 0.28, 0.36],
    },
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "Minimalist Micro-Loop",
        subtitle: "FM metallic plucks, rolling 909 pulse & resonant dub space",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 4, // FM Pluck
        drum_kit: 0,    // 909 Techno
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[12]),
        hat_mask: steps(&[2, 5, 6, 10, 14, 15]),
        mix: [0.68, 0.44, 0.90],
        macros: [0.70, 0.64, 0.42, 0.58],
        lead_params: [0.45, 0.62, 0.42, 0.80],
        chord_params: [0.46, 0.48, 0.46, 0.60],
        fx_params: [0.78, 0.48, 0.44, 0.42],
    },
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "Basic Dub Chords",
        subtitle: "Deep 909 kick, warm chord stabs & cavernous ping-pong echo",
        bpm: 122.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Dub minor
        lead_engine: 4, // FM Pluck
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.54, 0.76, 0.84],
        macros: [0.58, 0.52, 0.32, 0.44],
        lead_params: [0.30, 0.44, 0.54, 0.74],
        chord_params: [0.70, 0.62, 0.52, 0.68],
        fx_params: [0.74, 0.34, 0.66, 0.68],
    },
    // ==================== DUB & BASS ====================
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "Deep Roots Dub",
        subtitle: "Warm Moog sub-bass, dub rimshots, velvet Cm chords & tape ping-pong echo",
        bpm: 116.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 6, // MOOG LADDER (warm round analog dub sub!)
        drum_kit: 3,    // Dub Perc (roots kick + woody rimshot + shaker)
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.88, 0.62, 0.84],
        macros: [0.56, 0.48, 0.20, 0.32],
        lead_params: [0.35, 0.34, 0.72, 0.90],
        chord_params: [0.62, 0.64, 0.46, 0.52],
        fx_params: [0.76, 0.22, 0.62, 0.58],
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
        name: "Electro Break",
        subtitle: "Syncopated electro kick, snappy FM bass & tight room",
        bpm: 130.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
        lead_engine: 4, // FM Pluck
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 6, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.76, 0.48, 0.92],
        macros: [0.76, 0.74, 0.50, 0.58],
        lead_params: [0.55, 0.66, 0.44, 0.84],
        chord_params: [0.54, 0.50, 0.58, 0.58],
        fx_params: [0.86, 0.40, 0.30, 0.32],
    },
    // ==================== SCI-FI / AMBIENT ====================
    MusicalPreset {
        category: PresetCategory::SciFiAmbient,
        name: "Dystopic Sci-Fi",
        subtitle: "Slow analog brass swells, F Lydian pads & massive hall reverb",
        bpm: 74.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,  // Dystopic Lydian
        lead_engine: 3, // Dystopic Brass
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.68, 0.88, 0.0],
        macros: [0.38, 0.30, 0.48, 0.46],
        lead_params: [0.58, 0.42, 0.88, 0.84],
        chord_params: [0.78, 0.82, 0.52, 0.04],
        fx_params: [0.60, 0.24, 0.56, 0.92],
    },
    MusicalPreset {
        category: PresetCategory::SciFiAmbient,
        name: "Orbital Drift",
        subtitle: "Crystalline FM bells floating over weightless wide chords",
        bpm: 86.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 4, // FM Pluck/Bell
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.54, 0.84, 0.0],
        macros: [0.32, 0.28, 0.20, 0.34],
        lead_params: [0.65, 0.48, 0.86, 0.74],
        chord_params: [0.74, 0.78, 0.62, 0.04],
        fx_params: [0.68, 0.18, 0.66, 0.88],
    },
    MusicalPreset {
        category: PresetCategory::SciFiAmbient,
        name: "Dark Cyber Drone",
        subtitle: "Deep sub pressure, slow dystopic brass & eerie shimmer",
        bpm: 68.0,
        auto_arrange: false,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 1,  // Phrygian dark
        lead_engine: 3, // Dystopic Brass
        drum_kit: 3,
        kick_mask: 0,
        snare_mask: 0,
        hat_mask: 0,
        mix: [0.74, 0.78, 0.0],
        macros: [0.46, 0.26, 0.78, 0.66],
        lead_params: [0.76, 0.28, 0.92, 0.86],
        chord_params: [0.68, 0.86, 0.34, 0.02],
        fx_params: [0.50, 0.36, 0.52, 0.90],
    },
    // ==================== ACID & RAVE ====================
    MusicalPreset {
        category: PresetCategory::AcidRave,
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
        mix: [0.84, 0.42, 0.96],
        macros: [0.92, 0.84, 0.74, 0.66],
        lead_params: [0.12, 0.84, 0.42, 0.88],
        chord_params: [0.48, 0.52, 0.54, 0.70],
        fx_params: [0.88, 0.72, 0.40, 0.38],
    },
    MusicalPreset {
        category: PresetCategory::AcidRave,
        name: "90s Rave Stabs",
        subtitle: "Fast rave 909 energy, wide euphoric chords & sharp acid",
        bpm: 144.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 0, // Acid 303
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xAAAA,
        mix: [0.76, 0.66, 1.00],
        macros: [0.94, 0.88, 0.64, 0.60],
        lead_params: [0.40, 0.72, 0.48, 0.84],
        chord_params: [0.68, 0.64, 0.72, 0.74],
        fx_params: [0.88, 0.50, 0.36, 0.44],
    },
    MusicalPreset {
        category: PresetCategory::AcidRave,
        name: "Psychedelic Acid",
        subtitle: "Square-wave 303 squelch drenched in stereo ping-pong delay",
        bpm: 140.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 0, // Acid 303 Square
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[1, 2, 3, 6, 9, 10, 11, 14]),
        mix: [0.82, 0.50, 0.90],
        macros: [0.86, 0.82, 0.82, 0.84],
        lead_params: [0.88, 0.90, 0.46, 0.86],
        chord_params: [0.52, 0.68, 0.58, 0.62],
        fx_params: [0.84, 0.78, 0.62, 0.50],
    },
    // ==================== HOUSE & GROOVE ====================
    MusicalPreset {
        category: PresetCategory::HouseGroove,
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
        category: PresetCategory::HouseGroove,
        name: "Afro Tech",
        subtitle: "Driving syncopated percussion, deep bass & warm chords",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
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
        category: PresetCategory::HouseGroove,
        name: "Melodic Sunset House",
        subtitle: "Soaring Dystopic brass lead, wide Dm9 chords & 909 pulse",
        bpm: 126.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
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
    // ==================== 11. LO-FI / BOOM-BAP ====================
    MusicalPreset {
        category: PresetCategory::LoFiBoomBap,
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
        mix: [0.78, 0.72, 0.55],
        macros: [0.52, 0.58, 0.28, 0.34],
        lead_params: [0.36, 0.52, 0.62, 0.86],
        chord_params: [0.72, 0.64, 0.56, 0.62],
        fx_params: [0.72, 0.22, 0.32, 0.48],
    },
    MusicalPreset {
        category: PresetCategory::LoFiBoomBap,
        name: "Midnight Rhodes 12-Bit",
        subtitle: "Swung MPC60 drums, FM-1 electric piano & deep vinyl warmth",
        bpm: 84.0,
        auto_arrange: false,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 soulful
        lead_engine: 7, // FM-1 Mini 4-Op EP
        drum_kit: 6,    // LO-FI 12-BIT
        kick_mask: steps(&[0, 9, 10]),
        snare_mask: steps(&[4, 12, 15]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.76, 0.78, 0.48],
        macros: [0.46, 0.52, 0.22, 0.40],
        lead_params: [0.22, 0.58, 0.66, 0.84],
        chord_params: [0.76, 0.70, 0.54, 0.58],
        fx_params: [0.68, 0.20, 0.38, 0.56],
    },
    // ==================== 12. MEDIEVAL / FOLK ====================
    MusicalPreset {
        category: PresetCategory::MedievalFolk,
        name: "Medieval War Tavern",
        subtitle: "Real CC0 Frame Drum, Darbuka & Folk Harp + modal fifth drone",
        bpm: 108.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 modal
        lead_engine: 4, // Plucked Lute vibe
        drum_kit: 3,
        kick_mask: steps(&[0, 3, 8, 11]),
        snare_mask: steps(&[4, 12, 14]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14]),
        mix: [0.80, 0.60, 0.35],
        macros: [0.62, 0.66, 0.42, 0.36],
        lead_params: [0.46, 0.68, 0.48, 0.86],
        chord_params: [0.58, 0.52, 0.55, 0.48],
        fx_params: [0.80, 0.24, 0.38, 0.58],
    },
    MusicalPreset {
        category: PresetCategory::MedievalFolk,
        name: "Bardic Harp & Drum",
        subtitle: "7/8 folk rhythm with acoustic harp, frame drum & warm brass",
        bpm: 114.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: true,
        style_mode: 2,  // Em-C-G-D folk
        lead_engine: 4, // Plucked harp/lute
        drum_kit: 3,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[6, 10]),
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12]),
        mix: [0.78, 0.66, 0.32],
        macros: [0.56, 0.62, 0.36, 0.32],
        lead_params: [0.38, 0.72, 0.56, 0.84],
        chord_params: [0.64, 0.60, 0.52, 0.42],
        fx_params: [0.78, 0.22, 0.42, 0.64],
    },
    // ==================== 13. EXTRA TECHNO ====================
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "Industrial 909 Rumble",
        subtitle: "Deep 45 Hz 909 sub kick, hypnotic Moog bassline & dub space",
        bpm: 132.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian Techno
        lead_engine: 6, // Moog Ladder sub
        drum_kit: 0,    // 909 Techno
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14, 15]),
        mix: [0.82, 0.50, 0.96],
        macros: [0.78, 0.72, 0.52, 0.40],
        lead_params: [0.48, 0.56, 0.54, 0.90],
        chord_params: [0.44, 0.54, 0.52, 0.76],
        fx_params: [0.82, 0.32, 0.42, 0.52],
    },
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "Schranz Peak 136",
        subtitle: "Relentless 136 BPM rolling sub, dark FM-1 bleeps & 909 ride",
        bpm: 136.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 7, // FM-1 Metallic Techno
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.80, 0.42, 0.98],
        macros: [0.82, 0.78, 0.58, 0.46],
        lead_params: [0.64, 0.60, 0.42, 0.88],
        chord_params: [0.38, 0.50, 0.48, 0.80],
        fx_params: [0.80, 0.38, 0.48, 0.54],
    },
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "Detroit Chord Machine",
        subtitle: "Deep 128 BPM chord stabs, ping-pong dub delay & warm 909",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,  // Dub Cm
        lead_engine: 6, // Moog sub
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.76, 0.74, 0.92],
        macros: [0.64, 0.60, 0.36, 0.48],
        lead_params: [0.32, 0.44, 0.56, 0.88],
        chord_params: [0.74, 0.68, 0.58, 0.72],
        fx_params: [0.76, 0.34, 0.66, 0.68],
    },
    // ==================== 14. HARDTEK / TRIBE ====================
    MusicalPreset {
        category: PresetCategory::HardtekTribe,
        name: "Tribe Tekno 178",
        subtitle: "Pounding 178 BPM Tribe kick, screaming Acid 303 & rave pump",
        bpm: 178.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Phrygian
        lead_engine: 0, // Acid 303
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12, 15]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.86, 0.40, 1.0],
        macros: [0.92, 0.84, 0.76, 0.50],
        lead_params: [0.82, 0.74, 0.46, 0.94],
        chord_params: [0.36, 0.48, 0.50, 0.86],
        fx_params: [0.88, 0.44, 0.36, 0.34],
    },
    MusicalPreset {
        category: PresetCategory::HardtekTribe,
        name: "Frenchcore Hammer",
        subtitle: "Heavy distorted offbeat bass, relentless kick & hardcore stab",
        bpm: 174.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 6,  // Dark Drop-C
        lead_engine: 1, // Reese / Hardcore Bass
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12, 14]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.88, 0.44, 1.0],
        macros: [0.94, 0.88, 0.80, 0.56],
        lead_params: [0.84, 0.72, 0.52, 0.94],
        chord_params: [0.40, 0.50, 0.54, 0.88],
        fx_params: [0.90, 0.40, 0.30, 0.28],
    },
    MusicalPreset {
        category: PresetCategory::HardtekTribe,
        name: "Mental Spiral 152",
        subtitle: "152 BPM hypnotic Acid 303 spiral, deep kick & trippy delay",
        bpm: 152.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 0, // Acid 303
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[6, 12]),
        hat_mask: steps(&[2, 6, 10, 14, 15]),
        mix: [0.84, 0.48, 0.96],
        macros: [0.84, 0.80, 0.72, 0.58],
        lead_params: [0.78, 0.68, 0.50, 0.90],
        chord_params: [0.46, 0.56, 0.54, 0.78],
        fx_params: [0.84, 0.46, 0.56, 0.48],
    },
    // ==================== 15. IDM / GLITCH ====================
    MusicalPreset {
        category: PresetCategory::IdmGlitch,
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
        mix: [0.82, 0.64, 0.90],
        macros: [0.68, 0.82, 0.64, 0.58],
        lead_params: [0.62, 0.70, 0.44, 0.86],
        chord_params: [0.60, 0.72, 0.58, 0.52],
        fx_params: [0.84, 0.36, 0.52, 0.60],
    },
    MusicalPreset {
        category: PresetCategory::IdmGlitch,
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
        mix: [0.78, 0.72, 0.82],
        macros: [0.58, 0.74, 0.52, 0.62],
        lead_params: [0.56, 0.64, 0.58, 0.84],
        chord_params: [0.70, 0.74, 0.62, 0.48],
        fx_params: [0.82, 0.38, 0.58, 0.72],
    },
    // ==================== 16. EDM / FESTIVAL ====================
    MusicalPreset {
        category: PresetCategory::EdmFestival,
        name: "Big Room Festival",
        subtitle: "Anthemic 128 BPM brass lead, huge 909 sub kick & club pump",
        bpm: 128.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,  // Dm9 uplifting
        lead_engine: 3, // Dystopic Brass / Anthemic lead
        drum_kit: 0,    // 909
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.86, 0.76, 0.98],
        macros: [0.88, 0.74, 0.56, 0.48],
        lead_params: [0.68, 0.78, 0.62, 0.92],
        chord_params: [0.76, 0.72, 0.70, 0.84],
        fx_params: [0.90, 0.28, 0.42, 0.54],
    },
    MusicalPreset {
        category: PresetCategory::EdmFestival,
        name: "Future Bass Melodic",
        subtitle: "140 BPM half-time bounce, lush wide chords & punchy FM pluck",
        bpm: 140.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 emotional
        lead_engine: 4, // FM Pluck
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 6, 10]),
        snare_mask: steps(&[8]), // Half-time snare on beat 3!
        hat_mask: steps(&[0, 2, 4, 6, 8, 10, 12, 14, 15]),
        mix: [0.82, 0.84, 0.92],
        macros: [0.78, 0.70, 0.48, 0.54],
        lead_params: [0.54, 0.76, 0.52, 0.88],
        chord_params: [0.84, 0.78, 0.72, 0.86],
        fx_params: [0.88, 0.26, 0.44, 0.60],
    },
    // ==================== 17. EXTRA VARIETY PACK (10 PRESETS) ====================
    MusicalPreset {
        category: PresetCategory::Techno,
        name: "808 Deep Pulse",
        subtitle: "126 BPM stripped-back 808 sub pulse, plucked FM motif & subtle space",
        bpm: 126.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 4, // FM Pluck
        drum_kit: 4,    // 808 SUB
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.76, 0.42, 0.96],
        macros: [0.64, 0.58, 0.40, 0.36],
        lead_params: [0.42, 0.58, 0.38, 0.86],
        chord_params: [0.36, 0.48, 0.46, 0.74],
        fx_params: [0.78, 0.28, 0.46, 0.52],
    },
    MusicalPreset {
        category: PresetCategory::HardtekTribe,
        name: "Acidcore 165",
        subtitle: "165 BPM relentless hardcore kick, screaming 303 & 909 rave claps",
        bpm: 165.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,
        lead_engine: 0, // Acid 303
        drum_kit: 5,    // HARDTEK / GABBER
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xAAAA,
        mix: [0.86, 0.38, 1.0],
        macros: [0.90, 0.82, 0.74, 0.52],
        lead_params: [0.86, 0.76, 0.48, 0.92],
        chord_params: [0.34, 0.46, 0.52, 0.84],
        fx_params: [0.88, 0.48, 0.42, 0.36],
    },
    MusicalPreset {
        category: PresetCategory::BassHouse,
        name: "UK Garage 2-Step",
        subtitle: "132 BPM swung 2-step shuffle, warm Moog sub & shuffled percussion",
        bpm: 132.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,
        lead_engine: 6, // Moog Ladder sub
        drum_kit: 0,
        kick_mask: steps(&[0, 6, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 3, 6, 10, 11, 14]),
        mix: [0.84, 0.64, 0.92],
        macros: [0.74, 0.70, 0.44, 0.48],
        lead_params: [0.46, 0.52, 0.54, 0.90],
        chord_params: [0.66, 0.62, 0.58, 0.70],
        fx_params: [0.84, 0.28, 0.36, 0.44],
    },
    MusicalPreset {
        category: PresetCategory::EdmFestival,
        name: "Progressive Melodic",
        subtitle: "124 BPM euphoric FM-1 chords, driving 909 & shimmering delay",
        bpm: 124.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 5,
        lead_engine: 7, // FM-1 Mini 4-Op
        drum_kit: 0,
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[4, 12]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.82, 0.80, 0.94],
        macros: [0.80, 0.72, 0.48, 0.52],
        lead_params: [0.52, 0.72, 0.58, 0.88],
        chord_params: [0.78, 0.74, 0.68, 0.80],
        fx_params: [0.88, 0.24, 0.48, 0.62],
    },
    MusicalPreset {
        category: PresetCategory::IdmGlitch,
        name: "Drill'n'Bass 168",
        subtitle: "168 BPM hyper-syncopated FM glitch kit & rapid crystalline plucks",
        bpm: 168.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 4, // FM Pluck
        drum_kit: 7,    // IDM GLITCH
        kick_mask: steps(&[0, 3, 9, 11, 14]),
        snare_mask: steps(&[4, 6, 12, 15]),
        hat_mask: steps(&[0, 1, 2, 5, 7, 8, 10, 13, 14, 15]),
        mix: [0.80, 0.54, 0.94],
        macros: [0.82, 0.88, 0.70, 0.60],
        lead_params: [0.68, 0.76, 0.36, 0.86],
        chord_params: [0.54, 0.68, 0.56, 0.48],
        fx_params: [0.86, 0.34, 0.46, 0.52],
    },
    MusicalPreset {
        category: PresetCategory::LoFiBoomBap,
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
        mix: [0.76, 0.78, 0.46],
        macros: [0.48, 0.56, 0.24, 0.38],
        lead_params: [0.28, 0.54, 0.52, 0.84],
        chord_params: [0.78, 0.68, 0.56, 0.54],
        fx_params: [0.70, 0.20, 0.36, 0.54],
    },
    MusicalPreset {
        category: PresetCategory::MedievalFolk,
        name: "Viking War Ritual",
        subtitle: "96 BPM deep frame drum ritual, low war brass horn & dark fifth drone",
        bpm: 96.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 1,  // Dark Phrygian
        lead_engine: 3, // Low War Brass
        drum_kit: 3,
        kick_mask: steps(&[0, 4, 8, 11]),
        snare_mask: steps(&[6, 12]),
        hat_mask: steps(&[0, 2, 4, 8, 10, 12]),
        mix: [0.84, 0.58, 0.36],
        macros: [0.68, 0.60, 0.50, 0.38],
        lead_params: [0.52, 0.44, 0.72, 0.90],
        chord_params: [0.56, 0.52, 0.44, 0.44],
        fx_params: [0.74, 0.24, 0.42, 0.68],
    },
    MusicalPreset {
        category: PresetCategory::DubAndBass,
        name: "Half-Time Sub 140",
        subtitle: "140 BPM UK sound-system stepper, heavy Moog sub & tape dub echo",
        bpm: 140.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 3,
        lead_engine: 6, // Moog Ladder sub
        drum_kit: 3,    // DUB / TRIBAL
        kick_mask: steps(&[0, 4, 8, 12]),
        snare_mask: steps(&[8]),
        hat_mask: steps(&[2, 6, 10, 14]),
        mix: [0.86, 0.62, 0.96],
        macros: [0.72, 0.64, 0.42, 0.46],
        lead_params: [0.34, 0.42, 0.66, 0.92],
        chord_params: [0.64, 0.60, 0.52, 0.68],
        fx_params: [0.76, 0.30, 0.68, 0.62],
    },
    MusicalPreset {
        category: PresetCategory::SciFiAmbient,
        name: "Deep Abyss Sonar",
        subtitle: "78 BPM submarine shimmer drone, crystalline FM-1 & slow dub echo",
        bpm: 78.0,
        auto_arrange: true,
        mute_drums: true,
        meter_7_8: false,
        style_mode: 4,
        lead_engine: 7, // FM-1 Mini 4-Op
        drum_kit: 3,
        kick_mask: steps(&[0, 8]),
        snare_mask: steps(&[12]),
        hat_mask: steps(&[4, 10]),
        mix: [0.76, 0.82, 0.20],
        macros: [0.44, 0.42, 0.28, 0.56],
        lead_params: [0.38, 0.62, 0.78, 0.84],
        chord_params: [0.82, 0.80, 0.60, 0.30],
        fx_params: [0.78, 0.26, 0.64, 0.82],
    },
    MusicalPreset {
        category: PresetCategory::DrumAndBass,
        name: "Soulful Roller 174",
        subtitle: "174 BPM rolling liquid break, soulful FM-1 keys & warm sub bass",
        bpm: 174.0,
        auto_arrange: true,
        mute_drums: false,
        meter_7_8: false,
        style_mode: 0,  // Cm9 soulful
        lead_engine: 7, // FM-1 Mini 4-Op
        drum_kit: 1,    // DNB BREAK
        kick_mask: steps(&[0, 10]),
        snare_mask: steps(&[4, 12]),
        hat_mask: 0xFFFF,
        mix: [0.82, 0.76, 0.94],
        macros: [0.76, 0.74, 0.42, 0.48],
        lead_params: [0.42, 0.66, 0.56, 0.86],
        chord_params: [0.76, 0.70, 0.66, 0.68],
        fx_params: [0.86, 0.26, 0.46, 0.58],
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
        let render_secs = 4;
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

        for (cat_i, &cat) in PresetCategory::ALL.iter().enumerate() {
            let Some((_, p)) = presets_in_category(cat).next() else {
                continue;
            };
            let (mut cmd_tx, cmd_rx) = RingBuffer::new(256);
            let (telem_tx, _telem_rx) = RingBuffer::new(64);
            let (trash_tx, _trash_rx) = RingBuffer::new(16);

            let mut core = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, 64);
            core.set_sample_rate(sr as f32);
            let mut coord =
                HotReloadCoordinator::new(specs.clone(), sr as f32, DEFAULT_BLOCK_SIZE).unwrap();
            let evs = coord.load_all(&mut cmd_tx);
            if cat_i == 0 {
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
                value: p.style_mode as f32 / 6.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(0),
                index: 12,
                value: if p.meter_7_8 { 1.0 } else { 0.0 },
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(1),
                index: 8,
                value: p.lead_engine as f32 / 7.0,
            });
            let _ = cmd_tx.push(AudioCommand::SetNodeParam {
                node: NodeId(2),
                index: 8,
                value: p.style_mode as f32 / 6.0,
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
            let wav_path = out_dir.join(format!("{cat_i:02}_{safe_name}.wav"));
            write_wav_16bit_stereo(&wav_path, sr, &out_l, &out_r);
            println!("Rendered {}", wav_path.display());
        }
    }
}
