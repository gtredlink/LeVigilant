<p align="center">
  <img src="assets/levigilant_icon.png" alt="LeVigilant Logo" width="140" />
</p>

# LeVigilant

A real-time, generative modular audio engine and live performance instrument written in **Rust**, featuring **hot-reloadable WebAssembly (WASM) DSP modules**, GPU-accelerated telemetry (`wgpu`), and a built-in **Model Context Protocol (MCP)** server for AI-assisted live patching and module authoring.

## Key Features

- **Strict Real-Time Safety**: Zero heap allocations, zero locks, zero I/O, and zero WASM instance drops on the audio thread (`cpal` + lock-free `rtrb` ring buffers), with smooth anti-click parameter/mute/BPM/cable transitions and an RT-safe S-curve master fast-fade envelope for `GEN TRACK`, `NEW RIFF`, and preset switching.
- **Click-Free WASM Hot-Reload**: Recompile and swap individual `#![no_std]` WASM DSP modules on the fly with smooth crossfading (immediate or beat-quantized), plus 5-generation instant `Revert` history per node.
- **8 Lead/Bass Synthesis Engines (`fm-voice`)**: `ACID 303`, `REESE BASS`, `ROCK / METAL GUITAR` (double-tracked stereo 6-oscillator bridge-pickup comb + 2x-oversampled 4-stage 12AX7 5150/Mesa preamp + 4x12" Celestion V30 cabinet + centered Darkglass bass), `DYSTOPIC BRASS`, `FM PLUCK`, `BASS HOUSE WUB`, `MOOG LADDER` (Minimoog 3-Osc PolyBLEP + asymmetric CP3 overdrive + dedicated filter contour + 24 dB/oct 4-pole transistor ladder), and `FM-1 MINI 4-OP` (4-operator synth with 4 algorithms) — all backed by a phase-locked sub-octave sine layer and calibrated inter-engine mastering gain staging.
- **8 Synth Drum Kits (`perc-synth`) & 7-Track Parallel Step Sequencer (`DRUMS / SEQ`)**: `909 TECHNO`, `DNB BREAK`, `ROCK KIT`, `DUB / TRIBAL`, `808 SUB`, `HARDTEK / GABBER`, `LO-FI 12-BIT`, and `IDM GLITCH` (uncompressed pure sub-sine kicks + 65 Hz Techno rumble), paired with **4 parallel clickable WAV tracks (`S1..S4`)** featuring individual per-slot sound pickers, `SYN:ON / WAV ONLY` toggle, `4/4 (16 steps)` & `7/8 (14 steps)` meters, **8 Arpeggiator algorithms**, and live Strudel-style rhythm + melody notation.
- **Polymetric Euclidean Studio (`EUCLID`)**: Live circular Sonar Euclidean ring visualizer, independent per-track `STEPS` (`2..16`), `PULSES`, `ROTATE`, and per-bar `PROB %` across all 8 tracks (`KICK`, `SNARE`, `HATS`, `LEAD`, `SMPL1..4`), plus 6 classic rhythm presets (`3/8`, `5/8`, `5/16`, `7/12`, `4/16`, `5/7`) and `SET ALL / ROT ALL / POLY RND`.
- **62 Curated Musical Presets (15 Categories) + Persistent `SOUND LAB`**: Techno, Hardtek/Tribe, Acid & Rave, Bass House, EDM/Festival, House & Groove, Drum & Bass, IDM/Glitch, Lo-Fi/Boom-Bap, Dub & Bass, Analog/FM-1 (incl. 7 Minimoog Fat Bass sub-styles: P-Funk, G-Funk, Italo Disco, Electro Funk 808, Berlin School, Melodic Techno), Sci-Fi/Ambient, Medieval/Folk, Rock/Post-Punk, and Metal/Core (incl. 5 Metal/Nu-Metal/Djent/7/8/Thrash kits) — plus Sound Lab solo audition, persistent `user_presets.json`, and `GEN TRACK` (with `SAME STYLE` category lock).
- **6 Built-in GPLv3 Sample Packs + Local `samples/` WAV Browser & RT Sequencer**: Built-in `808/909`, `LO-FI 12B`, `MEDIEVAL`, `DNB`, `RAVE`, and `DUB` packs driven by a sample-accurate RT-thread 4-slot WAV sequencer with shells-only parallel Studio Drum Bus Punch (keeping cymbals clean and uncompressed), auto peak-normalization, drag-and-drop `.wav` loading, and an optional downloader script (`scripts/fetch_cc0_packs.sh`) for verified open/CC0 vintage & studio acoustic kits (`TR-808`, `TR-909`, `LinnDrum`, `AkaiMPC60`, `VCSL-Medieval`, `AVL-Metal`, `AVL-Rock`).
- **Live `STRUDEL` Tab (Bidirectional `strudel.cc` Mirror)**: Real-time Strudel pattern export reflecting active BPM/meter, drum masks & machine bank, WAV sample layers, transposed Lead/Bass riffs, chord voicings, drone, and master FX — with `LIVE SYNC`, `COPY STRUDEL`, and bidirectional `APPLY TO ENGINE` parsing.
- **Live Performance Deck & SNLE Submarine Console UI**:
  - **8 Tactical Knobs per Track (`K1–K4` direct + `SEL+ K5–K8` Shift Bank, M-VAVE FM-1 ready)** across all 5 tracks (`40` live mapped controls).
  - **Unified `TARGET` Multi-Track Selector (`ALL / SEQ / LEAD / CHRD / DRUM / FX`)** + **Notes/Drums-focused `MUTATE %`** (`ANC SET` / `ANC RST` / `UNDO`) + dedicated **`AUTO-MUT` timer pills (`OFF / 2B / 4B / 8B / 16B`)**.
  - **Global `Spacebar` Play/Stop** (safe outside text inputs), **8 Live Scenes (`A-H`)** with **Follow Actions (`CHAIN: 4/8/16B`)**.
  - **Club `BREAK > DROP` Engine**: 2-bar percussion-cut High-Pass break -> 2-bar tension build + de-clicked `1/8 -> 1/16` stutter + 2-step air-pocket -> 2-bar multi-boom Drop impact (6 sub hits + 100% drums bus) -> 2-bar progressive smooth return, plus `AUTO DROP`.
  - **Mastering & Extended Stereo FX Rack (`dub-space` + `RealtimeCore`)**: Full-range LP SVF, 10 ms per-sample anti-click smoothing, BPM Ping-Pong Delay, 4-line Hadamard FDN Reverb, optional **Stereo Background Drone**, Tape Drive, linearly-interpolated BBD Stereo Chorus, Lo-Fi Bitcrusher, Club Pump, de-clicked Beat-Repeat Stutter, **Mid/Side Stereo Widener (> 140 Hz) with mono-locked sub-bass (< 140 Hz)**, continuous bipolar `DJ FLT` (HPF/LPF), and `TAPE STOP`.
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
