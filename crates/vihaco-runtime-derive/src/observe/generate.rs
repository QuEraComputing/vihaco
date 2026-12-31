// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Emit calls in declaration order. Unit effects are consumed locally.

use super::signature::Handler;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{ItemImpl, Path, Type};

fn follow_up(root: &Path, handler: &Handler<'_>, effect: &Type) -> TokenStream {
    let method = &handler.method.sig.ident;
    let local = handler.effect;
    if handler.is_unit() {
        quote! {
            let __follow_ups: #root::Effects<#local> =
                ::std::convert::Into::<#root::Effects<_>>::into(self.#method(effect)?);
            for () in __follow_ups {}
        }
    } else {
        quote! {
            effects = effects.extend(
                ::std::convert::Into::<#root::Effects<_>>::into(self.#method(effect)?)
                    .map(::std::convert::Into::<#effect>::into)
            );
        }
    }
}

pub(super) fn emit(
    root: &Path,
    item: &ItemImpl,
    event: &Path,
    handlers: &[Handler<'_>],
    effect: &Type,
    error: &Type,
) -> TokenStream {
    let self_ty = &item.self_ty;
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let calls = handlers
        .iter()
        .map(|handler| follow_up(root, handler, effect));
    quote! {
        impl #impl_generics #root::Observe<#event> for #self_ty #where_clause {
            type Effect = #effect;
            type Error = #error;

            fn observe(
                &mut self,
                effect: &#event,
            ) -> ::std::result::Result<#root::Effects<Self::Effect>, Self::Error> {
                let mut effects = #root::Effects::none();
                #(#calls)*
                Ok(effects)
            }
        }
    }
}
