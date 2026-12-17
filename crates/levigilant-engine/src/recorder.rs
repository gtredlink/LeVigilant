//! Enregistreur WAV stéréo 16-bit PCM 100 % RT-safe (zéro allocation sur le thread audio).
//!
//! Le thread audio pousse des blocs `[f32; DEFAULT_BLOCK_SIZE]` L/R dans un ring buffer `rtrb` ;
//! un thread dédié écrit le fichier `.wav` dans `recordings/` et met à jour l'en-tête RIFF à la fermeture.

use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use levigilant_abi::DEFAULT_BLOCK_SIZE;
use rtrb::Consumer;

/// Paire de blocs stéréo envoyée du thread audio vers le thread d'écriture disque.
#[derive(Copy, Clone)]
pub struct StereoRecBlock {
    pub left: [f32; DEFAULT_BLOCK_SIZE],
    pub right: [f32; DEFAULT_BLOCK_SIZE],
    pub len: usize,
}

/// Handle d'un enregistrement WAV en cours.
pub struct WavRecorder {
    stop_flag: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<u64>>,
    pub path: PathBuf,
}

impl WavRecorder {
    pub fn start(
        mut rx: Consumer<StereoRecBlock>,
        sample_rate: u32,
        output_dir: &Path,
    ) -> Result<Self> {
        fs::create_dir_all(output_dir)
            .with_context(|| format!("impossible de créer '{}'", output_dir.display()))?;

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = output_dir.join(format!("levigilant_{ts}.wav"));
        let file = File::create(&path)
            .with_context(|| format!("impossible de créer '{}'", path.display()))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = stop_flag.clone();

        let handle = thread::spawn(move || {
            let mut writer = BufWriter::new(file);
            // Placeholder d'en-tête WAV 44 octets (mis à jour à la fin)
            let _ = write_wav_header(&mut writer, sample_rate, 0);
            let mut total_frames: u64 = 0;

            while !flag_clone.load(Ordering::Relaxed) {
                let mut wrote_any = false;
                while let Ok(blk) = rx.pop() {
                    wrote_any = true;
                    for i in 0..blk.len.min(DEFAULT_BLOCK_SIZE) {
                        let l = (blk.left[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let r = (blk.right[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let _ = writer.write_all(&l.to_le_bytes());
                        let _ = writer.write_all(&r.to_le_bytes());
                        total_frames += 1;
                    }
                }
                if !wrote_any {
                    thread::sleep(Duration::from_millis(8));
                }
            }

            // Vider les derniers blocs restants
            while let Ok(blk) = rx.pop() {
                for i in 0..blk.len.min(DEFAULT_BLOCK_SIZE) {
                    let l = (blk.left[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    let r = (blk.right[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    let _ = writer.write_all(&l.to_le_bytes());
                    let _ = writer.write_all(&r.to_le_bytes());
                    total_frames += 1;
                }
            }

            let data_bytes = (total_frames * 4).min(u32::MAX as u64) as u32;
            let _ = writer.flush();
            if let Ok(mut file) = writer.into_inner() {
                let _ = file.seek(SeekFrom::Start(0));
                let _ = write_wav_header(&mut file, sample_rate, data_bytes);
                let _ = file.flush();
            }
            total_frames
        });

        Ok(Self {
            stop_flag,
            handle: Some(handle),
            path,
        })
    }

    pub fn stop(mut self) -> (PathBuf, u64) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let frames = self.handle.take().and_then(|h| h.join().ok()).unwrap_or(0);
        (self.path.clone(), frames)
    }
}

impl Drop for WavRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn write_wav_header<W: Write>(w: &mut W, sample_rate: u32, data_bytes: u32) -> std::io::Result<()> {
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * channels as u32 * (bits_per_sample as u32 / 8);
    let block_align = channels * (bits_per_sample / 8);
    let riff_size = 36u32.saturating_add(data_bytes);

    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits_per_sample.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}
