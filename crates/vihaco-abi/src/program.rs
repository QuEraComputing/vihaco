// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#[path = "value.rs"]
pub mod value;

#[path = "scalar.rs"]
pub mod scalar;

pub use scalar::{Scalar, ScalarType};
pub use value::Type;
