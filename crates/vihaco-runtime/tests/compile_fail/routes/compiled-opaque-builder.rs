#[vihaco_runtime::route::static_route(compile)]
fn opaque() -> impl vihaco_runtime::route::RouteDeclaration<(), (), ()> {
    build_route()
}

fn main() {}
