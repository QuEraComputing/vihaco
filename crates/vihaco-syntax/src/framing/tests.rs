// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::*;

fn sst(body: &str) -> String {
    format!("sst v{SST_VERSION}\n{body}")
}

fn parse_sst(body: &str) -> eyre::Result<SSTFile> {
    SSTFile::from_text(&sst(body))
}

#[test]
fn parses_sst_flat_sections() {
    let parsed = parse_sst(
        ".section cpu  ; the controller\n\
         .header\n    cpu header\n\
         .text\n    cpu text\n\n\
         .section alu\n\
         .text\n    alu text\n",
    )
    .unwrap();

    assert_eq!(
        parsed.sections().map(|s| s.name()).collect::<Vec<_>>(),
        ["cpu", "alu"]
    );

    let cpu = parsed.section("cpu").unwrap();
    assert_eq!(cpu.header_text(), "    cpu header\n");
    assert_eq!(cpu.text(), "    cpu text\n\n");

    let alu = parsed.section("alu").unwrap();
    assert_eq!(alu.header_text(), "");
    assert_eq!(alu.text(), "    alu text\n");
}

#[test]
fn sst_blocks_may_appear_in_either_order() {
    let parsed = parse_sst(".section main\n.text\nt\n.header\nh\n").unwrap();
    let main = parsed.section("main").unwrap();
    assert_eq!(main.header_text(), "h\n");
    assert_eq!(main.text(), "t\n");
}

#[test]
fn sst_block_content_is_passed_through_verbatim() {
    // Lines that merely resemble directives belong to the enclosing block.
    let body = "  .texture 1\n  sst value\n  ; comment\n  .section_like x\n";
    let parsed = parse_sst(&format!(".section main\n.text\n{body}")).unwrap();
    assert_eq!(parsed.section("main").unwrap().text(), body);
}

#[test]
fn parses_sst_with_crlf_line_endings_and_indented_directives() {
    let parsed = parse_sst("\t.section main\r\n  .text\r\nbody\r\n").unwrap();
    assert_eq!(parsed.section("main").unwrap().text(), "body\r\n");
}

#[test]
fn parses_sst_file_with_no_sections() {
    let parsed = SSTFile::from_text("sst v3\n").unwrap();
    assert_eq!(parsed.sections().len(), 0);
}

#[test]
fn rejects_removed_global_blocks() {
    for body in [
        ".global\n",
        ".global\ncpu\n.section main\n",
        ".global arg\n",
        ".section main\n.header\n.global\n",
        ".section main\n.text\n.global\n",
    ] {
        let error = parse_sst(body).unwrap_err();
        assert!(
            error.to_string().contains("`.global` was removed"),
            "{error}"
        );
    }
}

#[test]
fn recovering_scan_isolates_removed_blocks() {
    let text = concat!(
        "sst v3\r\n.section a\r\n.header\r\n.global_rate 5\r\n",
        "  .global ; bad\r\nignored\r\n",
        ".text\r\nprint \".global\"\r\n; .global\r\n",
        ".global\r\nignored\r\n",
        ".section b\r\n.text\r\nhalt\r\n",
    );
    let layout = scan_sst(text);
    assert_eq!(layout.errors.len(), 2);
    assert_eq!(layout.errors[0].line, 5);
    assert_eq!(&text[layout.errors[0].span.clone()], ".global");
    assert_eq!(layout.errors[1].line, 10);
    let a = &layout.sections[0];
    assert_eq!(
        &text[a.header.as_ref().unwrap().body.clone()],
        ".global_rate 5\r\n"
    );
    assert_eq!(
        &text[a.text.as_ref().unwrap().body.clone()],
        "print \".global\"\r\n; .global\r\n"
    );
    assert_eq!(
        &text[layout.sections[1].text.as_ref().unwrap().body.clone()],
        "halt\r\n"
    );
}

