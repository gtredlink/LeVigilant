//! Kernel d'orchestration musicale de LeVigilant :
//! horloge maître, Auto-Arrangeur de sections, macros globales et actions One-Shot.

/// Les 4 macros sémantiques globales par défaut.
#[derive(Copy, Clone, Debug)]
pub struct GlobalMacros {
    pub energy: f32,
    pub density: f32,
    pub tension: f32,
    pub morph: f32,
}

impl Default for GlobalMacros {
    fn default() -> Self {
        Self {
            energy: 0.50,
            density: 0.50,
            tension: 0.25,
            morph: 0.00,
        }
    }
}

/// Sections musicales de l'Auto-Arrangeur Kernel.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SectionSpec {
    pub name: &'static str,
    pub bars: u64,
    pub target_energy: f32,
    pub target_density: f32,
    pub target_tension: f32,
    pub target_morph: f32,
}

/// Style d'arc narratif pour l'Auto-Arrangeur long terme (`Director`, façon Sillon).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
pub enum DirectorStyle {
    #[default]
    Club,
    Cinema,
    Ambient,
    LoFi,
    IndustrialEbm,
}

impl DirectorStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Club => "CLUB",
            Self::Cinema => "CINEMA",
            Self::Ambient => "AMBIENT",
            Self::LoFi => "LO-FI",
            Self::IndustrialEbm => "INDUS / EBM",
        }
    }
}

pub const ARRANGEMENT_SECTIONS: [SectionSpec; 5] = [
    SectionSpec {
        name: "INTRO",
        bars: 4,
        target_energy: 0.34,
        target_density: 0.38,
        target_tension: 0.18,
        target_morph: 0.08,
    },
    SectionSpec {
        name: "FILLING UP",
        bars: 4,
        target_energy: 0.68,
        target_density: 0.66,
        target_tension: 0.55,
        target_morph: 0.32,
    },
    SectionSpec {
        name: "CARRY",
        bars: 8,
        target_energy: 0.78,
        target_density: 0.74,
        target_tension: 0.38,
        target_morph: 0.22,
    },
    SectionSpec {
        name: "BREAK",
        bars: 4,
        target_energy: 0.26,
        target_density: 0.25,
        target_tension: 0.62,
        target_morph: 0.52,
    },
    SectionSpec {
        name: "DROP",
        bars: 8,
        target_energy: 0.92,
        target_density: 0.86,
        target_tension: 0.68,
        target_morph: 0.35,
    },
];

pub const CINEMA_SECTIONS: [SectionSpec; 6] = [
    SectionSpec {
        name: "INTRO",
        bars: 8,
        target_energy: 0.28,
        target_density: 0.28,
        target_tension: 0.24,
        target_morph: 0.14,
    },
    SectionSpec {
        name: "THEME A",
        bars: 8,
        target_energy: 0.50,
        target_density: 0.46,
        target_tension: 0.36,
        target_morph: 0.28,
    },
    SectionSpec {
        name: "BUILD",
        bars: 4,
        target_energy: 0.68,
        target_density: 0.60,
        target_tension: 0.62,
        target_morph: 0.42,
    },
    SectionSpec {
        name: "CLIMAX",
        bars: 8,
        target_energy: 0.84,
        target_density: 0.74,
        target_tension: 0.68,
        target_morph: 0.48,
    },
    SectionSpec {
        name: "BREATH",
        bars: 4,
        target_energy: 0.30,
        target_density: 0.24,
        target_tension: 0.30,
        target_morph: 0.56,
    },
    SectionSpec {
        name: "THEME B",
        bars: 8,
        target_energy: 0.56,
        target_density: 0.50,
        target_tension: 0.34,
        target_morph: 0.32,
    },
];

pub const AMBIENT_SECTIONS: [SectionSpec; 4] = [
    SectionSpec {
        name: "DRIFT",
        bars: 8,
        target_energy: 0.26,
        target_density: 0.22,
        target_tension: 0.18,
        target_morph: 0.28,
    },
    SectionSpec {
        name: "SWELL A",
        bars: 16,
        target_energy: 0.44,
        target_density: 0.34,
        target_tension: 0.32,
        target_morph: 0.48,
    },
    SectionSpec {
        name: "SHIMMER",
        bars: 8,
        target_energy: 0.54,
        target_density: 0.40,
        target_tension: 0.40,
        target_morph: 0.68,
    },
    SectionSpec {
        name: "SWELL B",
        bars: 16,
        target_energy: 0.36,
        target_density: 0.28,
        target_tension: 0.26,
        target_morph: 0.38,
    },
];

