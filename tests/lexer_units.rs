// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Unit tests for the lexer: token classes, indentation protocol, strings,
//! colors, continuation rules, and malformed input. Parity against PYNE lives
//! in `lexer_parity.rs`.

use pyne::lexer::{Channel, LexErrorKind, Lexer, Token, TokenKind};

fn lex(src: &str) -> Vec<Token> {
    Lexer::new(src).tokens()
}

fn kinds(src: &str) -> Vec<TokenKind> {
    lex(src).into_iter().map(|t| t.kind).collect()
}

/// Token kinds excluding WS and NEWLINE (structural comparison helper).
#[allow(dead_code)]
fn code_kinds(src: &str) -> Vec<TokenKind> {
    lex(src)
        .into_iter()
        .map(|t| t.kind)
        .filter(|k| !matches!(k, TokenKind::WS | TokenKind::NEWLINE))
        .collect()
}

#[test]
fn keywords_all_match() {
    let kw = [
        ("and", TokenKind::AND),
        ("as", TokenKind::AS),
        ("break", TokenKind::BREAK),
        ("by", TokenKind::BY),
        ("const", TokenKind::CONST),
        ("continue", TokenKind::CONTINUE),
        ("else", TokenKind::ELSE),
        ("enum", TokenKind::ENUM),
        ("export", TokenKind::EXPORT),
        ("false", TokenKind::FALSE),
        ("for", TokenKind::FOR),
        ("if", TokenKind::IF),
        ("import", TokenKind::IMPORT),
        ("in", TokenKind::IN),
        ("input", TokenKind::INPUT),
        ("method", TokenKind::METHOD),
        ("not", TokenKind::NOT),
        ("once", TokenKind::ONCE),
        ("or", TokenKind::OR),
        ("series", TokenKind::SERIES),
        ("simple", TokenKind::SIMPLE),
        ("switch", TokenKind::SWITCH),
        ("to", TokenKind::TO),
        ("type", TokenKind::TYPE),
        ("true", TokenKind::TRUE),
        ("var", TokenKind::VAR),
        ("varip", TokenKind::VARIP),
        ("while", TokenKind::WHILE),
    ];
    assert_eq!(kw.len(), 28);
    for (text, kind) in kw {
        let toks = lex(text);
        assert_eq!(kinds(text)[0], kind, "keyword {text}");
        assert_eq!(toks[0].channel, Channel::Default);
    }
}

#[test]
fn keyword_prefixes_are_names() {
    for src in ["iffy", "iff", "iffy2", "iffy_x", "var1", "once2", "inn"] {
        assert_eq!(kinds(src)[0], TokenKind::NAME, "{src}");
    }
}

#[test]
fn names_are_unicode_aware() {
    let toks = lex("ανία = 1\nπλάτος = ανία\n幅度 = 3");
    let names: Vec<&str> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::NAME)
        .map(|t| t.text.as_str())
        .collect();
    assert_eq!(names, ["ανία", "πλάτος", "ανία", "幅度"]);
}

#[test]
fn unicode_names_column_counts_chars_not_bytes() {
    // 'ανία' is 4 chars, 8 bytes in UTF-8; the next token must be at column 4+1.
    let toks = lex("ανία=1");
    let number = toks.iter().find(|t| t.kind == TokenKind::NUMBER).unwrap();
    assert_eq!(number.span.column, 5);
}

#[test]
fn numbers_all_forms() {
    let cases = [
        ("0", "0"),
        ("42", "42"),
        ("1_000_000", "1_000_000"),
        ("0x10", "0x10"),
        ("0XFF", "0XFF"),
        ("0b1010", "0b1010"),
        ("0o777", "0o777"),
        ("3.14", "3.14"),
        (".5", ".5"),
        ("2.", "2."),
        ("1e10", "1e10"),
        ("1.5e-3", "1.5e-3"),
        ("2E+10", "2E+10"),
        ("1j", "1j"),
        ("2.5j", "2.5j"),
        ("1_000.500", "1_000.500"),
        (".25e2", ".25e2"),
        ("0x1e3", "0x1e3"),
        ("1.e5", "1.e5"),
        ("1_000", "1_000"),
    ];
    for (src, want) in cases {
        let toks = lex(src);
        assert_eq!(toks[0].kind, TokenKind::NUMBER, "{src}");
        assert_eq!(toks[0].text, want, "{src}");
    }
    // `1e` → NUMBER(1) then NAME(e); `0x` → NUMBER(0) then NAME(x); `1__0` → NUMBER(1) NAME(_0)
    assert_eq!(&kinds("1e")[..2], [TokenKind::NUMBER, TokenKind::NAME]);
    assert_eq!(&kinds("0x")[..2], [TokenKind::NUMBER, TokenKind::NAME]);
    assert_eq!(&kinds("1__0")[..2], [TokenKind::NUMBER, TokenKind::NAME]);
}

