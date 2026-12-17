#![no_std]

//! Contrat C-ABI v2 partagé entre le host LeVigilant et les modules DSP WASM.
//!
//! Layout mémoire linéaire planaire (zéro allocation) :
//! - `lv_input_ptr()`  pointe vers `[f32; MAX_CHANNELS * DEFAULT_BLOCK_SIZE]`
//! - `lv_output_ptr()` pointe vers `[f32; MAX_CHANNELS * DEFAULT_BLOCK_SIZE]`
//! - Le canal `c` (`0..MAX_CHANNELS`) occupe l'intervalle `[c * DEFAULT_BLOCK_SIZE .. (c + 1) * DEFAULT_BLOCK_SIZE]`.

/// Version courante de l'ABI LeVigilant (v2 : 4 canaux planaires E/S Audio/CV/Gate).
pub const ABI_VERSION: u32 = 2;

/// Taille de bloc audio par défaut (en samples par canal).
pub const DEFAULT_BLOCK_SIZE: usize = 128;

/// Nombre de canaux planaires E/S par module WASM (Audio, CV ou Gate).
pub const MAX_CHANNELS: usize = 4;

/// Taille totale d'un buffer planaire E/S en nombre de `f32`.
pub const IO_BUFFER_FLOATS: usize = MAX_CHANNELS * DEFAULT_BLOCK_SIZE;

/// Nombre maximal de paramètres normalisés [0.0..1.0] par module.
pub const MAX_PARAMS: usize = 16;

/// Nombre maximal de nœuds simultanés dans le graphe RT.
pub const MAX_NODES: usize = 8;

/// Type de signal transporté par un câble du graphe.
#[repr(u32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum SignalKind {
    Audio = 0,
    Cv = 1,
    Gate = 2,
}

/// Catégorie fonctionnelle d'un module.
#[repr(u32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ModuleCategory {
    Generator = 0,
    Sequencer = 1,
    Effect = 2,
    Control = 3,
}

/// État de transport transmis au module à chaque bloc.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct TransportState {
    pub sample_pos: u64,
    pub sample_rate: f32,
    pub bpm: f32,
    pub playing: u32,
}
