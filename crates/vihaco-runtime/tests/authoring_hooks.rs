// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

use std::task::{Context, Poll, Waker};
use std::{cell::Cell, future::poll_fn};
use vihaco_runtime::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncHandleEffect, AsyncReusableMessageRecipe, Field,
    HandleEffect, composite, field,
};

struct Capture<'a>(&'a str);
struct Input<'a>(i32, &'a str);
struct Reading<'a>(i32, &'a str);

#[derive(Default)]
struct Recorder(i32);

impl Apply<Reading<'_>> for Recorder {
    type Effect = i32;
    type Error = eyre::Report;

    fn apply(&mut self, reading: Reading<'_>) -> eyre::Result<i32> {
        let prev = self.0;
        self.0 = reading.0;
        eyre::ensure!(reading.0 >= 0, "negative reading");
        Ok(prev)
    }
}

impl<'a> AsyncApply<Reading<'a>> for Recorder {
    type Effect = (i32, &'a str);
    type Error = eyre::Report;

    async fn apply(&mut self, reading: Reading<'a>) -> eyre::Result<Self::Effect> {
        suspend_once().await;
        let label = reading.1;
        Ok((Apply::apply(self, reading)?, label))
    }
}

#[composite]
#[derive(Default)]
struct Machine {
    source: i32,
    records: Recorder,
}

type Source = field!(Machine::source);
type Records = field!(Machine::records);

impl<'a, Parent: Field<Source, Child = i32>>
    AsyncReusableMessageRecipe<Parent, Source, Capture<'a>, i32> for Input<'a>
{
    type Error = eyre::Report;

    async fn prepare(
        parent: &mut Parent,
        capture: &Capture<'a>,
        offset: &i32,
    ) -> eyre::Result<Self> {
        suspend_once().await;
        Ok(Self(*parent.get() + offset, capture.0))
    }
}

impl<'a> AsyncBuildMessage<Source, Capture<'a>, i32> for Machine {
    type Message = Input<'a>;
    type Error = eyre::Report;

    async fn build_message(
        &mut self,
        instruction: &Capture<'a>,
        offset: &i32,
    ) -> eyre::Result<Self::Message> {
        Input::prepare(self, instruction, offset).await
    }
}

impl HandleEffect<Source, Records, Reading<'_>> for Machine {
    type Effect = i32;

    fn handle_effect(&mut self, effect: Reading<'_>, _: &()) -> eyre::Result<i32> {
        self.source += 1;
        Apply::apply(&mut self.records, effect)
    }
}

impl<'a> AsyncHandleEffect<Source, Records, Reading<'a>, i32> for Machine {
    type Effect = (i32, &'a str);

    async fn handle_effect(
        &mut self,
        effect: Reading<'a>,
        increment: &i32,
    ) -> eyre::Result<Self::Effect> {
        let result = AsyncApply::apply(&mut self.records, effect).await;
        self.source += increment;
        result
    }
}

async fn suspend_once() {
    let parked = Cell::new(false);
    poll_fn(|task| {
        if parked.replace(true) {
            Poll::Ready(())
        } else {
            task.waker().wake_by_ref();
            Poll::Pending
        }
    })
    .await;
}

fn complete_after_wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut task = Context::from_waker(Waker::noop());
    assert!(future.as_mut().poll(&mut task).is_pending());
    match future.poll(&mut task) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("fixture future must complete on its second poll"),
    }
}

#[test]
fn authoring_hooks_can_borrow_across_suspension_and_preserve_effect_errors() -> eyre::Result<()> {
    let mut machine = Machine::default();
    let name = String::from("capture");
    let capture = Capture(&name);
    let offset = 7;
    let Input(message, label) = complete_after_wait(machine.build_message(&capture, &offset))?;
    assert_eq!((message, label), (7, "capture"));

    machine.source = 1;
    assert_eq!(
        HandleEffect::handle_effect(&mut machine, Reading(message, label), &())?,
        0
    );
    let increment = 1;
    let work = AsyncHandleEffect::handle_effect(&mut machine, Reading(8, label), &increment);
    assert_eq!(complete_after_wait(work)?, (message, label));
    assert_eq!(machine.source, 3);
    let work = AsyncHandleEffect::handle_effect(&mut machine, Reading(-2, label), &increment);
    assert_eq!(
        complete_after_wait(work).unwrap_err().to_string(),
        "negative reading"
    );
    assert_eq!(machine.source, 4);
    assert_eq!(machine.records.0, -2);
    Ok(())
}
