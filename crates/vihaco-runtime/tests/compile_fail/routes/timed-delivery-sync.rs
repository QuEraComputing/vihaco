#[path = "../../support/routes.rs"]
mod support;
#[path = "../../support/policy_route.rs"]
mod policy_route;

use policy_route::{Bus, publish};
use std::future::{Pending, Ready, pending, ready};
use vihaco_runtime::route::{Admit, SyncCompiledRouteDeclaration, Deliver};

struct Timing;
impl vihaco_runtime::route::RoutePolicy for Timing {}
impl Admit<Bus> for Timing {
    type Wait<'a> = Ready<()>;
    fn admit(&self) -> Ready<()> { ready(()) }
}
impl Deliver<Bus> for Timing {
    type Wait<'a> = Pending<()>;
    fn deliver(&self) -> Pending<()> { pending() }
}

fn main() {
    let _ = publish().bind_sync(&support::Issue, "", &Timing);
}
