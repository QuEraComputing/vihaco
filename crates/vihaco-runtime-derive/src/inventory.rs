// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Hidden inventory transport. Producers send names and slots; Rust resolves types.
//!
//! The collector queries one child's `__enumerate!` macro at a time. That producer
//! forwards opaque continuation tokens and appends its inventory records:
//!
//! ```text
//! __inventory_collect! {
//!     resume {
//!         target [composite; ::vihaco; struct Machine<T> where T: Clone;]
//!         requests [(child_macro; Provider; [(cpu ["cpu"])] [7])]
//!         entries []
//!     }
//!     [([] arithmetic Add 0 [] 0 0 false)]
//! }
//! ```
//!
//! `target` retains only the generation kind, framework path, and declaration
//! name/generics/bounds; the unit struct is a signature, never emitted as an item.
//! `requests` keeps the current query first, followed by remaining queries.
//! `entries` contains resolved responses from previous children. On `resume`,
//! the collector removes the current request and combines its provider, field
//! prefix, and device codes with each returned record. Once no requests remain,
//! it publishes the inventory and invokes the built-in consumer through
//! `with_inventory!`. `start` uses the same three sections without a response.
//!
//! Request rows are `(enumerator; provider; [segments] [codes] dialect_index?)`.
//! Response rows are `([segments] dialect leaf slot [codes] dialect_index opcode unit)`; a segment is
//! `(identifier [source_names])`. Collected entries pair a response row with its
//! source provider. Slots select
//! `LeafAt` associations; producers never transport leaf type spellings.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use std::sync::atomic::{AtomicUsize, Ordering};
use syn::{
    Fields, Ident, ItemStruct, LitInt, Path, Result, Token, Type, Visibility, braced, bracketed,
    parenthesized,
    parse::{Parse, ParseStream},
};
pub(crate) use vihaco_inventory::{__private::module_ident, Segment};
use vihaco_inventory::{Inventory, Record};

#[derive(Clone)]
pub(crate) struct Request {
    pub callback: Path,
    pub provider: Type,
    pub prefix: Vec<Segment>,
    pub codes: Vec<LitInt>,
    pub dialect_index: Option<usize>,
}

impl Parse for Request {
    /// Read the child enumerator, provider, and parent routing information for one query.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let callback = body.parse()?;
        body.parse::<Token![;]>()?;
        let provider = body.parse()?;
        body.parse::<Token![;]>()?;
        let prefix;
        bracketed!(prefix in body);
        let mut segments = Vec::new();
        while !prefix.is_empty() {
            segments.push(prefix.parse()?);
        }
        let codes;
        bracketed!(codes in body);
        let codes = codes
            .parse_terminated(LitInt::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self {
            callback,
            provider,
            prefix: segments,
            codes,
            dialect_index: body
                .parse::<Option<LitInt>>()?
                .map(|n| n.base10_parse())
                .transpose()?,
        })
    }
}

impl ToTokens for Request {
    /// Serialize a pending child query into the continuation state.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            callback,
            provider,
            prefix,
            codes,
            dialect_index,
        } = self;
        tokens.extend(quote!((#callback; #provider; [#(#prefix)*] [#(#codes),*] #dialect_index)));
    }
}

struct Collected {
    record: Record,
    provider: Type,
}

impl Parse for Collected {
    /// Read a collected record with its source provider.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let record = body.parse()?;
        let provider;
        bracketed!(provider in body);
        Ok(Self {
            record,
            provider: provider.parse()?,
        })
    }
}

