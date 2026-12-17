//! Bus de contrôle unifié de LeVigilant :
//! - Commandes typées partagées entre UI, agents IA (MCP) et surfaces matérielles.
//! - Abstraction `ControlSurface` prête pour MIDI CC et un futur firmware M-VAVE FM-1.

use levigilant_engine::NodeId;

/// Commandes unifiées pouvant provenir de l'UI, d'un agent MCP ou d'un contrôleur physique.
#[derive(Clone, Debug)]
pub enum ControlCommand {
    SetPlaying(bool),
    SetBpm(f32),
    SetMacro { index: u8, value: f32 },
    SetNodeParam { node: NodeId, param: u32, value: f32 },
    TriggerReloadModule { node: NodeId, wasm_path: String },
}

/// Instantané compact destiné au retour visuel sur surface matérielle (ex. écran 240x240 FM-1).
#[derive(Clone, Debug, Default)]
pub struct SurfaceFeedback {
    pub page_title: String,
    pub labels: [String; 8],
    pub values: [f32; 8],
    pub peak_l: f32,
    pub peak_r: f32,
}

/// Abstraction d'une surface de contrôle matérielle (MIDI générique ou futur M-VAVE FM-1).
pub trait ControlSurface: Send {
    fn name(&self) -> &str;
    fn poll_commands(&mut self, out: &mut Vec<ControlCommand>);
    fn push_feedback(&mut self, feedback: &SurfaceFeedback);
}
