//! Moteur audio temps réel et graphe DAG stéréo 5 nœuds de LeVigilant.
//!
//! - `WasmNode` : exécution `wasmtime` ABI v2 (4 canaux planaires Audio/CV/Gate).
//! - `RealtimeCore` : graphe DAG 5-nœuds Stéréo L/R RT-safe, double DC-Blocker/Limiter,
//!   swap lock-free (`rtrb`) + crossfade par nœud + quantification au temps fort.
//! - `HotReloadCoordinator` : watcher multi-modules `notify` + historique `Revert`.

pub mod hot_reload;
pub mod realtime;
pub mod recorder;
pub mod sampler;
pub mod wasm_node;

#[cfg(feature = "audio")]
pub mod audio_cpal;

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE};

pub use hot_reload::{
    HotReloadCoordinator, NodeWatchSpec, ReloadEvent, drain_trash, spawn_multi_wasm_watcher,
};
pub use realtime::{AudioCommand, PatchCable, RealtimeCore, TelemetryBlock, TrackFxParams};
pub use recorder::{StereoRecBlock, WavRecorder};
pub use sampler::{
    MAX_SAMPLE_SLOTS, SAMPLE_PACK_NAMES, SampleBuffer, SamplerCore, build_builtin_sample_pack,
    build_sample_pack, decode_wav_file,
};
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
        "LeVigilant Engine Stereo 5-Node (ABI v{}, {} Hz, bloc {} samples, crossfade {} samples)",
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
    fn stereo_five_node_dag_and_per_node_hot_reload_crossfade() {
        let clock_path = wasm_artifact("clock_logic.wasm");
        let fm_path = wasm_artifact("fm_voice.wasm");
        let pad_path = wasm_artifact("chord_pad.wasm");
        let perc_path = wasm_artifact("perc_synth.wasm");
        let dub_path = wasm_artifact("dub_space.wasm");
        if !clock_path.exists()
            || !fm_path.exists()
            || !pad_path.exists()
            || !perc_path.exists()
            || !dub_path.exists()
        {
            return;
        }

        let engine = Engine::default();
        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(32);
        let (trash_tx, mut trash_rx) = RingBuffer::<Box<WasmNode>>::new(32);
        let (telem_tx, mut telem_rx) = RingBuffer::<TelemetryBlock>::new(32);

        let mut rt = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, 128);

        let mut p_clock = [0.0; MAX_PARAMS];
        p_clock[0] = 0.65;
        p_clock[1] = 0.20;
        p_clock[2] = 0.25;
        p_clock[3] = 0.42;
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
        p_fm[0] = 0.35;
        p_fm[1] = 0.45;
        p_fm[2] = 0.55;
        p_fm[3] = 0.65;
        let n1 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&fm_path).unwrap(),
            48_000.0,
            128,
            &p_fm,
            1,
        )
        .unwrap();

        let mut p_pad = [0.0; MAX_PARAMS];
        p_pad[0] = 0.50;
        p_pad[1] = 0.55;
        p_pad[2] = 0.50;
        p_pad[3] = 0.68;
        let n2 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&pad_path).unwrap(),
            48_000.0,
            128,
            &p_pad,
            1,
        )
        .unwrap();

        let mut p_perc = [0.0; MAX_PARAMS];
        p_perc[0] = 0.78;
        p_perc[1] = 0.56;
        p_perc[2] = 0.45;
        p_perc[3] = 0.58;
        let n3 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&perc_path).unwrap(),
            48_000.0,
            128,
            &p_perc,
            1,
        )
        .unwrap();

        let mut p_dub = [0.0; MAX_PARAMS];
        p_dub[0] = 0.72;
        p_dub[1] = 0.30;
        p_dub[2] = 0.34;
        p_dub[3] = 0.42;
        let n4 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&dub_path).unwrap(),
            48_000.0,
            128,
            &p_dub,
            1,
        )
        .unwrap();

        for (id, node) in [(0, n0), (1, n1), (2, n2), (3, n3), (4, n4)] {
            cmd_tx
                .push(AudioCommand::SwapNode {
                    node: NodeId(id),
                    new_node: Box::new(node),
                })
                .unwrap();
        }

        let mut out_l = [0.0f32; 128];
        let mut out_r = [0.0f32; 128];
        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        for _ in 0..8 {
            rt.render_stereo_block(&mut out_l, &mut out_r);
            for (&sl, &sr) in out_l.iter().zip(out_r.iter()) {
                assert!(sl.is_finite() && sr.is_finite());
                assert!(
                    sl.abs() <= 0.90 && sr.abs() <= 0.90,
                    "safety limiter must cap output"
                );
                peak_l = peak_l.max(sl.abs());
                peak_r = peak_r.max(sr.abs());
            }
        }
        assert!(
            peak_l > 0.05 && peak_r > 0.05,
            "la chaîne stéréo 5 nœuds doit produire du son L/R (L={peak_l}, R={peak_r})"
        );

        let n2_v2 = WasmNode::from_bytes(
            &engine,
            &std::fs::read(&pad_path).unwrap(),
            48_000.0,
            128,
            &p_pad,
            2,
        )
        .unwrap();
        cmd_tx
            .push(AudioCommand::SwapNode {
                node: NodeId(2),
                new_node: Box::new(n2_v2),
            })
            .unwrap();
        rt.render_stereo_block(&mut out_l, &mut out_r);

        assert_eq!(drain_trash(&mut trash_rx), 1);

        let mut last_gens = [0u64; levigilant_abi::MAX_NODES];
        while let Ok(t) = telem_rx.pop() {
            last_gens = t.node_generations;
        }
        assert_eq!(last_gens[0], 1);
        assert_eq!(last_gens[1], 1);
        assert_eq!(last_gens[2], 2);
        assert_eq!(last_gens[3], 1);
        assert_eq!(last_gens[4], 1);
    }
}
