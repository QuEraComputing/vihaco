// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

#[rt::dialect]
mod local {
    #[instruction]
    pub struct Halt;
}

#[rt::component]
#[instructions { local }]
struct Cpu;

impl rt::Execute<local::Halt> for Cpu {
    type Message = (); type Effect = (); type Error = std::convert::Infallible;

    fn execute(&mut self, _: &local::Halt, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

#[test]
fn cross_crate_dialects_share_the_runtime_contract() {
    use rt::{Parse, chumsky::Parser};
    assert!(local::Halt::parser().parse("halt").has_output());
    rt::__private::require_available::<Cpu, local::Halt>();
    assert_eq!(
        <producer::exported::Add as rt::__private::InstructionSpec>::MNEMONIC,
        "add"
    );
}

#[rt::composite]
struct Machine {
    #[device(7, alias = "host")]
    r#type: Cpu,
}

type MachineAlias = Machine;

#[test]
fn composite_preserves_actual_child_and_source_identity() {
    fn same<T>(_: std::marker::PhantomData<T>, _: std::marker::PhantomData<T>) {}
    same(
        std::marker::PhantomData::<<MachineAlias as rt::Field<rt::field!(Machine::r#type)>>::Child>,
        std::marker::PhantomData::<Cpu>,
    );
    assert_eq!(<MachineAlias as rt::Field<rt::field!(Machine::r#type)>>::SOURCE, ["type", "host"]);
    let rows: Vec<_> = rt::__private::capabilities::<MachineAlias>().collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row.target == ["type"]));
}

impl<I> rt::Step<rt::field!(Machine::r#type), I> for Machine
where Cpu: rt::Execute<I, Message = (), Error = std::convert::Infallible> {
    fn step(&mut self, instruction: &I, _: &()) -> rt::eyre::Result<()> { rt::Execute::execute(&mut self.r#type, instruction, ())?; Ok(()) }
}

// The renamed runtime is the only framework dependency. In particular this
// crate has no direct dependency on eyre.
#[derive(rt::Message)]
struct Recorded<T>(T)
where
    T: 'static;

struct Recorder<T>(Option<T>);

#[rt::observe(Recorded<T>)]
impl<T> Recorder<T>
where
    T: Clone + 'static,
{
    fn observe_recorded(&mut self, value: &Recorded<T>) -> rt::eyre::Result<rt::Effects<()>> {
        self.0 = Some(value.0.clone());
        Ok(rt::Effects::none())
    }
}

#[test]
fn generic_observer_and_message_keep_their_bounds() {
    fn assert_message<M: rt::Message>() {}
    assert_message::<Recorded<String>>();

    let mut recorder = Recorder(None);
    let value = Recorded(String::from("recorded"));
    let _ = rt::Observe::observe(&mut recorder, &value).unwrap();
    assert_eq!(recorder.0, Some(value.0));
}
