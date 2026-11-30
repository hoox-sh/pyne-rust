// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Round-trip: `dump(parse(unparse(parse(src)))) == dump(parse(src))`.
//!
//! Text equality is intentionally NOT required — the AST is the contract.
//! Runs over every fixture: all of `tests/fixtures/parser/*.pine` (30) plus
//! the slice-3a expression fixtures in `tests/fixtures/unparse/expr/`.

use pyne::ast::dump;
use pyne::parser::parse;
use pyne::unparse::unparse;

#[test]
fn unparse_roundtrip_all_fixtures() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let mut paths: Vec<String> = Vec::new();
    for dir in ["tests/fixtures/parser", "tests/fixtures/unparse/expr"] {
        let mut entries: Vec<_> = std::fs::read_dir(format!("{manifest}/{dir}"))
            .unwrap_or_else(|e| panic!("read_dir {dir}: {e}"))
            .map(|e| e.expect("dir entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "pine"))
            .collect();
        entries.sort();
        paths.extend(entries.into_iter().map(|p| p.display().to_string()));
    }
    let mut failures = Vec::new();
    for path in &paths {
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        match check_roundtrip(path, &src) {
            Ok(()) => eprintln!("ok   {path}"),
            Err(msg) => {
                eprintln!("FAIL {path}\n{msg}");
                failures.push(path.clone());
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} fixture(s) failed round-trip:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("round-trip OK: {} fixtures", paths.len());
}

fn check_roundtrip(path: &str, src: &str) -> Result<(), String> {
    let once = parse(src).map_err(|e| format!("parse {path}: {e}"))?;
    let text = unparse(&once).map_err(|e| format!("unparse {path}: {e}"))?;
    let twice =
        parse(&text).map_err(|e| format!("re-parse {path}: {e}\n---unparsed---\n{text}"))?;
    let d1 = dump(&once);
    let d2 = dump(&twice);
    if d1 != d2 {
        let i = d1
            .chars()
            .zip(d2.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let lo = i.saturating_sub(120);
        let ctx = |s: &str| -> String { s[lo..s.len().min(i + 160)].replace('\n', "\\n") };
        return Err(format!(
            "dump mismatch in {path}\n---unparsed---\n{text}\n--- first difference at char {i} ---\nA: …{}…\nB: …{}…",
            ctx(&d1),
            ctx(&d2),
        ));
    }
    Ok(())
}
