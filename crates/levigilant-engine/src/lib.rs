//! Moteur audio temps réel et graphe DAG de LeVigilant.
//!
//! Phase 2 :
//! - `WasmNode` : exécution `wasmtime` ABI v2 (4 canaux planaires Audio/CV/Gate).
//! - `RealtimeCore` : graphe DAG multi-nœuds RT-safe, swap lock-free (`rtrb`) + crossfade par nœud.
//! - `HotReloadCoordinator` : watcher multi-modules `notify` + destruction hors-RT.
//! - Backend audio `cpal` (feature `audio`, activée par défaut).

pub mod hot_reload;
pub mod realtime;
pub mod wasm_node;

#[cfg(feature = "audio")]
pub mod audio_cpal;

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE};

pub use hot_reload::{
    HotReloadCoordinator, NodeWatchSpec, ReloadEvent, drain_trash, spawn_multi_wasm_watcher,
};
pub use realtime::{AudioCommand, PatchCable, RealtimeCore, TelemetryBlock};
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

    fn wasm_artifact(filename: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release")
            .join(filename)
    }

    #[test]
    fn multi_node_dag_and_per_node_hot_reload_crossfade() {
        let clock_path = wasm_artifact("clock_logic.wasm");
        let fm_path = wasm_artifact("fm_voice.wasm");
        let svf_path = wasm_artifact("svf_filter.wasm");
        if !clock_path.exists() || !fm_path.exists() || !svf_path.exists() {
            return;
        }

        let engine = Engine::default();
        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(32);
        let (trash_tx, mut trash_rx) = RingBuffer::<Box<WasmNode>>::new(32);
        let (telem_tx, mut telem_rx) = RingBuffer::<TelemetryBlock>::new(32);

        let mut rt = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, 128);

        let mut p_clock = [0.0; MAX_PARAMS];
        p_clock[0] = 0.5; // division / density
        p_clock[1] = 0.5; // pattern
        let n0 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&clock_path).unwrap(),
            48_000.0,
            128,
            &p_clock,
            1,
        )
        .unwrap();

        let mut p_fm = [0.0; MAX_PARAMS];
        p_fm[0] = 0.35; // ratio
        p_fm[1] = 0.45; // index
        p_fm[2] = 0.65; // decay
        p_fm[3] = 0.6; // gain
        let n1 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&fm_path).unwrap(),
            48_000.0,
            128,
            &p_fm,
            1,
        )
        .unwrap();

        let mut p_svf = [0.0; MAX_PARAMS];
        p_svf[0] = 0.65; // cutoff
        p_svf[1] = 0.3; // resonance
        p_svf[2] = 0.2; // drive
        p_svf[3] = 0.5; // mod depth
        let n2 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&svf_path).unwrap(),
            48_000.0,
            128,
            &p_svf,
            1,
        )
        .unwrap();

        cmd_tx
            .push(AudioCommand::SwapNode {
                node: NodeId(0),
                new_node: Box::new(n0),
            })
            .unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode {
                node: NodeId(1),
                new_node: Box::new(n1),
            })
            .unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode {
                node: NodeId(2),
                new_node: Box::new(n2),
            })
            .unwrap();

        // Rendre plusieurs blocs pour déclencher le premier pas et entendre la chaîne complète
        let mut out = [0.0f32; 128];
        let mut peak_seen = 0.0f32;
        for _ in 0..8 {
            rt.render_block(&mut out);
            for &s in &out {
                assert!(s.is_finite(), "NaN/Inf détecté dans la sortie DAG");
                peak_seen = peak_seen.max(s.abs());
            }
        }
        assert!(
            peak_seen > 0.05,
            "la chaîne clock-logic -> fm-voice -> svf-filter doit produire du son (peak={peak_seen})"
        );

        // Hot-reload uniquement sur Node 1 (fm-voice) -> génération 2
        let n1_v2 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&fm_path).unwrap(),
            48_000.0,
            128,
            &p_fm,
            2,
        )
        .unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode {
                node: NodeId(1),
                new_node: Box::new(n1_v2),
            })
            .unwrap();
        rt.render_block(&mut out);

        // L'ancienne instance de Node 1 doit être dans trash_rx après 128 samples de crossfade
        assert_eq!(drain_trash(&mut trash_rx), 1);

        let mut last_gens = [0u64; levigilant_abi::MAX_NODES];
        while let Ok(t) = telem_rx.pop() {
            last_gens = t.node_generations;
        }
        assert_eq!(last_gens[0], 1);
        assert_eq!(last_gens[1], 2);
        assert_eq!(last_gens[2], 1);
    }
}
