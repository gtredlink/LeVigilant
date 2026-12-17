# AGENTS.md — Guide d'ingénierie IA pour LeVigilant

Ce fichier définit les règles, invariants et boucles de vérification que tout agent IA (ou développeur) doit respecter sur **LeVigilant**. Inspiré des principes d'ingénierie logicielle assistée par IA (boucles courtes vérifiables, portée minimale, zéro complexité spéculative).

---

## 1. Principes de travail (Karpathy-style)

1. **Penser avant de coder, exposer les hypothèses** : avant de toucher au code, identifier les invariants impactés et privilégier la solution la plus simple qui tient la route.
2. **Diffs chirurgicaux** : ne modifier que ce qui est nécessaire à la tâche en cours ; ne pas refactoriser des fichiers non concernés ni ajouter d'abstractions spéculatives.
3. **Vérification systématique (boucle serrée)** : ne jamais déclarer une tâche terminée sans avoir compilé et exécuté les tests pertinents (`cargo test`, build WASM, `clippy`).
4. **Isolation de la complexité** : les modules DSP/séquenceurs vivent dans `modules/<nom>/` en WASM sandboxé. Un agent qui crée un synthé ou un effet n'a **pas** à modifier le host.

---

## 2. Invariants d'architecture & Standards Rust 2026 (NON NÉGOCIABLES)

- **Rust moderne (Edition 2024+, `rustc 1.96+`)** :
  - Utiliser les dernières versions stables des dépendances (`cpal`, `eframe`/`egui`, `wasmtime`, `rtrb`, `notify`).
  - Zéro API dépréciée, zéro warning toléré (`cargo clippy -- -D warnings`), formatage strict (`cargo fmt --check`).
  - Syntaxe Edition 2024 (`#[unsafe(no_mangle)]`, `let` chains si pertinent, éviter les mots-clés réservés comme `gen`).
- **Sûreté temps réel (RT-Safety)** dans `levigilant-engine/src/realtime.rs` et dans tout `lv_process` WASM :
  - **Zéro allocation** (`Vec::push`, `Box::new`, `String`, `format!`).
  - **Zéro verrou** (`Mutex`, `RwLock`, `Condvar`).
  - **Zéro I/O** (disque, réseau, `println!`).
  - **Zéro `drop` d'instance WASM** sur le thread audio : toute ancienne instance est renvoyée au thread non-RT via `trash_tx` (`rtrb`).
- **Contrat ABI (`levigilant-abi`)** :
  - Toujours `#![no_std]`.
  - Tout changement cassant d'ABI incrémente `ABI_VERSION`.
- **Bus de contrôle unifié (`levigilant-control`)** :
  - UI, futurs agents MCP et futures surfaces matérielles (MIDI / **M-VAVE FM-1**) émettent tous des `ControlCommand` et lisent `SurfaceFeedback`. Ne jamais court-circuiter ce bus pour un contrôleur particulier.

---

## 3. Commandes de vérification rapide

```bash
# 1. Compiler le(s) module(s) WASM
cargo build -p osc-sine --target wasm32-unknown-unknown --release

# 2. Exécuter tous les tests unitaires + test d'intégration hot-reload WASM (hors-ligne)
cargo test --workspace --exclude osc-sine --no-default-features

# 3. Vérifier le binaire complet (avec audio si libasound2-dev est installé)
cargo check --workspace --exclude osc-sine

# 4. Qualité & lint
cargo fmt --all -- --check
cargo clippy --workspace --exclude osc-sine --no-default-features -- -D warnings
```

---

## 4. Checklist pour ajouter un nouveau module WASM

1. Créer `modules/<nom>/` (`crate-type = ["cdylib"]`, `#![no_std]`, dépendance `levigilant-abi`).
2. Exporter `lv_abi_version`, `lv_init`, `lv_set_param`, `lv_input_ptr`, `lv_output_ptr`, `lv_process` (voir [docs/WASM_MODULE_SPEC.md](docs/WASM_MODULE_SPEC.md)).
3. Ajouter le crate dans `members` du `Cargo.toml` racine.
4. Compiler vers `wasm32-unknown-unknown --release` et ajouter un test hors-ligne dans `levigilant-engine` vérifiant :
   - chargement sans erreur + ABI valide,
   - absence de `NaN`/`Inf` et amplitude bornée `[-1.0, 1.0]`,
   - hot-reload sans clic.
