//! Bus de contrôle unifié de LeVigilant :
//! - `ControlCommand` : unique langage de commande partagé entre UI, agents MCP et surfaces matérielles.
//! - `ControlBank` / `ParameterPage` : banque multi-pages de 8 emplacements + Snapshots A/B Morph
//!   alignée sur les surfaces physiques type M-VAVE FM-1.
//! - `ControlSurface` : trait à implémenter pour MIDI CC ou un futur firmware FM-1 sans toucher au moteur.

pub mod mcp_server;
pub mod midi;

use levigilant_engine::{NodeId, PatchCable};
use levigilant_kernel::{KernelState, SemanticAction};

pub use mcp_server::{
    DEFAULT_MCP_ADDR, LiveSnapshot, McpServerHandle, NodeSnapshot, ParamSnapshot, spawn_mcp_server,
};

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
    RevertModule {
        node: NodeId,
    },
    SetQuantizedSwap(bool),
    SetAutoArrange(bool),
    SetProbeNode(Option<NodeId>),
    ApplySemantic(SemanticAction),
    RollNewSeed,
    SetAbMorph(f32),
    SetCable(PatchCable),
    SetNodeMuted {
        node: NodeId,
        muted: bool,
    },
    SetNodeLabels {
        node: NodeId,
        title: Option<String>,
        param_labels: Option<[String; 4]>,
    },
    ToggleRecording,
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
    pub default_value: f32,
}

impl EncoderSlot {
    pub fn node_param(label: impl Into<String>, node: NodeId, param: u32, default: f32) -> Self {
        let d = default.clamp(0.0, 1.0);
        Self {
            label: label.into(),
            target: SlotTarget::NodeParam { node, param },
            value: d,
            default_value: d,
        }
    }

    pub fn kernel_macro(label: impl Into<String>, macro_idx: u8, default: f32) -> Self {
        let d = default.clamp(0.0, 1.0);
        Self {
            label: label.into(),
            target: SlotTarget::KernelMacro(macro_idx),
            value: d,
            default_value: d,
        }
    }

