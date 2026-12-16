// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Resolve named struct and whole-array operands before CPU execution.

use crate::{FieldSlot, StructLayout, cpu};
use vihaco_abi::{Lower, Raise, Syntax, TypeId};
use vihaco_module::{loader::MetadataLoweringContext, module::TypeExpr, raising::TypeNames};
use vihaco_parser::Ident;

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub enum StructOperand {
    #[pattern = "`@` $0"]
    Symbol(Ident),
}

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub enum FieldOperand {
    #[pattern = "`@` $0"]
    Symbol(Ident),
}

/// The resolved operands a CPU dialect needs from its section.
pub trait TypeLookup {
    fn struct_layout(&self, name: &str) -> eyre::Result<StructLayout>;
    fn field_slot(&self, name: &str, field: &str) -> eyre::Result<FieldSlot>;
    fn array_id(&mut self, ty: &TypeExpr) -> eyre::Result<TypeId>;
}

impl TypeLookup for MetadataLoweringContext {
    fn struct_layout(&self, name: &str) -> eyre::Result<StructLayout> {
        let index = self.struct_index(name)?;
        Ok(StructLayout {
            struct_id: TypeId(index),
            field_count: self.struct_field_count(index)?,
        })
    }
    fn field_slot(&self, name: &str, field: &str) -> eyre::Result<FieldSlot> {
        let index = self.struct_index(name)?;
        Ok(FieldSlot {
            struct_id: TypeId(index),
            slot: self.field_index(index, field)?,
        })
    }
    fn array_id(&mut self, ty: &TypeExpr) -> eyre::Result<TypeId> {
        MetadataLoweringContext::array_id(self, ty)
    }
}

fn field_slot<C: TypeLookup + ?Sized>(
    FieldOperand::Symbol(symbol): FieldOperand,
    context: &C,
) -> eyre::Result<FieldSlot> {
    let (name, field) = symbol
        .as_str()
        .rsplit_once('.')
        .filter(|(name, field)| !name.is_empty() && !field.is_empty())
        .ok_or_else(|| eyre::eyre!("field operand must have the form `@Struct.field`"))?;
    context.field_slot(name, field)
}

impl<C: TypeLookup + ?Sized> Lower<C> for cpu::StructNew<Syntax> {
    type Runtime = cpu::StructNew;
    fn lower(self, context: &mut C) -> eyre::Result<Self::Runtime> {
        let StructOperand::Symbol(name) = self.0;
        Ok(cpu::StructNew(context.struct_layout(name.as_str())?))
    }
}

impl<C: TypeLookup + ?Sized> Lower<C> for cpu::GetField<Syntax> {
    type Runtime = cpu::GetField;
    fn lower(self, context: &mut C) -> eyre::Result<Self::Runtime> {
        Ok(cpu::GetField(field_slot(self.0, context)?))
    }
}

impl<C: TypeLookup + ?Sized> Lower<C> for cpu::SetField<Syntax> {
    type Runtime = cpu::SetField;
    fn lower(self, context: &mut C) -> eyre::Result<Self::Runtime> {
        Ok(cpu::SetField(field_slot(self.0, context)?))
    }
}

impl<C: TypeLookup + ?Sized> Lower<C> for cpu::ArrayNew<Syntax> {
    type Runtime = cpu::ArrayNew;
    fn lower(self, context: &mut C) -> eyre::Result<Self::Runtime> {
        Ok(cpu::ArrayNew(context.array_id(&self.0)?, self.1))
    }
}

impl<C: TypeNames + ?Sized> Raise<C> for cpu::ArrayNew {
    type Syntax = cpu::ArrayNew<Syntax>;
    fn raise(&self, c: &C) -> eyre::Result<Self::Syntax> {
        Ok(cpu::ArrayNew(c.array_type(self.0)?, self.1))
    }
}

macro_rules! arrays {
    ($($i:ident),*)=>{$(
        impl<C: TypeLookup+?Sized> Lower<C> for cpu::$i<Syntax>{
            type Runtime=cpu::$i;
            fn lower(self,c:&mut C)->eyre::Result<Self::Runtime>{
                Ok(cpu::$i(c.array_id(&self.0)?))
            }
        }
        impl<C:TypeNames+?Sized> Raise<C> for cpu::$i{
            type Syntax=cpu::$i<Syntax>;
            fn raise(&self,c:&C)->eyre::Result<Self::Syntax>{
                Ok(cpu::$i(c.array_type(self.0)?))
            }
        }
    )*}
}
arrays!(ArrayGet, ArraySet, ArrayReserve, ArrayPush);

