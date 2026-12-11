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

// All context, ticket and factory types are generic here. Existing machines
// can acquire new context types in crates that the machine never depended on.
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
        key_impls
            .push(quote!(impl #impl_g #ri::Key<#machine_ty> for #key #where_g {type Leaf=#leaf;}));
        // The key identifies one tuple position. Only Empty implements insertion
        // here, so attaching a second handler fails during trait resolution.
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
        inserts.push(
            quote!(impl<F,#(#rest),*> #ri::Insert<#key,F> for #ns::Slots<#(#before),*> {
                type Out=#ns::Slots<#(#after),*>;
                fn insert(self,_:#key,handler:F)->Self::Out {#ns::Slots(#(#values),*)}
            }),
        );
        let s = &slots[i];
        let var = variant(&entry.record);
        let local = format_ident!("factory_{i}");
        captures.push(quote!(let #local=self.#j.0;));
        leaves.push((s, var, local, leaf));
    }
    // Capture each callable by value so a prepared invocation can outlive
    // the provider group. Function items add no bytes to the capture.
    let defs = names.emit();
    let mut dispatch_g = item.generics.clone();
    dispatch_g.params.insert(0, syn::parse_quote!('__leaf));
    dispatch_g
        .make_where_clause()
        .predicates
        .push(syn::parse_quote!(__Ticket:#ri::Ticket<'__leaf,#runtime>));
    dispatch_g.params.push(syn::parse_quote!(__Ctx:?Sized));
    dispatch_g.params.push(syn::parse_quote!(__Ticket));
    for s in &slots {
        dispatch_g.params.push(syn::parse_quote!(#s));
    }
    dispatch_g
        .params
        .push(syn::parse_quote!(__Policy:#ri::PolicyHandle<'__leaf>));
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
    // Only the mode-specific leaf bound and invocation differ. Both modes
    // dispatch once on the already generated instruction enum.
    let mut selection = TokenStream::new();
    for synchronous in [false, true] {
        let (action, select, method, issue, callable, asyncness, wait) = if synchronous {
            (
                quote!(SyncAction),
                quote!(SelectSync),
                quote!(select_sync),
                quote!(issue_sync),
                quote!(FnOnce),
                quote!(),
                quote!(),
            )
        } else {
            (
                quote!(Action),
                quote!(Select),
                quote!(select),
                quote!(issue),
                quote!(AsyncFnOnce),
                quote!(async),
                quote!(.await),
            )
        };
        let mut g = dispatch_g.clone();
        let mut arms = Vec::new();
        for (slot, var, local, leaf) in &leaves {
            g.make_where_clause().predicates.push(syn::parse_quote!(#slot:#ri::#action<'__leaf,#machine_ty,__Ctx,__Ticket,#leaf,__Policy::Policy>));
            arms.push(
                quote!(#runtime::#var(leaf)=>#local.#issue(ticket,leaf,m,c,policy.policy())#wait),
            );
        }
        let (dispatch, _, where_d) = g.split_for_impl();
        let body = if arms.is_empty() {
            quote!(match *ticket.instruction() {})
        } else {
            quote!(match ticket.instruction(){#(#arms),*})
        };
        selection.extend(quote! {
            impl #dispatch #ri::#select<'__leaf,#machine_ty,__Ctx,__Ticket,__Policy> for #ns::Slots<#(#ri::Filled<#slots>),*> #where_d{
                fn #method(&self,ticket:__Ticket,policy:__Policy)
                  ->impl ::core::ops::#callable(&mut #machine_ty,&__Ctx)->#root::eyre::Result<()> + use<'__leaf,#(#type_params,)*__Ctx,__Ticket,__Policy,#(#slots),*>{
                    #(#captures)*
                    #asyncness move |m:&mut #machine_ty,c:&__Ctx| {#body}
                }
            }
        });
    }
    quote! {
        #visibility mod #ns {
            #[derive(Default)]
            pub struct Slots<#(#slots),*>(#(pub(super) #slots),*);
            #defs
        }
        impl #impl_g #ri::Inventory for #machine_ty #where_g {type Empty=#ns::Slots<#(#empty),*>;}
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
