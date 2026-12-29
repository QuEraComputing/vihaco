// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

/// These examples implement synchronous Step with routes containing only
/// synchronous hooks and the immediate policy. Pending would require the
/// caller to retain the invocation and arrange another poll.
pub fn complete(future: impl Future<Output = eyre::Result<()>>) -> eyre::Result<()> {
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => Err(eyre::eyre!("synchronous step suspended")),
    }
}