impl ToTokens for Collected {
    /// Carry a resolved leaf through subsequent child queries.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { record, provider } = self;
        tokens.extend(quote!((#record [#provider])));
    }
}

struct Target {
    kind: Ident,
    root: Path,
    item: ItemStruct,
}

impl Parse for Target {
    /// Read the generation kind, framework path, and reduced declaration signature.
    fn parse(input: ParseStream) -> Result<Self> {
        let kind = input.parse()?;
        input.parse::<Token![;]>()?;
        let root = input.parse()?;
        input.parse::<Token![;]>()?;
        let item = input.parse()?;
        Ok(Self { kind, root, item })
    }
}

impl ToTokens for Target {
    /// Serialize the information needed to generate the final declaration companions.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { kind, root, item } = self;
        tokens.extend(quote!(#kind; #root; #item));
    }
}

mod section {
    syn::custom_keyword!(target);
    syn::custom_keyword!(requests);
    syn::custom_keyword!(entries);
}

struct Collection {
    target: Target,
    requests: Vec<Request>,
    entries: Vec<Collected>,
}

impl Parse for Collection {
    /// Read the three named continuation sections: target, requests, and entries.
    fn parse(input: ParseStream) -> Result<Self> {
        input.parse::<section::target>()?;
        let signature;
        bracketed!(signature in input);
        let target = signature.parse()?;
        input.parse::<section::requests>()?;
        let pending;
        bracketed!(pending in input);
        let mut requests = Vec::new();
        while !pending.is_empty() {
            requests.push(pending.parse()?);
        }
        input.parse::<section::entries>()?;
        let collected;
        bracketed!(collected in input);
        let mut entries = Vec::new();
        while !collected.is_empty() {
            entries.push(collected.parse()?);
        }
        Ok(Self {
            target,
            requests,
            entries,
        })
    }
}

impl ToTokens for Collection {
    /// Serialize collector state using the named callback protocol.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            target,
            requests,
            entries,
        } = self;
        tokens.extend(quote!(target [#target] requests [#(#requests)*] entries [#(#entries)*]));
    }
}

/// Begin inventory collection with only the declaration signature and pending child queries.
pub(crate) fn start(
    kind: &str,
    root: &Path,
    item: &ItemStruct,
    requests: Vec<Request>,
) -> TokenStream {
    let kind = Ident::new(kind, item.ident.span());
    // Retain Rust's generic signature, including defaults and where bounds,
    // without carrying authored fields, visibility, or attributes through callbacks.
    let mut signature = item.clone();
    signature.attrs.clear();
    signature.vis = Visibility::Inherited;
    signature.fields = Fields::Unit;
    signature.semi_token = Some(Default::default());
    let collection = Collection {
        target: Target {
            kind,
            root: root.clone(),
            item: signature,
        },
        requests,
        entries: Vec::new(),
    };
    quote!(#root::__private::__inventory_collect! { start {#collection} })
}

/// Resume child inventory queries, resolve leaf and route projections, and emit when complete.
pub(crate) fn collect(input: TokenStream) -> Result<TokenStream> {
    struct Input {
        mode: Ident,
        collection: Collection,
        records: Vec<Record>,
    }

    impl Parse for Input {
        /// Read the collection mode, continuation state, and optional child response.
        fn parse(input: ParseStream) -> Result<Self> {
            let mode = input.parse()?;
            let context;
            braced!(context in input);
            let collection = context.parse()?;
            let mut records = Vec::new();
            if !input.is_empty() {
                let rows;
                bracketed!(rows in input);
                while !rows.is_empty() {
                    records.push(rows.parse()?);
                }
            }
            Ok(Self {
                mode,
                collection,
                records,
            })
        }
    }
    let Input {
        mode,
        mut collection,
        records,
    } = syn::parse2(input)?;
    if mode == "resume" {
        if collection.requests.is_empty() {
            return Err(syn::Error::new(
                mode.span(),
                "inventory response without a pending request",
            ));
        }
        // The first request remains in the continuation until its response arrives.
        let current = collection.requests.remove(0);
        let provider = &current.provider;
        for mut record in records {
            if let Some(position) = current.dialect_index {
                record.dialect_index = position;
            }
            record.segments = current
                .prefix
                .iter()
                .cloned()
                .chain(record.segments)
                .collect();
            record.codes = current.codes.iter().cloned().chain(record.codes).collect();
            collection.entries.push(Collected {
                record,
                provider: provider.clone(),
            });
        }
    } else if mode != "start" {
        return Err(syn::Error::new(
            mode.span(),
            "unknown inventory collection mode",
        ));
    }
    if let Some(request) = collection.requests.first() {
        let callback = &request.callback;
        let root = &collection.target.root;
        Ok(quote!(#callback! { #root::__private::__inventory_collect, {#collection} }))
    } else {
        let (inventory, sources) = collection.finish()?;
        emit(&inventory, &sources)
    }
}

/// Generate a companion enumerator that returns records while forwarding opaque collector state.
pub(crate) fn producer(
    module: &Ident,
    records: TokenStream,
    export: Option<TokenStream>,
) -> TokenStream {
    static NEXT_EXPORT: AtomicUsize = AtomicUsize::new(0);
    let suffix = NEXT_EXPORT.fetch_add(1, Ordering::Relaxed);
    let exported = format_ident!("__vihaco_inventory_export_{suffix}");
    let declaration = export.map(|export| {
        quote!(
            #[doc(hidden)]
            pub struct Provider;
            #export
        )
    });
    quote! {
        #[doc(hidden)]
        #[macro_export]
        #[allow(non_local_definitions)]
        macro_rules! #exported {
            // The producer only forwards continuation state; the collector owns
            // its grammar and resolves the returned slots against the provider.
            ($callback:path, {$($context:tt)*}) => {
                $callback! { resume {$($context)*} [#records] }
            };
        }

        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub mod #module {
            #declaration
            #[doc(hidden)]
            pub use #exported as __enumerate;
        }
    }
}

impl Collection {
    /// Freeze the ordering at the boundary between collection and generation.
    fn finish(self) -> Result<(Inventory, Vec<Type>)> {
        let Target { kind, root, item } = self.target;
        let kind = syn::parse2(quote!(#kind))?;
        let target = Path::from(item.ident.clone());
        let (records, sources) = self
            .entries
            .into_iter()
            .map(|e| (e.record, e.provider))
            .unzip();
        Ok((Inventory::new(kind, item, target, root, records), sources))
    }
}

fn emit(inventory: &Inventory, sources: &[Type]) -> Result<TokenStream> {
    let root = inventory.root();
    let item = inventory.signature();
    let name = &item.ident;
    let module = module_ident(name);
    let provider = inventory.provider();
    let records = inventory.child_records();
    let export = macro_magic::mm_core::export_tokens_internal(
        quote!(Rows),
        inventory.export_item(),
        false,
        true,
    )?;
    // Bind the export lexically for this declaration. A module-qualified
    // invocation can conflict with a parent glob import, while self:: is
    // unavailable for function-local declarations.
    let file = syn::parse2::<syn::File>(export)?;
    let [syn::Item::Macro(definition), syn::Item::Use(alias)] = &file.items[..] else {
        return Err(syn::Error::new(
            name.span(),
            "unexpected macro_magic export",
        ));
    };
    let local = definition
        .ident
        .as_ref()
        .ok_or_else(|| syn::Error::new(name.span(), "missing inventory macro name"))?;
    let producer = producer(&module, records, Some(quote!(#alias)));
    let associations = inventory.entries().zip(sources).map(|(entry, source)| {
        let child_slot = LitInt::new(&entry.child_slot().to_string(), entry.leaf().span());
        let codes = entry.device_codes();
        let slot = LitInt::new(&entry.slot().to_string(), entry.leaf().span());
        quote! {
            impl #root::__private::LeafAt<#slot> for #provider {
                type Instruction = <#source as #root::__private::LeafAt<#child_slot>>::Instruction;
                type Source = #source;
                const DEVICE_CODES: &'static [u8] = &[#(#codes),*];
            }
        }
    });
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    Ok(quote! {
        #[allow(non_local_definitions)]
        #definition
        #producer
        impl #impl_generics #root::__private::HasInventory for #name #type_generics #where_clause {
            type Provider = #provider;
        }
        #(#associations)*
        #root::with_inventory! {
            #[vihaco(crate = #root)]
            #name #type_generics @ #local => #root::__private::__generate_inventory
        }
    })
}

/// Keep generated aggregate parameters distinct from authored framework paths.
pub(crate) fn fresh_aggregate_ident(base: &str, tokens: TokenStream) -> Ident {
    fn collect(tokens: TokenStream, names: &mut std::collections::HashSet<String>) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Ident(ident) => {
                    names.insert(ident.to_string());
                }
                proc_macro2::TokenTree::Group(group) => collect(group.stream(), names),
                _ => {}
            }
        }
    }
    let mut names = std::collections::HashSet::new();
    collect(tokens, &mut names);
    let mut candidate = base.to_owned();
    while names.contains(&candidate) {
        candidate.push('_');
    }
    Ident::new(&candidate, proc_macro2::Span::call_site())
}

mod adapter;
mod inspection;
mod sst;

mod generate;
pub(crate) use generate::generate;
