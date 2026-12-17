//! Bus de contrôle unifié de LeVigilant :
//! - `ControlCommand` : unique langage de commande partagé entre UI, agents MCP et surfaces matérielles.
//! - `ControlBank` / `ParameterPage` : banque multi-pages de 8 emplacements alignée sur les
//!   surfaces physiques type M-VAVE FM-1 (sélection de page + 8 encodeurs + retour écran 240x240).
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

/// Banque multi-pages synchronisée (les macros Kernel restent cohérentes d'une page à l'autre).
#[derive(Clone, Debug)]
pub struct ControlBank {
    pub pages: Vec<ParameterPage>,
    pub active_page: usize,
}

impl ControlBank {
    /// Banque Phase 2 par défaut : 3 pages correspondant aux 3 nœuds du graphe DAG + macros Kernel.
    pub fn default_phase2() -> Self {
        let macros = |e, d, t, m| {
            [
                EncoderSlot::kernel_macro("ENERGY", 0, e),
                EncoderSlot::kernel_macro("DENSITY", 1, d),
                EncoderSlot::kernel_macro("TENSION", 2, t),
                EncoderSlot::kernel_macro("MORPH", 3, m),
            ]
        };

        let m0 = macros(0.50, 0.50, 0.25, 0.00);
        let p_clock = ParameterPage {
            title: "N0 CLOCK-LOGIC".to_string(),
            slots: [
                EncoderSlot::node_param("DENSITY", NodeId(0), 0, 0.65),
                EncoderSlot::node_param("PATTERN", NodeId(0), 1, 0.35),
                EncoderSlot::node_param("GATE LEN", NodeId(0), 2, 0.45),
                EncoderSlot::node_param("MELODY", NodeId(0), 3, 0.50),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_fm = ParameterPage {
            title: "N1 FM-VOICE".to_string(),
            slots: [
                EncoderSlot::node_param("RATIO", NodeId(1), 0, 0.35),
                EncoderSlot::node_param("FM INDEX", NodeId(1), 1, 0.45),
                EncoderSlot::node_param("DECAY", NodeId(1), 2, 0.55),
                EncoderSlot::node_param("GAIN", NodeId(1), 3, 0.65),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_svf = ParameterPage {
            title: "N2 SVF-FILTER".to_string(),
            slots: [
                EncoderSlot::node_param("CUTOFF", NodeId(2), 0, 0.65),
                EncoderSlot::node_param("RESO", NodeId(2), 1, 0.30),
                EncoderSlot::node_param("DRIVE", NodeId(2), 2, 0.20),
                EncoderSlot::node_param("MOD AMT", NodeId(2), 3, 0.50),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        Self {
            pages: vec![p_clock, p_fm, p_svf],
            active_page: 0,
        }
    }

    pub fn current(&self) -> &ParameterPage {
        &self.pages[self.active_page]
    }

    pub fn current_mut(&mut self) -> &mut ParameterPage {
        &mut self.pages[self.active_page]
    }

    pub fn select_page(&mut self, index: usize) {
        if index < self.pages.len() {
            self.active_page = index;
        }
    }

    /// Synchronise la valeur d'une macro Kernel sur toutes les pages qui l'exposent.
    pub fn sync_macro(&mut self, macro_idx: u8, value: f32) {
        let v = value.clamp(0.0, 1.0);
        for page in &mut self.pages {
            for slot in &mut page.slots {
                if slot.target == SlotTarget::KernelMacro(macro_idx) {
                    slot.value = v;
                }
            }
        }
    }
}

/// Instantané compact destiné au retour visuel sur surface matérielle (ex. écran 240x240 FM-1).
#[derive(Clone, Debug, Default)]
pub struct SurfaceFeedback {
    pub page_index: usize,
    pub page_count: usize,
    pub page_title: String,
    pub labels: [String; 8],
    pub values: [f32; 8],
    pub peak_l: f32,
    pub peak_r: f32,
    pub bpm: f32,
    pub playing: bool,
    pub gate_lanes: [f32; 4],
}

impl SurfaceFeedback {
    pub fn from_bank(
        bank: &ControlBank,
        kernel: &KernelState,
        peak: f32,
        gate_lanes: [f32; 4],
    ) -> Self {
        let page = bank.current();
        Self {
            page_index: bank.active_page,
            page_count: bank.pages.len(),
            page_title: page.title.clone(),
            labels: core::array::from_fn(|i| page.slots[i].label.clone()),
            values: core::array::from_fn(|i| page.slots[i].value),
            peak_l: peak,
            peak_r: peak,
            bpm: kernel.bpm,
            playing: kernel.playing,
            gate_lanes,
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
    fn multi_page_bank_maps_nodes_and_syncs_macros() {
        let mut bank = ControlBank::default_phase2();
        assert_eq!(bank.pages.len(), 3);
        assert_eq!(bank.current().title, "N0 CLOCK-LOGIC");

        // Slot 0 de la page 0 -> NodeId(0), param 0
        match bank.current().slots[0].command_for_value(1.5) {
            Some(ControlCommand::SetNodeParam { node, param, value }) => {
                assert_eq!(node, NodeId(0));
                assert_eq!(param, 0);
                assert!((value - 1.0).abs() < f32::EPSILON);
            }
            other => panic!("commande inattendue: {other:?}"),
        }

        // Changement de page -> N1 FM-VOICE
        bank.select_page(1);
        assert_eq!(bank.current().title, "N1 FM-VOICE");
        match bank.current().slots[1].command_for_value(0.8) {
            Some(ControlCommand::SetNodeParam { node, param, value }) => {
                assert_eq!(node, NodeId(1));
                assert_eq!(param, 1);
                assert!((value - 0.8).abs() < f32::EPSILON);
            }
            other => panic!("commande inattendue: {other:?}"),
        }

        // Synchronisation macro Kernel 0 (ENERGY) sur toutes les pages
        bank.sync_macro(0, 0.91);
        for page in &bank.pages {
            assert!((page.slots[4].value - 0.91).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn surface_feedback_mirrors_active_page_and_gates() {
        let mut bank = ControlBank::default_phase2();
        bank.select_page(2);
        let kernel = KernelState {
            bpm: 132.0,
            playing: true,
            ..Default::default()
        };

        let fb = SurfaceFeedback::from_bank(&bank, &kernel, 0.72, [1.0, 0.5, 0.8, 0.0]);
        assert_eq!(fb.page_index, 2);
        assert_eq!(fb.page_count, 3);
        assert_eq!(fb.page_title, "N2 SVF-FILTER");
        assert_eq!(fb.labels[0], "CUTOFF");
        assert_eq!(fb.labels[4], "ENERGY");
        assert!((fb.bpm - 132.0).abs() < f32::EPSILON);
        assert!(fb.playing);
        assert!((fb.gate_lanes[0] - 1.0).abs() < f32::EPSILON);
    }
}
