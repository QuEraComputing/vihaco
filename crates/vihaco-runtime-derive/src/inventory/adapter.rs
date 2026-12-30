// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Generate record conversion from the same rows used for runtime dispatch.

use super::{Entry, Record, phase_ident, runtime_ident};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::HashSet;
use syn::{Ident, ItemStruct, Path, Type};

/// Only composites with distinct, byte-sized routes can be encoded.
/// Other composites retain their normal execution and SST implementations.
fn keys<'a>(records: impl Iterator<Item = &'a Record>) -> Option<Vec<Vec<u8>>> {
    let mut seen = HashSet::new();
    records
        .map(|row| {
            let mut bytes = row
                .codes
                .iter()
                .map(|code| code.base10_parse::<u8>().ok())
                .collect::<Option<Vec<_>>>()?;
            bytes.push(u8::try_from(row.dialect_index).ok()?);
            bytes.push(u8::try_from(row.opcode).ok()?);
            seen.insert(bytes.clone()).then_some(bytes)
        })
        .collect()
}

pub(super) fn emit(
    root: &Path,
    item: &ItemStruct,
    entries: &[Entry],
    variants: &[Ident],
    types: &[Type],
    members: &[Ident],
    phase_parameter: &Ident,
) -> TokenStream {
    let name = &item.ident;
    let runtime = runtime_ident(name);
    let phase = phase_ident(name);
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let Some(keys) = keys(entries.iter().map(|e| &e.record)) else {
        return TokenStream::new();
    };
    let mut bounds = Vec::new();
    let mut writes = Vec::new();
    let mut reads = Vec::new();
    let mut routes = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let bytes = &keys[i];
        let variant = &variants[i];
        let ty = &types[i];
        let member = &members[i];
        let leaf = quote!(#phase_parameter::#member);
        let key = quote!(#(#bytes),*);
        let (binding, write, read) = if entry.record.unit {
            bounds.push(quote!(#leaf: #root::__private::UnitInstruction));
            (
                quote!(_),
                quote!(),
                quote!({
                    #root::eyre::ensure!(payload.is_empty(), "unexpected unit operands");
                    <#leaf as #root::__private::UnitInstruction>::UNIT
                }),
            )
        } else {
            bounds.push(quote!(#leaf: #root::bytecode::Payload));
            (
                quote!(value),
                quote!(<#leaf as #root::bytecode::Payload>::encode(value, types, out)?;),
                quote!(<#leaf as #root::bytecode::Payload>::decode(payload, types)?),
            )
        };
        writes.push(quote! {
            Self::#variant(#binding) => { out.extend_from_slice(&[#key]); #write }
        });
        reads.push(quote! {
            [#key, payload @ ..] => Ok(Self::#variant(#read))
        });
        routes.push(quote! {
            #root::bytecode::Route { key: &[#key], mnemonic: <#ty as #root::__private::InstructionSpec>::MNEMONIC }
        });
    }
    // Use the enum's phase parameter to defer checking individual Payload
    // bounds until the runtime instruction type is used as a binary record.
    let (generics, args, predicates, write) = if entries.is_empty() {
        (quote!(), quote!(), quote!(), quote!(match *self {}))
    } else {
        (
            quote!(<#phase_parameter: #phase>),
            quote!(<#phase_parameter>),
            quote!(where #(#bounds),*),
            quote!(match self { #(#writes),* } Ok(())),
        )
    };
    quote! {
        #root::__private::with_bytecode! {
            impl #impl_generics #root::bytecode::CompositeCode for #name #type_generics #where_clause {
                type Instruction = #runtime;
            }
            impl #generics #root::bytecode::Record for #runtime #args #predicates {
                const ROUTES: &'static [#root::bytecode::Route] = &[#(#routes),*];
                fn emit(&self, types: &[#root::module::TypeDef], out: &mut ::std::vec::Vec<u8>) -> #root::eyre::Result<()> {
                    #write
                }
                fn parse(record: &[u8], types: &[#root::module::TypeDef]) -> #root::eyre::Result<Self> {
                    match record {
                        #(#reads,)*
                        _ => Err(#root::eyre::eyre!("unknown or truncated instruction key")),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_keys_require_unique_byte_sized_routes() {
        let mut row: Record =
            syn::parse_quote!(([(port ["port"])] control Stop 400 [255] 255 255 true));
        assert_eq!(keys([&row].into_iter()).unwrap(), [vec![255, 255, 255]]);
        assert!(keys([&row, &row].into_iter()).is_none());
        row.dialect_index = 256;
        assert!(keys([&row].into_iter()).is_none());
        row.dialect_index = 0;
        row.opcode = 256;
        assert!(keys([&row].into_iter()).is_none());
    }
}
