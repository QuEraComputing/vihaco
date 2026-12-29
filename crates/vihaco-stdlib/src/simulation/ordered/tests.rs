// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::*;
use std::{cell::RefCell, future::poll_fn, pin::pin, task::Poll};

#[test]
fn replacement_parking_and_one_shot_turns() -> Result<()> {
    let sim = Simulator::default();
    let mut tasks = sim.task_set(TaskOrder::new([])?);
    let output = tasks.add_ready("output", |_: &mut (), at| Ok(at));
    let other = tasks.add_ready("worker", |_: &mut (), at| Ok(at));
    let mut driver = tasks.build();
    assert_eq!(driver.next_tick(), None);
    output.ready_at(GlobalTick(125))?;
    output.ready_at(GlobalTick(100))?;
    other.ready_at(GlobalTick(90))?;
    assert_eq!(driver.next_tick(), Some(GlobalTick(90)));
    other.ready_at(GlobalTick(150))?;
    assert_eq!(driver.next_tick(), Some(GlobalTick(100)));
    let run = |driver: &mut TaskSimulation<'_, _, (), _>| driver.step_with_context(&mut ());
    assert!(matches!(
        run(&mut driver)?,
        TaskAction::Turn {
            role: "output",
            output: GlobalTick(100),
            ..
        }
    ));
    // Rejecting a past deadline preserves an existing registration.
    assert!(other.ready_at(GlobalTick(99)).is_err());
    assert!(matches!(
        run(&mut driver)?,
        TaskAction::Turn {
            role: "worker",
            output: GlobalTick(150),
            ..
        }
    ));
    output.ready_at(GlobalTick(200))?;
    output.park();
    assert_eq!(driver.next_tick(), None);
    assert!(matches!(run(&mut driver)?, TaskAction::Idle));
    assert_eq!(sim.clock().now(), GlobalTick(150));
    other.ready_at(GlobalTick(150))?;
    assert!(matches!(
        run(&mut driver)?,
        TaskAction::Turn {
            role: "worker",
            at: GlobalTick(150),
            ..
        }
    ));
    assert!(matches!(run(&mut driver)?, TaskAction::Idle));
    Ok(())
}

#[test]
fn mixed_timer_and_controlled_task_share_precedence() -> Result<()> {
    let sim = Simulator::default();
    let clock = sim.clock();
    let mut tasks = sim.task_set(TaskOrder::new([("output", "worker")])?);
    tasks.add_future("worker", async {
        clock.sleep_until(GlobalTick(20)).await;
        Ok(())
    });
    let output = tasks.add_ready("output", |_: &mut (), _| Ok(()));
    output.ready_at(GlobalTick(20))?;
    let mut driver = tasks.build();
    assert_eq!(driver.next_tick(), Some(GlobalTick(0)));
    assert!(matches!(
        driver.step()?,
        TaskAction::Poll {
            role: "worker",
            status: TaskStatus::Parked,
            ..
        }
    ));
    assert_eq!(driver.next_tick(), Some(GlobalTick(20)));
    assert!(matches!(
        driver.step()?,
        TaskAction::Timer {
            at: GlobalTick(20),
            ..
        }
    ));
    assert_eq!(driver.next_tick(), Some(GlobalTick(20)));
    assert!(matches!(
        driver.step()?,
        TaskAction::Turn {
            role: "output",
            at: GlobalTick(20),
            ..
        }
    ));
    assert_eq!(driver.next_tick(), Some(GlobalTick(20)));
    assert!(matches!(
        driver.step()?,
        TaskAction::Poll {
            role: "worker",
            at: GlobalTick(20),
            status: TaskStatus::Finished,
            ..
        }
    ));
    assert_eq!(driver.next_tick(), None);
    Ok(())
}

