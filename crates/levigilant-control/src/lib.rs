//! Bus de contrôle unifié de LeVigilant :
//! - `ControlCommand` : unique langage de commande partagé entre UI, agents MCP et surfaces matérielles.
//! - `EncoderSlot` / `ParameterPage` : banque normalisée de 8 emplacements alignée sur les
//!   surfaces physiques type M-VAVE FM-1 (8 encodeurs + boutons + retour écran 240x240).
//! - `ControlSurface` : trait à implémenter pour MIDI CC ou un futur firmware FM-1 sans toucher au moteur.

use levigilant_engine::NodeId;
use levigilant_kernel::KernelState;

/// Commandes unifiées pouvant provenir de l'UI, d'un agent MCP ou d'un contrôleur physique.
#[derive(Clone, Debug)]
pub enum ControlCommand {
    SetPlaying(bool),
    SetBpm(f32),
    SetMacro {
        index: u8,
        value: f32,
    },
    SetNodeParam {
        node: NodeId,
        param: u32,
        value: f32,
    },
    TriggerReloadModule {
        node: NodeId,
        wasm_path: String,
    },
    SelectPage(usize),
}

/// Cible d'un slot d'encodeur dans une page de contrôle (8 slots par page).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotTarget {
    NodeParam { node: NodeId, param: u32 },
    KernelMacro(u8),
    Unassigned,
}

/// Un des 8 emplacements d'une page de contrôle (UI + MIDI + futur M-VAVE FM-1).
#[derive(Clone, Debug)]
pub struct EncoderSlot {
    pub label: String,
    pub target: SlotTarget,
    pub value: f32,
}

impl EncoderSlot {
    pub fn node_param(label: impl Into<String>, node: NodeId, param: u32, default: f32) -> Self {
        Self {
            label: label.into(),
            target: SlotTarget::NodeParam { node, param },
            value: default.clamp(0.0, 1.0),
        }
    }

    pub fn kernel_macro(label: impl Into<String>, macro_idx: u8, default: f32) -> Self {
        Self {
            label: label.into(),
            target: SlotTarget::KernelMacro(macro_idx),
            value: default.clamp(0.0, 1.0),
        }
    }

    pub fn empty() -> Self {
        Self {
            label: "---".to_string(),
            target: SlotTarget::Unassigned,
            value: 0.0,
        }
    }

    /// Convertit un changement de valeur sur ce slot en `ControlCommand` unifiée.
    pub fn command_for_value(&self, value: f32) -> Option<ControlCommand> {
        let v = value.clamp(0.0, 1.0);
        match self.target {
            SlotTarget::NodeParam { node, param } => Some(ControlCommand::SetNodeParam {
                node,
                param,
                value: v,
            }),
            SlotTarget::KernelMacro(index) => Some(ControlCommand::SetMacro { index, value: v }),
            SlotTarget::Unassigned => None,
        }
    }
}

/// Page de 8 paramètres/macros adressable simultanément par l'UI, MCP et un contrôleur 8-encodeurs.
#[derive(Clone, Debug)]
pub struct ParameterPage {
    pub title: String,
    pub slots: [EncoderSlot; 8],
}

impl ParameterPage {
    /// Page par défaut Phase 1 : 4 paramètres du nœud 0 + 4 macros globales du Kernel.
    pub fn default_phase1() -> Self {
        let n0 = NodeId(0);
        Self {
            title: "OSC-SINE + KERNEL".to_string(),
            slots: [
                EncoderSlot::node_param("FREQ", n0, 0, 0.35),
                EncoderSlot::node_param("GAIN", n0, 1, 0.25),
                EncoderSlot::node_param("P2", n0, 2, 0.0),
                EncoderSlot::node_param("P3", n0, 3, 0.0),
                EncoderSlot::kernel_macro("ENERGY", 0, 0.50),
                EncoderSlot::kernel_macro("DENSITY", 1, 0.50),
                EncoderSlot::kernel_macro("TENSION", 2, 0.25),
                EncoderSlot::kernel_macro("MORPH", 3, 0.00),
            ],
        }
    }
}

/// Instantané compact destiné au retour visuel sur surface matérielle (ex. écran 240x240 FM-1).
#[derive(Clone, Debug, Default)]
pub struct SurfaceFeedback {
    pub page_title: String,
    pub labels: [String; 8],
    pub values: [f32; 8],
    pub peak_l: f32,
    pub peak_r: f32,
    pub bpm: f32,
    pub playing: bool,
    pub active_generation: u64,
}

impl SurfaceFeedback {
    pub fn from_page(
        page: &ParameterPage,
        kernel: &KernelState,
        peak: f32,
        active_generation: u64,
    ) -> Self {
        Self {
            page_title: page.title.clone(),
            labels: core::array::from_fn(|i| page.slots[i].label.clone()),
            values: core::array::from_fn(|i| page.slots[i].value),
            peak_l: peak,
            peak_r: peak,
            bpm: kernel.bpm,
            playing: kernel.playing,
            active_generation,
        }
    }
}

/// Abstraction d'une surface de contrôle matérielle (MIDI générique ou futur M-VAVE FM-1).
pub trait ControlSurface: Send {
    fn name(&self) -> &str;
    fn poll_commands(&mut self, out: &mut Vec<ControlCommand>);
    fn push_feedback(&mut self, feedback: &SurfaceFeedback);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_page_maps_node_params_and_kernel_macros() {
        let page = ParameterPage::default_phase1();
        assert_eq!(page.slots.len(), 8);

        // Slot 0 -> NodeId(0), param 0 (clampé dans [0.0, 1.0])
        match page.slots[0].command_for_value(1.5) {
            Some(ControlCommand::SetNodeParam { node, param, value }) => {
                assert_eq!(node, NodeId(0));
                assert_eq!(param, 0);
                assert!((value - 1.0).abs() < f32::EPSILON);
            }
            other => panic!("commande inattendue: {other:?}"),
        }

        // Slot 4 -> Macro Kernel 0 (ENERGY)
        match page.slots[4].command_for_value(-0.2) {
            Some(ControlCommand::SetMacro { index, value }) => {
                assert_eq!(index, 0);
                assert!((value - 0.0).abs() < f32::EPSILON);
            }
            other => panic!("commande inattendue: {other:?}"),
        }
    }

    #[test]
    fn surface_feedback_mirrors_page_and_kernel_state() {
        let page = ParameterPage::default_phase1();
        let kernel = KernelState {
            bpm: 132.0,
            playing: true,
            ..Default::default()
        };

        let fb = SurfaceFeedback::from_page(&page, &kernel, 0.72, 3);
        assert_eq!(fb.page_title, page.title);
        assert_eq!(fb.labels[0], "FREQ");
        assert_eq!(fb.labels[4], "ENERGY");
        assert!((fb.bpm - 132.0).abs() < f32::EPSILON);
        assert!(fb.playing);
        assert_eq!(fb.active_generation, 3);
    }
}
