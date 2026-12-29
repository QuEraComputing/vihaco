use vihaco::{composite, route_builder::BuildRoutes};

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

fn main() {
    let routes = Machine::routes().add_context::<()>();
    let _ = routes.finish();
}