pub const LOFI_SECTIONS: [SectionSpec; 5] = [
    SectionSpec {
        name: "INTRO",
        bars: 4,
        target_energy: 0.38,
        target_density: 0.40,
        target_tension: 0.16,
        target_morph: 0.22,
    },
    SectionSpec {
        name: "GROOVE A",
        bars: 8,
        target_energy: 0.56,
        target_density: 0.58,
        target_tension: 0.24,
        target_morph: 0.30,
    },
    SectionSpec {
        name: "CHILL B",
        bars: 8,
        target_energy: 0.48,
        target_density: 0.50,
        target_tension: 0.32,
        target_morph: 0.42,
    },
    SectionSpec {
        name: "BREATH",
        bars: 4,
        target_energy: 0.32,
        target_density: 0.32,
        target_tension: 0.20,
        target_morph: 0.48,
    },
    SectionSpec {
        name: "GROOVE A'",
        bars: 8,
        target_energy: 0.60,
        target_density: 0.62,
        target_tension: 0.26,
        target_morph: 0.32,
    },
];

pub const INDUS_EBM_SECTIONS: [SectionSpec; 5] = [
    SectionSpec {
        name: "INTRO",
        bars: 4,
        target_energy: 0.66,
        target_density: 0.58,
        target_tension: 0.46,
        target_morph: 0.28,
    },
    SectionSpec {
        name: "VERSE",
        bars: 8,
        target_energy: 0.78,
        target_density: 0.74,
        target_tension: 0.54,
        target_morph: 0.38,
    },
    SectionSpec {
        name: "CHORUS",
        bars: 8,
        target_energy: 0.94,
        target_density: 0.88,
        target_tension: 0.72,
        target_morph: 0.50,
    },
    SectionSpec {
        name: "BREAKDOWN",
        bars: 4,
        target_energy: 0.86,
        target_density: 0.64,
        target_tension: 0.86,
        target_morph: 0.44,
    },
    SectionSpec {
        name: "RIFF OUT",
        bars: 8,
        target_energy: 0.92,
        target_density: 0.84,
        target_tension: 0.68,
        target_morph: 0.48,
    },
];

/// Actions sémantiques One-Shot coordonnant plusieurs macros d'un seul geste.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum SemanticAction {
    BoostEnergy,
    Darker,
    Sparser,
    Build,
    Break,
    Reset,
}

impl SemanticAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::BoostEnergy => "+ENERGY",
            Self::Darker => "DARKER",
            Self::Sparser => "SPARSER",
            Self::Build => "BUILD",
            Self::Break => "BREAK",
            Self::Reset => "RESET",
        }
    }
}

/// État haut niveau du Kernel.
#[derive(Clone, Debug)]
pub struct KernelState {
    pub bpm: f32,
    pub playing: bool,
    pub auto_arrange: bool,
    pub director_style: DirectorStyle,
    pub active_section: String,
    pub section_index: usize,
    pub bar_in_section: u64,
    pub section_bars: u64,
    pub macros: GlobalMacros,
}

impl Default for KernelState {
    fn default() -> Self {
        Self {
            bpm: 124.0,
            playing: false,
            auto_arrange: true,
            director_style: DirectorStyle::Club,
            active_section: "INTRO".to_string(),
            section_index: 0,
            bar_in_section: 0,
            section_bars: ARRANGEMENT_SECTIONS[0].bars,
            macros: GlobalMacros::default(),
        }
    }
}

