use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

use anyhow::Result;
use levigilant_abi::MAX_PARAMS;
use levigilant_engine::{
    AudioCommand, EngineConfig, HotReloadCoordinator, NodeId, NodeWatchSpec, RealtimeCore,
    TelemetryBlock, WasmNode, engine_banner, spawn_multi_wasm_watcher,
};
use levigilant_ui::{CockpitInit, run_cockpit};
use rtrb::RingBuffer;

fn default_dag_specs() -> Vec<NodeWatchSpec> {
    let base = PathBuf::from("target/wasm32-unknown-unknown/release");

    let mut p_clock = [0.0; MAX_PARAMS];
    p_clock[0] = 0.65; // DENSITY
    p_clock[1] = 0.35; // PATTERN
    p_clock[2] = 0.45; // GATE LEN
    p_clock[3] = 0.50; // MELODY
    p_clock[4] = 0.50; // MACRO ENERGY
    p_clock[5] = 0.50; // MACRO DENSITY
    p_clock[6] = 0.25; // MACRO TENSION

    let mut p_fm = [0.0; MAX_PARAMS];
    p_fm[0] = 0.35; // RATIO
    p_fm[1] = 0.45; // FM INDEX
    p_fm[2] = 0.55; // DECAY
    p_fm[3] = 0.65; // GAIN
    p_fm[4] = 0.50;
    p_fm[5] = 0.50;
    p_fm[6] = 0.25;

    let mut p_svf = [0.0; MAX_PARAMS];
    p_svf[0] = 0.65; // CUTOFF
    p_svf[1] = 0.30; // RESO
    p_svf[2] = 0.20; // DRIVE
    p_svf[3] = 0.50; // MOD AMT
    p_svf[4] = 0.50;
    p_svf[5] = 0.50;
    p_svf[6] = 0.25;

    vec![
        NodeWatchSpec {
            node: NodeId(0),
            package_name: "clock-logic".to_string(),
            wasm_path: base.join("clock_logic.wasm"),
            initial_params: p_clock,
        },
        NodeWatchSpec {
            node: NodeId(1),
            package_name: "fm-voice".to_string(),
            wasm_path: base.join("fm_voice.wasm"),
            initial_params: p_fm,
        },
        NodeWatchSpec {
            node: NodeId(2),
            package_name: "svf-filter".to_string(),
            wasm_path: base.join("svf_filter.wasm"),
            initial_params: p_svf,
        },
    ]
}

fn main() -> Result<()> {
    let cfg = EngineConfig::default();
    println!("{}", engine_banner(cfg));

    let specs = default_dag_specs();

    let (cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(128);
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
    let (watcher_rx, _watcher_handle) = spawn_multi_wasm_watcher(specs.clone(), stop_flag.clone())?;
    let coordinator = HotReloadCoordinator::new(specs, sample_rate, cfg.block_size)?;

    let init = CockpitInit {
        cmd_tx,
        trash_rx,
        telem_rx,
        watcher_rx,
        coordinator,
        audio_status,
        stop_flag,
    };

    run_cockpit(init).map_err(|e| anyhow::anyhow!("erreur eframe/wgpu : {e}"))?;
    Ok(())
}
