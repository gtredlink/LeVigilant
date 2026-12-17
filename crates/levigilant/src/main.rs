use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

use anyhow::Result;
use levigilant_engine::{
    AudioCommand, EngineConfig, HotReloadCoordinator, RealtimeCore, TelemetryBlock, WasmNode,
    engine_banner, spawn_wasm_watcher,
};
use levigilant_ui::{CockpitInit, run_cockpit};
use rtrb::RingBuffer;

fn default_wasm_path() -> PathBuf {
    if let Some(arg) = std::env::args().nth(1) {
        return PathBuf::from(arg);
    }
    PathBuf::from("target/wasm32-unknown-unknown/release/osc_sine.wasm")
}

fn main() -> Result<()> {
    let cfg = EngineConfig::default();
    println!("{}", engine_banner(cfg));

    let wasm_path = default_wasm_path();
    let wasm_path_display = wasm_path.display().to_string();

    let (cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(64);
    let (trash_tx, trash_rx) = RingBuffer::<Box<WasmNode>>::new(64);
    let (telem_tx, telem_rx) = RingBuffer::<TelemetryBlock>::new(64);

    let rt_core = RealtimeCore::new(cmd_rx, trash_tx, telem_tx, cfg.crossfade_samples);

    #[cfg(feature = "audio")]
    let (_audio_guard, sample_rate, audio_status) = {
        match levigilant_engine::audio_cpal::AudioOutput::start(rt_core) {
            Ok(out) => {
                let sr = out.sample_rate;
                let status = format!("{} ({} Hz, {} ch)", out.device_name, sr, out.channels);
                (Some(out), sr as f32, status)
            }
            Err(e) => {
                eprintln!("[WARN] Audio indisponible : {e:#}");
                (None, cfg.sample_rate as f32, format!("Hors-ligne ({e})"))
            }
        }
    };

    #[cfg(not(feature = "audio"))]
    let (sample_rate, audio_status) = {
        let _ = rt_core;
        (
            cfg.sample_rate as f32,
            "Mode sans-audio (--no-default-features)".to_string(),
        )
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let (watcher_rx, _watcher_handle) = spawn_wasm_watcher(wasm_path.clone(), stop_flag.clone())?;
    let coordinator = HotReloadCoordinator::new(wasm_path, sample_rate, cfg.block_size)?;

    let init = CockpitInit {
        cmd_tx,
        trash_rx,
        telem_rx,
        watcher_rx,
        coordinator,
        audio_status,
        wasm_path_display,
        stop_flag,
    };

    run_cockpit(init).map_err(|e| anyhow::anyhow!("erreur eframe/wgpu : {e}"))?;
    Ok(())
}
