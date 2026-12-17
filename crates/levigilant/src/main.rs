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
    p_clock[0] = 0.55; // DENSITY
    p_clock[1] = 0.14; // MUTATE
    p_clock[2] = 0.28; // SWING
    p_clock[3] = 0.37; // SEED
    p_clock[4] = 0.50;
    p_clock[5] = 0.50;
    p_clock[6] = 0.25;

    let mut p_fm = [0.0; MAX_PARAMS];
    p_fm[0] = 0.25; // VOICE (Acid / Pluck / Sub)
    p_fm[1] = 0.52; // FILTER
    p_fm[2] = 0.52; // DECAY
    p_fm[3] = 0.68; // GAIN
    p_fm[4] = 0.50;
    p_fm[5] = 0.50;
    p_fm[6] = 0.25;

    let mut p_pad = [0.0; MAX_PARAMS];
    p_pad[0] = 0.44; // LEVEL
    p_pad[1] = 0.50; // SPREAD
    p_pad[2] = 0.44; // FILTER
    p_pad[3] = 0.78; // SIDECHAIN
    p_pad[4] = 0.50;
    p_pad[5] = 0.50;
    p_pad[6] = 0.25;

    let mut p_perc = [0.0; MAX_PARAMS];
    p_perc[0] = 0.78; // KICK
    p_perc[1] = 0.56; // SNARE
    p_perc[2] = 0.45; // HATS
    p_perc[3] = 0.58; // PUNCH
    p_perc[4] = 0.50;
    p_perc[5] = 0.50;
    p_perc[6] = 0.25;

    let mut p_dub = [0.0; MAX_PARAMS];
    p_dub[0] = 0.78; // CUTOFF
    p_dub[1] = 0.28; // RESO
    p_dub[2] = 0.36; // DELAY
    p_dub[3] = 0.45; // REVERB
    p_dub[4] = 0.50;
    p_dub[5] = 0.50;
    p_dub[6] = 0.25;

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
            package_name: "chord-pad".to_string(),
            wasm_path: base.join("chord_pad.wasm"),
            initial_params: p_pad,
        },
        NodeWatchSpec {
            node: NodeId(3),
            package_name: "perc-synth".to_string(),
            wasm_path: base.join("perc_synth.wasm"),
            initial_params: p_perc,
        },
        NodeWatchSpec {
            node: NodeId(4),
            package_name: "dub-space".to_string(),
            wasm_path: base.join("dub_space.wasm"),
            initial_params: p_dub,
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
