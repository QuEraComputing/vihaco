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
//! it emits the inventory associations and, for composites, the flat enums and
//! dispatch implementation. `start` uses the same three sections without a response.
//!
//! Request rows are `(enumerator; provider; [segments] [codes] dialect_index?)`.
//! Response rows are `([segments] dialect leaf slot [codes] dialect_index opcode unit)`; a segment is
//! `(identifier [source_names])`. Collected entries pair a response row with its
//! resolved instruction projection. Slots select
//! `LeafAt` associations; producers never transport leaf type spellings.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use std::sync::atomic::{AtomicUsize, Ordering};
use syn::{
    Fields, Ident, ItemStruct, LitInt, LitStr, Path, Result, Token, Type, Visibility, braced,
    bracketed,
    ext::IdentExt,
    parenthesized,
    parse::{Parse, ParseStream},
};

/// Derive the fixed companion namespace used to query a component or composite inventory.
pub(crate) fn module_ident(name: &Ident) -> Ident {
    format_ident!("__vihaco_inventory_{}", name.unraw(), span = name.span())
}

#[derive(Clone)]
pub(crate) struct Segment {
    pub name: Ident,
    pub source: Vec<LitStr>,
}

impl Parse for Segment {
    /// Read a structural field identifier and its accepted source spellings.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let name = body.parse()?;
        let source;
        bracketed!(source in body);
        let source = source
            .parse_terminated(<LitStr as Parse>::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self { name, source })
    }
}

impl ToTokens for Segment {
    /// Serialize a field segment for inventory transport between macro expansions.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { name, source } = self;
        tokens.extend(quote!((#name [#(#source),*])));
    }
}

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

struct Record {
    segments: Vec<Segment>,
    dialect: Ident,
    leaf: Ident,
    slot: usize,
    // These are fixed by the originating declarations, even when the
    // provider assigns a different slot to the leaf at every level.
    dialect_index: usize,
    opcode: usize,
    unit: bool,
    codes: Vec<LitInt>,
}

impl Parse for Record {
    /// Read a producer's structural leaf identity, slot, and device code path.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let fields;
        bracketed!(fields in body);
        let mut segments = Vec::new();
        while !fields.is_empty() {
            segments.push(fields.parse()?);
        }
        let dialect = body.parse()?;
        let leaf = body.parse()?;
        let slot = body.parse::<LitInt>()?.base10_parse()?;
        let codes;
        bracketed!(codes in body);
        let codes = codes
            .parse_terminated(LitInt::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self {
            segments,
            dialect,
            leaf,
            slot,
            codes,
            dialect_index: body.parse::<LitInt>()?.base10_parse()?,
            opcode: body.parse::<LitInt>()?.base10_parse()?,
            unit: body.parse::<syn::LitBool>()?.value,
        })
    }
}

struct Entry {
    record: Record,
    instruction: Type,
    provider: Type,
}

impl Parse for Entry {
    /// Read a collected record with its resolved instruction type.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let record = body.parse()?;
        let instruction = body.parse()?;
        let provider;
        bracketed!(provider in body);
        Ok(Self {
            record,
            instruction,
            provider: provider.parse()?,
        })
    }
}

