<p align="center">
  <img src="assets/levigilant_icon.png" alt="LeVigilant Logo" width="140" />
</p>

# LeVigilant

A real-time, generative modular audio engine and live performance instrument written in **Rust**, featuring **hot-reloadable WebAssembly (WASM) DSP modules**, GPU-accelerated telemetry (`wgpu`), and a built-in **Model Context Protocol (MCP)** server for AI-assisted live patching and module authoring.

## Key Features

- **Strict Real-Time Safety**: Zero heap allocations, zero locks, zero I/O, and zero WASM instance drops on the audio thread (`cpal` + lock-free `rtrb` ring buffers), with smooth anti-click parameter/mute/BPM/cable transitions and an RT-safe S-curve master fast-fade envelope for `GEN TRACK`, `NEW RIFF`, and preset switching.
- **Click-Free WASM Hot-Reload**: Recompile and swap individual `#![no_std]` WASM DSP modules on the fly with smooth crossfading (immediate or beat-quantized), plus 5-generation instant `Revert` history per node.
- **12 Lead/Bass Synthesis Engines (`fm-voice`)**: `ACID 303`, `REESE BASS`, `ROCK / METAL GUITAR` (double-tracked stereo 6-oscillator bridge-pickup comb + 2x-oversampled 4-stage 12AX7 5150/Mesa preamp + 4x12" Celestion V30 cabinet + centered Darkglass bass), `DYSTOPIC BRASS` (PolyBLEP CS-80/Prophet style), `FM PLUCK` (warm 2-pole low-passed FM), `BASS HOUSE WUB`, `MOOG LADDER` (Minimoog 3-Osc PolyBLEP + asymmetric CP3 overdrive + dedicated filter contour + 24 dB/oct 4-pole transistor ladder), `FM-1 MINI 4-OP` (incl. warm sustaining Cathedral Organ drawbar algo), **`LUTE / HARP (KS)`** (Jaffe-Smith Karplus-Strong physical-modeling plucked string with DC removal & 220 Hz wooden body resonator), **`HURDY / PIPE`** (PolyBLEP hurdy-gurdy / Celtic pipe / tagelharpa with open-5th bourdon, rosin bow noise & twin reed formants), **`RHODES / WURLI`**, and **`ANALOG STRINGS`** — all backed by calibrated inter-engine mastering gain staging.
- **Dedicated `NOTES / ARP` Tab (Piano Roll, `MEL RATE` & Arpeggiator Pro)**: Interactive **8-row x 16/14-step clickable Piano Roll** synced across 1/2/4 bars, independent **`MEL RATE` melodic/arp clock divider (`1/4x | 1/2x | 1x | 2x`)** calibrated per preset (persisted in sessions/snapshots), **Smart Auto vs Manual (`MEL: AUTO / MANUAL`)** lock (plus `KNOB LOCK` on bottom rotary encoders and `MACROS: AUTO / MANUAL` on Performance Macros so manual tweaks are never clobbered by Auto-Mutate or Anchor Gravity), Elektron/Oxi One transforms (`RND RIFF`, `EUCLID`, `ROT < / >`, `INVERT`, `TR- / TR+`, `CLR`), **8 harmonic styles** (incl. **Medieval D Dorian** with pure `G` major IV chord and `7/8`-synced `chord-pad`), and **9 Arpeggiator modes**.
- **Dedicated `DRONES` Tab (Niagara Drift / Sillon-Inspired Dual-Drone Engine)**: Full **dual stereo PolyBLEP drone synthesizer** (`MAX_PARAMS = 32` in `levigilant-abi` / `dub-space`) with 8 intervals, sub-octave, detune/spread, dual resonant SVF filters with opposing breath LFOs, drift/age, Lyra-8 cross-mod, pink air noise, BPM-synced Swell, dedicated Drive, independent Delay & Reverb sends, smooth **Morph Time** transitions (`0.08s..6.0s`), 8 instant moods, live dual-breath visualizer, bar-synced **`WANDER`**, **`AUTO-EVOLVE`**, **`AUTO-MORPH`**, 4 storable scenes (`S1..S4`), and 4 momentary/latched performance gestures (`WEIGHT`, `WASH`, `SNARL`, `SHIMMER`).
- **Dedicated Advanced `FX` Tab (Per-Track Insert Studio)**: True RT-safe per-bus insert FX (`TrackInsertFx` on `LEAD`, `CHORDS`, `DRUMS`, and `SAMPLER` + `MASTER` rack) with independent bipolar HP/LP resonant SVF filter, tube drive, stereo chorus/mod, lo-fi bitcrush, BPM-synced stereo echo, rhythmic trance gate, and dry/wet mix — plus multi-track routing checkboxes (`MULTI`), 6 instant FX presets, and `DRONE FX ->` jump.
- **Reusable Phosphor 2D `XY` Pads & Creative Organic `SOUND LAB`**: Larger submarine-phosphor **`XY` controllers** (`draw_phosphor_xy_pad`, live `%` readout, bipolar center cross, ghost modulation dot & double-click reset) across **`SOUND LAB`** (`TIMBRE/SPACE`, `FLT/RESO`, `CHRD/ATMOS`, `DRUM/GRIT`), **`FX`** (`MASTER` & per-bus `INSERT`), **`DRONES`** (paired with the live Dual-Breath visualizer), and **`PERFORMANCE // MACROS`** (`XY PAD` toggle) — alongside **`ORGANIC BREATH`**, **`ORGANIC RND`**, **`MUTATE`**, **`BREED`**, 6 organic flavors, solo note audition, `TEST RIFF`, and persistent `user_presets.json` library.
- **8 Synth Drum Kits (`perc-synth`) & 7-Track Multi-Bar Step Sequencer (`DRUMS / SEQ`)**: `909 TECHNO`, `DNB BREAK`, `ROCK KIT`, `DUB / TRIBAL`, `808 SUB`, `HARDTEK / GABBER`, `LO-FI 12-BIT`, and `IDM GLITCH` (uncompressed pure sub-sine kicks + 65 Hz Techno rumble), paired with **4 parallel clickable WAV tracks (`S1..S4`)**, **1 / 2 / 4 BARS (16 / 32 / 64 steps)** with horizontal Bar Slider, `PAGE` pills, `FOLLOW`, **`BAR VAR`** (automatic subtle `A - A' - A - B` bar-to-bar variation on generation & Euclid edits), **`VAR BARS`** (1-click re-roll), and `DUP>ALL` synchronized with **`EUCLID`**, individual per-slot sound pickers, `SYN:ON / WAV ONLY` toggle, Mixer **`LINK DRUMS`** mute coupling + live Sampler activity meter, `4/4` & `7/8` meters, and live Strudel-style rhythm + melody notation.
- **Dedicated Stacked Circular `EUCLID` Visualizer Tab**: Full geometric beat-clock radar (`1.0..4.4` subdivisions) with neon glowing polygons, smooth sweeping clock hand, **`ALL (STACK)`** multi-layer overlay and per-track isolation, concentric collision dots, direct click-to-toggle on the ring and synchronized clickable linear step matrix underneath, independent `STEPS` (`2..16`), `PULSES`, `ROTATE`, and per-bar `PROB %` across all 8 tracks (`KICK`, `SNARE`, `HATS`, `LEAD`, `S1..S4`), 6 stacked groove presets (`DNB 2-STEP`, `4/4 TECHNO`, `AFRO 3+5`, `HALF BREAK`, `7/8 GROOVE`, `POLYRHYTHM`), 6 classic ratios, and `SET ALL / ROT- / ROT+ / POLY RND`.
- **61 Curated Musical Presets (12 Sillon-Inspired Categories) + Search, Favorites & Persistent `SOUND LAB`**: **Ambient / Drone** (`Amb Mist`, `Deep Abyss Sonar`, `Orbital Aurora`, `Submerge Dark Sub`, `Temple Zen Drone`, `Zero Gravity Sleep`), **Cinema / OST** (`Dystopic Sci-Fi`, `Cine Interstellar`, `Cine Drama Pulse`, `Cine Horror Tension`, `Cine Noir Midnight`), **Gaming / Retro** (`Arcade Boss 140`, `Retro 8-Bit Quest`, `Dungeon Synth Crypt`, `Cyber Stealth 112`, `Ghibli Music Box`), **World / Medieval** (`Medieval War Tavern`, `Bardic Harp & Drum`, `Viking Nordic Ritual`, `Tibetan Bowl Drone`), **Lo-Fi / Chill** (`Lo-Fi 12-Bit Dusty`, `Midnight Rhodes 12-Bit`, `Jazzhop 90s Vinyl`, `Downtempo Trip-Hop`), **Synthwave / Analog** (`Outrun 80s Drive`, Italo, Berlin School, P-Funk, G-Funk, FM-1 Keys), **Dub & Bass** (76 BPM `Deep Roots One-Drop`, `UK Steppers`, `UK Dubstep 140`, `Trap / Phonk 808`), **House & Bass**, **Techno & Acid** (incl. `Dub Techno Chords`, `Psytrance Rolling 142`, `Schranz Peak 148`), **Hardtek & Rave**, **DNB & IDM** (clean `poly_blep` Stereo Reese & tight breakbeats), and **Rock & Metal** — with **22 drone-enabled atmospheric/modal worlds**, live cross-category search & star favorites (`favorites.json`), complete **Session Save/Load (`sessions/*.json`)**, reproducible 6-digit **`SEED #XXXXXX`**, Sound Lab solo audition, persistent `user_presets.json`, and `GEN TRACK` (with `SAME STYLE` & `SAME SUB` locks).
- **10 Built-in GPLv3 Sample Packs + Local `samples/` WAV Browser & RT Sequencer**: Built-in `808/909`, `LO-FI 12B`, `MEDIEVAL` (deep stereo Bodhran, Tapan/Davul, soft Tambourine & War Horn), `DNB`, `RAVE`, `DUB`, **`ORCHESTRA`**, **`WORLD PERC`**, **`CHIP 8-BIT`**, and **`INDUSTRIAL`** packs driven by a sample-accurate RT-thread 4-slot WAV sequencer with shells-only parallel Studio Drum Bus Punch (keeping cymbals clean and uncompressed), automatic leading-silence trim & peak-normalization, drag-and-drop `.wav` loading, and an optional downloader script (`scripts/fetch_cc0_packs.sh`) for verified open/CC0 vintage & studio acoustic kits (`TR-808`, `TR-909`, `LinnDrum`, `AkaiMPC60`, **`VCSL-Medieval`**, **`VCSL-Orchestra`**, **`VCSL-WorldPerc`**, **`VCSL-AcousticBells`**, `AVL-Metal`, `AVL-Rock`).
- **Live `STRUDEL` Tab (Bidirectional `strudel.cc` Mirror)**: Real-time valid Strudel pattern export reflecting active BPM/meter, `MEL RATE`, drum masks & machine bank, WAV sample layers (with mute awareness & valid drum tokens), transposed Lead/Bass riffs, chord voicings, live-synced drone, and master FX — with `LIVE SYNC`, `COPY STRUDEL`, and bidirectional `APPLY TO ENGINE` parsing.
- **Live Performance Deck & SNLE Submarine Console UI**:
  - **Global Persistent `TRACKS` Mute / Solo / `MEL RATE` Strip**: Always-visible top bar strip to mute/unmute `LEAD`, `CHORDS`, `SYN DRUM`, `SAMPLER`, and `DRONE` (right-click Solo, `ALL ON`, `MEL 1/4x..2x` rate cycler, and `PACK:` shortcut to `MIXER`) from any tab.
  - **8 Tactical Knobs per Track (`K1–K4` direct + `SEL+ K5–K8` Shift Bank, M-VAVE FM-1 ready)** across all 5 tracks (`40` live mapped controls).
  - **Unified `TARGET` Multi-Track Selector (`ALL / SEQ / LEAD / CHRD / DRUM / FX`)** + **Notes/Drums-focused `MUTATE %`** (`ANC SET` / `ANC RST` / `UNDO`) + **Elastic `GRAVITY %`** (periodically returns auto-mutations home to the Anchor, Sillon-style) + dedicated **`AUTO-MUT` timer pills (`OFF / 2B / 4B / 8B / 16B`)**.
  - **Genre-Aware Long-Form Director**: 5 automatic narrative arcs (`CLUB`, `CINEMA`, `AMBIENT`, `LO-FI`, `ROCK / METAL`) adapting arrangement pacing and energy swells to the active preset.
  - **Global Shortcuts, `TAP` Tempo & Key/Scale Badge**: `Space` Play/Stop, `Ctrl+Z` Undo, `Ctrl+R` New Riff, `Ctrl+M` Mutate, `Ctrl+G` Gen Track, `Ctrl+S` Quick-Save Session, `F1–F8` Scene Recall (`Shift+F1–F8` Save), live `TAP` Tempo button, and clickable Key/Scale/Meter indicator — plus **8 Live Scenes (`A-H`)** with **Follow Actions (`CHAIN: 4/8/16B`)**.
  - **Club `BREAK > DROP` Engine**: 2-bar percussion-cut High-Pass break -> 2-bar tension build + de-clicked `1/8 -> 1/16` stutter + 2-step air-pocket -> 2-bar multi-boom Drop impact (6 sub hits + 100% drums bus) -> 2-bar progressive smooth return, plus `AUTO DROP`.
  - **Mastering & Extended Stereo FX Rack (`dub-space` + `RealtimeCore`)**: Full-range LP SVF, 10 ms per-sample anti-click smoothing, BPM Ping-Pong Delay, 4-line Hadamard FDN Reverb, **Dual-Breathing Stereo Drone** (Sillon-inspired 4-voice saw/tri/sine with opposing L/R LFO 2-pole filters, slow pitch drift, automatic club pump ducking, and curated per-scene ambient defaults), Tape Drive, linearly-interpolated BBD Stereo Chorus, Lo-Fi Bitcrusher, Club Pump, de-clicked Beat-Repeat Stutter, **Mid/Side Stereo Widener (> 140 Hz) with mono-locked sub-bass (< 140 Hz)**, continuous bipolar `DJ FLT` (HPF/LPF), and `TAPE STOP`.
- **SNLE Tactical `VISUALS` Telemetry Suite**: Adaptive-height viewport (plus vertical scroll on compact screens) with **8 switchable GPU modes**, defaulting to **`SONAR`** (expanded radar + radial FFT ring + live telemetry readout), **`BRIDGE`** (phosphor scope with Crest Factor + circular Sonar/Lissajous Phase XY + segmented 32-band log spectrum with `SUB / MID / AIR` balance), **`WATERFALL`** (64-row passive sonar LOFAR spectrogram), **`ABYSS 3D`** (occluded 3D bathymetric spectral terrain), **`ORBITAL`** (symmetrical polar FFT mandala + 3-band rotating orbital rings + 360° waveform reactor core), **`RGB WAVE`** (Pioneer CDJ-3000 3-band scrolling waveform + 5-bus live stem timeline + dynamics headroom meter), **`VECTOR`** (true stereo L/R goniometer + Pearson phase correlation & Mid/Side imager), and **`PULSAR`** (3D audio-reactive warp tunnel) — plus **6 clickable live stem probe meters** (`MASTER`, `SEQ`, `LEAD`, `CHRD`, `DRUM`, `FX`).
- **USB & Virtual MIDI Input (`midir`, M-VAVE FM-1 Ready) + 1-Click Right-Click MIDI Learn**: Auto-detects M-VAVE FM-1 hardware or opens a Linux virtual ALSA MIDI input (`LeVigilant MIDI In`), with `PLAY / PADS` 12-pad scale-locked grid (guaranteed rising-edge live retrigger for mouse click, hold, glissando, and PC keyboard), quantized multi-bar live melody recording (`REC`), right-click **MIDI Learn** on any rotary knob, and persistent M-VAVE FM-1 CC profile (`midi_learn.json`, `FM-1 MAP` / `CLR CC`).
- **Agent-Native MCP Server**: Built-in Streamable HTTP MCP server (`http://127.0.0.1:7878/mcp`) exposing 8 live tools for inspecting the graph, reading real-time spectral telemetry, tweaking parameters, rewiring cables, and writing/compiling/hot-reloading WASM modules without audio dropouts.
- **Direct Stereo WAV Recording & Multi-Track Standard MIDI (`.mid`) Export**: RT-safe lock-free `REC` capture and 4-track SMF Format 1 **`EXP .MID`** export (tempo/meter meta track, Lead/Bass, Chords, GM Drums + Sampler slots) to `recordings/`.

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
