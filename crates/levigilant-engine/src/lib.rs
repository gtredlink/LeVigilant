//! Moteur audio temps réel et graphe DAG de LeVigilant.
//!
//! Phase 1 : intégration `cpal`, `rtrb` (lock-free) et `wasmtime` avec hot-reload + crossfade.

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE};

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

/// Résumé d'état du moteur (squelette Phase 0).
pub fn engine_banner(cfg: EngineConfig) -> String {
    format!(
        "LeVigilant Engine (ABI v{}, {} Hz, bloc {} samples, crossfade {} samples)",
        ABI_VERSION, cfg.sample_rate, cfg.block_size, cfg.crossfade_samples
    )
}
