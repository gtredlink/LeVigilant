//! Interface temps réel GPU de LeVigilant (`eframe` / `egui` sur backend `wgpu`).
//!
//! Phase 1 : fenêtre cockpit avec oscilloscope temps réel, 4 sliders macros et statut hot-reload.

use levigilant_kernel::KernelState;

/// Point d'entrée UI (squelette Phase 0).
pub fn describe_ui(kernel: &KernelState) -> String {
    format!(
        "LeVigilant UI ready — BPM {:.1}, section '{}'",
        kernel.bpm, kernel.active_section
    )
}
