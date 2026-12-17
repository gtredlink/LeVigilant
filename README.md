<p align="center">
  <img src="assets/levigilant_icon.png" alt="LeVigilant Logo" width="140" />
</p>

# LeVigilant

A real-time, generative modular audio engine and live performance instrument written in **Rust**, featuring **hot-reloadable WebAssembly (WASM) DSP modules**, GPU-accelerated telemetry (`wgpu`), and a built-in **Model Context Protocol (MCP)** server for AI-assisted live patching and module authoring.

## Key Features

- **Strict Real-Time Safety**: Zero heap allocations, zero locks, zero I/O, and zero WASM instance drops on the audio thread (`cpal` + lock-free `rtrb` ring buffers), with smooth anti-click parameter/mute/BPM/cable transitions.
- **Click-Free WASM Hot-Reload**: Recompile and swap individual `#![no_std]` WASM DSP modules on the fly with smooth crossfading (immediate or beat-quantized), plus 5-generation instant `Revert` history per node.
- **8 Lead/Bass Synthesis Engines (`fm-voice`)**: `ACID 303`, `REESE BASS`, `ROCK GUITAR` (Karplus-Strong + Tube Overdrive + 12" Cab), `DYSTOPIC BRASS`, `FM PLUCK`, `BASS HOUSE WUB` (BPM-synced FM wobble + rubber pitch-drop), `MOOG LADDER` (3-Osc PolyBLEP + 24 dB/oct 4-pole transistor ladder), and `FM-1 MINI 4-OP` (4-operator DX-style synth with 4 algorithms).
- **4 Drum Kits (`perc-synth`) & Clickable 16/14-Step Sequencer (`clock-logic`)**: `909 TECHNO`, `DNB BREAK`, `ROCK KIT` (with Crash & Tom fills), and `DUB PERC`; supports both `4/4 (16 steps)` and odd `7/8 (14 steps)` meters, **8 Arpeggiator algorithms** (`UP`, `DOWN`, `UP-DOWN`, `CONVERGE`, `DIVERGE`, `OCT JUMP`, `EUCLIDEAN`, `RND WALK`), and live Strudel-style rhythm + melody notation (`k: x... | s: ....x... | m: c2 . eb2 f2`).
- **30 Categorized Musical Presets (10 Categories) + Persistent `SOUND LAB`**: Bass House, Analog/FM-1, Drum & Bass, Metal/Core, Rock/Post-Punk, Techno, Dub & Bass, Sci-Fi/Ambient, Acid & Rave, House & Groove — plus a built-in Sound Lab with instant solo audition and persistent JSON user presets (`user_presets.json`), and a fresh random track generator on startup (`GEN TRACK`).
- **Live Performance Deck**:
  - **Unified `TARGET` Multi-Track Selector (`ALL / SEQ / LEAD / CHRD / DRUM / FX`)** + **Elastic Anchor-Bounded `MUTATE %`** (`ANC SET` / `ANC RST` / `UNDO`) + bar-timed **`AUTO-MUT` (4/8/16 bars)**.
  - **8 Live Scenes (`A-H`)** with Ableton-style **Follow Actions (`CHAIN: 4/8/16B`)**.
  - **Automated `BREAK > DROP` Engine** (2-bar airy breakdown -> 2-bar tension build + 1/16 stutter -> beat-1 drop) & `AUTO DROP`.
  - **Extended Stereo FX Rack (`dub-space` + `RealtimeCore`)**: SVF Filter, BPM Ping-Pong Delay, 4-line Hadamard FDN Reverb, optional **Stereo Background Drone** (Warm Sub / Fifth / Shimmer / Dark), Tape Drive, BBD Stereo Chorus, Lo-Fi Bitcrusher, Club Sidechain Pump, live Beat-Repeat `STUT 1/8` & `1/16`, bipolar `DJ FLT` (HPF/LPF), and `TAPE STOP` vinyl brake.
- **Real-Time 4-Slot WAV Sampler + Unified 5-Track Mixer**: Native Rust PCM 16/24/32f WAV decoder with drag-and-drop `.wav` loading anywhere on the window, built-in 4-sample studio pack, step loop toggles, and a unified 5-track Mixer (`LEAD/BASS`, `CHORDS`, `DRUMS`, `DRONE`, `SAMPLER WAV`).
- **USB & Virtual MIDI Input (`midir`, M-VAVE FM-1 Ready)**: Auto-detects M-VAVE FM-1 hardware or opens a Linux virtual ALSA MIDI input (`LeVigilant MIDI In`), with `PLAY / PADS` 12-pad scale-locked grid, PC keyboard play, quantized live melody recording (`REC`), and CC-to-slot mapping.
- **Agent-Native MCP Server**: Built-in Streamable HTTP MCP server (`http://127.0.0.1:7878/mcp`) exposing 8 live tools for inspecting the graph, reading real-time spectral telemetry, tweaking parameters, rewiring cables, and writing/compiling/hot-reloading WASM modules without audio dropouts.
- **Direct Stereo WAV Recording**: RT-safe lock-free `REC` capture to `recordings/`.

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — Threading model, RT-safety invariants, and signal flow.
- [AGENTS.md](AGENTS.md) — Engineering guidelines, Rust 2024 standards, and verification loops for AI agents.
- [docs/WASM_MODULE_SPEC.md](docs/WASM_MODULE_SPEC.md) — `levigilant-abi` v2 planar C-ABI specification and module authoring guide.
- [docs/MCP_SERVER.md](docs/MCP_SERVER.md) — Live MCP server setup, tool reference, and `curl` examples.
- [docs/CONTROL_AND_FM1.md](docs/CONTROL_AND_FM1.md) — Unified `ControlCommand` bus, 8-slot page model, and future M-VAVE FM-1 integration.

## System Prerequisites (Linux / Ubuntu)

```bash
rustup target add wasm32-unknown-unknown
sudo apt install -y libasound2-dev pkg-config libwayland-dev libxkbcommon-dev
```

## Quick Start

1. **Build all WASM DSP modules**:
   ```bash
   cargo build -p osc-sine -p clock-logic -p fm-voice -p svf-filter -p perc-synth -p dub-space -p chord-pad --target wasm32-unknown-unknown --release
   ```
2. **Run LeVigilant**:
   ```bash
   cargo run -p levigilant
   ```
   The audio engine starts the 5-node stereo DAG (`N0 CLOCK → N1 VOICE + N2 CHORD + N3 DRUMS → N4 SPACE → MASTER L/R LIM`) and opens the MCP server on `http://127.0.0.1:7878/mcp`.
3. **Test Live Hot-Reload**:
   - Edit any module under `modules/<name>/src/lib.rs`.
   - Click **⚡ Rebuild & Swap** in the node inspector (or run `cargo build -p <name> --target wasm32-unknown-unknown --release` from a terminal).
   - The file watcher compiles/instantiates the updated module off-thread and crossfades it live without clicking.

## Offline Tests & Quality Checks

```bash
# Run all unit tests + 5-node stereo DAG hot-reload & MCP roundtrip tests
cargo test --workspace --exclude osc-sine --exclude clock-logic --exclude fm-voice --exclude svf-filter --exclude perc-synth --exclude dub-space --exclude chord-pad

# Strict lint & formatting
cargo fmt --all -- --check
cargo clippy --workspace --exclude osc-sine --exclude clock-logic --exclude fm-voice --exclude svf-filter --exclude perc-synth --exclude dub-space --exclude chord-pad --all-targets -- -D warnings
```

## Roadmap

- [x] **Phase 0**: Cargo workspace, `#![no_std]` ABI crate, initial module template.
- [x] **Phase 1**: Real-time `cpal` + `wasmtime` engine, lock-free `rtrb` crossfade hot-reload, `wgpu` oscilloscope cockpit.
- [x] **Phase 2**: ABI v2 (4-channel planar Audio/CV/Gate), 5-node stereo DAG, harmonized Euclidean sequencer, multi-voice synth, polyphonic chord pad, stereo drums, dub delay + FDN reverb, Kernel Auto-Arranger, 32-band spectrum & loudness telemetry.
- [x] **Phase 3**: Live Streamable HTTP MCP server (8 tools including live WASM authoring/hot-reload & dynamic cable patching) + RT-safe WAV recorder.
- [x] **Phase 4a**: Native USB & Virtual ALSA MIDI input (`midir`), CC-to-slot mapping, `PLAY / PADS` scale-locked keyboard & quantized live melody recording, RT-safe 4-slot WAV Sampler, 8-engine synth (incl. Moog Ladder, FM-1 Mini 4-Op, Bass House Wub), 8-algo Arpeggiator, Extended Stereo FX Rack + DJ Filter + Tape Stop, and Sound Lab.
- [ ] **Phase 4b**: Bidirectional SysEx/display feedback protocol for **M-VAVE FM-1** hardware.

## License

Licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-or-later`).