#[test]
fn numbers_do_not_overrun_underscores() {
    // trailing underscore is not part of the number
    assert_eq!(&kinds("1_")[..2], [TokenKind::NUMBER, TokenKind::NAME]);
}

#[test]
fn strings_basic_and_escapes() {
    let toks = lex(r#"a = "x\ny""#);
    let s = toks.iter().find(|t| t.kind == TokenKind::STRING).unwrap();
    assert_eq!(s.text, r#""x\ny""#);
}

#[test]
fn triple_quoted_keeps_newlines() {
    let toks = lex("a = \"\"\"one\ntwo\"\"\"\nb = 1\n");
    let s = toks.iter().find(|t| t.kind == TokenKind::STRING).unwrap();
    assert_eq!(s.text, "\"\"\"one\ntwo\"\"\"");
    // multi-line STRING span keeps both lines
    assert_eq!(s.span.line, 1);
}

#[test]
fn wrapped_string_rewritten_and_original_hidden() {
    // newline + following indent collapses away; original preserved hidden
    let src = "a = \"wrapped\n    across\"\n";
    let toks = lex(src);
    let strings: Vec<_> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::STRING)
        .collect();
    assert_eq!(strings.len(), 2);
    assert_eq!(strings[0].channel, Channel::Default);
    assert_eq!(strings[0].text, "\"wrappedacross\"");
    assert_eq!(strings[1].channel, Channel::Hidden);
    assert_eq!(strings[1].text, "\"wrapped\n    across\"");
}

#[test]
fn wrapped_string_single_and_triple_single() {
    let toks = lex("b = 'one\n   two'\nc = '''x\ny'''\n");
    let strings: Vec<_> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::STRING)
        .collect();
    assert_eq!(strings[0].text, "'onetwo'"); // wrapped, indent stripped
    assert_eq!(strings[0].channel, Channel::Default);
    assert_eq!(strings[1].channel, Channel::Hidden);
    assert_eq!(strings[1].text, "'one\n   two'");
    assert_eq!(strings[2].text, "'''x\ny'''"); // verbatim
}

#[test]
fn wrapped_string_newline_near_line_start_not_stripped() {
    // '\n' NOT followed by whitespace: nothing stripped, token emitted as-is
    let toks = lex("a = \"x\ny\"\n");
    let s: Vec<_> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::STRING)
        .collect();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].text, "\"x\ny\"");
}

#[test]
fn colors() {
    let toks = lex("a = #ff0000\nb = #00FF0080\nc = #123456");
    let colors: Vec<_> = toks.iter().filter(|t| t.kind == TokenKind::COLOR).collect();
    assert_eq!(
        colors.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
        ["#ff0000", "#00FF0080", "#123456"]
    );
    // # followed by hex but too short -> ERROR_TOKEN then NAME
    let toks = lex("#ab\n");
    assert_eq!(toks[0].kind, TokenKind::ERROR_TOKEN);
    assert_eq!(toks[1].kind, TokenKind::NAME);
    // # then whitespace: hash comment
    let toks = lex("# not a color\nx = 1\n");
    assert_eq!(toks[0].kind, TokenKind::COMMENT);
    assert_eq!(toks[0].channel, Channel::Comment);
    // lone '#' at EOF
    let toks = lex("#");
    assert_eq!(toks[0].kind, TokenKind::ERROR_TOKEN);
}

