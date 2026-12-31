use vihaco_runtime::{component, dialect, with_inventory};
#[dialect] mod arithmetic { #[instruction] pub struct Add(pub i64); }
#[component] #[instructions { arithmetic }] struct Cpu;
impl<I> vihaco_runtime::Execute<I> for Cpu {
    type Message=(); type Effect=(); type Error=std::convert::Infallible;
    fn execute(&mut self, _: &I, _:()) -> Result<(),Self::Error> { Ok(()) }
}
#[component] #[instructions { arithmetic }] struct Other;
impl<I> vihaco_runtime::Execute<I> for Other {
    type Message=(); type Effect=(); type Error=std::convert::Infallible;
    fn execute(&mut self, _: &I, _:()) -> Result<(),Self::Error> { Ok(()) }
}
type Alias = Cpu;
pub use __vihaco_fields_Cpu as __vihaco_fields_Alias;
pub use __vihaco_inventory_Other as __vihaco_inventory_Alias;
macro_rules! consume { ($($tt:tt)*) => {}; }
with_inventory!(Alias => consume);
fn main() {}
