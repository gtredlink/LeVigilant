use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use levigilant_abi::{MAX_NODES, MAX_PARAMS};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rtrb::{Consumer, Producer};
use wasmtime::Engine;

use crate::NodeId;
use crate::realtime::AudioCommand;
use crate::wasm_node::WasmNode;

const MAX_REVERT_HISTORY: usize = 5;

/// Événements de statut remontés par le thread Coordinator/Hot-Reloader vers l'UI.
#[derive(Clone, Debug)]
pub enum ReloadEvent {
    Loaded {
        node: NodeId,
        generation: u64,
        bytes: usize,
        path: String,
        is_revert: bool,
    },
    Error {
        node: NodeId,
        message: String,
    },
}

/// Descripteur d'un nœud surveillé par le `HotReloadCoordinator`.
#[derive(Clone, Debug)]
pub struct NodeWatchSpec {
    pub node: NodeId,
    pub package_name: String,
    pub wasm_path: PathBuf,
    pub initial_params: [f32; MAX_PARAMS],
}

/// Gère le chargement WASM multi-nœuds, l'historique de rollback (`Revert`) et le cache des paramètres.
pub struct HotReloadCoordinator {
    wasm_engine: Engine,
    specs: Vec<NodeWatchSpec>,
    sample_rate: f32,
    block_size: usize,
    generations: [u64; MAX_NODES],
    cached_params: [[f32; MAX_PARAMS]; MAX_NODES],
    history: [VecDeque<Vec<u8>>; MAX_NODES],
}

impl HotReloadCoordinator {
    pub fn new(specs: Vec<NodeWatchSpec>, sample_rate: f32, block_size: usize) -> Result<Self> {
        let wasm_engine = Engine::default();
        let mut cached_params = [[0.0; MAX_PARAMS]; MAX_NODES];
        for spec in &specs {
            let idx = spec.node.0 as usize;
            if idx < MAX_NODES {
                cached_params[idx] = spec.initial_params;
            }
        }

        Ok(Self {
            wasm_engine,
            specs,
            sample_rate,
            block_size,
            generations: [0; MAX_NODES],
            cached_params,
            history: core::array::from_fn(|_| VecDeque::with_capacity(MAX_REVERT_HISTORY)),
        })
    }

    pub fn specs(&self) -> &[NodeWatchSpec] {
        &self.specs
    }

    pub fn can_revert(&self, node: NodeId) -> bool {
        let idx = node.0 as usize;
        idx < MAX_NODES && self.history[idx].len() > 1
    }

    pub fn set_cached_param(&mut self, node: NodeId, index: u32, value: f32) {
        let n_idx = node.0 as usize;
        let p_idx = index as usize;
        if n_idx < MAX_NODES && p_idx < MAX_PARAMS {
            self.cached_params[n_idx][p_idx] = value;
        }
    }

    pub fn set_cached_macro(&mut self, macro_idx: u8, value: f32) {
        let p_idx = 4 + macro_idx as usize;
        if p_idx < MAX_PARAMS {
            for params in &mut self.cached_params {
                params[p_idx] = value;
            }
        }
    }

    /// Charge tous les nœuds déclarés au démarrage.
    pub fn load_all(&mut self, cmd_tx: &mut Producer<AudioCommand>) -> Vec<ReloadEvent> {
        let ids: Vec<NodeId> = self.specs.iter().map(|s| s.node).collect();
        ids.into_iter()
            .map(|id| self.load_node(id, cmd_tx))
            .collect()
    }

    /// Recharge un nœud précis depuis le disque et archive son binaire dans l'historique `Revert`.
    pub fn load_node(&mut self, node: NodeId, cmd_tx: &mut Producer<AudioCommand>) -> ReloadEvent {
        let Some(path) = self
            .specs
            .iter()
            .find(|s| s.node == node)
            .map(|s| s.wasm_path.clone())
        else {
            return ReloadEvent::Error {
                node,
                message: format!("nœud {:?} introuvable dans la table", node),
            };
        };

        let bytes = match std::fs::read(&path)
            .with_context(|| format!("impossible de lire '{}'", path.display()))
        {
            Ok(b) => b,
            Err(e) => {
                return ReloadEvent::Error {
                    node,
                    message: format!("{e:#}"),
                };
            }
        };

        match self.instantiate_bytes(node, &bytes) {
            Ok(wasm_node) => {
                let idx = node.0 as usize;
                if self.history[idx].len() >= MAX_REVERT_HISTORY {
                    self.history[idx].pop_front();
                }
                self.history[idx].push_back(bytes.clone());

                let generation = wasm_node.generation();
                if cmd_tx
                    .push(AudioCommand::SwapNode {
                        node,
                        new_node: Box::new(wasm_node),
                    })
                    .is_err()
                {
                    ReloadEvent::Error {
                        node,
                        message: "file AudioCommand saturée lors du swap".to_string(),
                    }
                } else {
                    ReloadEvent::Loaded {
                        node,
                        generation,
                        bytes: bytes.len(),
                        path: path.display().to_string(),
                        is_revert: false,
                    }
                }
            }
            Err(e) => ReloadEvent::Error {
                node,
                message: format!("{e:#}"),
            },
        }
    }