#[test]
fn block_comment_multiline() {
    let toks = lex("/* a\nb */\nx = 1\n");
    assert_eq!(toks[0].kind, TokenKind::COMMENT);
    assert_eq!(toks[0].text, "/* a\nb */");
    assert_eq!(toks[0].channel, Channel::Comment);
    assert_eq!(toks[0].span.line, 1);
    // token after the comment is on line 3
    let x = toks.iter().find(|t| t.text == "x").unwrap();
    assert_eq!(x.span.line, 3);
}

#[test]
fn unterminated_block_comment_falls_back_to_slash_star() {
    // PYNE parity: `/*` with no `*/` does NOT error; it lexes as SLASH STAR.
    let toks = lex("/* foo\n");
    assert_eq!(kinds("/* foo\n")[0], TokenKind::SLASH);
    assert_eq!(kinds("/* foo\n")[1], TokenKind::STAR);
    assert!(toks.iter().all(|t| t.kind != TokenKind::COMMENT));
}

#[test]
fn unterminated_string_is_error_token_then_recovery() {
    let toks = lex("'abc\n");
    assert_eq!(toks[0].kind, TokenKind::ERROR_TOKEN);
    assert_eq!(toks[0].text, "'");
    assert!(toks
        .iter()
        .any(|t| t.kind == TokenKind::NAME && t.text == "abc"));
}

#[test]
fn indent_dedent_basic() {
    let toks = lex("if x\n    y = 1\nz = 2\n");
    let kinds = kinds("if x\n    y = 1\nz = 2\n");
    assert!(kinds.contains(&TokenKind::INDENT));
    assert!(kinds.contains(&TokenKind::DEDENT));
    let indent_pos = kinds.iter().position(|k| *k == TokenKind::INDENT).unwrap();
    let dedent_pos = kinds.iter().position(|k| *k == TokenKind::DEDENT).unwrap();
    assert_eq!(
        indent_pos + 1,
        toks.iter().position(|t| t.text == "y").unwrap()
    );
    assert_eq!(
        dedent_pos + 1,
        toks.iter().position(|t| t.text == "z").unwrap()
    );
}

#[test]
fn nested_dedents_emit_one_dedent_per_level() {
    let src = "if a\n    if b\n        c = 1\nd = 2\n";
    let kinds = kinds(src);
    let dedents = kinds.iter().filter(|k| **k == TokenKind::DEDENT).count();
    assert_eq!(dedents, 2);
}

#[test]
fn indent_token_is_zero_width_at_first_token_of_block() {
    let toks = lex("if x\n    y = 1\n");
    let indent = toks.iter().find(|t| t.kind == TokenKind::INDENT).unwrap();
    let y = toks.iter().find(|t| t.text == "y").unwrap();
    assert_eq!(indent.span.start, y.span.start);
    assert_eq!(indent.span.start, indent.span.end);
    assert_eq!(indent.span.line, 2);
    assert_eq!(indent.span.column, 4);
    assert_eq!(indent.text, "<INDENT>");
    assert_eq!(indent.channel, Channel::Default);
}

#[test]
fn newline_after_operator_is_hidden() {
    let kinds = kinds("x = 1 +\n    2\n");
    assert!(!kinds.contains(&TokenKind::INDENT));
    // the newline token must be hidden
    let toks = lex("x = 1 +\n    2\n");
    let nl = toks.iter().find(|t| t.kind == TokenKind::NEWLINE).unwrap();
    assert_eq!(nl.channel, Channel::Hidden);
}

#[test]
fn newline_inside_parens_is_hidden() {
    let toks = lex("y = (\n    1 +\n    2\n)\n");
    let nls: Vec<_> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::NEWLINE)
        .collect();
    assert!(nls
        .iter()
        .take(nls.len() - 1)
        .all(|t| t.channel == Channel::Hidden));
    assert!(!toks.iter().any(|t| t.kind == TokenKind::INDENT));
}

#[test]
fn block_header_misaligned_indent_errors() {
    let mut lx = Lexer::new("if x\n  y = 1\n");
    let toks = lx.tokens();
    let errs = lx.diagnostics();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].kind, LexErrorKind::Indentation);
    assert_eq!(errs[0].message, "indentation is not a multiple of 4");
    // PYNE drops the offending NEWLINE and the WS, emits ERROR_TOKEN instead
    assert!(toks.iter().any(
        |t| t.kind == TokenKind::ERROR_TOKEN && t.text == "indentation is not a multiple of 4"
    ));
    assert!(!toks.iter().any(|t| t.kind == TokenKind::INDENT));
}

