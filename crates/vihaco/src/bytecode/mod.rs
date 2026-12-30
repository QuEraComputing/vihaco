// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Binary images for composite machines. Use the `#[composite]` type directly
//! with [encode] and [decode]. Implement [Payload] for custom
//! instructions that have operands.

mod cpu;
mod program;

use crate::module::TypeDef;
use eyre::Result;
pub use vihaco_bytecode::*;

/// Encode the operands of one runtime leaf. The generated instruction enum owns the key.
/// Decode must reject extra bytes. Unit leaves need no implementation.
pub trait Payload: Sized {
    fn encode(&self, types: &[TypeDef], out: &mut Vec<u8>) -> Result<()>;
    fn decode(bytes: &[u8], types: &[TypeDef]) -> Result<Self>;
}

fn word(bytes: &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes.try_into()?))
}

fn pair(bytes: &[u8]) -> Result<(u32, u32)> {
    let bytes: &[u8; 8] = bytes.try_into()?;
    Ok((word(&bytes[..4])?, word(&bytes[4..])?))
}