impl KernelState {
    pub fn active_sections(&self) -> &'static [SectionSpec] {
        match self.director_style {
            DirectorStyle::Club => &ARRANGEMENT_SECTIONS,
            DirectorStyle::Cinema => &CINEMA_SECTIONS,
            DirectorStyle::Ambient => &AMBIENT_SECTIONS,
            DirectorStyle::LoFi => &LOFI_SECTIONS,
            DirectorStyle::IndustrialEbm => &INDUS_EBM_SECTIONS,
        }
    }

    /// Met à jour l'Auto-Arrangeur sur la mesure courante et interpole doucement les 4 macros.
    /// Retourne `Some([energy, density, tension, morph])` si l'Auto-Arrangeur a fait évoluer les macros.
    pub fn tick_auto_arrange(&mut self, total_bar: u64) -> Option<[f32; 4]> {
        if !self.auto_arrange || !self.playing {
            return None;
        }
        let sections = self.active_sections();
        let total_cycle: u64 = sections.iter().map(|s| s.bars).sum();
        let mut rem = total_bar % total_cycle;
        let mut idx = 0;
        for (i, sec) in sections.iter().enumerate() {
            if rem < sec.bars {
                idx = i;
                break;
            }
            rem -= sec.bars;
        }

        let sec = sections[idx];
        self.section_index = idx;
        self.bar_in_section = rem;
        self.section_bars = sec.bars;
        self.active_section = sec.name.to_string();

        // Rampe douce vers les cibles de la section active
        let rate = 0.025;
        self.macros.energy += (sec.target_energy - self.macros.energy) * rate;
        self.macros.density += (sec.target_density - self.macros.density) * rate;
        self.macros.tension += (sec.target_tension - self.macros.tension) * rate;
        self.macros.morph += (sec.target_morph - self.macros.morph) * rate;

        Some([
            self.macros.energy,
            self.macros.density,
            self.macros.tension,
            self.macros.morph,
        ])
    }

    /// Applique une action sémantique sur les 4 macros et met à jour le nom de section.
    pub fn apply_semantic(&mut self, action: SemanticAction) -> [f32; 4] {
        match action {
            SemanticAction::BoostEnergy => {
                self.macros.energy = (self.macros.energy + 0.18).clamp(0.0, 1.0);
                self.macros.density = (self.macros.density + 0.10).clamp(0.0, 1.0);
                self.active_section = "DRIVE".to_string();
            }
            SemanticAction::Darker => {
                self.macros.energy = (self.macros.energy - 0.16).clamp(0.0, 1.0);
                self.macros.morph = (self.macros.morph - 0.15).clamp(0.0, 1.0);
                self.macros.tension = (self.macros.tension + 0.08).clamp(0.0, 1.0);
                self.active_section = "SHADOW".to_string();
            }
            SemanticAction::Sparser => {
                self.macros.density = (self.macros.density - 0.22).clamp(0.0, 1.0);
                self.macros.energy = (self.macros.energy - 0.08).clamp(0.0, 1.0);
                self.active_section = "SPARSE".to_string();
            }
            SemanticAction::Build => {
                self.macros.energy = (self.macros.energy + 0.22).clamp(0.0, 1.0);
                self.macros.density = (self.macros.density + 0.20).clamp(0.0, 1.0);
                self.macros.tension = (self.macros.tension + 0.25).clamp(0.0, 1.0);
                self.macros.morph = (self.macros.morph + 0.18).clamp(0.0, 1.0);
                self.active_section = "FILLING UP".to_string();
            }
            SemanticAction::Break => {
                self.macros.energy = 0.25;
                self.macros.density = 0.22;
                self.macros.tension = 0.15;
                self.macros.morph = 0.45;
                self.active_section = "BREAK".to_string();
            }
            SemanticAction::Reset => {
                self.macros = GlobalMacros::default();
                self.active_section = "CARRY".to_string();
            }
        }
        [
            self.macros.energy,
            self.macros.density,
            self.macros.tension,
            self.macros.morph,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_defaults_are_valid() {
        let k = KernelState::default();
        assert!((k.bpm - 124.0).abs() < f32::EPSILON);
        assert!(!k.playing);
        assert!((0.0..=1.0).contains(&k.macros.energy));
    }

    #[test]
    fn auto_arranger_cycles_sections_and_ramps_macros() {
        let mut k = KernelState {
            playing: true,
            auto_arrange: true,
            ..Default::default()
        };
        let _ = k.tick_auto_arrange(0);
        assert_eq!(k.active_section, "INTRO");
        let _ = k.tick_auto_arrange(5);
        assert_eq!(k.active_section, "FILLING UP");
        let _ = k.tick_auto_arrange(16);
        assert_eq!(k.active_section, "BREAK");
        let _ = k.tick_auto_arrange(21);
        assert_eq!(k.active_section, "DROP");
    }

    #[test]
    fn semantic_actions_mutate_macros_and_clamp() {
        let mut k = KernelState::default();
        let vals = k.apply_semantic(SemanticAction::Build);
        assert!(vals[0] > 0.5 && vals[2] > 0.25);
        assert_eq!(k.active_section, "FILLING UP");
    }

    #[test]
    fn director_styles_cycle_distinct_sections() {
        let cases = [
            (DirectorStyle::Club, 0, "INTRO"),
            (DirectorStyle::Cinema, 20, "CLIMAX"),
            (DirectorStyle::Ambient, 0, "DRIFT"),
            (DirectorStyle::LoFi, 4, "GROOVE A"),
            (DirectorStyle::IndustrialEbm, 20, "BREAKDOWN"),
        ];
        for (style, bar, expected) in cases {
            let mut k = KernelState {
                playing: true,
                auto_arrange: true,
                director_style: style,
                ..Default::default()
            };
            let _ = k.tick_auto_arrange(bar);
            assert_eq!(k.active_section, expected, "style={style:?} bar={bar}");
        }
    }
}