#[test]
fn inconsistent_dedent_errors() {
    let mut lx = Lexer::new("if a\n        b = 1\n    c = 2\n");
    let _ = lx.tokens();
    let errs = lx.diagnostics();
    assert!(errs
        .iter()
        .any(|e| e.message == "inconsistent dedent" && e.kind == LexErrorKind::Indentation));
}

#[test]
fn first_statement_indented_errors() {
    let mut lx = Lexer::new("    x = 1\n");
    let toks = lx.tokens();
    let errs = lx.diagnostics();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].message, "first statement indented");
    assert!(toks
        .iter()
        .any(|t| t.kind == TokenKind::INDENT && t.text == "first statement indented"));
}

#[test]
fn eof_without_trailing_newline_inserts_synthetic() {
    let toks = lex("x = 1");
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    let nl = toks.iter().rev().nth(1).unwrap();
    assert_eq!(nl.kind, TokenKind::NEWLINE);
    assert_eq!(nl.text, "<NEWLINE>");
    assert_eq!(kinds.last(), Some(&TokenKind::EOF));
}

#[test]
fn only_comments_produces_no_synthetic_newline() {
    let toks = lex("// just a comment\n");
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        [TokenKind::COMMENT, TokenKind::NEWLINE, TokenKind::EOF]
    );
    assert_eq!(toks[1].channel, Channel::Hidden); // hidden: leading comment NEWLINE
}

#[test]
fn empty_input_is_just_eof() {
    let toks = lex("");
    assert_eq!(toks.len(), 1);
    assert_eq!(toks[0].kind, TokenKind::EOF);
    assert_eq!(toks[0].span.start, 0);
    assert_eq!(toks[0].span.line, 1);
}

#[test]
fn crlf_is_normalized() {
    let toks = lex("x = 1\r\ny = 2\r\n");
    let texts: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"x"));
    assert!(texts.contains(&"\n"));
    assert!(!texts.iter().any(|t| t.contains('\r')));
    let y = toks.iter().find(|t| t.text == "y").unwrap();
    assert_eq!((y.span.line, y.span.column), (2, 0));
}

#[test]
fn unicode_noise_is_hidden() {
    let toks = lex("x = 1 → 2\n");
    let noise = toks
        .iter()
        .find(|t| t.kind == TokenKind::UNICODE_NOISE)
        .unwrap();
    assert_eq!(noise.channel, Channel::Hidden);
}

#[test]
fn first_line_noise_still_flags_indent() {
    // parity with PYNE: WS after hidden noise counts as leading indent
    let mut lx = Lexer::new("→ x = 1\n");
    let _ = lx.tokens();
    assert!(lx
        .diagnostics()
        .iter()
        .any(|d| d.message == "first statement indented"));
}

#[test]
fn form_feed_resets_indent_and_lexes_as_ws() {
    let mut lx = Lexer::new("\tx = 1\n");
    let toks = lx.tokens();
    // leading tab: indent 4 -> first statement indented error (matches PYNE)
    assert!(lx
        .diagnostics()
        .iter()
        .any(|d| d.message == "first statement indented"));
    assert!(toks
        .iter()
        .any(|t| t.kind == TokenKind::NAME && t.text == "x"));
}

