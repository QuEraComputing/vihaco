use vihaco::composite;

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

struct Calibration;

fn decode(section: &vihaco::bytecode::Section<'_>) {
    let _ = section.load_with_extra::<Machine, Calibration>();
}

fn main() {}
