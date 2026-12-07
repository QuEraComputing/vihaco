// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#[rt::dialect]
pub mod arithmetic {
    use std::primitive::i64 as Signed;
    /// Add an integer operand.
    #[instruction]
    #[pattern = "'add $0:Signed"]
    pub struct Add(pub i64);

    #[instruction]
    pub struct Halt;
}

pub use arithmetic as exported;

impl<C: ?Sized> rt::Lower<C> for arithmetic::Add<rt::Syntax> {
    type Runtime = arithmetic::Add;
    fn lower(self, _: &mut C) -> rt::eyre::Result<Self::Runtime> {
        Ok(arithmetic::Add(self.0))
    }
}

#[rt::component]
#[instructions { crate::arithmetic }]
pub struct Cpu;

impl<I> rt::Execute<I> for Cpu {
    type Message = ();

    type Effect = ();

    type Error = std::convert::Infallible;

    fn execute(&mut self, _: &I, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

#[rt::composite]
pub struct Machine {
    #[allow(dead_code)]
    #[device(42, alias = "host")]
    pub cpu: Cpu,
}

mod pattern_machine {
    #[rt::composite]
    pub struct PatternMachine {
        #[device(0)]
        cpu: crate::Cpu,
    }
}

pub use pattern_machine::PatternMachine;

#[rt::dialect]
mod private_control {
    #[instruction]
    pub struct Stop;
}

pub use private_control::Stop as PrivateStop;

#[rt::component]
#[instructions { private_control }]
pub struct PrivateDevice;

impl rt::Execute<PrivateStop> for PrivateDevice {
    type Message = (); type Effect = (); type Error = std::convert::Infallible;

    fn execute(&mut self, _: &PrivateStop, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

impl<I> rt::Step<rt::field!(Machine::cpu), I> for Machine
where Cpu: rt::Execute<I, Message = (), Error = std::convert::Infallible> {
    fn step(&mut self, instruction: &I, _: &()) -> rt::eyre::Result<()> { rt::Execute::execute(&mut self.cpu, instruction, ())?; Ok(()) }
}

#[rt::composite]
pub struct Encapsulated {
    #[device(5, alias = "host")]
    first: Cpu,
    #[device(6)]
    second: Cpu,
    hits: Vec<i64>,
}

impl Encapsulated {
    pub fn new() -> Self {
        Self { first: Cpu, second: Cpu, hits: Vec::new() }
    }

    pub fn hits(&self) -> &[i64] { &self.hits }
}

impl Default for Encapsulated {
    fn default() -> Self { Self::new() }
}

impl<I> rt::Step<rt::field!(Encapsulated::first), I, i64> for Encapsulated
where Cpu: rt::Execute<I, Message = (), Error = std::convert::Infallible> {
    fn step(&mut self, instruction: &I, context: &i64) -> rt::eyre::Result<()> {
        rt::Execute::execute(&mut self.first, instruction, ())?;
        self.hits.push(*context);
        Ok(())
    }
}

impl<I> rt::Step<rt::field!(Encapsulated::second), I, i64> for Encapsulated
where Cpu: rt::Execute<I, Message = (), Error = std::convert::Infallible> {
    fn step(&mut self, instruction: &I, context: &i64) -> rt::eyre::Result<()> {
        rt::Execute::execute(&mut self.second, instruction, ())?;
        self.hits.push(-*context);
        Ok(())
    }
}