    pub fn empty() -> Self {
        Self {
            label: "---".to_string(),
            target: SlotTarget::Unassigned,
            value: 0.0,
            default_value: 0.0,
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

/// Instantané complet des valeurs de toutes les pages pour le morphing A ↔ B (façon Octatrack).
#[derive(Clone, Debug)]
pub struct PatchSnapshot {
    pub values: Vec<[f32; 8]>,
}

/// Banque multi-pages synchronisée + Snapshots A/B Morph.
#[derive(Clone, Debug)]
pub struct ControlBank {
    pub pages: Vec<ParameterPage>,
    pub active_page: usize,
    pub snap_a: Option<PatchSnapshot>,
    pub snap_b: Option<PatchSnapshot>,
    pub ab_morph: f32,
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
            title: "N0 CLOCK".to_string(),
            slots: [
                EncoderSlot::node_param("DENSITY", NodeId(0), 0, 0.55),
                EncoderSlot::node_param("MUTATE", NodeId(0), 1, 0.14),
                EncoderSlot::node_param("SWING", NodeId(0), 2, 0.28),
                EncoderSlot::node_param("SEED", NodeId(0), 3, 0.37),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_fm = ParameterPage {
            title: "N1 VOICE".to_string(),
            slots: [
                EncoderSlot::node_param("VOICE", NodeId(1), 0, 0.25),
                EncoderSlot::node_param("FILTER", NodeId(1), 1, 0.52),
                EncoderSlot::node_param("DECAY", NodeId(1), 2, 0.52),
                EncoderSlot::node_param("GAIN", NodeId(1), 3, 0.68),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_pad = ParameterPage {
            title: "N2 CHORD".to_string(),
            slots: [
                EncoderSlot::node_param("LEVEL", NodeId(2), 0, 0.44),
                EncoderSlot::node_param("SPREAD", NodeId(2), 1, 0.50),
                EncoderSlot::node_param("FILTER", NodeId(2), 2, 0.44),
                EncoderSlot::node_param("SIDECHN", NodeId(2), 3, 0.78),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_perc = ParameterPage {
            title: "N3 DRUMS".to_string(),
            slots: [
                EncoderSlot::node_param("KICK", NodeId(3), 0, 0.78),
                EncoderSlot::node_param("SNARE", NodeId(3), 1, 0.56),
                EncoderSlot::node_param("HATS", NodeId(3), 2, 0.45),
                EncoderSlot::node_param("PUNCH", NodeId(3), 3, 0.58),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let p_dub = ParameterPage {
            title: "N4 SPACE".to_string(),
            slots: [
                EncoderSlot::node_param("CUTOFF", NodeId(4), 0, 0.78),
                EncoderSlot::node_param("RESO", NodeId(4), 1, 0.28),
                EncoderSlot::node_param("DELAY", NodeId(4), 2, 0.36),
                EncoderSlot::node_param("REVERB", NodeId(4), 3, 0.45),
                m0[0].clone(),
                m0[1].clone(),
                m0[2].clone(),
                m0[3].clone(),
            ],
        };

        let mut bank = Self {
            pages: vec![p_clock, p_fm, p_pad, p_perc, p_dub],
            active_page: 0,
            snap_a: None,
            snap_b: None,
            ab_morph: 0.0,
        };
        bank.store_snapshot_a();
        let mut snap_b_vals = bank.capture_snapshot().values;
        snap_b_vals[0][0] = 0.88; // clock density
        snap_b_vals[0][1] = 0.55; // clock mutate
        snap_b_vals[1][0] = 0.62; // fm ratio
        snap_b_vals[1][1] = 0.82; // fm index
        snap_b_vals[2][2] = 0.82; // pad filter open
        snap_b_vals[3][0] = 0.88; // kick
        snap_b_vals[3][2] = 0.75; // glitch
        snap_b_vals[4][0] = 0.88; // dub cutoff
        snap_b_vals[4][2] = 0.58; // delay mix
        snap_b_vals[4][3] = 0.72; // reverb
        for page_vals in &mut snap_b_vals {
            page_vals[4] = 0.85;
            page_vals[5] = 0.80;
            page_vals[6] = 0.70;
            page_vals[7] = 0.45;
        }
        bank.snap_b = Some(PatchSnapshot {
            values: snap_b_vals,
        });
        bank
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

    pub fn capture_snapshot(&self) -> PatchSnapshot {
        PatchSnapshot {
            values: self
                .pages
                .iter()
                .map(|p| core::array::from_fn(|i| p.slots[i].value))
                .collect(),
        }
    }

    pub fn store_snapshot_a(&mut self) {
        self.snap_a = Some(self.capture_snapshot());
    }

    pub fn store_snapshot_b(&mut self) {
        self.snap_b = Some(self.capture_snapshot());
    }

    /// Interpole tous les paramètres entre Snapshot A (`t = 0.0`) et Snapshot B (`t = 1.0`)
    /// et retourne la liste des `ControlCommand` à dispatcher vers le moteur RT.
    pub fn apply_ab_morph(&mut self, t: f32) -> Vec<ControlCommand> {
        let t = t.clamp(0.0, 1.0);
        self.ab_morph = t;
        let (Some(a), Some(b)) = (self.snap_a.as_ref(), self.snap_b.as_ref()) else {
            return Vec::new();
        };

        let mut cmds = Vec::new();
        for (p_idx, page) in self.pages.iter_mut().enumerate() {
            if p_idx >= a.values.len() || p_idx >= b.values.len() {
                continue;
            }
            for s_idx in 0..8 {
                let va = a.values[p_idx][s_idx];
                let vb = b.values[p_idx][s_idx];
                let v = (va + (vb - va) * t).clamp(0.0, 1.0);
                page.slots[s_idx].value = v;
                // Éviter de dupliquer les macros Kernel sur chaque page (on les émet depuis page 0)
                if p_idx > 0 && matches!(page.slots[s_idx].target, SlotTarget::KernelMacro(_)) {
                    continue;
                }
                if let Some(cmd) = page.slots[s_idx].command_for_value(v) {
                    cmds.push(cmd);
                }
            }
        }
        cmds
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
        assert_eq!(bank.pages.len(), 5);
        assert_eq!(bank.current().title, "N0 CLOCK");

        match bank.current().slots[0].command_for_value(1.5) {
            Some(ControlCommand::SetNodeParam { node, param, value }) => {
                assert_eq!(node, NodeId(0));
                assert_eq!(param, 0);
                assert!((value - 1.0).abs() < f32::EPSILON);
            }
            other => panic!("commande inattendue: {other:?}"),
        }

        bank.select_page(2);
        assert_eq!(bank.current().title, "N2 CHORD");
        bank.sync_macro(0, 0.91);
        for page in &bank.pages {
            assert!((page.slots[4].value - 0.91).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn ab_morph_interpolates_snapshots_and_emits_commands() {
        let mut bank = ControlBank::default_phase2();
        let cmds_mid = bank.apply_ab_morph(0.5);
        // 5 pages * 4 node params + 4 global macros = 24 commands
        assert_eq!(cmds_mid.len(), 24);
        assert!((bank.pages[0].slots[4].value - 0.675).abs() < 0.01);
    }

    #[test]
    fn surface_feedback_mirrors_active_page_and_gates() {
        let mut bank = ControlBank::default_phase2();
        bank.select_page(4);
        let kernel = KernelState {
            bpm: 132.0,
            playing: true,
            ..Default::default()
        };

        let fb = SurfaceFeedback::from_bank(&bank, &kernel, 0.72, [1.0, 0.5, 0.8, 0.0]);
        assert_eq!(fb.page_index, 4);
        assert_eq!(fb.page_count, 5);
        assert_eq!(fb.page_title, "N4 SPACE");
        assert_eq!(fb.labels[0], "CUTOFF");
        assert_eq!(fb.labels[4], "ENERGY");
        assert!((fb.bpm - 132.0).abs() < f32::EPSILON);
        assert!(fb.playing);
        assert!((fb.gate_lanes[0] - 1.0).abs() < f32::EPSILON);
    }
}
