# LeVigilant

Environnement de création musicale génératif, modulaire et temps réel en **Rust**, avec modules DSP **WebAssembly (WASM)** rechargeables à chaud (*hot-reload*) et architecture **Agent-Native (MCP)**.

Inspiré par l'approche modulaire/télémétrique de *Sentinel 2*, pensé dès l'origine pour :
- un moteur audio temps réel strict (`no_alloc`, `no_lock`, `no_drop` sur le thread audio),
- un graphe DAG multi-nœuds (Audio / CV / Gate) où chaque module WASM se recharge indépendamment sans clic,
- un contrôle unifié (UI GPU `wgpu`, futur serveur MCP, et à terme surface matérielle **M-VAVE FM-1**).

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — Architecture globale, modèle de threads et flux temps réel.
- [AGENTS.md](AGENTS.md) — Standards Rust 2024/2026, invariants RT-safety et guide pour agents IA.
- [docs/WASM_MODULE_SPEC.md](docs/WASM_MODULE_SPEC.md) — Contrat ABI v2 (4 canaux planaires) et modules de référence.
- [docs/MCP_SERVER.md](docs/MCP_SERVER.md) — Serveur MCP live (`http://127.0.0.1:7878/mcp`) pour pilotage & authoring WASM par agents IA.
- [docs/CONTROL_AND_FM1.md](docs/CONTROL_AND_FM1.md) — Bus `ControlCommand`, pages 8-slots et option **M-VAVE FM-1**.

## Prérequis système (Linux / Ubuntu)

```bash
rustup target add wasm32-unknown-unknown
sudo apt install -y libasound2-dev pkg-config libwayland-dev libxkbcommon-dev
```

## Démarrage rapide (Phase 2 — Graphe DAG Génératif)

1. **Compiler tous les modules WASM** :
   ```bash
   cargo build -p osc-sine -p clock-logic -p fm-voice -p svf-filter -p perc-synth -p dub-space --target wasm32-unknown-unknown --release
   ```
2. **Lancer LeVigilant** :
   ```bash
   cargo run -p levigilant
   ```
   Le graphe stéréo démarre automatiquement avec la chaîne à 4 nœuds :
   `N0 clock-logic` *(Turing Machine mutable + 5 gammes + Seed)* → `N1 fm-voice` + `N2 perc-synth` *(Kick FM + Glitch stéréo)* → `N3 dub-space` *(SVF stéréo + Delay Ping-Pong BPM)* → `MASTER L/R LIM`.
3. **Tester le Hot-Reload par nœud** :
   - Modifie par exemple `modules/fm-voice/src/lib.rs` ou `modules/clock-logic/src/lib.rs`.
   - Clique sur **Rebuild** sur la carte du nœud dans le cockpit (ou compile depuis un terminal) : le watcher détecte le `.wasm` modifié et fait un swap sans clic (crossfade 256 samples) sans couper les autres nœuds !

## Tests hors-ligne (CI / Agents)

```bash
cargo test --workspace --exclude osc-sine --exclude clock-logic --exclude fm-voice --exclude svf-filter
```

## Feuille de route

- [x] **Phase 0** : Workspace Cargo, contrat ABI `no_std`, squelette des crates et premier module WASM (`osc-sine`).
- [x] **Phase 1** : Moteur audio `cpal` + `wasmtime` + hot-reload sans clic (`rtrb` + crossfade) + cockpit GPU `eframe`/`wgpu`.
- [x] **Phase 2** : ABI v2 (4 canaux planaires), graphe DAG multi-nœuds (Audio/CV/Gate), `clock-logic` + `fm-voice` + `svf-filter`, matrice de gates temps réel et banque multi-pages 8-slots (prête FM-1).
- [x] **Phase 2.5** : Protection native DC-Blocker + Soft Limiter (-1 dBFS), historique `Revert` par nœud, swap quantifié au temps (`QUANT: BEAT`), sonde `PROBE`, pads sémantiques (`+ENERGY`/`DARKER`/`SPARSER`/`BUILD`/`BREAK`), morphing A ↔ B, encodeurs rotatifs vectoriels lumineux et barre `INTENT >`.
- [x] **Phase 3** : Serveur MCP live Streamable HTTP (`http://127.0.0.1:7878/mcp`) avec 7 outils (`graph_inspect`, `telemetry_read`, `param_set`, `transport_control`, `module_build_reload`, `module_write_and_reload`, `module_revert`).
- [ ] **Phase 4** : Bridge matériel MIDI CC (`midir`) puis protocole bidirectionnel pour firmware **M-VAVE FM-1**.
