#![no_std]

//! Contrat C-ABI minimal partagé entre le host LeVigilant et les modules DSP WASM.

/// Version courante de l'ABI LeVigilant.
pub const ABI_VERSION: u32 = 1;

/// Taille de bloc audio par défaut (en samples par canal).
pub const DEFAULT_BLOCK_SIZE: usize = 128;

/// Nombre maximal de canaux par port E/S dans un module WASM.
pub const MAX_CHANNELS: usize = 4;

/// Nombre maximal de paramètres normalisés [0.0..1.0] par module.
pub const MAX_PARAMS: usize = 16;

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
