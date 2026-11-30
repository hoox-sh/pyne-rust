// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Parity test: the Rust lexer must reproduce PYNE's goldens byte-for-byte.
//!
//! For every `tests/fixtures/lexer/*.pine` there is a `tests/golden/lexer_tsv/<stem>.tsv`
//! produced by `scripts/lexer_golden.py --write` (itself produced by PYNE's
//! ANTLR lexer). The stream of `(type, channel, line, column, text)` must
//! match exactly, including hidden/comment channels and the final EOF.

use pyne::lexer::{Lexer, Token};

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => panic!("bad escape in golden TSV: \\{other}"),
            None => panic!("trailing backslash in golden TSV"),
        }
    }
    out
}

#[derive(Debug)]
struct Expected {
    type_name: String,
    channel: u8,
    line: u32,
    column: u32,
    text: String,
}

fn parse_tsv(content: &str) -> Vec<Expected> {
    content
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut parts = line.splitn(5, '\t');
            let type_name = parts.next().unwrap().to_string();
            let channel: u8 = parts.next().unwrap().parse().expect("channel int");
            let line_n: u32 = parts.next().unwrap().parse().expect("line int");
            let column: u32 = parts.next().unwrap().parse().expect("column int");
            let text = unescape(parts.next().expect("text column"));
            Expected {
                type_name,
                channel,
                line: line_n,
                column,
                text,
            }
        })
        .collect()
}

fn actual(tokens: &[Token]) -> Vec<Expected> {
    tokens
        .iter()
        .map(|t| Expected {
            type_name: t.kind.name().to_string(),
            channel: t.channel as u8,
            line: t.span.line,
            column: t.span.column,
            text: t.text.clone(),
        })
        .collect()
}

#[test]
fn parity_against_pyne_goldens() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let fixtures_dir = format!("{manifest}/tests/fixtures/lexer");
    let golden_dir = format!("{manifest}/tests/golden/lexer_tsv");

    let mut fixtures: Vec<_> = std::fs::read_dir(&fixtures_dir)
        .expect("fixtures dir must exist")
        .filter_map(|e| {
            let p = e.expect("dir entry").path();
            (p.extension().and_then(|e| e.to_str()) == Some("pine")).then_some(p)
        })
        .collect();
    fixtures.sort();
    assert!(!fixtures.is_empty(), "no fixtures found in {fixtures_dir}");

    let mut total = 0usize;
    let mut failures = 0usize;

    for fixture in &fixtures {
        let stem = fixture.file_stem().unwrap().to_str().unwrap().to_string();
        let golden_path = format!("{golden_dir}/{stem}.tsv");
        let golden = std::fs::read_to_string(&golden_path).unwrap_or_else(|e| {
            panic!("cannot read {golden_path}: {e} (run scripts/lexer_golden.py --write)")
        });
        let expected = parse_tsv(&golden);

        let src = std::fs::read_to_string(fixture).expect("fixture is utf-8");
        let mut lexer = Lexer::new(&src);
        let mut tokens = Vec::new();
        loop {
            let t = lexer.next_token();
            let done = t.kind == pyne::lexer::TokenKind::EOF;
            tokens.push(t);
            if done {
                break;
            }
        }
        let diags = lexer.diagnostics();
        let got = actual(&tokens);
        total += expected.len();

        if !diags.is_empty() {
            failures += 1;
            eprintln!("FAIL {stem}: {} lexer diagnostics:", diags.len());
            for d in diags {
                eprintln!("    {}:{} {}", d.span.line, d.span.column, d.message);
            }
            continue;
        }

        if got.len() != expected.len() {
            failures += 1;
            eprintln!(
                "FAIL {stem}: token count mismatch (rust {} vs pyne {})",
                got.len(),
                expected.len()
            );
            let n = got.len().max(expected.len());
            for i in 0..n {
                match (got.get(i), expected.get(i)) {
                    (Some(g), Some(e))
                        if g.type_name == e.type_name
                            && g.channel == e.channel
                            && g.line == e.line
                            && g.column == e.column
                            && g.text == e.text => {}
                    (g, e) => {
                        eprintln!("  first divergence at token #{i}:");
                        eprintln!("    expected: {e:?}");
                        eprintln!("    actual:   {g:?}");
                        break;
                    }
                }
            }
            continue;
        }

        let mismatch = got
            .iter()
            .zip(expected.iter())
            .enumerate()
            .find(|(_, (g, e))| {
                g.type_name != e.type_name
                    || g.channel != e.channel
                    || g.line != e.line
                    || g.column != e.column
                    || g.text != e.text
            });
        if let Some((i, (g, e))) = mismatch {
            failures += 1;
            eprintln!("FAIL {stem}: token #{i} diverges");
            eprintln!(
                "  expected: type={} channel={} line={} col={} text={:?}",
                e.type_name, e.channel, e.line, e.column, e.text
            );
            eprintln!(
                "  actual:   type={} channel={} line={} col={} text={:?}",
                g.type_name, g.channel, g.line, g.column, g.text
            );
            // Show a small window around the divergence for context.
            for (j, item) in expected
                .iter()
                .enumerate()
                .take((i + 3).min(expected.len()))
                .skip(i.saturating_sub(2))
            {
                eprintln!("  ctx [{j}] expected {item:?}");
            }
        } else {
            eprintln!("ok   {stem} ({} tokens)", expected.len());
        }
    }

    assert_eq!(
        failures, 0,
        "{failures} fixture(s) diverged from the PYNE goldens"
    );
    eprintln!(
        "parity: {} fixtures, {total} tokens compared",
        fixtures.len()
    );
}
