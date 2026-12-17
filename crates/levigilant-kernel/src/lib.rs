//! Kernel d'orchestration musicale de LeVigilant :
//! horloge maître, sections, macros sémantiques globales et morphing de scènes.

/// Les 4 macros sémantiques globales par défaut.
#[derive(Copy, Clone, Debug)]
pub struct GlobalMacros {
    pub energy: f32,
    pub density: f32,
    pub tension: f32,
    pub morph: f32,
}

impl Default for GlobalMacros {
    fn default() -> Self {
        Self {
            energy: 0.5,
            density: 0.5,
            tension: 0.25,
            morph: 0.0,
        }
    }
}

/// État haut niveau du Kernel.
#[derive(Clone, Debug)]
pub struct KernelState {
    pub bpm: f32,
    pub playing: bool,
    pub active_section: String,
    pub macros: GlobalMacros,
}

impl Default for KernelState {
    fn default() -> Self {
        Self {
            bpm: 124.0,
            playing: false,
            active_section: "INIT".to_string(),
            macros: GlobalMacros::default(),
        }
    }
}
