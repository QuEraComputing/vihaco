// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Name rules shared by header parsing, types and binary module validation.
use chumsky::{error::Simple, extra, prelude::*};
use std::fmt;

type E<'src> = extra::Err<Simple<'src, char>>;

/// True for unprefixed SST label, function, parameter, type and field names.
pub fn is_program_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(name_char)
}

/// Characters allowed in a symbol or parameter name.
fn name_char(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c,
            ':' | '@' | ',' | ';' | '(' | ')' | '{' | '}' | '[' | ']' | '"' | '\'' | '`'
        )
}

pub(crate) fn name<'src>() -> impl Parser<'src, &'src str, String, E<'src>> + Clone {
    any()
        .filter(|c: &char| name_char(*c))
        .repeated()
        .at_least(1)
        .collect::<String>()
}

pub(crate) fn print_name(text: &str, out: &mut dyn fmt::Write) -> fmt::Result {
    // A name that starts like an arrow or a number is still a valid name;
    // only the characters matter.
    if !is_program_name(text) {
        return Err(fmt::Error);
    }
    out.write_str(text)
}
