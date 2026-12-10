use vihaco::{composite, instruction_routes};

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

instruction_routes! { for Machine { context = (); } }

fn main() {}
