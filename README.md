# LeVigilant

Environnement de création musicale génératif, modulaire et temps réel en **Rust**, avec modules DSP **WebAssembly (WASM)** rechargeables à chaud (*hot-reload*) et architecture **Agent-Native (MCP)**.

Inspiré par l'approche modulaire/télémétrique de *Sentinel 2*, pensé dès l'origine pour :
- un moteur audio temps réel strict (`no_alloc`, `no_lock`, `no_drop` sur le thread audio),
- des modules DSP/séquenceurs WASM codables et injectables en direct par un humain ou un essaim d'agents IA,
- un contrôle unifié (UI GPU `wgpu`, futur serveur MCP, et à terme surface matérielle **M-VAVE FM-1**).

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — Architecture globale, modèle de threads et flux temps réel.
- [docs/WASM_MODULE_SPEC.md](docs/WASM_MODULE_SPEC.md) — Contrat ABI v1 (`levigilant-abi`) et guide pour écrire/hot-reloader un module WASM.
- [docs/CONTROL_AND_FM1.md](docs/CONTROL_AND_FM1.md) — Bus `ControlCommand`, modèle de pages 8-slots et préparation du pilotage **M-VAVE FM-1**.

## Prérequis système (Linux / Ubuntu)

- Rust avec la cible WASM :
  ```bash
  rustup target add wasm32-unknown-unknown
  ```
- Dépendances système pour l'audio (`cpal` / ALSA) et l'UI GPU (`wgpu` / Wayland) :
  ```bash
  sudo apt install -y libasound2-dev pkg-config libwayland-dev libxkbcommon-dev
  ```

## Démarrage rapide (Phase 1)

1. **Compiler le module WASM exemple** :
   ```bash
   cargo build -p osc-sine --target wasm32-unknown-unknown --release
   ```
2. **Lancer LeVigilant** :
   ```bash
   cargo run -p levigilant
   ```
   *(Ou pour tester l'UI/compilation sans sortie audio système : `cargo run -p levigilant --no-default-features`.)*
3. **Tester le Hot-Reload sans coupure audio** :
   - Édite `modules/osc-sine/src/lib.rs` (par exemple ajoute une harmonique `0.3 * fast_sin((phase * 2.0) % TAU)`).
   - Clique sur **Rebuild & Hot-Reload** dans la barre supérieure (ou lance `cargo build -p osc-sine --target wasm32-unknown-unknown --release` dans un autre terminal).
   - Le watcher détecte le nouveau `.wasm`, le compile hors thread audio et effectue un crossfade de 256 samples sans clic.

## Tests hors-ligne (CI / Agents)

Le test d'intégration du moteur exécute `osc_sine.wasm` dans `wasmtime`, vérifie la génération de signal, le hot-reload avec crossfade et le retour de l'ancienne instance dans la file de destruction hors-RT :

```bash
cargo test -p levigilant-engine --no-default-features
```

## Feuille de route

- [x] **Phase 0** : Workspace Cargo, contrat ABI `no_std`, squelette des crates et premier module WASM (`osc-sine`).
- [x] **Phase 1** : Moteur audio `cpal` + `wasmtime` + hot-reload sans clic (`rtrb` + crossfade) + cockpit GPU `eframe`/`wgpu` avec oscilloscope et banque 8-slots.
- [ ] **Phase 2** : Graphe DAG multi-nœuds (Audio / CV / Gate), horloge logique, macros Kernel, 4 modules de base.
- [ ] **Phase 3** : Serveur MCP live (inspection, pilotage, compilation & injection de modules WASM par agents).
- [ ] **Phase 4** : Bridge matériel MIDI CC (`midir`) puis protocole bidirectionnel pour firmware **M-VAVE FM-1**.
