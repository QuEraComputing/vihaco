// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::*;
use crate::ParsedModule;
use vihaco_bytecode::{NoContext, SSTFile};

// No Clone implementation: parsing and iteration must not require one.
#[derive(Debug, PartialEq, vihaco_parser_derive::Parse)]
#[syntax_class(metadata, head = "device")]
enum Declaration {
    #[pattern = "gain $0"]
    Gain(u64),
    #[pattern = "name $0"]
    Name(String),
}

#[test]
fn declarations_preserve_order_and_support_comments_and_owned_iteration() -> eyre::Result<()> {
    let headers = HeaderDeclarations::<Declaration>::from_text(
        "; configuration\ndevice gain 2\n  device name \"controller\" ; end\n",
    )?;
    assert_eq!(
        headers.into_iter().collect::<Vec<_>>(),
        [Declaration::Gain(2), Declaration::Name("controller".into())]
    );
    Ok(())
}

#[test]
fn empty_headers_are_valid_collections() -> eyre::Result<()> {
    assert!(
        HeaderDeclarations::<Declaration>::from_text(" ; no declarations\n\n")?
            .0
            .is_empty()
    );
    Ok(())
}

#[test]
fn invalid_declarations_and_statements_sharing_a_line_are_rejected() {
    for source in [
        "device gain",
        "device unknown 2",
        "device gain invalid",
        "device gain 2 trailing",
        "device gain 2 device gain 3",
        "device gain\n2",
    ] {
        assert!(HeaderDeclarations::<Declaration>::from_text(source).is_err());
    }
}

#[test]
fn collections_are_parsed_through_the_section_header_interface() -> eyre::Result<()> {
    #[derive(vihaco_parser_derive::Parse)]
    #[syntax_class(instruction, head = "example")]
    enum Instruction {
        Halt,
    }

    let file = SSTFile::<NoContext>::from_text(
        "sst v3\n.section main\n.header\ndevice gain 2\n.text\n@main: example.halt\n",
    )?;
    let parsed = ParsedModule::<Instruction, HeaderDeclarations<Declaration>>::parse_section(
        file.section("main").expect("main section"),
    )?;
    assert_eq!(parsed.header.0, [Declaration::Gain(2)]);
    assert_eq!(parsed.code.len(), 1);
    assert_eq!(parsed.symbols[0].name, "main");
    Ok(())
}

#[test]
fn types_nested_too_deep_are_named_in_the_parse_error() {
    use vihaco_module::module::ProgramDirective;
    use vihaco_module::module::TypeExpr;

    let deep = format!("{}i64", "array ".repeat(TypeExpr::MAX_ARRAY_DEPTH + 1));
    for declaration in [
        format!(".func @main(p: {deep}), locals 1"),
        format!(".func @main() -> ({deep}), locals 0"),
        format!(".func @main() -> (u64, {deep}), locals 0"),
        format!(".type @Point struct(x: {deep})"),
    ] {
        let err = HeaderDeclarations::<ProgramDirective>::from_text(&declaration).unwrap_err();
        assert!(
            err.to_string()
                .contains("array type nested 33 levels deep; at most 32 are allowed"),
            "{err}"
        );
    }
}

#[test]
fn array_words_in_filenames_and_comments_do_not_mask_parse_errors() {
    use vihaco_module::module::ProgramDirective;
    use vihaco_module::module::TypeExpr;

    let words = "array ".repeat(TypeExpr::MAX_ARRAY_DEPTH + 1);
    for declaration in [
        format!(r#".file "{words}source.sst" trailing"#),
        format!(r#".file "an escaped quote \" {words}source.sst" trailing"#),
        format!(".func @main(\n; {words}u64\nx: u64), locals 1 trailing"),
    ] {
        let parsed = crate::parse_declarations::<ProgramDirective>(&declaration);
        let [error] = parsed.errors.as_slice() else {
            panic!("expected one diagnostic, got {:?}", parsed.errors);
        };
        assert_eq!(&declaration[error.span.clone()], "trailing");
        assert_eq!(error.label, "one declaration per line");
    }
}