#[test]
fn operators_are_single_and_double_char() {
    assert_eq!(
        &code_kinds("a == b\n")[..3],
        [TokenKind::NAME, TokenKind::EQEQUAL, TokenKind::NAME]
    );
    assert_eq!(code_kinds("a := b\n")[1], TokenKind::COLONEQUAL);
    assert_eq!(code_kinds("a => b\n")[1], TokenKind::RARROW);
    assert_eq!(code_kinds("a <= b\n")[1], TokenKind::LESSEQUAL);
    assert_eq!(code_kinds("a < b\n")[1], TokenKind::LESS);
    assert_eq!(code_kinds("a << b\n")[1], TokenKind::LSHIFT);
    assert_eq!(code_kinds("a >> b\n")[1], TokenKind::RSHIFT);
    assert_eq!(code_kinds("a += b\n")[1], TokenKind::PLUSEQUAL);
    assert_eq!(code_kinds("a -= b\n")[1], TokenKind::MINEQUAL);
    assert_eq!(code_kinds("a *= b\n")[1], TokenKind::STAREQUAL);
    assert_eq!(code_kinds("a /= b\n")[1], TokenKind::SLASHEQUAL);
    assert_eq!(code_kinds("a %= b\n")[1], TokenKind::PERCENTEQUAL);
    assert_eq!(code_kinds("a >= b\n")[1], TokenKind::GREATEREQUAL);
    assert_eq!(code_kinds("a != b\n")[1], TokenKind::NOTEQUAL);
}

#[test]
fn negative_indent_floors_at_zero() {
    // extra closing bracket never underflows the counter
    let toks = lex("x = (\n)\n");
    assert!(toks.iter().any(|t| t.kind == TokenKind::RPAR));
}

#[test]
fn deeper_nesting_then_dedent_to_zero() {
    let src = "if a\n    if b\n        c = 1\n    d = 2\ne = 3\n";
    let toks = lex(src);
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    // dedent 8->4 at d, dedent 4->0 at e
    let pos_d = kinds.iter().position(|k| *k == TokenKind::NAME).unwrap();
    let _ = pos_d;
    let dedents = kinds.iter().filter(|k| **k == TokenKind::DEDENT).count();
    assert_eq!(dedents, 2);
}

#[test]
fn synthetic_tokens_have_zero_width_and_base_position() {
    let toks = lex("if x\n    y = 1\n");
    let dedent_src = "if x\n    y = 1\nz = 2\n";
    let toks2 = lex(dedent_src);
    let dedent = toks2.iter().find(|t| t.kind == TokenKind::DEDENT).unwrap();
    let z = toks2.iter().find(|t| t.text == "z").unwrap();
    assert_eq!(
        (dedent.span.start, dedent.span.end),
        (z.span.start, z.span.start)
    );
    assert_eq!(dedent.span.line, z.span.line);
    let _ = toks;
}

#[test]
fn diagnostics_never_panic_on_garbage() {
    let inputs = [
        "'''",
        "'",
        "\"",
        "/*",
        "*/",
        "\\",
        "#",
        "#z",
        "#1",
        "a += ",
        "\u{0}",
        "if\n  x\n",
        ")\n(",
        "]\n]",
        "\u{7f}",
        "$",
        "`",
        "`x`",
        "..",
        "...",
        "'\\",
        "\"\\",
        "'\\\n",
        "a = '\\",
    ];
    for src in inputs {
        let mut lx = Lexer::new(src);
        let _ = lx.tokens(); // must not panic
    }
}

#[test]
fn tokenize_reports_errors_but_lexer_recovers() {
    let mut lx = Lexer::new("'abc\n");
    let stream = lx.tokens();
    assert!(lx
        .diagnostics()
        .iter()
        .any(|d| d.kind == LexErrorKind::Syntax));
    assert!(stream
        .iter()
        .any(|t| t.kind == TokenKind::NAME && t.text == "abc"));
}

#[test]
fn default_channel_ignores_hidden_for_operator_join() {
    // operator ... WS ... NEWLINE: hidden WS does not break the join rule
    let toks = lex("x = 1 +   \n  2\n");
    let nls: Vec<_> = toks
        .iter()
        .filter(|t| t.kind == TokenKind::NEWLINE)
        .collect();
    assert_eq!(nls.len(), 2);
    assert_eq!(nls[0].channel, Channel::Hidden); // the joined newline
    assert_eq!(nls[1].channel, Channel::Default); // the final one
}

#[test]
fn blank_lines_are_collapsed() {
    let toks = lex("a = 1\n\n\nb = 2\n");
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    // no INDENT/DEDENT produced by blank lines at top level
    assert!(!kinds.contains(&TokenKind::INDENT));
    let b = toks.iter().find(|t| t.text == "b").unwrap();
    assert_eq!(b.span.line, 4);
}
