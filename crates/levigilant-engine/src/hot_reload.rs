use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use levigilant_abi::MAX_PARAMS;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rtrb::{Consumer, Producer};
use wasmtime::Engine;

use crate::realtime::AudioCommand;
use crate::wasm_node::WasmNode;

/// Événements de statut remontés par le thread Coordinator/Hot-Reloader vers l'UI.
#[derive(Clone, Debug)]
pub enum ReloadEvent {
    Loaded {
        generation: u64,
        bytes: usize,
        path: String,
    },
    Error(String),
}

/// Gère le chargement WASM, la surveillance fichier (`notify`) et la destruction hors-RT
/// des anciennes instances WASM.
pub struct HotReloadCoordinator {
    wasm_engine: Engine,
    wasm_path: PathBuf,
    sample_rate: f32,
    block_size: usize,
    generation: u64,
    current_params: [f32; MAX_PARAMS],
}

impl HotReloadCoordinator {
    pub fn new(wasm_path: PathBuf, sample_rate: f32, block_size: usize) -> Result<Self> {
        let wasm_engine = Engine::default();
        let mut current_params = [0.0; MAX_PARAMS];
        current_params[0] = 0.35;
        current_params[1] = 0.25;

        Ok(Self {
            wasm_engine,
            wasm_path,
            sample_rate,
            block_size,
            generation: 0,
            current_params,
        })
    }

    pub fn set_cached_param(&mut self, index: u32, value: f32) {
        if (index as usize) < MAX_PARAMS {
            self.current_params[index as usize] = value;
        }
    }

    pub fn load_now(&mut self, cmd_tx: &mut Producer<AudioCommand>) -> ReloadEvent {
        match self.try_load(&self.wasm_path.clone()) {
            Ok((node, bytes)) => {
                let generation = node.generation();
                if cmd_tx.push(AudioCommand::SwapNode(Box::new(node))).is_err() {
                    ReloadEvent::Error("file AudioCommand saturée lors du swap".to_string())
                } else {
                    ReloadEvent::Loaded {
                        generation,
                        bytes,
                        path: self.wasm_path.display().to_string(),
                    }
                }
            }
            Err(e) => ReloadEvent::Error(format!("{e:#}")),
        }
    }

    fn try_load(&mut self, path: &Path) -> Result<(WasmNode, usize)> {
        let bytes = std::fs::read(path)
            .with_context(|| format!("impossible de lire '{}'", path.display()))?;
        let next_gen = self.generation + 1;
        let node = WasmNode::from_bytes(
            &self.wasm_engine,
            &bytes,
            self.sample_rate,
            self.block_size,
            &self.current_params,
            next_gen,
        )?;
        self.generation = next_gen;
        Ok((node, bytes.len()))
    }
}

/// Lance un thread surveillant le fichier `.wasm` et signalant toute modification (avec anti-rebond).
pub fn spawn_wasm_watcher(
    wasm_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
) -> Result<(mpsc::Receiver<()>, thread::JoinHandle<()>)> {
    let (signal_tx, signal_rx) = mpsc::channel();
    let watch_dir = wasm_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let target_name = wasm_path.file_name().map(|n| n.to_os_string());

    let handle = thread::spawn(move || {
        let (raw_tx, raw_rx) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher: RecommendedWatcher = match notify::recommended_watcher(move |res| {
            let _ = raw_tx.send(res);
        }) {
            Ok(w) => w,
            Err(_) => return,
        };

        if watcher
            .watch(&watch_dir, RecursiveMode::NonRecursive)
            .is_err()
        {
            return;
        }

        let mut last_trigger: Option<Instant> = None;
        while !stop_flag.load(Ordering::Relaxed) {
            if let Ok(Ok(event)) = raw_rx.recv_timeout(Duration::from_millis(50)) {
                let relevant_kind =
                    matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_));
                let matches_file = event
                    .paths
                    .iter()
                    .any(|p| p.file_name().map(|n| n.to_os_string()) == target_name);
                if relevant_kind && matches_file {
                    last_trigger = Some(Instant::now());
                }
            }

            if let Some(t) = last_trigger
                && t.elapsed() >= Duration::from_millis(90)
            {
                last_trigger = None;
                let _ = signal_tx.send(());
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
