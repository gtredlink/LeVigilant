# Spécification des Modules WASM (`levigilant-abi` v1)

Ce document décrit le contrat exact que doit respecter tout module DSP, séquenceur ou générateur WebAssembly destiné à **LeVigilant** — qu'il soit écrit par un humain ou généré par un agent IA.

---

## 1. Objectif & Contraintes RT

Un module LeVigilant est un binaire `wasm32-unknown-unknown` (`crate-type = ["cdylib"]`), idéalement `#![no_std]` et **sans allocateur dynamique**.

Règles strictes :
- **Zéro allocation** dans `lv_process` et `lv_set_param`.
- **Buffers statiques fixes** en mémoire linéaire WASM (`[f32; DEFAULT_BLOCK_SIZE]`).
- **Bornage systématique** : ne jamais dépasser `DEFAULT_BLOCK_SIZE` (`128` samples) et garder les sorties audio dans `[-1.0, 1.0]`.
- **Pas de panique** : utiliser `.clamp(...)`, `.min(...)`, et des opérations saturantes.

---

## 2. Exports C-ABI obligatoires (v1)

Tout module valide doit exporter sa mémoire linéaire `"memory"` ainsi que ces 6 fonctions :

| Export | Signature | Rôle |
| --- | --- | --- |
| `lv_abi_version` | `() -> u32` | Doit retourner `levigilant_abi::ABI_VERSION` (`1`). Vérifié avant instanciation. |
| `lv_init` | `(sample_rate: f32, block_size: u32)` | Initialise l'état interne statique. Appelé hors thread audio. |
| `lv_set_param` | `(index: u32, value: f32)` | Reçoit un paramètre normalisé `value ∈ [0.0, 1.0]` (`index ∈ 0..15`). |
| `lv_input_ptr` | `() -> *mut f32` | Adresse du buffer d'entrée `f32` (`DEFAULT_BLOCK_SIZE` éléments). |
| `lv_output_ptr` | `() -> *const f32` | Adresse du buffer de sortie `f32` (`DEFAULT_BLOCK_SIZE` éléments). |
| `lv_process` | `(block_size: u32, sample_pos: u64, bpm: f32)` | Traite `block_size` samples depuis `lv_input_ptr()` vers `lv_output_ptr()`. |

---

## 3. Convention des paramètres (`0..15`)

- **Slots `0..3`** : paramètres directs du module (mappés aux encodeurs `E1..E4` sur la page contrôle).
- **Slots `4..7`** : macros globales du Kernel (`ENERGY`, `DENSITY`, `TENSION`, `MORPH`, mappées sur `E5..E8`). Un module peut choisir d'y réagir ou de les ignorer.
- **Slots `8..15`** : réservés aux paramètres étendus / modulations internes.

---

## 4. Cycle de vie Hot-Reload (sans clic)

1. Tu (ou un agent) modifies le source d'un module dans `modules/<nom>/src/lib.rs`.
2. Tu compiles :
   ```bash
   cargo build -p osc-sine --target wasm32-unknown-unknown --release
   ```
3. Le watcher `notify` de LeVigilant détecte la mise à jour du `.wasm` (avec anti-rebond de 90 ms).
4. Le `HotReloadCoordinator` compile/instancie la nouvelle version **hors thread audio**, vérifie `lv_abi_version()`, appelle `lv_init()` et restaure les paramètres courants.
5. La nouvelle instance est poussée dans le ring buffer lock-free `rtrb`.
6. Le thread audio effectue un **crossfade linéaire sur 256 samples (~5.3 ms à 48 kHz)** entre l'ancienne et la nouvelle instance, puis renvoie l'ancienne dans `trash_rx` pour libération hors-RT.

---

## 5. Exemple de référence

Voir [modules/osc-sine/src/lib.rs](../modules/osc-sine/src/lib.rs) : oscillateur sinusoïdal `#![no_std]` complet compilant en **< 1 Ko**.
