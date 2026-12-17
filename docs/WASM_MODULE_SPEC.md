# Spécification des Modules WASM (`levigilant-abi` v2)

Ce document décrit le contrat exact que doit respecter tout module DSP, séquenceur ou générateur WebAssembly destiné à **LeVigilant** — qu'il soit écrit par un humain ou généré par un agent IA.

---

## 1. Objectif & Contraintes RT

Un module LeVigilant est un binaire `wasm32-unknown-unknown` (`crate-type = ["cdylib"]`), idéalement `#![no_std]` et **sans allocateur dynamique**.

Règles strictes :
- **Zéro allocation** dans `lv_process` et `lv_set_param`.
- **Buffers planaires statiques fixes** en mémoire linéaire WASM : `[f32; IO_BUFFER_FLOATS]` (`4 canaux × 128 samples = 512 f32`).
- **Bornage systématique** : ne jamais dépasser `DEFAULT_BLOCK_SIZE` (`128`), éviter tout `NaN`/`Inf`, et garder les sorties audio dans `[-1.0, 1.0]`.

---

## 2. Layout mémoire planaire (ABI v2)

Les 4 canaux planaires (`MAX_CHANNELS = 4`) transportent librement Audio, CV ou Gate :
- Canal `0` : `[0 .. 128]`
- Canal `1` : `[128 .. 256]`
- Canal `2` : `[256 .. 384]`
- Canal `3` : `[384 .. 512]`

### Exports C-ABI obligatoires (v2)

| Export | Signature | Rôle |
| --- | --- | --- |
| `lv_abi_version` | `() -> u32` | Doit retourner `levigilant_abi::ABI_VERSION` (`2`). Vérifié avant instanciation. |
| `lv_init` | `(sample_rate: f32, block_size: u32)` | Initialise l'état interne statique. Appelé hors thread audio. |
| `lv_set_param` | `(index: u32, value: f32)` | Reçoit un paramètre normalisé `value ∈ [0.0, 1.0]` (`index ∈ 0..15`). |
| `lv_input_ptr` | `() -> *mut f32` | Adresse du buffer planaire d'entrée (`512 × f32`). |
| `lv_output_ptr` | `() -> *const f32` | Adresse du buffer planaire de sortie (`512 × f32`). |
| `lv_process` | `(block_size: u32, sample_pos: u64, bpm: f32)` | Lit `lv_input_ptr()` et écrit `lv_output_ptr()` sur `block_size` samples. |

---

## 3. Convention des paramètres (`0..15`)

- **Slots `0..3`** : paramètres directs du module (mappés aux encodeurs `E1..E4` sur sa page contrôle).
- **Slots `4..7`** : macros globales du Kernel diffusées à tous les nœuds (`ENERGY`, `DENSITY`, `TENSION`, `MORPH`, mappées sur `E5..E8`).
- **Slots `8..15`** : réservés aux paramètres étendus / modulations futures.

---

## 4. Modules de référence inclus

| Module | Rôle | Entrées | Sorties |
| --- | --- | --- | --- |
| [clock-logic](../modules/clock-logic/src/lib.rs) | Compteur binaire & portes logiques | — | `ch0` Gate, `ch1` Pitch CV, `ch2` Accent CV, `ch3` XOR Gate |
| [fm-voice](../modules/fm-voice/src/lib.rs) | Synthé FM 2 opérateurs | `ch0` Gate, `ch1` Pitch CV, `ch2` Accent CV | `ch0` Audio FM |
| [svf-filter](../modules/svf-filter/src/lib.rs) | Filtre SVF LP/BP/HP + drive | `ch0` Audio, `ch1` Mod CV | `ch0` Audio filtré |
| [osc-sine](../modules/osc-sine/src/lib.rs) | Oscillateur sinusoïdal minimal | — | `ch0` Audio |
