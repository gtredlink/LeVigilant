//! Kernel d'orchestration musicale de LeVigilant :
//! horloge maître, sections, macros sémantiques globales et actions One-Shot (façon Sentinel 2).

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

/// Actions sémantiques One-Shot coordonnant plusieurs macros d'un seul geste
/// (UI, agent MCP ou boutons physiques sur futur M-VAVE FM-1).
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
    pub active_section: String,
    pub macros: GlobalMacros,
}

impl Default for KernelState {
    fn default() -> Self {
        Self {
            bpm: 124.0,
            playing: false,
            active_section: "CARRY".to_string(),
            macros: GlobalMacros::default(),
        }
    }
}

impl KernelState {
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
        assert!((0.0..=1.0).contains(&k.macros.density));
        assert!((0.0..=1.0).contains(&k.macros.tension));
        assert!((0.0..=1.0).contains(&k.macros.morph));
    }

    #[test]
    fn semantic_actions_mutate_macros_and_clamp() {
        let mut k = KernelState::default();
        let vals = k.apply_semantic(SemanticAction::Build);
        assert!(vals[0] > 0.5 && vals[2] > 0.25);
        assert_eq!(k.active_section, "FILLING UP");

        let brk = k.apply_semantic(SemanticAction::Break);
        assert!(brk[1] < 0.3);
        assert_eq!(k.active_section, "BREAK");
    }
}
