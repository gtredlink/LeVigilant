# WASM Module Specification (`levigilant-abi` v2)

This document defines the exact binary contract every WebAssembly DSP, sequencer, or effect module must satisfy to run inside **LeVigilant**—whether written by a human or authored live by an AI agent.

---

## 1. Real-Time Constraints

A LeVigilant module is compiled as `wasm32-unknown-unknown` (`crate-type = ["cdylib"]`), ideally `#![no_std]` with **no dynamic allocator**.

Strict rules:
- **Zero heap allocation** in `lv_process` and `lv_set_param`.
- **Static planar buffers** in WASM linear memory: `[f32; IO_BUFFER_FLOATS]` (`4 channels × 128 samples = 512 f32`).
- **Safe bounds**: never exceed `DEFAULT_BLOCK_SIZE` (`128`), never output `NaN`/`Inf`, and keep audio outputs bounded in `[-1.0, 1.0]`.

---

## 2. Planar Memory Layout (ABI v2)

All 4 planar channels (`MAX_CHANNELS = 4`) can carry Audio, CV, or Gate signals:
- Channel `0`: `[0 .. 128]`
- Channel `1`: `[128 .. 256]`
- Channel `2`: `[256 .. 384]`
- Channel `3`: `[384 .. 512]`

### Required C-ABI Exports

| Export | Signature | Role |
| --- | --- | --- |
| `lv_abi_version` | `() -> u32` | Must return `levigilant_abi::ABI_VERSION` (`2`). Verified before instantiation. |
| `lv_init` | `(sample_rate: f32, block_size: u32)` | Initializes static internal state. Called off the audio thread. |
| `lv_set_param` | `(index: u32, value: f32)` | Receives a normalized parameter `value ∈ [0.0, 1.0]` (`index ∈ 0..15`). |
| `lv_input_ptr` | `() -> *mut f32` | Pointer to the planar input buffer (`512 × f32`). |
| `lv_output_ptr` | `() -> *const f32` | Pointer to the planar output buffer (`512 × f32`). |
| `lv_process` | `(block_size: u32, sample_pos: u64, bpm: f32)` | Processes `block_size` samples from `lv_input_ptr()` into `lv_output_ptr()`. |

---

## 3. Parameter Slot Convention (`0..15`)

- **Slots `0..3`**: Direct module parameters (mapped to rotary encoders `E1..E4` on the node's control page).
- **Slots `4..7`**: Global Kernel macros broadcast to every node (`ENERGY`, `DENSITY`, `TENSION`, `MORPH`, mapped to `E5..E8`).
- **Slots `8..15`**: Reserved for extended parameters and future modulation targets.

---

## 4. Reference Modules

| Module | Role | Inputs | Outputs |
| --- | --- | --- | --- |
| [clock-logic](../modules/clock-logic/src/lib.rs) | Harmonized Euclidean + swing + mutable sequencer | — | `ch0` Gate, `ch1` Pitch CV, `ch2` Accent CV, `ch3` Percussion Bus |
| [fm-voice](../modules/fm-voice/src/lib.rs) | Multi-voice synth (Acid / FM Pluck / Sub-Fold) + filter | `ch0` Gate, `ch1` Pitch CV, `ch2` Accent CV | `ch0` Audio |
| [chord-pad](../modules/chord-pad/src/lib.rs) | 4-voice polyphonic detuned pad + kick sidechain | `ch0` Pitch CV, `ch1` Kick Bus | `ch0` Left, `ch1` Right |
| [perc-synth](../modules/perc-synth/src/lib.rs) | Stereo FM Kick + Snare/Clap + metallic Hats/Glitch | `ch0` Percussion Bus, `ch1` Accent CV | `ch0` Left, `ch1` Right |
| [dub-space](../modules/dub-space/src/lib.rs) | Stereo SVF + 180 Hz HPF send + Ping-Pong Delay + FDN Reverb | `ch0` Left, `ch1` Right, `ch2` Mod CV | `ch0` Master Left, `ch1` Master Right |
| [svf-filter](../modules/svf-filter/src/lib.rs) | Standalone resonant State Variable Filter | `ch0` Audio, `ch1` Mod CV | `ch0` Filtered Audio |
| [osc-sine](../modules/osc-sine/src/lib.rs) | Minimal sine oscillator (< 1 KB) | — | `ch0` Audio |