#[test]
fn consumed_registration_is_not_replayed_after_an_error() -> Result<()> {
    let sim = Simulator::default();
    let mut tasks = sim.task_set(TaskOrder::new([])?);
    let handle = tasks.add_ready(0, |_: &mut (), _| -> Result<()> {
        Err(eyre::eyre!("boom"))
    });
    let mut driver = tasks.build();
    handle.ready_at(GlobalTick(0))?;
    assert_eq!(driver.step().unwrap_err().to_string(), "boom");
    assert!(matches!(driver.step()?, TaskAction::Idle));
    Ok(())
}

#[test]
fn cycle_rejected_and_transitivity_crosses_parked_roles() -> Result<()> {
    assert!(TaskOrder::new([(1, 2), (2, 1)]).is_err());
    let order = TaskOrder::new([(1, 2), (2, 3)])?;
    assert!(order.precedes(1, 3));
    assert!(!order.precedes(1, 4));
    Ok(())
}

#[test]
fn all_due_timers_fire_before_a_poll_and_precedence_beats_registration_order() -> Result<()> {
    let sim = Simulator::default();
    let clock = sim.clock();
    let log = RefCell::new(Vec::new());
    let run = |role| {
        let clock = &clock;
        let log = &log;
        async move {
            clock.sleep_until(GlobalTick(5)).await;
            log.borrow_mut().push(role);
            Ok(())
        }
    };
    let last = pin!(run(3));
    let first = pin!(run(1));
    let mut driver = sim.stepwise_with_order(
        TaskOrder::new([(1, 2), (2, 3)])?,
        [(3, Task::new(last)), (1, Task::new(first))],
    );
    let mut at_five = Vec::new();
    loop {
        match driver.step()? {
            TaskAction::Finished => break,
            TaskAction::Timer {
                at: GlobalTick(5), ..
            } => at_five.push('t'),
            TaskAction::Poll {
                at: GlobalTick(5), ..
            } => at_five.push('p'),
            _ => {}
        }
    }
    assert_eq!(at_five, ['t', 't', 'p', 'p']);
    assert_eq!(*log.borrow(), [1, 3]);
    Ok(())
}

#[test]
fn unrelated_tasks_keep_round_robin_order() -> Result<()> {
    let run = || {
        let mut first = true;
        poll_fn(move |cx| {
            if std::mem::take(&mut first) {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                Poll::Ready(Ok(()))
            }
        })
    };
    let mut sim = Simulator::default().stepwise_with_order(
        TaskOrder::new([])?,
        [(7, Task::new(run())), (8, Task::new(run()))],
    );
    let mut roles = Vec::new();
    while let TaskAction::Poll { role, .. } = sim.step()? {
        roles.push(role);
    }
    assert_eq!(roles, [7, 8, 7, 8]);
    Ok(())
}

#[test]
fn peeking_preserves_rotation_and_empty_drivers_have_no_tick() -> Result<()> {
    let sim = Simulator::default();
    let empty = sim.task_set::<u8, (), ()>(TaskOrder::new([])?);
    let mut empty = empty.build();
    assert_eq!(empty.next_tick(), None);
    assert_eq!(empty.step()?, TaskAction::Finished);

    let mut tasks = sim.task_set(TaskOrder::new([])?);
    let handles = [0, 1].map(|role| tasks.add_ready(role, |_: &mut (), _| Ok(())));
    let mut driver = tasks.build();
    for handle in &handles {
        handle.ready_at(GlobalTick(8))?;
    }
    for role in [0, 1, 0] {
        let before = sim.clock().now();
        assert_eq!(driver.next_tick(), Some(GlobalTick(8)));
        assert_eq!(driver.next_tick(), Some(GlobalTick(8)));
        assert_eq!(sim.clock().now(), before);
        assert_eq!(
            driver.step()?,
            TaskAction::Turn {
                role,
                at: GlobalTick(8),
                output: ()
            }
        );
        handles[role].ready_at(GlobalTick(8))?;
    }
    Ok(())
}