impl<C: TypeNames + ?Sized> Raise<C> for cpu::StructNew {
    type Syntax = cpu::StructNew<Syntax>;
    fn raise(&self, c: &C) -> eyre::Result<Self::Syntax> {
        let (name, count) = c.struct_layout(self.0.struct_id)?;
        eyre::ensure!(
            count == self.0.field_count,
            "struct {} has {count} fields, but the instruction allocates {}",
            self.0.struct_id,
            self.0.field_count
        );
        Ok(cpu::StructNew(StructOperand::Symbol(Ident(name.into()))))
    }
}

fn field_name<C: TypeNames + ?Sized>(c: &C, slot: FieldSlot) -> eyre::Result<FieldOperand> {
    let (name, count) = c.struct_layout(slot.struct_id)?;
    eyre::ensure!(slot.slot < count, "invalid field slot {}", slot.slot);
    let field = c.field_name(slot.struct_id, slot.slot)?;
    eyre::ensure!(
        !field.contains('.') && !field.is_empty() && !name.is_empty(),
        "ambiguous field name"
    );
    Ok(FieldOperand::Symbol(Ident(format!("{name}.{field}"))))
}

impl<C: TypeNames + ?Sized> Raise<C> for cpu::GetField {
    type Syntax = cpu::GetField<Syntax>;
    fn raise(&self, c: &C) -> eyre::Result<Self::Syntax> {
        Ok(cpu::GetField(field_name(c, self.0)?))
    }
}
impl<C: TypeNames + ?Sized> Raise<C> for cpu::SetField {
    type Syntax = cpu::SetField<Syntax>;
    fn raise(&self, c: &C) -> eyre::Result<Self::Syntax> {
        Ok(cpu::SetField(field_name(c, self.0)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chumsky::Parser;
    use vihaco_module::module::{NoInfo, ProgramDirective, ProgramHeader};
    use vihaco_runtime::Parse;
    fn lower<I>(text: &str) -> eyre::Result<I::Runtime>
    where
        I: for<'src> Parse<'src> + Lower<MetadataLoweringContext>,
    {
        let header: ProgramHeader = [
            ".type @Point struct(x: f64, y: f64)",
            ".type @Path array @Point",
            ".type @Samples array @Point",
        ]
        .map(|s| ProgramDirective::parser().parse(s).into_result().unwrap())
        .into_iter()
        .collect();
        let metadata = header.finish(NoInfo)?;
        let mut cx = MetadataLoweringContext::new(&metadata, &[])?;
        I::parser()
            .parse(text)
            .into_result()
            .map_err(|e| eyre::eyre!("{e:?}"))?
            .lower(&mut cx)
    }
    #[test]
    fn names_select_layouts_and_slots() {
        assert_eq!(
            lower::<cpu::StructNew<Syntax>>("struct_new @Point")
                .unwrap()
                .0,
            StructLayout {
                struct_id: TypeId(0),
                field_count: 2
            }
        );
        assert_eq!(
            lower::<cpu::GetField<Syntax>>("get_field @Point.y")
                .unwrap()
                .0,
            FieldSlot {
                struct_id: TypeId(0),
                slot: 1
            }
        );
        assert!(lower::<cpu::StructNew<Syntax>>("struct_new @Path").is_err());
        assert!(lower::<cpu::StructNew<Syntax>>("struct_new 0").is_err());
        assert!(lower::<cpu::SetField<Syntax>>("set_field 0, 1").is_err());
        for operand in ["0, 1", "@Point.z", "@Line.x", "@Point", "@.y", "@Point."] {
            assert!(lower::<cpu::GetField<Syntax>>(&format!("get_field {operand}")).is_err());
        }
    }
    #[test]
    fn require_whole_array_types() {
        for operand in [
            "0",
            "@Point",
            "@Missing",
            "u64",
            "struct 0",
            "array struct @Point",
        ] {
            assert!(lower::<cpu::ArrayGet<Syntax>>(&format!("array_get {operand}")).is_err());
        }
        assert_eq!(
            lower::<cpu::ArrayNew<Syntax>>("array_new @Path, 3").unwrap(),
            cpu::ArrayNew(TypeId(1), 3)
        );
        assert_eq!(
            lower::<cpu::ArrayGet<Syntax>>("array_get @Samples")
                .unwrap()
                .0,
            TypeId(2)
        );
        assert_eq!(
            lower::<cpu::ArrayPush<Syntax>>("array_push array @Point")
                .unwrap()
                .0,
            TypeId(3)
        );
        assert_eq!(
            lower::<cpu::ArraySet<Syntax>>("array_set array array f64")
                .unwrap()
                .0,
            TypeId(4)
        );
        assert_eq!(
            lower::<cpu::ArrayReserve<Syntax>>("array_reserve array str")
                .unwrap()
                .0,
            TypeId(3)
        );
    }
    #[test]
    fn bounded_inline_depth() {
        for n in [32, 33, 200_000] {
            let text = format!("array_get {}@Point", "array ".repeat(n));
            assert_eq!(lower::<cpu::ArrayGet<Syntax>>(&text).is_ok(), n == 32);
        }
    }
}
