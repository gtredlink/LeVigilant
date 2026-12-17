use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};

use crate::realtime::RealtimeCore;

/// Flux audio temps réel `cpal` actif. Tant que cette structure reste vivante, l'audio tourne.
pub struct AudioOutput {
    _stream: Stream,
    pub sample_rate: u32,
    pub channels: usize,
    pub device_name: String,
}

impl AudioOutput {
    pub fn start(mut core: RealtimeCore) -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .context("aucun périphérique de sortie audio trouvé")?;
        let device_name = device
            .name()
            .unwrap_or_else(|_| "Default Audio Output".to_string());

        let supported = device
            .default_output_config()
            .context("impossible de lire la configuration audio par défaut")?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_format = supported.sample_format();
        let config = supported.into();
        core.set_sample_rate(sample_rate as f32);

        let err_fn = |err| {
            eprintln!("[LeVigilant audio error] {err}");
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    core.render_interleaved(data, channels);
                },
                err_fn,
                None,
            )?,
            SampleFormat::I16 => {
                let mut scratch = vec![0.0f32; 4096];
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        let len = data.len().min(scratch.len());
                        core.render_interleaved(&mut scratch[..len], channels);
                        for i in 0..len {
                            data[i] = (scratch[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                    },
                    err_fn,
                    None,
                )?
            }
            other => {
                anyhow::bail!("format audio non supporté pour l'instant : {other:?}");
            }
        };

        stream.play().context("échec du démarrage du flux audio")?;

        Ok(Self {
            _stream: stream,
            sample_rate,
            channels,
            device_name,
        })
    }
}
