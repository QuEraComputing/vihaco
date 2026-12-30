// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Validate inline dialect items and emit parsers in their original scope.

mod generate;
mod validate;

use proc_macro2::TokenStream;
use syn::{ItemMod, Path, Result};

struct Dialect {
    module: ItemMod,
    parent_root: Path,
    root: Path,
    /// Positions in the authored module, in opcode order.
    leaves: Vec<usize>,
}

/// Validate an inline dialect declaration and generate instruction syntax parsers.
pub(crate) fn expand(options: TokenStream, item: TokenStream) -> Result<TokenStream> {
    if !options.is_empty() {
        return Err(syn::Error::new_spanned(
            options,
            "#[dialect] takes no arguments",
        ));
    }
    let module = syn::parse2(item)?;
    let declaration = validate::validate(module)?;
    generate::emit(declaration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn expansion_exposes_declarations_to_rust_formatters() {
        let expanded = expand(
            TokenStream::new(),
            quote! {
                #[vihaco(crate = crate)]
                mod control {
                    #[instruction]
                    pub struct Halt;
                }
            },
        )
        .unwrap();
        let file: syn::File = syn::parse2(expanded).unwrap();
        let formatted = prettyplease::unparse(&file);
        assert!(
            formatted.contains("#[__vihaco_runtime(Halt)]"),
            "{formatted}"
        );
        assert!(formatted.contains("pub struct Halt;"), "{formatted}");
        assert!(
            formatted.contains("\n    pub struct __VihacoDialect;\n"),
            "{formatted}"
        );
        assert!(
            formatted.contains("\n    impl crate::__private::DialectSpec for __VihacoDialect {\n"),
            "{formatted}"
        );
        assert!(!formatted.contains("__dialect_parsers!"), "{formatted}");
    }
}