    /// Revient instantanément à la génération WASM précédente pour ce nœud (crossfade sans clic).
    pub fn revert_node(
        &mut self,
        node: NodeId,
        cmd_tx: &mut Producer<AudioCommand>,
    ) -> ReloadEvent {
        let idx = node.0 as usize;
        if idx >= MAX_NODES || self.history[idx].len() < 2 {
            return ReloadEvent::Error {
                node,
                message: "aucune génération précédente disponible pour Revert".to_string(),
            };
        }

        // Retirer la version courante et récupérer la précédente
        let _ = self.history[idx].pop_back();
        let prev_bytes = self.history[idx].back().cloned().unwrap_or_default();

        match self.instantiate_bytes(node, &prev_bytes) {
            Ok(wasm_node) => {
                let generation = wasm_node.generation();
                if cmd_tx
                    .push(AudioCommand::SwapNode {
                        node,
                        new_node: Box::new(wasm_node),
                    })
                    .is_err()
                {
                    ReloadEvent::Error {
                        node,
                        message: "file AudioCommand saturée lors du Revert".to_string(),
                    }
                } else {
                    ReloadEvent::Loaded {
                        node,
                        generation,
                        bytes: prev_bytes.len(),
                        path: "history-rollback".to_string(),
                        is_revert: true,
                    }
                }
            }
            Err(e) => ReloadEvent::Error {
                node,
                message: format!("{e:#}"),
            },
        }
    }

    fn instantiate_bytes(&mut self, node: NodeId, bytes: &[u8]) -> Result<WasmNode> {
        let idx = node.0 as usize;
        let next_gen = self.generations[idx] + 1;
        let instance = WasmNode::from_bytes(
            &self.wasm_engine,
            bytes,
            self.sample_rate,
            self.block_size,
            &self.cached_params[idx],
            next_gen,
        )?;
        self.generations[idx] = next_gen;
        Ok(instance)
    }
}

/// Surveille le dossier de sortie WASM et remonte le `NodeId` de chaque module modifié.
pub fn spawn_multi_wasm_watcher(
    specs: Vec<NodeWatchSpec>,
    stop_flag: Arc<AtomicBool>,
) -> Result<(mpsc::Receiver<NodeId>, thread::JoinHandle<()>)> {
    let (signal_tx, signal_rx) = mpsc::channel();
    let watch_dir = specs
        .first()
        .and_then(|s| s.wasm_path.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let targets: Vec<(NodeId, Option<std::ffi::OsString>)> = specs
        .into_iter()
        .map(|s| (s.node, s.wasm_path.file_name().map(|n| n.to_os_string())))
        .collect();

    let handle = thread::spawn(move || {
        let (raw_tx, raw_rx) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher: RecommendedWatcher = match notify::recommended_watcher(move |res| {
            let _ = raw_tx.send(res);
        }) {
            Ok(w) => w,
            Err(_) => return,
        };

        let _ = std::fs::create_dir_all(&watch_dir);
        if watcher
            .watch(&watch_dir, RecursiveMode::NonRecursive)
            .is_err()
        {
            return;
        }

        let mut pending: [Option<Instant>; MAX_NODES] = [None; MAX_NODES];
        while !stop_flag.load(Ordering::Relaxed) {
            if let Ok(Ok(event)) = raw_rx.recv_timeout(Duration::from_millis(50)) {
                let relevant_kind =
                    matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_));
                if relevant_kind {
                    for (node_id, target_name) in &targets {
                        let matches_file = event
                            .paths
                            .iter()
                            .any(|p| p.file_name().map(|n| n.to_os_string()) == *target_name);
                        if matches_file && (node_id.0 as usize) < MAX_NODES {
                            pending[node_id.0 as usize] = Some(Instant::now());
                        }
                    }
                }
            }

            for (idx, slot) in pending.iter_mut().enumerate() {
                if let Some(t) = *slot
                    && t.elapsed() >= Duration::from_millis(90)
                {
                    *slot = None;
                    let _ = signal_tx.send(NodeId(idx as u32));
                }
            }
        }
    });

    Ok((signal_rx, handle))
}

/// Vide la file des anciennes instances WASM pour les libérer hors thread audio.
pub fn drain_trash(trash_rx: &mut Consumer<Box<WasmNode>>) -> usize {
    let mut dropped = 0;
    while let Ok(old_node) = trash_rx.pop() {
        drop(old_node);
        dropped += 1;
    }
    dropped
}
