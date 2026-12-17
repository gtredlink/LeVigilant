use levigilant_abi::{DEFAULT_BLOCK_SIZE, MAX_PARAMS};
use rtrb::{Consumer, Producer};

use crate::wasm_node::WasmNode;

/// Commandes envoyées vers le thread audio temps réel (lock-free via `rtrb`).
pub enum AudioCommand {
    SetPlaying(bool),
    SetBpm(f32),
    SetParam { index: u32, value: f32 },
    SwapNode(Box<WasmNode>),
}

/// Bloc de télémétrie poussé du thread audio vers l'UI / contrôleurs (lock-free).
#[derive(Clone, Copy, Debug)]
pub struct TelemetryBlock {
    pub samples: [f32; DEFAULT_BLOCK_SIZE],
    pub valid_len: usize,
    pub peak: f32,
    pub rms: f32,
    pub active_generation: u64,
    pub swap_count: u64,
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
            active_generation: 0,
            swap_count: 0,
            playing: false,
            bpm: 124.0,
        }
    }
}

/// Cœur de traitement temps réel (zéro allocation, zéro verrou, zéro drop d'instance WASM).
pub struct RealtimeCore {
    cmd_rx: Consumer<AudioCommand>,
    trash_tx: Producer<Box<WasmNode>>,
    telem_tx: Producer<TelemetryBlock>,

    active: Option<Box<WasmNode>>,
    fading_out: Option<Box<WasmNode>>,
    crossfade_samples: usize,
    crossfade_pos: usize,

    playing: bool,
    bpm: f32,
    sample_pos: u64,
    swap_count: u64,
    params: [f32; MAX_PARAMS],

    buf_new: [f32; DEFAULT_BLOCK_SIZE],
    buf_old: [f32; DEFAULT_BLOCK_SIZE],
}

impl RealtimeCore {
    pub fn new(
        cmd_rx: Consumer<AudioCommand>,
        trash_tx: Producer<Box<WasmNode>>,
        telem_tx: Producer<TelemetryBlock>,
        crossfade_samples: usize,
    ) -> Self {
        let mut params = [0.0; MAX_PARAMS];
        params[0] = 0.35; // fréquence par défaut (~260 Hz)
        params[1] = 0.25; // gain par défaut

        Self {
            cmd_rx,
            trash_tx,
            telem_tx,
            active: None,
            fading_out: None,
            crossfade_samples: crossfade_samples.max(1),
            crossfade_pos: 0,
            playing: true,
            bpm: 124.0,
            sample_pos: 0,
            swap_count: 0,
            params,
            buf_new: [0.0; DEFAULT_BLOCK_SIZE],
            buf_old: [0.0; DEFAULT_BLOCK_SIZE],
        }
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                AudioCommand::SetPlaying(p) => self.playing = p,
                AudioCommand::SetBpm(b) => self.bpm = b.clamp(20.0, 300.0),
                AudioCommand::SetParam { index, value } => {
                    let i = index as usize;
                    if i < MAX_PARAMS {
                        self.params[i] = value;
                    }
                    if let Some(node) = self.active.as_mut() {
                        node.set_param(index, value);
                    }
                    if let Some(node) = self.fading_out.as_mut() {
                        node.set_param(index, value);
                    }
                }
                AudioCommand::SwapNode(mut new_node) => {
                    // Synchroniser les paramètres courants au moment exact du swap
                    for (idx, &val) in self.params.iter().enumerate() {
                        new_node.set_param(idx as u32, val);
                    }
                    // Si un ancien fade était encore en cours, l'envoyer au trash hors-RT
                    if let Some(prev_fade) = self.fading_out.take() {
                        let _ = self.trash_tx.push(prev_fade);
                    }
                    self.fading_out = self.active.replace(new_node);
                    self.crossfade_pos = 0;
                    self.swap_count += 1;
                }
            }
        }
    }

    /// Rend un bloc mono de taille `<= DEFAULT_BLOCK_SIZE` dans `out_mono`.
    pub fn render_block(&mut self, out_mono: &mut [f32]) {
        self.drain_commands();

        let n = out_mono.len().min(DEFAULT_BLOCK_SIZE);
        if !self.playing || self.active.is_none() {
            out_mono[..n].fill(0.0);
            self.push_telemetry(&out_mono[..n]);
            return;
        }

        if let Some(active) = self.active.as_mut() {
            active.process_block(&mut self.buf_new[..n], self.sample_pos, self.bpm);
        }

        if let Some(old) = self.fading_out.as_mut() {
            old.process_block(&mut self.buf_old[..n], self.sample_pos, self.bpm);
            let total = self.crossfade_samples as f32;

            for (i, out_sample) in out_mono.iter_mut().enumerate().take(n) {
                let t = (self.crossfade_pos as f32 / total).min(1.0);
                *out_sample = self.buf_old[i] * (1.0 - t) + self.buf_new[i] * t;
                if self.crossfade_pos < self.crossfade_samples {
                    self.crossfade_pos += 1;
                }
            }

            if self.crossfade_pos >= self.crossfade_samples
                && let Some(done_old) = self.fading_out.take()
            {
                let _ = self.trash_tx.push(done_old);
            }
        } else {
            out_mono[..n].copy_from_slice(&self.buf_new[..n]);
        }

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

        let telem = TelemetryBlock {
            samples,
            valid_len: n,
            peak,
            rms,
            active_generation: self.active.as_ref().map_or(0, |a| a.generation()),
            swap_count: self.swap_count,
            playing: self.playing,
            bpm: self.bpm,
        };
        let _ = self.telem_tx.push(telem);
    }
}
