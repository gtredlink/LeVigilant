use anyhow::{Context, Result, bail};
use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, MAX_PARAMS};
use wasmtime::{Engine, Instance, Memory, Module, Store, TypedFunc};

/// Instance WASM pré-compilée et prête pour le thread audio temps réel.
///
/// Toutes les validations (ABI, exports, pointeurs mémoire) sont faites à la création
/// sur le thread de fond, jamais sur le thread audio.
pub struct WasmNode {
    store: Store<()>,
    _instance: Instance,
    memory: Memory,
    fn_set_param: TypedFunc<(u32, f32), ()>,
    fn_process: TypedFunc<(u32, u64, f32), ()>,
    _input_ptr: usize,
    output_ptr: usize,
    generation: u64,
}

impl WasmNode {
    /// Compile, valide l'ABI et initialise un module WASM hors thread temps réel.
    pub fn from_bytes(
        engine: &Engine,
        wasm_bytes: &[u8],
        sample_rate: f32,
        block_size: usize,
        initial_params: &[f32; MAX_PARAMS],
        generation: u64,
    ) -> Result<Self> {
        let module = Module::new(engine, wasm_bytes).context("compilation WASM échouée")?;
        let mut store = Store::new(engine, ());
        let instance =
            Instance::new(&mut store, &module, &[]).context("instanciation WASM échouée")?;

        let memory = instance
            .get_memory(&mut store, "memory")
            .context("export mémoire linéaire 'memory' manquant")?;

        let fn_abi_version = instance
            .get_typed_func::<(), u32>(&mut store, "lv_abi_version")
            .context("export 'lv_abi_version' manquant")?;
        let version = fn_abi_version.call(&mut store, ())?;
        if version != ABI_VERSION {
            bail!(
                "version ABI incompatible : module v{}, host v{}",
                version,
                ABI_VERSION
            );
        }

        let fn_init = instance
            .get_typed_func::<(f32, u32), ()>(&mut store, "lv_init")
            .context("export 'lv_init' manquant")?;
        let fn_set_param = instance
            .get_typed_func::<(u32, f32), ()>(&mut store, "lv_set_param")
            .context("export 'lv_set_param' manquant")?;
        let fn_input_ptr = instance
            .get_typed_func::<(), u32>(&mut store, "lv_input_ptr")
            .context("export 'lv_input_ptr' manquant")?;
        let fn_output_ptr = instance
            .get_typed_func::<(), u32>(&mut store, "lv_output_ptr")
            .context("export 'lv_output_ptr' manquant")?;
        let fn_process = instance
            .get_typed_func::<(u32, u64, f32), ()>(&mut store, "lv_process")
            .context("export 'lv_process' manquant")?;

        fn_init.call(&mut store, (sample_rate, block_size as u32))?;

        let input_ptr = fn_input_ptr.call(&mut store, ())? as usize;
        let output_ptr = fn_output_ptr.call(&mut store, ())? as usize;

        let mem_len = memory.data_size(&store);
        let needed_bytes = DEFAULT_BLOCK_SIZE * core::mem::size_of::<f32>();
        if output_ptr + needed_bytes > mem_len || input_ptr + needed_bytes > mem_len {
            bail!(
                "pointeurs E/S hors limites mémoire WASM (mem={} B, in={}, out={})",
                mem_len,
                input_ptr,
                output_ptr
            );
        }

        for (idx, &val) in initial_params.iter().enumerate() {
            let _ = fn_set_param.call(&mut store, (idx as u32, val));
        }

        Ok(Self {
            store,
            _instance: instance,
            memory,
            fn_set_param,
            fn_process,
            _input_ptr: input_ptr,
            output_ptr,
            generation,
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Met à jour un paramètre normalisé [0.0..1.0]. RT-safe (zéro allocation).
    #[inline]
    pub fn set_param(&mut self, index: u32, value: f32) {
        let _ = self.fn_set_param.call(&mut self.store, (index, value));
    }

    /// Exécute un bloc DSP et copie la sortie dans `out`. RT-safe (zéro allocation).
    #[inline]
    pub fn process_block(&mut self, out: &mut [f32], sample_pos: u64, bpm: f32) {
        let n = out.len().min(DEFAULT_BLOCK_SIZE);
        if self
            .fn_process
            .call(&mut self.store, (n as u32, sample_pos, bpm))
            .is_err()
        {
            out[..n].fill(0.0);
            return;
        }

        let data = self.memory.data(&self.store);
        let byte_len = n * 4;
        if self.output_ptr + byte_len <= data.len() {
            let bytes = &data[self.output_ptr..self.output_ptr + byte_len];
            for (i, chunk) in bytes.chunks_exact(4).enumerate() {
                out[i] = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
        } else {
            out[..n].fill(0.0);
        }
    }
}
