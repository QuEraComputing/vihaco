// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::*;
use convert_case::{Case, Casing};
use std::collections::BTreeMap;

#[derive(Default)]
struct Names(BTreeMap<Ident, Names>);

impl Names {
    fn emit(&self) -> TokenStream {
        self.0
            .iter()
            .map(|(name, child)| {
                if child.0.is_empty() {
                    quote!(pub struct #name;)
                } else {
                    let nested = child.emit();
                    quote!(pub mod #name { #nested })
                }
            })
            .collect()
    }
}

/// Generate the single legal transition for this key: the slot is empty
/// before insertion and contains the handler afterward. Other slots keep
/// their existing types and values.
fn insert_impl(
    ri: &TokenStream,
    ns: &Ident,
    key: &TokenStream,
    slots: &[Ident],
    idx: &[syn::Index],
    i: usize,
) -> TokenStream {
    let rest = slots
        .iter()
        .enumerate()
        .filter_map(|(n, s)| (n != i).then_some(s));
    let mut before: Vec<_> = slots.iter().map(|s| quote!(#s)).collect();
    let mut after = before.clone();
    let mut values: Vec<_> = idx.iter().map(|j| quote!(self.#j)).collect();
    before[i] = quote!(#ri::Empty);
    after[i] = quote!(#ri::Filled<F>);
    values[i] = quote!(#ri::Filled(handler));
    quote!(impl<F,#(#rest),*> #ri::Insert<#key,F> for #ns::Slots<#(#before),*> {
        type Out=#ns::Slots<#(#after),*>;
        fn insert(self,_:#key,handler:F)->Self::Out {#ns::Slots(#(#values),*)}
    })
}

/// Extend the machine's generics with the borrowed ticket, backend policy and handler slots.
fn dispatch_generics(
    generics: &syn::Generics,
    ri: &TokenStream,
    runtime: &Ident,
    slots: &[Ident],
) -> syn::Generics {
    let mut dispatch_g = generics.clone();
    dispatch_g.params.insert(0, syn::parse_quote!('__leaf));
    dispatch_g
        .make_where_clause()
        .predicates
        .push(syn::parse_quote!(__Ticket:#ri::Ticket<'__leaf,#runtime>));
    dispatch_g.params.push(syn::parse_quote!(__Ctx:?Sized));
    dispatch_g.params.push(syn::parse_quote!(__Ticket));
    for s in slots {
        dispatch_g.params.push(syn::parse_quote!(#s));
    }
    dispatch_g
        .params
        .push(syn::parse_quote!(__Policy:#ri::PolicyHandle<'__leaf>));
    dispatch_g
}

/// The generated selector shares its match arms across both calling conventions.
struct DispatchMode {
    action: Ident,
    selector: Ident,
    method: Ident,
    issue: Ident,
    callable: Ident,
    asyncness: TokenStream,
    wait: TokenStream,
}

impl DispatchMode {
    fn synchronous() -> Self {
        Self {
            action: format_ident!("SyncAction"),
            selector: format_ident!("SyncSelect"),
            method: format_ident!("select_sync"),
            issue: format_ident!("issue_sync"),
            callable: format_ident!("FnOnce"),
            asyncness: quote!(),
            wait: quote!(),
        }
    }

    fn asynchronous() -> Self {
        Self {
            action: format_ident!("AsyncAction"),
            selector: format_ident!("AsyncSelect"),
            method: format_ident!("select_async"),
            issue: format_ident!("issue_async"),
            callable: format_ident!("AsyncFnOnce"),
            asyncness: quote!(async),
            wait: quote!(.await),
        }
    }
}

/// All context, ticket and factory types are generic here. Existing machines
/// can acquire new context types in crates that the machine never depended on.
pub(super) fn emit(root: &Path, item: &ItemStruct, entries: &[Entry]) -> TokenStream {
    let machine = &item.ident;
    let visibility = &item.vis;
    let ns = format_ident!(
        "{}_routes",
        machine.unraw().to_string().to_case(Case::Snake)
    );
    let provider = module_ident(machine);
    let runtime = runtime_ident(machine);
    let ri = quote!(#root::route_inventory);
    let (impl_g, ty_g, where_g) = item.generics.split_for_impl();
    let machine_ty = quote!(#machine #ty_g);
    let mut names = Names::default();
    let slots: Vec<_> = (0..entries.len())
        .map(|i| format_ident!("__Slot{i}"))
        .collect();
    let other: Vec<_> = (0..entries.len())
        .map(|i| format_ident!("__Other{i}"))
        .collect();
    let idx: Vec<_> = (0..entries.len()).map(syn::Index::from).collect();
    let empty: Vec<_> = slots.iter().map(|_| quote!(#ri::Empty)).collect();
    let mut key_impls = Vec::new();
    let mut inserts = Vec::new();
    let mut leaves = Vec::new();
    let mut captures = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let path: Vec<_> = entry.record.names().collect();
        let mut n = &mut names;
        for seg in &path {
            n = n.0.entry((*seg).clone()).or_default();
        }
        let key = quote!(#ns::#(#path)::*);
        let j = &idx[i];
        let leaf = quote!(<#provider::Provider as #root::__private::LeafAt<#j>>::Instruction);
        key_impls.push(
            quote! { impl #impl_g #ri::Key<#machine_ty> for #key #where_g { type Leaf = #leaf; } },
        );
        // The key identifies one tuple position. Only Empty implements insertion
        // here, so attaching a second handler fails during trait resolution.
        inserts.push(insert_impl(&ri, &ns, &key, &slots, &idx, i));
        let s = &slots[i];
        let var = variant(&entry.record);
        let local = format_ident!("factory_{i}");
        captures.push(quote!(let #local=self.#j.0;));
        leaves.push((s, var, local, leaf));
    }
    // Capture each callable by value so a prepared invocation can outlive
    // the provider group. Function items add no bytes to the capture.
    let defs = names.emit();
    let dispatch_g = dispatch_generics(&item.generics, &ri, &runtime, &slots);
    let type_params = item
        .generics
        .params
        .iter()
        .map(|p| match p {
            syn::GenericParam::Type(p) => p.ident.to_token_stream(),
            syn::GenericParam::Const(p) => p.ident.to_token_stream(),
            syn::GenericParam::Lifetime(p) => p.lifetime.to_token_stream(),
        })
        .collect::<Vec<_>>();
    let selection = Selectors {
        root,
        ri: &ri,
        ns: &ns,
        machine_ty: &machine_ty,
        runtime: &runtime,
        slots: &slots,
        leaves: &leaves,
        captures: &captures,
        type_params: &type_params,
    }
    .emit(dispatch_g);

    quote! {
        #visibility mod #ns {
            #[derive(Default)]
            pub struct Slots<#(#slots),*>(#(pub(super) #slots),*);
            #defs
        }
        impl #impl_g #ri::Inventory for #machine_ty #where_g {
            type Empty = #ns::Slots<#(#empty),*>;
        }
        #(#key_impls)* #(#inserts)*
        impl<#(#slots,)*#(#other),*> #ri::Merge<#ns::Slots<#(#other),*>> for #ns::Slots<#(#slots),*>
        where #(#slots:#ri::Disjoint<#other>),*{
            type Out=#ns::Slots<#(#slots::Out),*>;
            fn merge(self,rhs:#ns::Slots<#(#other),*>)->Self::Out{
                #ns::Slots(#(#ri::Disjoint::combine(self.#idx,rhs.#idx)),*)
            }
        }
        impl<#(#slots),*> #ri::Full for #ns::Slots<#(#ri::Filled<#slots>),*>{}
        #selection
    }
}

/// Inputs common to both completed-slot selectors. Each leaf records the slot type,
/// instruction variant, captured handler name, and concrete instruction type.
struct Selectors<'a> {
    root: &'a Path,
    ri: &'a TokenStream,
    ns: &'a Ident,
    machine_ty: &'a TokenStream,
    runtime: &'a Ident,
    slots: &'a [Ident],
    leaves: &'a [(&'a Ident, Ident, Ident, TokenStream)],
    captures: &'a [TokenStream],
    type_params: &'a [TokenStream],
}

impl Selectors<'_> {
    /// Require every leaf to support the calling convention, then generate one exhaustive match.
    fn emit(self, dispatch_g: syn::Generics) -> TokenStream {
        let Self {
            root,
            ri,
            ns,
            machine_ty,
            runtime,
            slots,
            leaves,
            captures,
            type_params,
        } = self;
        // Only the mode-specific leaf bound and invocation differ. Both modes
        // dispatch once on the already generated instruction enum.
        let mut selection = TokenStream::new();
        for mode in [DispatchMode::asynchronous(), DispatchMode::synchronous()] {
            let DispatchMode {
                action,
                selector,
                method,
                issue,
                callable,
                asyncness,
                wait,
            } = mode;
            let mut g = dispatch_g.clone();
            let mut arms = Vec::new();
            for (slot, var, local, leaf) in leaves {
                g.make_where_clause().predicates.push(syn::parse_quote! {
                #slot: #ri::#action<'__leaf, #machine_ty, __Ctx, __Ticket, #leaf, __Policy::Policy>
            });
                arms.push(
                quote! {
                    #runtime::#var(leaf) => #local.#issue(ticket, leaf, machine, context, policy.policy())#wait
                },
            );
            }
            let (dispatch, _, where_d) = g.split_for_impl();
            let body = if arms.is_empty() {
                quote!(match *ticket.instruction() {})
            } else {
                quote!(match ticket.instruction(){#(#arms),*})
            };
            selection.extend(quote! {
            impl #dispatch #ri::#selector<'__leaf, #machine_ty, __Ctx, __Ticket, __Policy>
                for #ns::Slots<#(#ri::Filled<#slots>),*> #where_d
            {
                fn #method(&self, ticket: __Ticket, policy: __Policy)
                  -> impl ::core::ops::#callable(&mut #machine_ty, &__Ctx) -> #root::eyre::Result<()>
                    + use<'__leaf, #(#type_params,)* __Ctx, __Ticket, __Policy, #(#slots),*>
                {
                    #(#captures)*
                    #asyncness move |machine: &mut #machine_ty, context: &__Ctx| {#body}
                }
            }
        });
        }
        selection
    }
}
