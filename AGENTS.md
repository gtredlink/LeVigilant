# AGENTS.md — AI Engineering Guidelines for LeVigilant

This document defines the architectural invariants, Rust standards, and verification loops that every AI agent or human contributor must follow in **LeVigilant**.

---

## 1. Engineering Principles

1. **Think before coding**: Identify affected invariants first and prefer the simplest robust design.
2. **Surgical diffs**: Touch only what is needed for the task; avoid speculative abstractions or unrelated refactors.
3. **Tight verification loops**: Never declare a task complete without building WASM targets, running `cargo test`, `cargo clippy -- -D warnings`, and `cargo fmt --check`.
4. **Isolate DSP complexity**: Audio generators, sequencers, and effects belong in `modules/<name>/` as sandboxed `#![no_std]` WASM crates. Adding or modifying a synth should not require modifying the host engine.

---

## 2. Non-Negotiable Invariants & Rust Standards

- **Modern Rust (Edition 2024, `rustc 1.96+`)**:
  - Zero deprecated APIs, zero warnings (`cargo clippy --all-targets -- -D warnings`), strict formatting (`cargo fmt --all -- --check`).
  - Use Edition 2024 idioms (`#[unsafe(no_mangle)]`, `let`-chains, avoid reserved keyword `gen`).
- **Real-Time Safety (RT-Safety)** in `crates/levigilant-engine/src/realtime.rs` and every WASM `lv_process`:
  - **Zero heap allocations** (`Box`, `Vec::push`, `String`, `format!`).
  - **Zero locks** (`Mutex`, `RwLock`, `Condvar`).
  - **Zero I/O** (disk, network, `println!`).
  - **Zero WASM instance drops** on the audio thread — always retire old instances through `trash_tx` (`rtrb`).
- **ABI Contract (`levigilant-abi`)**:
  - Must remain `#![no_std]`.
  - Any breaking ABI change must increment `ABI_VERSION`.
- **Unified Control Bus (`levigilant-control`)**:
  - UI, MCP agents, and hardware controllers (MIDI / future **M-VAVE FM-1**) must all go through `ControlCommand` and `SurfaceFeedback`. Never bypass the bus for a specific controller.

---

## 3. Fast Verification Commands

```bash
# 1. Build all WASM modules
cargo build -p osc-sine -p clock-logic -p fm-voice -p svf-filter -p perc-synth -p dub-space -p chord-pad --target wasm32-unknown-unknown --release

# 2. Run all unit + 5-node stereo DAG hot-reload + MCP roundtrip tests
cargo test --workspace --exclude osc-sine --exclude clock-logic --exclude fm-voice --exclude svf-filter --exclude perc-synth --exclude dub-space --exclude chord-pad

# 3. Formatting & strict Clippy
cargo fmt --all -- --check
cargo clippy --workspace --exclude osc-sine --exclude clock-logic --exclude fm-voice --exclude svf-filter --exclude perc-synth --exclude dub-space --exclude chord-pad --all-targets -- -D warnings
```

---

## 4. Checklist for Adding a New WASM Module

1. Create `modules/<name>/` (`crate-type = ["cdylib"]`, `#![no_std]`, dependency `levigilant-abi`).
2. Export `lv_abi_version`, `lv_init`, `lv_set_param`, `lv_input_ptr`, `lv_output_ptr`, `lv_process` (see [docs/WASM_MODULE_SPEC.md](docs/WASM_MODULE_SPEC.md)).
3. Add the crate to root `Cargo.toml` workspace `members` and `.github/workflows/ci.yml`.
4. Compile to `wasm32-unknown-unknown --release` and verify offline that output is finite (no `NaN`/`Inf`), bounded within `[-1.0, 1.0]`, and hot-reloads cleanly.
