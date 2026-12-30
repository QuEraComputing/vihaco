use vihaco::{Execute, component, composite, dialect};

#[dialect]
pub mod pulses {
    #[instruction]
    pub struct Delay(pub u32);
}

#[component]
#[instructions { pulses }]
struct Port;

impl Execute<pulses::Delay> for Port {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;
    fn execute(&mut self, _: &pulses::Delay, _: ()) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[composite]
struct Machine {
    #[device(0)]
    port: Port,
}

fn decode(section: &vihaco::bytecode::Section<'_>) {
    let _ = section.load::<Machine>();
}

fn main() {}
