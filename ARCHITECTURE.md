# Architecture de LeVigilant

## 1. Principes directeurs

1. **Sûreté temps réel absolue (RT-Safety)** : le thread audio ne fait **jamais** d'allocation mémoire (`malloc`/`Box`/`Vec::push`), **jamais** de verrou (`Mutex`/`RwLock`), **jamais** d'I/O, et **jamais** de `drop` d'objets lourds (comme une instance `wasmtime`).
2. **Isolation par WebAssembly** : tout module DSP/séquenceur custom tourne dans une sandbox WASM avec mémoire linéaire pré-allouée. Un bug dans un module généré par un agent IA ne peut pas faire crasher le host.
3. **Un seul bus de contrôle** : l'UI, les agents IA (via MCP) et les surfaces matérielles (MIDI / futur M-VAVE FM-1) envoient les mêmes commandes typées (`ControlCommand`) et consomment le même flux de télémétrie.
4. **Hot-reload sans coupure audio** : la compilation et l'instanciation WASM se font sur un thread de fond ; le remplacement dans le graphe audio s'effectue par échange atomique lock-free + micro-crossfade (5–10 ms).

---

## 2. Vue d'ensemble des threads

```text
┌───────────────────────────┐     ┌────────────────────────────────┐
│  Thread UI (eframe/wgpu)  │     │  Thread Control / MCP / MIDI   │
│  60+ FPS, scopes, rack    │     │  Serveur MCP + ControlSurface  │
└─────────────┬─────────────┘     └───────────────┬────────────────┘
              │ ControlCommand                    │ ControlCommand
              └──────────────────┬────────────────┘
                                 ▼
                  ┌─────────────────────────────┐
                  │  Thread Coordinator/Builder │
                  │  • Kernel (macros, scènes)  │
                  │  • Watcher & Build WASM     │
                  │  • Instanciation wasmtime   │
                  │  • Garbage-drop anciennes   │
                  │    instances WASM           │
                  └──────┬───────────────▲──────┘
           rtrb (AudioCmd│)              │ rtrb (Telemetry + OldInstances)
                         ▼               │
                  ┌─────────────────────────────┐
                  │   Thread Audio RT (cpal)    │
                  │  • Graphe DAG (blocs 64/128)│
                  │  • Audio / CV / Gate (f32)  │
                  │  • Swap & crossfade WASM    │
                  └─────────────────────────────┘
```

---

## 3. Contrat ABI (`levigilant-abi`)

Le crate `levigilant-abi` est `#![no_std]` et partagé entre le host et les modules WASM.

### Signaux unifiés
Tous les câbles du graphe transportent des blocs de `f32` de taille fixe (`BLOCK_SIZE = 64` ou `128`) :
- `SignalKind::Audio` : signal audio centré `[-1.0, 1.0]`.
- `SignalKind::Cv` : tension de contrôle / modulation `[0.0, 1.0]` ou `[-1.0, 1.0]`.
- `SignalKind::Gate` : horloge / trigger / gate (`> 0.5` = haut, `<= 0.5` = bas).

### Cycle de vie d'un module WASM
Chaque module exporte un petit ensemble de fonctions C-ABI :
- `lv_abi_version() -> u32` : vérifie la compatibilité ABI au chargement.
- `lv_init(sample_rate: f32, block_size: u32)` : initialise l'état interne statique.
- `lv_set_param(index: u32, value: f32)` : met à jour un paramètre normalisé `[0.0, 1.0]`.
- `lv_process(block_size: u32, sample_pos: u64, bpm: f32)` : lit ses buffers d'entrée dans sa mémoire linéaire et remplit ses buffers de sortie.
- `lv_input_ptr() -> *mut f32` / `lv_output_ptr() -> *const f32` : pointeurs statiques vers les buffers d'E/S en mémoire linéaire WASM (zéro allocation).

*(Dans les phases suivantes, `lv_describe()` exposera aussi les métadonnées JSON/binaire : nom, ports, labels de paramètres et télémétrie custom.)*

---

## 4. Hot-Reload WASM sans clic

1. Un fichier source (ou `.wasm`) change, ou un agent appelle l'outil MCP `module_build_reload`.
2. Le **Thread Coordinator** compile le module vers `wasm32-unknown-unknown` et crée une nouvelle `wasmtime::Instance` prête à tourner (`lv_init` déjà appelé, paramètres courants restaurés).
3. Il pousse `AudioCmd::SwapModule { node_id, new_instance }` dans le ring buffer lock-free (`rtrb`).
4. Le **Thread Audio RT** place `new_instance` en parallèle de `old_instance` pendant `CROSSFADE_SAMPLES` (ex. 256 samples ≈ 5.3 ms à 48 kHz), mixe en égal-puissance / linéaire, puis renvoie `old_instance` dans un ring buffer retour `TrashQueue` pour destruction hors thread audio.

---

## 5. Couche Agent-Native (MCP)

Le serveur MCP dans `levigilant-control` exposera à terme les outils suivants :
- `graph_inspect` : renvoie la topologie JSON du graphe, les nœuds, connexions et valeurs de paramètres.
- `node_add` / `node_remove` / `node_connect` : modifie le patch en direct.
- `param_set` / `macro_set` / `scene_morph` : pilote le moteur et le Kernel.
- `telemetry_read` : fournit un instantané de télémétrie (RMS, peak, LUFS court terme, densité de gates, charge CPU) pour permettre aux agents de réagir au son produit.
- `module_author_and_reload` : génère ou édite un module dans `modules/`, lance `cargo build --target wasm32-unknown-unknown`, valide l'ABI et déclenche le hot-reload.

---

## 6. Préparation Surface Matérielle (M-VAVE FM-1)

Dans `levigilant-control`, le trait `ControlSurface` abstrait les contrôleurs physiques :
- **Entrées** : encodeurs relatifs/absolus (mappés par pages sur les macros Kernel ou le nœud focalisé), boutons de transport/scènes/mute.
- **Sorties (retour télémétrie)** : titres de page, labels/valeurs des paramètres actifs, VU-mètre / mini-scope compact.
- **Transports prévus** :
  1. MIDI CC / Clock standard (`midir`) pour tout contrôleur générique.
  2. Protocole binaire léger (SysEx ou USB-CDC) pensé pour un futur firmware custom **M-VAVE FM-1** (encodeurs + boutons + écran LCD 240×240).
