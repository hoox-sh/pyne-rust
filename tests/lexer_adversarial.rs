// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! The adversarial corpus (`tests/fixtures/adversarial/*.pine`) is NOT part of
//! parity. It exists to prove the lexer never panics and always produces
//! diagnostics for malformed input. None of these files are valid Pine v6.

use pyne::lexer::{Lexer, TokenKind};

#[test]
fn adversarial_fixtures_never_panic() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/adversarial");
    let mut count = 0;
    for entry in std::fs::read_dir(dir).expect("adversarial dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("pine") {
            continue;
        }
        count += 1;
        let bytes = std::fs::read(&path).expect("readable fixture");
        let src = String::from_utf8_lossy(&bytes);
        let mut lexer = Lexer::new(&src);
        let tokens = lexer.tokens(); // must not panic
        assert_eq!(
            tokens.last().map(|t| t.kind),
            Some(TokenKind::EOF),
            "{}: stream must terminate in EOF",
            path.display()
        );
    }
    assert!(
        count >= 10,
        "expected the adversarial corpus, found {count}"
    );
}

#[test]
fn unterminated_string_reports_diagnostic() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/adversarial/unterminated_string.pine"
    ))
    .unwrap();
    let mut lexer = Lexer::new(&src);
    let _ = lexer.tokens();
    assert!(lexer
        .diagnostics()
        .iter()
        .any(|d| d.message.contains("token recognition error")));
}

#[test]
fn bad_dedent_reports_inconsistent_dedent() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/adversarial/bad_dedent.pine"
    ))
    .unwrap();
    let mut lexer = Lexer::new(&src);
    let _ = lexer.tokens();
    assert!(lexer
        .diagnostics()
        .iter()
        .any(|d| d.message == "inconsistent dedent"));
}

#[test]
fn misaligned_block_header_reports_multiple_of_4() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/adversarial/misaligned_block_header.pine"
    ))
    .unwrap();
    let mut lexer = Lexer::new(&src);
    let _ = lexer.tokens();
    assert!(lexer
        .diagnostics()
        .iter()
        .any(|d| d.message == "indentation is not a multiple of 4"));
}
