// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Driver for examples whose route policies guarantee immediate completion.

use std::{
    pin::pin,
    task::{Context, Poll, Waker},
};

use vihaco_runtime::eyre::{Result, eyre};

pub(super) fn complete_immediately<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(result) => result,
        Poll::Pending => Err(eyre!("the immediate driver received a pending route")),
    }
}
