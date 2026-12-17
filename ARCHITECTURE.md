# LeVigilant Architecture

## 1. Core Design Principles

1. **Strict Real-Time Safety (RT-Safety)**: The audio thread (`cpal` callback) performs **zero** heap allocations (`Box`, `Vec::push`, `String`), **zero** locks (`Mutex`, `RwLock`), **zero** I/O, and **zero** drops of heavy resources (such as `wasmtime::Store` / `Instance`).
2. **WebAssembly Sandboxing**: Every custom DSP, sequencer, or effect module runs in a sandboxed WASM linear memory with pre-allocated static buffers. Faulty or AI-generated DSP code cannot crash the host.
3. **Unified Control Bus**: The GPU UI, AI agents (via MCP), and future physical controllers (MIDI / M-VAVE FM-1) all emit the exact same typed `ControlCommand` enum and consume the same telemetry snapshots.
4. **Click-Free Hot-Reload**: WASM compilation and instantiation happen strictly off the audio thread; live node replacement uses a lock-free `rtrb` swap + 256-sample crossfade (immediate or beat-quantized), retiring old instances to a dedicated trash queue.

---

## 2. Threading Model

```text
┌──────────────────────────────┐     ┌────────────────────────────────┐
│   UI Thread (eframe / wgpu)  │     │  MCP Server Thread (HTTP/RPC)  │
│  60+ FPS, scopes, encoders   │     │  http://127.0.0.1:7878/mcp     │
└──────────────┬───────────────┘     └───────────────┬────────────────┘
               │ ControlCommand                      │ ControlCommand
               └──────────────────┬──────────────────┘
                                  ▼
                  ┌───────────────────────────────┐
                  │  Coordinator & File Watcher   │
                  │  • Kernel Auto-Arranger       │
                  │  • notify WASM watcher        │
                  │  • wasmtime instantiation     │
                  │  • Revert history (5 gens)    │
                  │  • Off-RT drop of old nodes   │
                  └──────┬─────────────────▲──────┘
            rtrb AudioCmd│                 │ rtrb (Telemetry + TrashQueue)
                         ▼                 │
                  ┌────────────────────────┴──────┐     rtrb StereoRecBlock
                  │    RT Audio Thread (cpal)     │────────────────────────► WAV Writer Thread
                  │  • 5-node stereo DAG (128f)   │                          (recordings/*.wav)
                  │  • Audio / CV / Gate (f32)    │
                  │  • Per-node crossfade swap    │
                  │  • Dual DC-Block + Limiter    │
                  └───────────────────────────────┘
```

---

## 3. Workspace Layout

| Crate / Path | Responsibility |
| --- | --- |
| `crates/levigilant-abi` | `#![no_std]` C-ABI v2 contract shared between host and WASM modules (`4 channels × 128 f32`). |
| `crates/levigilant-engine` | `WasmNode` (`wasmtime`), `RealtimeCore` (5-node stereo DAG, crossfade, dual safety limiter), `HotReloadCoordinator`, `WavRecorder`, `cpal` output. |
| `crates/levigilant-kernel` | Musical transport, Kernel Auto-Arranger (`INTRO → FILLING UP → CARRY → BREAK → DROP`), global semantic macros, one-shot actions. |
| `crates/levigilant-control` | Unified `ControlCommand` bus, 8-slot multi-page `ControlBank` + A/B snapshot morphing, `ControlSurface` trait, and Streamable HTTP MCP server. |
| `crates/levigilant-ui` | Clean 3-zone `eframe`/`wgpu` cockpit: custom rotary arc encoders, phosphor scope, 32-band Goertzel spectrum, 4-lane gate matrix, loudness curve, 16-step counter. |
| `crates/levigilant` | Main binary orchestrating audio, watcher, MCP server, and UI. |
| `modules/*` | Independent `#![no_std]` WASM DSP crates (`clock-logic`, `fm-voice`, `chord-pad`, `perc-synth`, `dub-space`, `svf-filter`, `osc-sine`). |

---

## 4. Click-Free Hot-Reload Lifecycle

1. A `.wasm` file changes on disk (detected by `notify` with 90 ms debounce) or an agent calls `module_build_reload` / `module_write_and_reload` via MCP.
2. `HotReloadCoordinator` compiles/instantiates the new `WasmNode` off-thread, validates `lv_abi_version() == 2`, calls `lv_init()`, and restores cached parameters.
3. The new `Box<WasmNode>` is pushed into the lock-free `rtrb` command queue (`AudioCommand::SwapNode`).
4. On the RT audio thread (immediately, or on the next beat boundary if `QUANT: BEAT` is enabled), `RealtimeCore` crossfades the old and new instances over `256` samples (~5.3 ms at 48 kHz).
5. Once the crossfade completes, the old `Box<WasmNode>` is pushed into `trash_tx` and dropped safely on the UI/coordinator thread.

---

## 5. Output Safety Stage

Before audio reaches `cpal`, both Left and Right master channels pass through an independent native `SafetyStage`:
- First-order **DC-Blocker** (~10 Hz high-pass at 48 kHz) to eliminate any DC offset.
- **Soft Limiter** engaging above `0.78` with a hard ceiling at `0.89` (-1 dBFS) to protect ears and speakers even during live AI-authored DSP experiments.
