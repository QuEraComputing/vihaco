// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, rc::Rc};

use eyre::{Result, eyre};

use crate::{
    __private::{Capabilities, Description, HasInventory},
    Apply, AsyncExecute, Component, Execute,
};

/// An owner-local device slot for borrowed [`AsyncExecute`] operations.
///
/// A pending invocation leases the device. Completion, failure, and dropping
/// the pending invocation all restore it to this slot. A composite can
/// declare it as a device through a type alias with the wrapped component's
/// field and inventory companion modules, as in the stdlib
/// `resumable_acquisition` example.
pub struct AsyncSlot<D>(Rc<RefCell<Option<D>>>);

impl<D: Default> Default for AsyncSlot<D> {
    fn default() -> Self {
        Self::new(D::default())
    }
}

impl<D> AsyncSlot<D> {
    /// Installs a device in an available slot.
    pub fn new(device: D) -> Self {
        Self(Rc::new(RefCell::new(Some(device))))
    }

    /// Reads the device while it is available.
    pub fn inspect<R>(&self, read: impl FnOnce(&D) -> R) -> Option<R> {
        self.0.borrow().as_ref().map(read)
    }

    pub(super) fn lease(&self) -> Result<Lease<D>> {
        let device = self
            .0
            .try_borrow_mut()?
            .take()
            .ok_or_else(|| eyre!("device already leased"))?;
        Ok(Lease {
            slot: Rc::clone(&self.0),
            device: Some(device),
        })
    }

    /// Applies an effect to the device while it is available.
    ///
    /// # Errors
    ///
    /// Returns an error if the slot is leased or the device rejects the effect.
    pub fn apply<E>(&mut self, effect: E) -> Result<D::Effect>
    where
        D: Apply<E, Error: Into<eyre::Report>>,
    {
        self.with_device(|device| device.apply(effect))?
            .map_err(Into::into)
    }

    fn with_device<R>(&mut self, call: impl FnOnce(&mut D) -> R) -> Result<R> {
        let mut slot = self.0.try_borrow_mut()?;
        let device = slot.as_mut().ok_or_else(|| eyre!("device still leased"))?;
        Ok(call(device))
    }
}

impl<D: Component> Component for AsyncSlot<D> {}

impl<D: HasInventory> HasInventory for AsyncSlot<D> {
    type Provider = D::Provider;
}

impl<D: Capabilities> Capabilities for AsyncSlot<D> {
    const DESCRIPTION: &'static Description = D::DESCRIPTION;
}

impl<D, I> Execute<I> for AsyncSlot<D>
where
    D: Execute<I, Error: Into<eyre::Report>>,
{
    type Message = D::Message;
    type Effect = D::Effect;
    type Error = eyre::Report;

    fn execute(&mut self, instruction: &I, message: Self::Message) -> Result<Self::Effect> {
        self.with_device(|device| device.execute(instruction, message))?
            .map_err(Into::into)
    }
}

impl<D, I> AsyncExecute<I> for AsyncSlot<D>
where
    D: AsyncExecute<I, Error: Into<eyre::Report>>,
{
    type Message = D::Message;
    type Effect = D::Effect;
    type Error = eyre::Report;

    async fn execute(&mut self, instruction: &I, message: Self::Message) -> Result<Self::Effect> {
        let mut lease = self.lease()?;
        lease
            .device_mut()
            .execute(instruction, message)
            .await
            .map_err(Into::into)
    }
}

pub(super) struct Lease<D> {
    slot: Rc<RefCell<Option<D>>>,
    device: Option<D>,
}

impl<D> Lease<D> {
    pub(super) fn device_mut(&mut self) -> &mut D {
        self.device.as_mut().expect("live lease owns its device")
    }
}

impl<D> Drop for Lease<D> {
    fn drop(&mut self) {
        *self.slot.borrow_mut() = self.device.take();
    }
}
