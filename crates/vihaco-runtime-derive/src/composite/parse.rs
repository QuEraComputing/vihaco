// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Parse field helpers and enforce uniqueness across the declaration.

use super::{Composite, Device, Field};
use crate::common::{gates, resolve_root, strip_attrs};
use proc_macro2::Span;
use std::collections::HashSet;
use syn::{
    Fields, Ident, ItemStruct, LitStr, Meta, Path, Result, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
};

struct DeviceArgs {
    code: Option<syn::LitInt>,
    aliases: Vec<LitStr>,
}

impl Parse for DeviceArgs {
    /// Read a device code and source aliases for subsequent declaration validation.
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let code = if input.peek(syn::LitInt) {
            let code = input.parse::<syn::LitInt>()?;
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
            Some(code)
        } else {
            None
        };
        let mut aliases = Vec::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key != "alias" {
                return Err(syn::Error::new(
                    key.span(),
                    "expected alias = \"source segment\"",
                ));
            }
            input.parse::<Token![=]>()?;
            aliases.push(input.parse()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(Self { code, aliases })
    }
}

/// Validate a field name or alias as one unambiguous source instruction segment.
fn segment(value: &str, span: Span) -> Result<()> {
    if value.is_empty()
        || value.contains("::")
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(syn::Error::new(
            span,
            "source segment must be nonempty and contain no whitespace, control characters, or `::`",
        ));
    }
    Ok(())
}

/// Record a declaration-local identity, reporting duplicates at the authored span.
fn insert<T: Eq + std::hash::Hash>(
    seen: &mut HashSet<T>,
    value: T,
    span: Span,
    message: &str,
) -> Result<()> {
    if !seen.insert(value) {
        return Err(syn::Error::new(span, message));
    }
    Ok(())
}

fn helpers(field: &syn::Field) -> Result<(Option<DeviceArgs>, bool)> {
    let mut device = None;
    let mut program = false;
    for attr in &field.attrs {
        if attr.path().is_ident("program") {
            if !matches!(attr.meta, Meta::Path(_)) {
                return Err(syn::Error::new_spanned(
                    attr,
                    "execution field helpers take no arguments",
                ));
            }
            if program {
                return Err(syn::Error::new_spanned(
                    attr,
                    "duplicate execution field helper",
                ));
            }
            program = true;
        } else if attr.path().is_ident("device") {
            if device.is_some() {
                return Err(syn::Error::new_spanned(attr, "duplicate #[device] helper"));
            }
            device = Some(match &attr.meta {
                Meta::Path(_) => DeviceArgs {
                    code: None,
                    aliases: Vec::new(),
                },
                Meta::List(_) => attr.parse_args()?,
                _ => {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "expected #[device] or #[device(...)]",
                    ));
                }
            });
        }
        if attr.path().is_ident("loadable") {
            return Err(syn::Error::new_spanned(
                attr,
                "#[loadable] was removed: sections are flat; construct an image from `file.section(name)` and pair it with `Loadable`",
            ));
        }
    }
    Ok((device, program))
}

fn child_path(ty: &Type, generics: &syn::Generics) -> Result<Path> {
    let Type::Path(child) = ty else {
        return Err(syn::Error::new_spanned(
            ty,
            "instruction inventory requires a named child declaration path",
        ));
    };
    let first = &child
        .path
        .segments
        .first()
        .expect("nonempty type path")
        .ident;
    if child.qself.is_some()
        || first == "Self"
        || generics.type_params().any(|param| param.ident == *first)
    {
        return Err(syn::Error::new_spanned(
            ty,
            "instruction inventory requires a named child declaration path; generic and associated child declarations cannot be inferred",
        ));
    }
    Ok(child.path.clone())
}

#[derive(Default)]
struct Devices {
    codes: HashSet<u8>,
    sources: HashSet<String>,
}

impl Devices {
    fn validate(
        &mut self,
        field: &syn::Field,
        args: DeviceArgs,
        generics: &syn::Generics,
    ) -> Result<Device> {
        let ident = field.ident.as_ref().expect("named field");
        let source = ident.unraw().to_string();
        if !gates(&field.attrs).is_empty() {
            return Err(syn::Error::new(
                ident.span(),
                "conditional device fields are unsupported; gate the composite",
            ));
        }
        segment(&source, ident.span())?;
        insert(
            &mut self.sources,
            source,
            ident.span(),
            "duplicate device source segment",
        )?;
        let code = args.code.ok_or_else(|| {
            syn::Error::new(ident.span(), "every #[device] requires an explicit u8 code")
        })?;
        let value = code.base10_parse::<u8>()?;
        insert(
            &mut self.codes,
            value,
            ident.span(),
            "duplicate device code",
        )?;
        // Normalize spelling and suffix while keeping diagnostics on the literal.
        let code = syn::LitInt::new(&value.to_string(), code.span());
        for alias in &args.aliases {
            segment(&alias.value(), alias.span())?;
            insert(
                &mut self.sources,
                alias.value(),
                alias.span(),
                "duplicate device source segment",
            )?;
        }
        Ok(Device {
            code,
            aliases: args.aliases,
            path: child_path(&field.ty, generics)?,
        })
    }
}

/// Validate device codes and aliases while collecting device fields.
pub(super) fn parse(mut item: ItemStruct) -> Result<Composite> {
    let root = resolve_root(&item.attrs)?;
    strip_attrs(&mut item.attrs, &["vihaco"]);
    let Fields::Named(named) = &mut item.fields else {
        return Err(syn::Error::new_spanned(
            &item,
            "typed composites require named fields",
        ));
    };
    let mut fields = Vec::with_capacity(named.named.len());
    let mut devices = Devices::default();
    for field in &mut named.named {
        let ident = field.ident.clone().expect("named field");
        let source = ident.unraw().to_string();
        let (args, program) = helpers(field)?;
        let device = args
            .map(|args| devices.validate(field, args, &item.generics))
            .transpose()?;
        if program && device.is_none() {
            return Err(syn::Error::new(
                ident.span(),
                "#[program] requires a #[device] field",
            ));
        }
        strip_attrs(&mut field.attrs, &["device", "program"]);
        fields.push(Field {
            ident,
            ty: field.ty.clone(),
            device,
            source,
            visibility: field.vis.clone(),
            gates: gates(&field.attrs),
            program,
        });
    }
    if fields.iter().filter(|f| f.program).count() > 1 {
        return Err(syn::Error::new_spanned(
            &item,
            "only one #[program] field is supported",
        ));
    }
    Ok(Composite { item, root, fields })
}