#[test]
fn rejects_sst_bad_or_missing_version() {
    let err = SSTFile::from_text("sst v1\n.section main\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("unsupported sst version 1 (expected 3)"),
        "{err}"
    );

    let err = SSTFile::from_text(".section main\n").unwrap_err();
    assert!(err.to_string().contains("expected `sst v3`"), "{err}");

    let err = SSTFile::from_text("").unwrap_err();
    assert!(err.to_string().contains("expected `sst v3`"), "{err}");
}

#[test]
fn rejects_sst_duplicate_sections() {
    let err = parse_sst(".section cpu\n.section cpu\n").unwrap_err();
    assert!(
        err.to_string().contains("line 3: duplicate section `cpu`"),
        "{err}"
    );
}

#[test]
fn rejects_sst_duplicate_blocks() {
    let err = parse_sst(".section cpu\n.header\n.header\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("section `cpu` declares duplicate `.header`"),
        "{err}"
    );

    let err = parse_sst(".section cpu\n.text\n.text\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("section `cpu` declares duplicate `.text`"),
        "{err}"
    );
}

#[test]
fn rejects_sst_blocks_outside_a_section() {
    let err = parse_sst(".text\nbody\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("`.text` must follow a `.section <name>` directive"),
        "{err}"
    );
}

#[test]
fn sst_comment_lines_are_allowed_outside_blocks() {
    let file = SSTFile::from_text(
        "; before the version\nsst v3\n; after it\n.section cpu\n; before .text\n.text\nhalt\n",
    )
    .unwrap();
    let cpu = file.section("cpu").unwrap();
    assert_eq!(cpu.text(), "halt\n");
}

#[test]
fn rejects_sst_content_outside_a_block() {
    let err = parse_sst("stray\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("line 2: unexpected content; expected `.section <name>`"),
        "{err}"
    );

    let err = parse_sst(".section cpu\nstray\n").unwrap_err();
    assert!(
        err.to_string().contains(
            "line 3: unexpected content; expected `.header`, `.text`, or `.section <name>`"
        ),
        "{err}"
    );
}

#[test]
fn rejects_sst_malformed_directives() {
    let err = parse_sst(".section\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("`.section` expects a section name"),
        "{err}"
    );

    let err = parse_sst(".section a b\n").unwrap_err();
    assert!(err.to_string().contains("expects a single name"), "{err}");

    let err = parse_sst(".section cpu\n.text cpu\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("`.text` takes no arguments, found `cpu`"),
        "{err}"
    );
}

#[test]
fn scan_reports_every_framing_error_with_locations() {
    let text = "sst v3\nstray\nmore\n.section a b\n.section cpu\n.header\n.header\n.section cpu\n.text x\n";
    let layout = crate::scan_sst(text);
    let errors: Vec<_> = layout
        .errors
        .iter()
        .map(|error| {
            (
                error.line,
                &text[error.span.clone()],
                error.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        errors,
        [
            (2, "stray", "unexpected content; expected `.section <name>`"),
            (4, "a b", "`.section` expects a single name, found `a b`"),
            (7, ".header", "section `cpu` declares duplicate `.header`"),
            (8, "cpu", "duplicate section `cpu`"),
            (9, "x", "`.text` takes no arguments, found `x`"),
        ]
    );
    let (related, note) = layout.errors[3].related.clone().unwrap();
    assert_eq!(
        (&text[related], note.as_str()),
        ("cpu", "first defined here")
    );
    assert_eq!(layout.sections.len(), 3);
    let header = layout.sections[1].header.clone().unwrap();
    assert_eq!(&text[header.directive], ".header");
    assert_eq!(&text[header.body], "");
    // The fail-fast parser reports the first classification error.
    let err = SSTFile::from_text(text).unwrap_err();
    assert_eq!(
        err.to_string(),
        "line 4: `.section` expects a single name, found `a b`"
    );
}

#[test]
fn section_views_expose_file_spans() {
    let text = "sst v3\n.section main\n.header\nh\n.text\nt\n";
    let file = SSTFile::from_text(text).unwrap();
    let section = file.section("main").unwrap();
    assert_eq!(&section.file_text()[section.header_span()], "h\n");
    assert_eq!(&section.file_text()[section.text_span()], "t\n");
}
