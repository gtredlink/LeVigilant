use levigilant_engine::{EngineConfig, engine_banner};
use levigilant_kernel::KernelState;
use levigilant_ui::describe_ui;

fn main() {
    let engine_cfg = EngineConfig::default();
    let kernel = KernelState::default();

    println!("{}", engine_banner(engine_cfg));
    println!("{}", describe_ui(&kernel));
}
