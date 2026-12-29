// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::{Payload, pair};
use crate::module::TypeDef;
use eyre::{Result, ensure};
use vihaco_stdlib::program::program::*;

// Integer and floating-point literals already contain their lowered bits.
// Narrow operands must have zero high bits in a runtime Word.
macro_rules! fixed {
    ($wire:ty; $($leaf:ident),+) => {$(
        impl Payload for $leaf {
            fn encode(&self, _: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
                let bits = <$wire>::try_from(self.0)?;
                out.extend(bits.to_le_bytes());
                Ok(())
            }
            fn decode(bytes: &[u8], _: &[TypeDef]) -> Result<Self> {
                Ok(Self(<$wire>::from_le_bytes(bytes.try_into()?).into()))
            }
        }
    )+};
}
fixed!(u32; Branch, Return, LoadI32, LoadI64, LoadU32, LoadU64, LoadF32, LoadF64,
    LoadBool, StoreI32, StoreI64, StoreU32, StoreU64, StoreF32, StoreF64, StoreBool,
    ConstI32, ConstF32, ConstU32, ConstString, ConstFunctionRef);
fixed!(u64; ConstI64, ConstF64, ConstU64);

impl Payload for ConstBool {
    fn encode(&self, _: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
        ensure!(self.0 <= 1, "invalid boolean word");
        out.push(self.0 as u8);
        Ok(())
    }
    fn decode(bytes: &[u8], _: &[TypeDef]) -> Result<Self> {
        ensure!(matches!(bytes, [0 | 1]), "invalid boolean operand");
        Ok(Self(bytes[0].into()))
    }
}

macro_rules! two_words {
    ($($leaf:ident),+) => {$(
        impl Payload for $leaf {
            fn encode(&self, _: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
                out.extend(self.0.to_le_bytes());
                out.extend(self.1.to_le_bytes());
                Ok(())
            }
            fn decode(bytes: &[u8], _: &[TypeDef]) -> Result<Self> {
                let (a,b) = pair(bytes)?;
                Ok(Self(a,b))
            }
        }
    )+};
}
two_words!(ConditionalBranch, Call);
