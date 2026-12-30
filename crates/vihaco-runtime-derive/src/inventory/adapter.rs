// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Generate record conversion from the same rows used for runtime dispatch.

use super::generate::ProjectedEntry;
use proc_macro2::TokenStream;
#[cfg(test)]
use quote::quote;
use quote::quote_spanned;
use std::collections::HashSet;
use syn::Ident;
use vihaco_inventory::{Composite, Inventory};

/// Only composites with distinct, byte-sized routes can be encoded.
/// Other composites retain their normal execution and SST implementations.
fn keys(inventory: &Inventory<Composite>) -> Option<Vec<Vec<u8>>> {
    let mut seen = HashSet::new();
    inventory
        .entries()
        .map(|row| {
            let mut bytes = row
                .device_codes()
                .iter()
                .map(|code| code.base10_parse::<u8>().ok())
                .collect::<Option<Vec<_>>>()?;
            bytes.push(u8::try_from(row.dialect_index()).ok()?);
            bytes.push(u8::try_from(row.opcode()).ok()?);
            seen.insert(bytes.clone()).then_some(bytes)
        })
        .collect()
}

struct Payload {
    bound: TokenStream,
    binding: TokenStream,
    write: TokenStream,
    read: TokenStream,
}

/// Unit instructions reject trailing bytes. Only leaves with operands need Payload.
fn payload(inventory: &Inventory<Composite>, leaf: &TokenStream, unit: bool) -> Payload {
    let root = inventory.root();
    let span = inventory.span();
    if unit {
        Payload {
            bound: quote_spanned!(span=>#leaf: #root::__private::UnitInstruction),
            binding: quote_spanned!(span=>_),
            write: TokenStream::new(),
            read: quote_spanned!(span=>{
                #root::eyre::ensure!(payload.is_empty(), "unexpected unit operands");
                <#leaf as #root::__private::UnitInstruction>::UNIT
            }),
        }
    } else {
        Payload {
            bound: quote_spanned!(span=>#leaf: #root::bytecode::Payload),
            binding: quote_spanned!(span=>value),
            write: quote_spanned!(span=><#leaf as #root::bytecode::Payload>::encode(value, types, out)?;),
            read: quote_spanned!(span=><#leaf as #root::bytecode::Payload>::decode(payload, types)?),
        }
    }
}

/// Connect the composite to its runtime enum with `CompositeCode` and
/// implement `Record` on the instruction enum for VBC3 encoding and decoding.
///
/// A VBC3 key lists the device codes from outermost to innermost, followed by
/// the zero-based dialect index and opcode. Suppose `Bench` declares a rack
/// named `rx` with code 240. Its `channel` device has code 8 and lists `tone`
/// as its first dialect. The second instruction in `tone` is `Stop`, which
/// has no operands. Its entire record is the four bytes `[240, 8, 0, 1]`.
/// The route table and encoder use the same key regardless of the position
/// of `rx` among the fields of `Bench`.
///
/// ```text
/// Route { key: &[240, 8, 0, 1], mnemonic: "stop" }
/// Self::V_rx__channel__tone__Stop(_) => { out.extend_from_slice(&[240, 8, 0, 1]); }
/// ```
///
/// `Record::parse` reconstructs a unit leaf through `UnitInstruction` and
/// rejects trailing bytes. Other leaves supply `Payload` for both directions.
/// Bounds on the enum's phase members defer those requirements until a codec
/// is used. The blanket `Machine` impl requires the runtime enum to implement `Record`.
///
/// If [`keys`] finds a duplicate key or a part outside `u8`, neither impl is emitted.
/// The facade enables them through `with_bytecode!` and the runtime-only
/// root discards them. An empty enum has no routes and rejects every record.
pub(super) fn emit(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let item = inventory.signature();
    let name = &item.ident;
    let runtime = inventory.runtime_ident();
    let phase = inventory.phase_ident();
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let Some(keys) = keys(inventory) else {
        return TokenStream::new();
    };
    let mut bounds = Vec::new();
    let mut writes = Vec::new();
    let mut reads = Vec::new();
    let mut routes = Vec::new();
    for (row, bytes) in rows.iter().zip(&keys) {
        let entry = row.entry;
        let variant = &row.variant;
        let mnemonic = entry.mnemonic();
        let member = &row.member;
        let leaf = quote_spanned!(span=>#phase_parameter::#member);
        let key = quote_spanned!(span=>#(#bytes),*);
        let Payload {
            bound,
            binding,
            write,
            read,
        } = payload(inventory, &leaf, entry.is_unit());
        bounds.push(bound);
        writes.push(quote_spanned! {span=>
            Self::#variant(#binding) => { out.extend_from_slice(&[#key]); #write }
        });
        reads.push(quote_spanned! {span=>
            [#key, payload @ ..] => Ok(Self::#variant(#read))
        });
        routes.push(quote_spanned! {span=>
            #root::bytecode::Route { key: &[#key], mnemonic: #mnemonic }
        });
    }
    // Use the enum's phase parameter to defer checking individual Payload
    // bounds until the runtime instruction type is used as a binary record.
    let (generics, args, predicates, write) = if keys.is_empty() {
        (
            TokenStream::new(),
            TokenStream::new(),
            TokenStream::new(),
            quote_spanned!(span=>match *self {}),
        )
    } else {
        (
            quote_spanned!(span=><#phase_parameter: #phase>),
            quote_spanned!(span=><#phase_parameter>),
            quote_spanned!(span=>where #(#bounds),*),
            quote_spanned!(span=>match self { #(#writes),* } Ok(())),
        )
    };
    quote_spanned! {span=>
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
        let inventory = |rows: TokenStream| -> Inventory<Composite> {
            syn::parse_quote!(Bench; rt; inventory_v1! { composite struct Bench; #rows })
        };
        let row = quote!(([(port ["port"])] control Stop 400 [255] 255 255 true));
        assert_eq!(
            keys(&inventory(row.clone())).unwrap(),
            [vec![255, 255, 255]]
        );
        assert!(keys(&inventory(quote!(#row #row))).is_none());
        for (dialect, opcode) in [(256usize, 0usize), (0, 256)] {
            let row = quote!(([(port ["port"])] control Stop 0 [255] #dialect #opcode true));
            assert!(keys(&inventory(row)).is_none());
        }
    }
}
