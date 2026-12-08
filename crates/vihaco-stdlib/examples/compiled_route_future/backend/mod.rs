// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend author code. Dispatches a program and drives whichever route its Step selects.

pub(crate) mod device;
pub(crate) mod simulator;

use std::{ops::ControlFlow, rc::Rc};

use vihaco_abi::{Type, Value};
use vihaco_module::module::LocalModule;
use vihaco_runtime::{
    Dispatch, HasProgram,
    eyre::{Result, eyre},
    route::{FuturePath, Route, RoutePolicy},
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, execution_state};

use crate::{clock::Clock, scheduler::Scheduler};
use device::Device;

pub(crate) struct Backend<T> {
    clock: Rc<Clock>,
    device: Rc<Device>,
    policy: T,
    scheduler: Scheduler,
}

pub(crate) struct ProgramContext<'a, I, T> {
    pub(crate) backend: &'a Backend<T>,
    pub(crate) module: &'a LocalModule<I, Value, Type>,
}

impl<T: RoutePolicy> Backend<T> {
    pub(crate) fn new(device_delay: u64, policy: impl FnOnce(Rc<Clock>) -> T) -> Self {
        let clock = Rc::new(Clock::default());
        Self {
            device: Rc::new(Device::new(clock.clone(), device_delay)),
            policy: policy(clock.clone()),
            clock,
            scheduler: Scheduler::default(),
        }
    }

    pub(crate) fn device(&self) -> &Rc<Device> {
        &self.device
    }

    pub(crate) fn tick(&self) -> u64 {
        self.clock.now()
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
        self.scheduler.drive(
            route.run_future(machine, instruction, hook_context, &self.policy),
            || {
                let tick = self
                    .clock
                    .next_deadline()
                    .ok_or_else(|| eyre!("parked route has no scheduled event"))?;
                self.clock.advance_to(tick);
                Ok(())
            },
        )?
    }
}
