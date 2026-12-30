// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::Message;

#[derive(Message)]
struct Mail<T = String>(T)
where
    T: Clone;

fn main() {
    fn assert_message<M: Message>() {}
    assert_message::<Mail>();
    assert_message::<Mail<u16>>();

    // The struct can still borrow when used outside the Message contract.
    let text = String::from("hello");
    let _borrowed = Mail(text.as_str());
}
