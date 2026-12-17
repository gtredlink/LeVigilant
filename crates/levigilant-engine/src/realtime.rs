use levigilant_abi::{DEFAULT_BLOCK_SIZE, MAX_CHANNELS, MAX_NODES, MAX_PARAMS};
use rtrb::{Consumer, Producer};

use crate::NodeId;
use crate::wasm_node::WasmNode;

/// Nombre maximal de câbles de routage dans le graphe RT.
pub const MAX_CABLES: usize = 32;

/// Câble unidirectionnel reliant un canal de sortie d'un nœud vers un canal d'entrée d'un autre.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PatchCable {
    pub from_node: usize,
    pub from_ch: usize,
    pub to_node: usize,
    pub to_ch: usize,
    pub gain: f32,
}

/// Commandes envoyées vers le thread audio temps réel (lock-free via `rtrb`).
pub enum AudioCommand {
    SetPlaying(bool),
    SetBpm(f32),
    SetNodeParam {
        node: NodeId,
        index: u32,
        value: f32,
    },
    SetMacro {
        index: u8,
        value: f32,
    },
    SwapNode {
        node: NodeId,
        new_node: Box<WasmNode>,
    },
    SetOutputNode(NodeId),
}

/// Bloc de télémétrie poussé du thread audio vers l'UI / contrôleurs (lock-free).
#[derive(Clone, Copy, Debug)]
pub struct TelemetryBlock {
    pub samples: [f32; DEFAULT_BLOCK_SIZE],
    pub valid_len: usize,
    pub peak: f32,
    pub rms: f32,
    /// Instantané des 4 canaux de sortie du nœud 0 (`clock-logic`) pour la matrice de gates.
    pub gate_lanes: [f32; MAX_CHANNELS],
    pub node_generations: [u64; MAX_NODES],
    pub node_swaps: [u64; MAX_NODES],
    pub playing: bool,
    pub bpm: f32,
}

impl Default for TelemetryBlock {
    fn default() -> Self {
        Self {
            samples: [0.0; DEFAULT_BLOCK_SIZE],
            valid_len: DEFAULT_BLOCK_SIZE,
            peak: 0.0,
            rms: 0.0,
            gate_lanes: [0.0; MAX_CHANNELS],
            node_generations: [0; MAX_NODES],
            node_swaps: [0; MAX_NODES],
            playing: false,
            bpm: 124.0,
        }
    }
}

struct NodeSlot {
    active: Option<Box<WasmNode>>,
    fading_out: Option<Box<WasmNode>>,
    crossfade_pos: usize,
    swap_count: u64,
    params: [f32; MAX_PARAMS],
    has_param: [bool; MAX_PARAMS],
}

impl NodeSlot {
    fn new() -> Self {
        Self {
            active: None,
            fading_out: None,
            crossfade_pos: 0,
            swap_count: 0,
            params: [0.0; MAX_PARAMS],
            has_param: [false; MAX_PARAMS],
        }
    }

    fn set_param(&mut self, index: u32, value: f32) {
        let i = index as usize;
        if i < MAX_PARAMS {
            self.params[i] = value;
            self.has_param[i] = true;
        }
        if let Some(n) = self.active.as_mut() {
            n.set_param(index, value);
        }
        if let Some(n) = self.fading_out.as_mut() {
            n.set_param(index, value);
        }
    }
}

/// Cœur temps réel DAG multi-nœuds (zéro allocation, zéro verrou, zéro drop WASM).
pub struct RealtimeCore {
    cmd_rx: Consumer<AudioCommand>,
    trash_tx: Producer<Box<WasmNode>>,
    telem_tx: Producer<TelemetryBlock>,

    nodes: [NodeSlot; MAX_NODES],
    cables: [Option<PatchCable>; MAX_CABLES],
    cable_count: usize,
    output_node: usize,
    crossfade_samples: usize,

    playing: bool,
    bpm: f32,
    sample_pos: u64,

