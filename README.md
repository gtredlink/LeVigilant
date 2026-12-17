<p align="center">
  <img src="assets/levigilant_icon.png" alt="LeVigilant Logo" width="140" />
</p>

# LeVigilant

A real-time, generative modular audio engine and live performance instrument written in **Rust**, featuring **hot-reloadable WebAssembly (WASM) DSP modules**, GPU-accelerated telemetry (`wgpu`), and a built-in **Model Context Protocol (MCP)** server for AI-assisted live patching and module authoring.

## Key Features

- **Strict Real-Time Safety**: Zero heap allocations, zero locks, zero I/O, and zero WASM instance drops on the audio thread (`cpal` + lock-free `rtrb` ring buffers).
- **Click-Free WASM Hot-Reload**: Recompile and swap individual `#![no_std]` WASM DSP modules on the fly with a 256-sample crossfade (immediate or beat-quantized), plus 5-generation instant `Revert` history per node.
- **5-Node Stereo DAG Patchbay (ABI v2)**: Unified 4-channel planar `f32` Audio / CV / Gate routing with dual native DC-Blocker + Soft Limiter (-1 dBFS) output protection.
- **Included `#![no_std]` WASM Modules** (`< 6 KB` each):
  - `clock-logic`: Euclidean rhythm + swing + Turing-machine mutable sequencer synchronized to chord progressions (`Cm9 → Fm9 → Abmaj7 → Gm7`).
  - `fm-voice`: Multi-voice synth (Acid Saw / Harmonic FM Pluck / Deep Sub-Fold) with dedicated resonant low-pass filter & envelope.
  - `chord-pad`: 4-voice polyphonic detuned stereo pad with slow filter LFO and kick-triggered sidechain ducking.
  - `perc-synth`: Stereo FM Sub-Kick, Snare/Clap, and metallic XOR Hi-Hat/Glitch generator.
  - `dub-space`: Stereo SVF filter, 180 Hz high-pass send (keeping kick & sub dry/tight), BPM-synced Ping-Pong Dub Delay, and 4-line Hadamard FDN Stereo Reverb.
- **Agent-Native MCP Server**: Built-in Streamable HTTP MCP server (`http://127.0.0.1:7878/mcp`) exposing 8 live tools for inspecting the graph, reading real-time spectral telemetry, tweaking parameters, rewiring cables, and writing/compiling/hot-reloading WASM modules without audio dropouts.
- **Hardware-Ready Control Bus**: Unified `ControlCommand` and 8-slot page architecture ready for MIDI controllers and a future **M-VAVE FM-1** bidirectional control surface.
- **Direct Stereo WAV Recording**: RT-safe lock-free `● REC` capture to `recordings/`.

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
- [ ] **Phase 4**: Hardware MIDI CC bridge (`midir`) + bidirectional control/display protocol for **M-VAVE FM-1**.

## License

Licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-or-later`).
