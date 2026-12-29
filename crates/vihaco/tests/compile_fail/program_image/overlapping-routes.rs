use vihaco::{composite, route_builder::BuildRoutes};

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

fn main() {
    let routes = Machine::routes().add_context::<()>();
    let key = || machine_routes::execution::program::Halt;
    let _ = routes.handle_sync(key(), |_,_,_| Ok(())).handle_sync(key(), |_,_,_| Ok(()));
}