    // Buffers pré-alloués pour l'évaluation du graphe (jamais d'allocation sur le thread RT)
    node_inputs: [[[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
    node_outputs: [[[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
    scratch_new: [[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
    scratch_old: [[f32; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
}

impl RealtimeCore {
    pub fn new(
        cmd_rx: Consumer<AudioCommand>,
        trash_tx: Producer<Box<WasmNode>>,
        telem_tx: Producer<TelemetryBlock>,
        crossfade_samples: usize,
    ) -> Self {
        let nodes = core::array::from_fn(|_| NodeSlot::new());

        let mut core = Self {
            cmd_rx,
            trash_tx,
            telem_tx,
            nodes,
            cables: [None; MAX_CABLES],
            cable_count: 0,
            output_node: 2, // Par défaut : sortie sur Node 2 (svf-filter)
            crossfade_samples: crossfade_samples.max(1),
            playing: true,
            bpm: 124.0,
            sample_pos: 0,
            node_inputs: [[[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
            node_outputs: [[[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS]; MAX_NODES],
            scratch_new: [[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
            scratch_old: [[0.0; DEFAULT_BLOCK_SIZE]; MAX_CHANNELS],
        };

        // Patch DAG Phase 2 par défaut :
        // Node 0 (clock-logic) -> Node 1 (fm-voice) -> Node 2 (svf-filter) -> OUT
        // ch0: Gate, ch1: Pitch CV, ch2: Accent CV, ch3: Sub-Gate
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 0,
            to_node: 1,
            to_ch: 0,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 1,
            to_node: 1,
            to_ch: 1,
            gain: 1.0,
        });
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 2,
            to_node: 1,
            to_ch: 2,
            gain: 1.0,
        });
        // Audio fm-voice ch0 -> svf-filter ch0
        core.add_cable(PatchCable {
            from_node: 1,
            from_ch: 0,
            to_node: 2,
            to_ch: 0,
            gain: 1.0,
        });
        // Accent/Mod CV clock-logic ch2 -> svf-filter ch1 (modulation de coupure)
        core.add_cable(PatchCable {
            from_node: 0,
            from_ch: 2,
            to_node: 2,
            to_ch: 1,
            gain: 1.0,
        });

        core
    }

    pub fn add_cable(&mut self, cable: PatchCable) {
        if self.cable_count < MAX_CABLES
            && cable.from_node < MAX_NODES
            && cable.to_node < MAX_NODES
            && cable.from_ch < MAX_CHANNELS
            && cable.to_ch < MAX_CHANNELS
            && cable.from_node < cable.to_node
        {
            self.cables[self.cable_count] = Some(cable);
            self.cable_count += 1;
        }
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                AudioCommand::SetPlaying(p) => self.playing = p,
                AudioCommand::SetBpm(b) => self.bpm = b.clamp(20.0, 300.0),
                AudioCommand::SetOutputNode(id) => {
                    if (id.0 as usize) < MAX_NODES {
                        self.output_node = id.0 as usize;
                    }
                }
                AudioCommand::SetNodeParam { node, index, value } => {
                    let idx = node.0 as usize;
                    if idx < MAX_NODES {
                        self.nodes[idx].set_param(index, value);
                    }
                }
                AudioCommand::SetMacro { index, value } => {
                    // Diffuse les macros globales du Kernel (slots 4..7) à tous les nœuds actifs
                    let param_idx = 4 + index as u32;
                    for slot in &mut self.nodes {
                        slot.set_param(param_idx, value);
                    }
                }
                AudioCommand::SwapNode { node, mut new_node } => {
                    let idx = node.0 as usize;
                    if idx >= MAX_NODES {
                        let _ = self.trash_tx.push(new_node);
                        continue;
                    }
                    let slot = &mut self.nodes[idx];
                    for (p_idx, (&val, &is_set)) in
                        slot.params.iter().zip(slot.has_param.iter()).enumerate()
                    {
                        if is_set {
                            new_node.set_param(p_idx as u32, val);
                        }
                    }
                    if let Some(prev_fade) = slot.fading_out.take() {
                        let _ = self.trash_tx.push(prev_fade);
                    }
                    slot.fading_out = slot.active.replace(new_node);
                    slot.crossfade_pos = 0;
                    slot.swap_count += 1;
                }
            }
        }
    }

    /// Évalue le graphe DAG en ordre topologique (index croissant 0..MAX_NODES) et écrit
    /// le signal mono maître dans `out_mono`.
    pub fn render_block(&mut self, out_mono: &mut [f32]) {
        self.drain_commands();

        let n = out_mono.len().min(DEFAULT_BLOCK_SIZE);
        if !self.playing {
            out_mono[..n].fill(0.0);
            self.push_telemetry(&out_mono[..n]);
            return;
        }

        // Remise à zéro des buffers d'entrée du graphe
        for node_in in &mut self.node_inputs {
            for ch in node_in.iter_mut() {
                ch[..n].fill(0.0);
            }
        }

        // Évaluation topologique nœud par nœud (0 -> MAX_NODES - 1)
        for node_idx in 0..MAX_NODES {
            // 1. Somme des câbles entrants vers `node_idx`
            for cable in self.cables.iter().take(self.cable_count).flatten() {
                if cable.to_node == node_idx {
                    let src = &self.node_outputs[cable.from_node][cable.from_ch];
                    let dst = &mut self.node_inputs[node_idx][cable.to_ch];
                    let g = cable.gain;
                    for (d, &s) in dst.iter_mut().zip(src.iter()).take(n) {
                        *d += s * g;
                    }
                }
            }

            // 2. Exécution du nœud (avec crossfade si hot-reload en cours)
            let slot = &mut self.nodes[node_idx];
            let inputs = &self.node_inputs[node_idx];

            if let Some(active) = slot.active.as_mut() {
                active.process_channels(
                    inputs,
                    &mut self.scratch_new,
                    n,
                    self.sample_pos,
                    self.bpm,
                );

                if let Some(old) = slot.fading_out.as_mut() {
                    old.process_channels(
                        inputs,
                        &mut self.scratch_old,
                        n,
                        self.sample_pos,
                        self.bpm,
                    );
                    let total = self.crossfade_samples as f32;
                    let start_pos = slot.crossfade_pos;

                    for ch in 0..MAX_CHANNELS {
                        let dst = &mut self.node_outputs[node_idx][ch];
                        for (i, d) in dst.iter_mut().enumerate().take(n) {
                            let pos = (start_pos + i).min(self.crossfade_samples);
                            let t = pos as f32 / total;
                            *d = self.scratch_old[ch][i] * (1.0 - t) + self.scratch_new[ch][i] * t;
                        }
                    }

                    slot.crossfade_pos = (start_pos + n).min(self.crossfade_samples);
                    if slot.crossfade_pos >= self.crossfade_samples
                        && let Some(done_old) = slot.fading_out.take()
                    {
                        let _ = self.trash_tx.push(done_old);
                    }
                } else {
                    for ch in 0..MAX_CHANNELS {
                        self.node_outputs[node_idx][ch][..n]
                            .copy_from_slice(&self.scratch_new[ch][..n]);
                    }
                }
            } else {
                // Nœud vide : bypass ch0 (pratique si un filtre n'est pas encore chargé)
                for (dst, src) in self.node_outputs[node_idx].iter_mut().zip(inputs.iter()) {
                    dst[..n].copy_from_slice(&src[..n]);
                }
            }
        }

        // Sortie maître depuis `output_node` canal 0
        out_mono[..n].copy_from_slice(&self.node_outputs[self.output_node][0][..n]);
        self.sample_pos += n as u64;
        self.push_telemetry(&out_mono[..n]);
    }

    /// Remplit un buffer audio entrelacé (ex. stéréo `cpal`) en découpant par blocs fixes.
    pub fn render_interleaved(&mut self, data: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let total_frames = data.len() / ch;
        let mut frame_offset = 0;
        let mut mono_block = [0.0f32; DEFAULT_BLOCK_SIZE];

        while frame_offset < total_frames {
            let chunk = (total_frames - frame_offset).min(DEFAULT_BLOCK_SIZE);
            self.render_block(&mut mono_block[..chunk]);

            for (i, &sample) in mono_block.iter().enumerate().take(chunk) {
                let s = sample.clamp(-1.0, 1.0);
                let base = (frame_offset + i) * ch;
                for c in 0..ch {
                    data[base + c] = s;
                }
            }
            frame_offset += chunk;
        }
    }

    #[inline]
    fn push_telemetry(&mut self, block: &[f32]) {
        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f32;
        for &s in block {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
            sum_sq += s * s;
        }
        let rms = if block.is_empty() {
            0.0
        } else {
            (sum_sq / block.len() as f32).sqrt()
        };

        let mut samples = [0.0f32; DEFAULT_BLOCK_SIZE];
        let n = block.len().min(DEFAULT_BLOCK_SIZE);
        samples[..n].copy_from_slice(&block[..n]);

        let gate_lanes = core::array::from_fn(|ch| self.node_outputs[0][ch][0]);
        let node_generations =
            core::array::from_fn(|i| self.nodes[i].active.as_ref().map_or(0, |a| a.generation()));
        let node_swaps = core::array::from_fn(|i| self.nodes[i].swap_count);

        let telem = TelemetryBlock {
            samples,
            valid_len: n,
            peak,
            rms,
            gate_lanes,
            node_generations,
            node_swaps,
            playing: self.playing,
            bpm: self.bpm,
        };
        let _ = self.telem_tx.push(telem);
    }
}
