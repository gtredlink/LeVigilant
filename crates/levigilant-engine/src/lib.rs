//! Moteur audio temps réel et graphe DAG de LeVigilant.
//!
//! Phase 1 :
//! - `WasmNode` : exécution `wasmtime` validée par `levigilant-abi`.
//! - `RealtimeCore` : traitement audio RT-safe avec swap lock-free (`rtrb`) + crossfade sans clic.
//! - `HotReloadCoordinator` : watcher `notify` + destruction hors-RT des anciennes instances.
//! - Backend audio `cpal` (feature `audio`, activée par défaut).

pub mod hot_reload;
pub mod realtime;
pub mod wasm_node;

#[cfg(feature = "audio")]
pub mod audio_cpal;

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE};

pub use hot_reload::{HotReloadCoordinator, ReloadEvent, drain_trash, spawn_wasm_watcher};
pub use realtime::{AudioCommand, RealtimeCore, TelemetryBlock};
pub use wasm_node::WasmNode;

/// Identifiant unique d'un nœud dans le graphe audio.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(pub u32);

/// Configuration initiale du moteur audio.
#[derive(Copy, Clone, Debug)]
pub struct EngineConfig {
    pub sample_rate: u32,
    pub block_size: usize,
    pub crossfade_samples: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            block_size: DEFAULT_BLOCK_SIZE,
            crossfade_samples: 256,
        }
    }
}

/// Résumé d'état du moteur.
pub fn engine_banner(cfg: EngineConfig) -> String {
    format!(
        "LeVigilant Engine (ABI v{}, {} Hz, bloc {} samples, crossfade {} samples)",
        ABI_VERSION, cfg.sample_rate, cfg.block_size, cfg.crossfade_samples
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use levigilant_abi::MAX_PARAMS;
    use rtrb::RingBuffer;
    use wasmtime::Engine;

    #[test]
    fn wasm_hot_reload_crossfade_and_trash_queue() {
        let wasm_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release/osc_sine.wasm");
        if !wasm_path.exists() {
            // Skip gracefully if the WASM module hasn't been compiled yet
            return;
        }

        let bytes = std::fs::read(&wasm_path).expect("read osc_sine.wasm");
        let engine = Engine::default();
        let mut params = [0.0; MAX_PARAMS];
        params[0] = 0.4;
        params[1] = 0.5;

        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (trash_tx, mut trash_rx) = RingBuffer::<Box<WasmNode>>::new(16);
        let (telem_tx, mut telem_rx) = RingBuffer::<TelemetryBlock>::new(16);

        let mut rt = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, 128);

        let node1 = WasmNode::from_bytes(&engine, &bytes, 48_000.0, 128, &params, 1).unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode(Box::new(node1)))
            .unwrap();

        let mut out = [0.0f32; 128];
        rt.render_block(&mut out);
        let max_abs = out.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(max_abs > 0.1, "osc_sine should produce audible signal");

        // Hot-reload vers une génération 2 et vérifier le crossfade + retour en trash_rx
        let node2 = WasmNode::from_bytes(&engine, &bytes, 48_000.0, 128, &params, 2).unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode(Box::new(node2)))
            .unwrap();
        rt.render_block(&mut out);

        // Après 128 samples (crossfade_samples = 128), node1 doit être dans trash_rx
        let dropped = drain_trash(&mut trash_rx);
        assert_eq!(
            dropped, 1,
            "old WASM instance must be retired off RT thread"
        );

        // La télémétrie doit refléter la génération 2
        let mut last_gen = 0;
        while let Ok(t) = telem_rx.pop() {
            last_gen = t.active_generation;
        }
        assert_eq!(last_gen, 2);
    }
}
