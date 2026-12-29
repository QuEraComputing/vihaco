// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::{Payload, pair, word};
use crate::{
    TypeId,
    module::{TypeDef, TypeKind},
};
use eyre::{Result, ensure, eyre};
use vihaco_cpu::{FieldSlot, StructLayout, cpu::*};

fn array(types: &[TypeDef], id: u32) -> Result<TypeId> {
    ensure!(
        matches!(
            types.get(id as usize).map(|t| &t.kind),
            Some(TypeKind::Array(_))
        ),
        "expected an array at type {id}"
    );
    Ok(TypeId(id))
}

fn layout(types: &[TypeDef], id: u32) -> Result<StructLayout> {
    let Some(TypeKind::Struct(fields)) = types.get(id as usize).map(|t| &t.kind) else {
        return Err(eyre!("expected a struct at type {id}"));
    };
    Ok(StructLayout {
        struct_id: TypeId(id),
        field_count: fields.len().try_into()?,
    })
}

fn field(types: &[TypeDef], id: u32, slot: u32) -> Result<FieldSlot> {
    let info = layout(types, id)?;
    ensure!(slot < info.field_count, "field {slot} outside struct {id}");
    Ok(FieldSlot {
        struct_id: info.struct_id,
        slot,
    })
}

impl Payload for StructNew {
    fn encode(&self, types: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
        let id = self.0.struct_id.0;
        ensure!(layout(types, id)? == self.0, "stale struct layout");
        out.extend(id.to_le_bytes());
        Ok(())
    }
    fn decode(bytes: &[u8], types: &[TypeDef]) -> Result<Self> {
        Ok(Self(layout(types, word(bytes)?)?))
    }
}
impl Payload for ArrayNew {
    fn encode(&self, types: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
        let TypeId(id) = self.0;
        array(types, id)?;
        out.extend(id.to_le_bytes());
        out.extend(self.1.to_le_bytes());
        Ok(())
    }
    fn decode(bytes: &[u8], types: &[TypeDef]) -> Result<Self> {
        let (id, count) = pair(bytes)?;
        Ok(Self(array(types, id)?, count))
    }
}
macro_rules! array_access {
    ($($leaf:ident),+) => {$(
        impl Payload for $leaf {
            fn encode(&self, types: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
                let TypeId(id) = self.0;
                array(types,id)?;
                out.extend(id.to_le_bytes());
                Ok(())
            }
            fn decode(bytes: &[u8], types: &[TypeDef]) -> Result<Self> {
                Ok(Self(array(types,word(bytes)?)?))
            }
        }
    )+};
}
array_access!(ArrayGet, ArraySet, ArrayReserve, ArrayPush);
macro_rules! field_access {
    ($($leaf:ident),+) => {$(
        impl Payload for $leaf {
            fn encode(&self, types: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
                let id = self.0.struct_id.0;
                field(types,id,self.0.slot)?;
                out.extend(id.to_le_bytes());
                out.extend(self.0.slot.to_le_bytes());
                Ok(())
            }
            fn decode(bytes: &[u8], types: &[TypeDef]) -> Result<Self> {
                let (id,slot) = pair(bytes)?;
                Ok(Self(field(types,id,slot)?))
            }
        }
    )+};
}
field_access!(GetField, SetField);
