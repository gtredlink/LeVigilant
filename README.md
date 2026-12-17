# LeVigilant

Environnement de création musicale génératif, modulaire et temps réel en **Rust**, avec modules DSP **WebAssembly (WASM)** rechargeables à chaud (*hot-reload*) et architecture **Agent-Native (MCP)**.

Inspiré par l'approche modulaire/télémétrique de *Sentinel 2*, pensé dès l'origine pour :
- un moteur audio temps réel strict (`no_alloc`, `no_lock` sur le thread audio),
- des modules DSP/séquenceurs WASM codables et injectables en direct par un humain ou un essaim d'agents IA,
- un contrôle unifié (UI GPU, serveur MCP, et à terme surface matérielle **M-VAVE FM-1**).

## Structure du workspace

```text
LeVigilant/
├── Cargo.toml                  # Workspace Cargo
├── ARCHITECTURE.md             # Spécification technique détaillée (ABI, RT-safety, MCP, FM-1)
├── crates/
│   ├── levigilant-abi/         # Contrat C-ABI partagé Host <-> Modules WASM (no_std)
│   ├── levigilant-engine/      # Moteur audio temps réel, graphe DAG, loader WASM hot-reload
│   ├── levigilant-kernel/      # Horloge maître, sections, macros globales, snapshots
│   ├── levigilant-control/     # Bus de commandes unifié, serveur MCP, trait ControlSurface (MIDI/FM-1)
│   ├── levigilant-ui/          # Cockpit temps réel GPU (eframe/egui sur wgpu)
│   └── levigilant/             # Binaire principal (orchestre les threads et l'UI)
└── modules/
    └── osc-sine/               # Premier module WASM exemple (générateur sinusoïdal)
```

## Compilation rapide

```bash
# Compiler le workspace host
cargo check --workspace --exclude osc-sine

# Compiler le module WASM exemple
cargo build -p osc-sine --target wasm32-unknown-unknown --release
```

## Feuille de route

- [x] **Phase 0** : Workspace Cargo, contrat ABI `no_std`, squelette des crates et premier module WASM.
- [ ] **Phase 1** : Moteur audio `cpal` + `wasmtime` + hot-reload sans clic (`rtrb` + crossfade) + mini UI oscilloscope.
- [ ] **Phase 2** : Graphe DAG multi-nœuds (Audio / CV / Gate), horloge logique, macros Kernel, 4 modules de base.
- [ ] **Phase 3** : Serveur MCP live (inspection, pilotage, compilation & injection de modules WASM par agents).
- [ ] **Phase 4** : Bridge matériel MIDI CC (`midir`) puis protocole bidirectionnel pour firmware **M-VAVE FM-1**.