impl Record {
    fn at_slot(&self, slot: usize) -> TokenStream {
        let Self {
            segments,
            dialect,
            leaf,
            codes,
            dialect_index,
            opcode,
            unit,
            ..
        } = self;
        let slot = LitInt::new(&slot.to_string(), leaf.span());
        quote!(([#(#segments)*] #dialect #leaf #slot [#(#codes),*] #dialect_index #opcode #unit))
    }
}

impl ToTokens for Record {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(self.at_slot(self.slot));
    }
}

impl ToTokens for Entry {
    /// Carry a resolved leaf through subsequent child queries.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            record,
            instruction,
            provider,
        } = self;
        tokens.extend(quote!((#record #instruction [#provider])));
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
    entries: Vec<Entry>,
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
        let root = &collection.target.root;
        let provider = &current.provider;
        for mut record in records {
            if let Some(position) = current.dialect_index {
                record.dialect_index = position;
            }
            let slot = LitInt::new(&record.slot.to_string(), record.leaf.span());
            let instruction =
                syn::parse_quote!(<#provider as #root::__private::LeafAt<#slot>>::Instruction);
            record.segments = current
                .prefix
                .iter()
                .cloned()
                .chain(record.segments)
                .collect();
            record.codes = current.codes.iter().cloned().chain(record.codes).collect();
            collection.entries.push(Entry {
                record,
                instruction,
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
        emit(collection)
    }
}

/// Generate a companion enumerator that returns records while forwarding opaque collector state.
pub(crate) fn producer(module: &Ident, records: TokenStream, provider: bool) -> TokenStream {
    static NEXT_EXPORT: AtomicUsize = AtomicUsize::new(0);
    let suffix = NEXT_EXPORT.fetch_add(1, Ordering::Relaxed);
    let exported = format_ident!("__vihaco_inventory_export_{suffix}");
    let declaration = provider.then(|| {
        quote!(
            #[doc(hidden)]
            pub struct Provider;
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

/// Encode the field, dialect, and leaf names into a readable, unambiguous flat variant name.
pub(crate) fn variant_ident<'a>(names: impl IntoIterator<Item = &'a Ident>, span: Span) -> Ident {
    let name = names
        .into_iter()
        .map(|name| name.unraw().to_string().replace('_', "_u"))
        .collect::<Vec<_>>()
        .join("__");
    format_ident!("V_{name}", span = span)
}

fn variant(record: &Record) -> Ident {
    let names = record
        .segments
        .iter()
        .map(|segment| &segment.name)
        .chain([&record.dialect, &record.leaf]);
    variant_ident(names, record.leaf.span())
}

fn phase_ident(name: &Ident) -> Ident {
    format_ident!("__vihaco_{}InstructionPhase", name.unraw())
}

pub(crate) fn runtime_ident(composite: &Ident) -> Ident {
    format_ident!(
        "__vihaco_{}Instruction",
        composite.unraw(),
        span = composite.span()
    )
}

/// Publish collected leaf associations and generate composite instruction machinery.
fn emit(collection: Collection) -> Result<TokenStream> {
    let Collection {
        target: Target { kind, root, item },
        entries,
        ..
    } = collection;
    let name = &item.ident;
    let module = module_ident(name);
    let provider = quote!(#module::Provider);
    // Re-export each record with its new provider slot. Its originating
    // dialect and opcode travel unchanged through nested composites.
    let records = entries
        .iter()
        .enumerate()
        .map(|(slot, entry)| entry.record.at_slot(slot))
        .collect::<TokenStream>();
    let producer = producer(&module, records, true);
    let associations = entries.iter().enumerate().map(|(slot, entry)| {
        let instruction = &entry.instruction;
        let codes = &entry.record.codes;
        let slot = LitInt::new(&slot.to_string(), entry.record.leaf.span());
        quote! {
            impl #root::__private::LeafAt<#slot> for #provider {
                type Instruction = #instruction;
                const DEVICE_CODES: &'static [u8] = &[#(#codes),*];
            }
        }
    });
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let generated = if kind == "composite" {
        aggregate(&root, &item, &entries)?
    } else {
        let instructions = entries.iter().map(|entry| &entry.instruction);
        let checks = instructions.map(|instruction| {
            quote_spanned! {name.span()=>
                (&&#root::__private::ExecutionProbe::<#name #type_generics, #instruction>(
                    ::core::marker::PhantomData,
                )).check_execution();
            }
        });
        quote! {
            const _: () = {
                // Rust checks this unused body under the exact authored bounds.
                #[allow(dead_code, clippy::multiple_bound_locations)]
                fn __vihaco_check_coverage #impl_generics () #where_clause {
                    use #root::__private::CheckExecution as _;
                    #(#checks)*
                }
            };
        }
    };
    Ok(quote! {
        #producer
        impl #impl_generics #root::__private::HasInventory for #name #type_generics #where_clause {
            type Provider = #provider;
        }
        #(#associations)* #generated
    })
}

/// Generate a phase-aware flat enum, lowering, qualified parsing, and runtime Step dispatch.
fn aggregate(root: &Path, item: &ItemStruct, entries: &[Entry]) -> Result<TokenStream> {
    let name = &item.ident;
    let runtime = runtime_ident(name);
    let phase = phase_ident(name);
    let provider = module_ident(name);
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let variants: Vec<_> = entries.iter().map(|entry| variant(&entry.record)).collect();
    let types: Vec<Type> = entries
        .iter()
        .enumerate()
        .map(|(slot, entry)| {
            let slot = LitInt::new(&slot.to_string(), entry.record.leaf.span());
            syn::parse_quote!(<#provider::Provider as #root::__private::LeafAt<#slot>>::Instruction)
        })
        .collect();
    let authored = quote!(#root #item #(#types)*);
    let phase_parameter = fresh_aggregate_ident("__VihacoPhase", authored.clone());
    let context_parameter = fresh_aggregate_ident("__VihacoLoader", authored);
    let execution_context = fresh_aggregate_ident("__VihacoExecutionContext", quote!(#root #item));
    let mut leaf_generics = item.generics.clone();
    leaf_generics
        .params
        .push(syn::parse_quote!(#execution_context: ?Sized));
    let field_module = crate::field::module_ident(name);
    let mut dispatch_generics = leaf_generics.clone();
    let mut arms = Vec::new();
    let mut leaf_dispatch_impls = Vec::new();
    for (slot, ((entry, variant), ty)) in entries.iter().zip(&variants).zip(&types).enumerate() {
        let field = &entry.record.segments[0].name;
        let field = quote!(#field_module::__markers::#field);
        let (bound, body) = if entry.record.segments.len() > 1 {
            let child_slot = LitInt::new(&entry.record.slot.to_string(), entry.record.leaf.span());
            let child = quote!(<Self as #root::Field<#field>>::Child);
            let dispatch_leaf =
                quote!(#root::__private::DispatchLeaf<#child_slot, #ty, #execution_context>);
            (
                syn::parse_quote!(#child: #dispatch_leaf),
                quote! {
                    <#child as #dispatch_leaf>::dispatch_leaf(
                        <Self as #root::Field<#field>>::get_mut(self), instruction, context
                    )
                },
            )
        } else {
            (
                syn::parse_quote!(Self: #root::Step<#field, #ty, #execution_context>),
                quote!(<Self as #root::Step<#field, #ty, #execution_context>>::step(self, instruction, context)),
            )
        };
        let bound: syn::WherePredicate = bound;
        dispatch_generics
            .make_where_clause()
            .predicates
            .push(bound.clone());
        arms.push(quote!(#runtime::#variant(instruction) => #body));

        // A parent delegating this field passes the borrowed leaf directly.
        // The private route type stays within this composition's module.
        let mut generics = leaf_generics.clone();
        generics.make_where_clause().predicates.push(bound);
        let (impl_generics, _, where_clause) = generics.split_for_impl();
        leaf_dispatch_impls.push(quote! {
            impl #impl_generics #root::__private::DispatchLeaf<#slot, #ty, #execution_context>
                for #name #type_generics #where_clause
            {
                #[inline]
                fn dispatch_leaf(
                    &mut self, instruction: &#ty, context: &#execution_context,
                ) -> #root::eyre::Result<()> {
                    #body
                }
            }
        });
    }
    let (dispatch_impl_generics, _, dispatch_where_clause) = dispatch_generics.split_for_impl();
    let members: Vec<_> = (0..entries.len())
        .map(|i| format_ident!("Instruction{i}"))
        .collect();
    let syntax_types: Vec<_> = types
        .iter()
        .map(|ty| quote!(<#ty as #root::__private::InstructionSpec>::Syntax))
        .collect();
    // Print the canonical route: each segment's field name (never an alias),
    // then the dialect, then the leaf's own spelling.
    let print_impl = if entries.is_empty() {
        quote! {
            impl #root::Print for #runtime {
                fn print(&self, _: &mut dyn ::core::fmt::Write) -> ::core::fmt::Result {
                    match *self {}
                }
            }
        }
    } else {
        let arms = entries.iter().zip(&variants).map(|(entry, variant)| {
            let mut route = String::new();
            for segment in &entry.record.segments {
                match segment.source.first() {
                    Some(source) => route.push_str(&source.value()),
                    None => route.push_str(&segment.name.unraw().to_string()),
                }
                route.push_str("::");
            }
            route.push_str(&entry.record.dialect.unraw().to_string());
            route.push_str("::");
            quote! {
                Self::#variant(instruction) => {
                    out.write_str(#route)?;
                    #root::Print::print(instruction, out)
                }
            }
        });
        quote! {
            impl<#phase_parameter: #phase> #root::Print for #runtime<#phase_parameter>
            where #(#phase_parameter::#members: #root::Print),* {
                fn print(&self, out: &mut dyn ::core::fmt::Write) -> ::core::fmt::Result {
                    match self { #(#arms),* }
                }
            }
        }
    };
    let (declaration, syntax, parser_impl, lowering) = if entries.is_empty() {
        (
            quote!(pub enum #runtime {}),
            quote!(#runtime),
            quote! {
                impl<'src> #root::Parse<'src> for #runtime {
                    fn parser() -> impl #root::chumsky::Parser<'src, &'src str, Self,
                        #root::chumsky::extra::Err<#root::chumsky::error::Simple<'src, char>>> {
                        use #root::chumsky::Parser as _;
                        #root::chumsky::primitive::empty().try_map(|_, span| -> ::core::result::Result<Self, #root::chumsky::error::Simple<'src, char>> {
                            Err(#root::chumsky::error::Simple::new(None, span))
                        })
                    }
                }
            },
            quote! {
                impl<#context_parameter: ?Sized> #root::Lower<#context_parameter> for #runtime {
                    type Runtime = Self;
                    fn lower(self, _: &mut #context_parameter) -> #root::eyre::Result<Self> { match self {} }
                }
                impl<#context_parameter: ?Sized> #root::Raise<#context_parameter> for #runtime {
                    type Syntax = Self;
                    fn raise(&self, _: &#context_parameter) -> #root::eyre::Result<Self> { match *self {} }
                }
            },
        )
    } else {
        let parsers = entries.iter().zip(&variants).zip(&members).map(|((entry, variant), member)| {
            let mut prefix = quote!(#root::chumsky::primitive::empty());
            for segment in &entry.record.segments {
                let source = &segment.source;
                let branches = source.iter().map(|source| quote!(#root::chumsky::primitive::just(#source).then_ignore(#root::chumsky::primitive::just("::"))));
                prefix = quote!(#prefix.ignore_then(#root::chumsky::primitive::choice(vec![#(#branches),*])));
            }
            let dialect = LitStr::new(&entry.record.dialect.unraw().to_string(), entry.record.dialect.span());
            quote!(#prefix.ignore_then(#root::chumsky::primitive::just(#dialect))
                .then_ignore(#root::chumsky::primitive::just("::"))
                .ignore_then(<#phase_parameter::#member as #root::Parse<'src>>::parser()).map(Self::#variant).boxed())
        }).collect::<Vec<_>>();
        let lower_arms = variants.iter().zip(&syntax_types).map(|(variant, ty)| quote! {
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Lower<#context_parameter>>::lower(instruction, context)?))
        });
        let raise_arms = variants.iter().zip(&types).map(|(variant, ty)| quote! {
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Raise<#context_parameter>>::raise(instruction, context)?))
        });
        (
            quote! {
                pub enum #runtime<#phase_parameter: #phase = #root::Runtime> { #(#variants(#phase_parameter::#members)),* }
                #[doc(hidden)]
                #[allow(non_camel_case_types)]
                pub trait #phase: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq {
                    #(type #members: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq;)*
                }
                impl #phase for #root::Syntax { #(type #members = #syntax_types;)* }
                impl #phase for #root::Runtime { #(type #members = #types;)* }
            },
            quote!(#runtime<#root::Syntax>),
            quote! {
                impl<'src, #phase_parameter: #phase + 'src> #root::Parse<'src> for #runtime<#phase_parameter>
                where #(#phase_parameter::#members: #root::Parse<'src> + 'src),* {
                    fn parser() -> impl #root::chumsky::Parser<'src, &'src str, Self,
                        #root::chumsky::extra::Err<#root::chumsky::error::Simple<'src, char>>> {
                        use #root::chumsky::Parser as _;
                        #root::chumsky::primitive::choice(vec![#(#parsers),*])
                    }
                }
            },
            quote! {
                impl<#context_parameter: ?Sized> #root::Lower<#context_parameter> for #runtime<#root::Syntax>
                where #(#syntax_types: #root::Lower<#context_parameter, Runtime = #types>),* {
                    type Runtime = #runtime;
                    fn lower(self, context: &mut #context_parameter) -> #root::eyre::Result<Self::Runtime> {
                        match self { #(#lower_arms),* }
                    }
                }
                impl<#context_parameter: ?Sized> #root::Raise<#context_parameter> for #runtime
                where #(#types: #root::Raise<#context_parameter, Syntax = #syntax_types>),* {
                    type Syntax = #runtime<#root::Syntax>;
                    fn raise(&self, context: &#context_parameter) -> #root::eyre::Result<Self::Syntax> {
                        match self { #(#raise_arms),* }
                    }
                }
            },
        )
    };
    let bytecode = adapter::emit(
        root,
        item,
        entries,
        &variants,
        &types,
        &members,
        &phase_parameter,
    );
    let inspection = inspection_impl(root, &runtime, entries, &variants, &types);
    // A distinct inventory slot keeps constructor impls disjoint during
    // coherence checking, including when leaf types resolve in another crate.
    let constructors = entries.iter().zip(&types).zip(&variants).enumerate().map(
        |(slot, ((entry, ty), variant))| {
            let field = &entry.record.segments[0].name;
            let head = quote!(#field_module::__markers::#field);
            let (generics, route, bounds) = if entry.record.segments.len() > 1 {
                let child_provider = &entry.provider;
                let child_slot = entry.record.slot;
                let tail = fresh_aggregate_ident("__VihacoRouteTail", quote!(#root #item #ty));
                (
                    quote!(<#tail>),
                    quote!(#root::__private::FieldPath<#head, #tail>),
                    quote!(where #child_provider: #root::__private::RouteMatches<#child_slot, #tail>),
                )
            } else {
                (TokenStream::new(), head, TokenStream::new())
            };
            quote! {
                impl #generics #root::__private::RouteMatches<#slot, #route> for #provider::Provider #bounds {}

                impl #generics #root::IntoInstruction<#runtime, #route, #root::__private::InstructionSlot<#slot>> for #ty #bounds {
                    fn into_instruction(self) -> #runtime {
                        #runtime::#variant(self)
                    }
                }
            }
        },
    );
    let dispatch_body = if entries.is_empty() {
        quote!(match *instruction {})
    } else {
        quote!(match instruction { #(#arms),* })
    };
    Ok(quote! {
        #[doc(hidden)] #[allow(non_camel_case_types, clippy::enum_variant_names)] #[derive(Clone, Debug, PartialEq)]
        #declaration

        impl #impl_generics #root::HasInstructionSet for #name #type_generics #where_clause {
            type Runtime = #runtime;
            type Syntax = #syntax;
        }
        #inspection
        #bytecode
        #(#constructors)*
        #(#leaf_dispatch_impls)*

        #parser_impl
        #print_impl
        #lowering
        impl #root::SurfaceInstruction for #syntax {}

        impl #dispatch_impl_generics #root::Dispatch<#execution_context> for #name #type_generics #dispatch_where_clause {
            type Instruction = #runtime;
            #[inline(always)]
            fn dispatch(&mut self, instruction: &#runtime, context: &#execution_context) -> #root::eyre::Result<()> {
                #dispatch_body
            }
        }
    })
}

/// Emit inspection for the resolved aggregate using its generated routes and leaves.
fn inspection_impl(
    root: &Path,
    runtime: &Ident,
    entries: &[Entry],
    variants: &[Ident],
    types: &[Type],
) -> TokenStream {
    let inspect_arms = entries.iter().zip(variants).zip(types).map(|((entry, variant), ty)| {
        let path = entry.record.segments.iter().map(|segment| segment.name.unraw().to_string());
        let dialect = entry.record.dialect.unraw().to_string();
        quote! {
            Self::#variant(leaf) => #root::__private::InspectOperands::inspect_operands(leaf, |operands| {
                inspect(#root::__private::InstructionView {
                    device_path: &[#(#path),*],
                    dialect: #dialect,
                    mnemonic: <#ty as #root::__private::InstructionSpec>::MNEMONIC,
                    operands,
                    leaf,
                })
            })
        }
    });
    let inspect_body = if entries.is_empty() {
        quote!(match *self {})
    } else {
        quote!(match self { #(#inspect_arms),* })
    };
    quote! {
        impl #root::__private::InspectInstruction for #runtime {
            fn inspect<__VihacoResult>(
                &self,
                inspect: impl FnOnce(#root::__private::InstructionView<'_>) -> __VihacoResult,
            ) -> __VihacoResult {
                #inspect_body
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_preserves_original_type_arguments_and_adds_execution_context() {
        let root = syn::parse_quote!(framework);
        let item: ItemStruct = syn::parse_quote!(
            struct Machine<T: Clone>
            where
                T: Default,
            {
                state: T,
            }
        );
        let entry = Entry {
            record: Record {
                segments: vec![Segment {
                    name: syn::parse_quote!(cpu),
                    source: vec![],
                }],
                dialect: syn::parse_quote!(arithmetic),
                leaf: syn::parse_quote!(Add),
                slot: 0,
                dialect_index: 0,
                opcode: 0,
                unit: false,
                codes: vec![],
            },
            instruction: syn::parse_quote!(arithmetic::Add),
            provider: syn::parse_quote!(CpuProvider),
        };
        let output: syn::File = syn::parse2(aggregate(&root, &item, &[entry]).unwrap()).unwrap();
        let implementation = output
            .items
            .iter()
            .find_map(|item| {
                let syn::Item::Impl(implementation) = item else {
                    return None;
                };
                implementation
                    .trait_
                    .as_ref()
                    .filter(|(_, path, _)| path.segments.last().unwrap().ident == "Dispatch")
                    .map(|_| implementation)
            })
            .expect("direct Dispatch implementation");
        let Type::Path(target) = implementation.self_ty.as_ref() else {
            panic!("named target")
        };
        assert_eq!(target.path.segments.len(), 1);
        assert_eq!(target.path.segments[0].ident, "Machine");
        let syn::PathArguments::AngleBracketed(arguments) = &target.path.segments[0].arguments
        else {
            panic!("original type arguments")
        };
        assert_eq!(arguments.args.len(), 1);
        assert!(
            matches!(&arguments.args[0], syn::GenericArgument::Type(Type::Path(ty)) if ty.path.is_ident("T"))
        );
        assert_eq!(implementation.generics.params.len(), 2);
        let syn::GenericParam::Type(parameter) = &implementation.generics.params[0] else {
            panic!("original parameter")
        };
        assert_eq!(parameter.ident, "T");
        assert_eq!(parameter.bounds.len(), 1);
        assert!(
            matches!(&parameter.bounds[0], syn::TypeParamBound::Trait(bound) if bound.path.is_ident("Clone"))
        );
        let predicates = &implementation
            .generics
            .where_clause
            .as_ref()
            .unwrap()
            .predicates;
        assert_eq!(predicates.len(), 2);
        let syn::WherePredicate::Type(predicate) = &predicates[0] else {
            panic!("original where predicate")
        };
        assert!(matches!(&predicate.bounded_ty, Type::Path(ty) if ty.path.is_ident("T")));
        assert_eq!(predicate.bounds.len(), 1);
        assert!(
            matches!(&predicate.bounds[0], syn::TypeParamBound::Trait(bound) if bound.path.is_ident("Default"))
        );
        let syn::WherePredicate::Type(step) = &predicates[1] else {
            panic!("generated step predicate")
        };
        assert!(matches!(&step.bounded_ty, Type::Path(ty) if ty.path.is_ident("Self")));
        assert_eq!(step.bounds.len(), 1);
        assert!(matches!(&step.bounds[0], syn::TypeParamBound::Trait(bound)
                if bound.path.segments.last().is_some_and(|segment| segment.ident == "Step")));
    }

    #[test]
    fn readable_names_preserve_segment_boundaries_and_underscores() {
        fn name(fields: &[&str]) -> String {
            variant(&Record {
                segments: fields
                    .iter()
                    .map(|field| Segment {
                        name: syn::parse_str(field).unwrap(),
                        source: vec![],
                    })
                    .collect(),
                dialect: syn::parse_quote!(arithmetic),
                leaf: syn::parse_quote!(Add),
                slot: 0,
                dialect_index: 0,
                opcode: 0,
                unit: false,
                codes: vec![],
            })
            .to_string()
        }
        assert_eq!(name(&["cpu"]), "V_cpu__arithmetic__Add");
        assert_eq!(name(&["cpu_2"]), "V_cpu_u2__arithmetic__Add");
        assert_ne!(name(&["a", "bc"]), name(&["ab", "c"]));
        assert_ne!(name(&["a__b"]), name(&["a", "b"]));
        assert_eq!(name(&["r#type", "Δ"]), "V_type__Δ__arithmetic__Add");
    }
}
