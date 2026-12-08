// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend author code. Dispatches a program and drives whichever route its Step selects.

pub(crate) mod device;
mod scheduler;
pub(crate) mod simulator;

use std::{cell::Cell, ops::ControlFlow, rc::Rc};

use vihaco_abi::{Type, Value};
use vihaco_module::module::LocalModule;
use vihaco_runtime::{
    Dispatch, HasProgram,
    eyre::{Result, eyre},
    route::{FuturePath, Route},
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, execution_state};

use device::Device;
use scheduler::Scheduler;
use simulator::{GateBinding, Policy, TimingProfile};

pub(crate) struct Backend<T> {
    now: Rc<Cell<u64>>,
    device: Rc<Device>,
    timing: T,
    scheduler: Scheduler,
}

pub(crate) struct ProgramContext<'a, I, T> {
    pub(crate) backend: &'a Backend<T>,
    pub(crate) module: &'a LocalModule<I, Value, Type>,
}

impl<T: TimingProfile> Backend<T> {
    pub(crate) fn new(timing: T, device_delay: u64) -> Self {
        let now = Rc::new(Cell::new(0));
        Self {
            device: Rc::new(Device::new(now.clone(), device_delay)),
            now,
            timing,
            scheduler: Scheduler::default(),
        }
    }

    pub(crate) fn device(&self) -> &Rc<Device> {
        &self.device
    }

    pub(crate) fn tick(&self) -> u64 {
        self.now.get()
    }

    pub(crate) fn execute<M, I>(&self, loaded: &mut Loadable<Image<I>, M>) -> Result<()>
    where
        M: HasProgram<Program = ExecutionState>,
        for<'a> M: Dispatch<ProgramContext<'a, I, T>, Instruction = I>,
    {
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        let context = ProgramContext {
            backend: self,
            module: &image.module,
        };
        execution_state::run(
            machine,
            |_| Ok(()),
            |machine, ()| {
                execution_state::execute_instruction_with_context(
                    &image.module,
                    machine,
                    None,
                    &context,
                )?;
                Ok(ControlFlow::Continue(()))
            },
        )
    }

    pub(crate) fn run_route<M, I, C: ?Sized, P: FuturePath<M, I, C>>(
        &self,
        route: Route<I, P, M, C>,
        machine: &mut M,
        instruction: &I,
        hook_context: &C,
    ) -> Result<P::Output> {
        match GateBinding::<P, T>::PLAN.count() {
            0 => self.scheduler.drive(
                route.run_future(machine, instruction, hook_context, &()),
                || self.advance_device(),
            )?,
            1 => self.run_timed::<1, _, _, _, _>(route, machine, instruction, hook_context),
            2 => self.run_timed::<2, _, _, _, _>(route, machine, instruction, hook_context),
            _ => unreachable!("the profile has at most two selectors"),
        }
    }

    fn advance_device(&self) -> Result<()> {
        let tick = self
            .device
            .next_tick()
            .ok_or_else(|| eyre!("parked route has no scheduled event"))?;
        self.now.set(tick);
        self.device.tick(tick);
        Ok(())
    }

    fn run_timed<const N: usize, M, I, C: ?Sized, P: FuturePath<M, I, C>>(
        &self,
        route: Route<I, P, M, C>,
        machine: &mut M,
        instruction: &I,
        hook_context: &C,
    ) -> Result<P::Output> {
        let policy = Policy::<P, T, N>::new(&self.now, &self.timing);
        self.scheduler.drive(
            route.run_future(machine, instruction, hook_context, &policy),
            || policy.advance(&self.device),
        )?
    }
}
