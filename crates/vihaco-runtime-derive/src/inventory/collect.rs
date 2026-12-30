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
use quote::{ToTokens, quote};
use syn::{
    Fields, Ident, ItemStruct, LitInt, Path, Result, Token, Type, Visibility, braced, bracketed,
    parenthesized,
    parse::{Parse, ParseStream},
};
use vihaco_inventory::{
    __private::{self, Record},
    Any, Inventory, Segment,
};

pub(crate) struct Request {
    callback: Path,
    provider: Type,
    prefix: Vec<Segment>,
    codes: Vec<LitInt>,
    dialect_index: Option<usize>,
}

impl Request {
    /// A component supplies the dialect's index in declaration order.
    pub(crate) fn dialect(path: &Path, index: usize) -> Self {
        Self {
            callback: syn::parse_quote!(#path::__vihaco_inventory::__enumerate),
            provider: syn::parse_quote!(#path::__VihacoDialect),
            dialect_index: Some(index),
            prefix: Vec::new(),
            codes: Vec::new(),
        }
    }

    /// A composite prepends exactly one segment and code to each child row.
    pub(crate) fn device(companion: &Path, segment: Segment, code: LitInt) -> Self {
        Self {
            callback: syn::parse_quote!(#companion::__enumerate),
            provider: syn::parse_quote!(#companion::Provider),
            dialect_index: None,
            prefix: vec![segment],
            codes: vec![code],
        }
    }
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
    kind: Any,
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
    kind: Any,
    root: &Path,
    item: &ItemStruct,
    requests: Vec<Request>,
) -> TokenStream {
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

/// Resume child inventory queries, resolve leaf and route projections, and emit when complete.
pub(crate) fn collect(input: TokenStream) -> Result<TokenStream> {
    let Input {
        mode,
        mut collection,
        records,
    } = syn::parse2(input)?;
    if mode == "resume" {
        collection.resume(mode, records)?;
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
        let (inventory, sources) = collection.finish();
        super::publish::emit(&inventory, &sources)
    }
}

impl Collection {
    fn resume(&mut self, mode: Ident, records: Vec<Record>) -> Result<()> {
        if self.requests.is_empty() {
            return Err(syn::Error::new(
                mode.span(),
                "inventory response without a pending request",
            ));
        }
        // The first request remains in the continuation until its response arrives.
        let current = self.requests.remove(0);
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
            self.entries.push(Collected {
                record,
                provider: provider.clone(),
            });
        }
        Ok(())
    }

    /// Freeze the ordering at the boundary between collection and generation.
    fn finish(self) -> (Inventory, Vec<Type>) {
        let Target { kind, root, item } = self.target;
        let (records, sources) = self
            .entries
            .into_iter()
            .map(|e| (e.record, e.provider))
            .unzip();
        (__private::declaration(kind, item, root, records), sources)
    }
}
