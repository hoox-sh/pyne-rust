// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! AST parity: for every `tests/fixtures/parser/*.pine`, the Rust parser's
//! `ast::dump(...)` output must equal `tests/golden/ast/<fixture>.txt`
//! byte-for-byte (PYNE's `dump()` is the oracle).

use pyne::{ast::dump, parser::parse};

#[test]
fn ast_parity_against_pyne() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let fixtures_dir = format!("{manifest}/tests/fixtures/parser");
    let golden_dir = format!("{manifest}/tests/golden/ast");

    let mut fixtures: Vec<_> = std::fs::read_dir(&fixtures_dir)
        .expect("fixtures dir")
        .filter_map(|e| {
            let p = e.expect("dir entry").path();
            (p.extension().and_then(|e| e.to_str()) == Some("pine")).then_some(p)
        })
        .collect();
    fixtures.sort();
    assert_eq!(
        fixtures.len(),
        30,
        "expected 27 previous fixtures + 3 import fixtures",
    );

    let mut failures = 0;
    for fixture in &fixtures {
        let stem = fixture.file_stem().unwrap().to_str().unwrap().to_string();
        let golden_path = format!("{golden_dir}/{stem}.txt");
        let expected = std::fs::read_to_string(&golden_path).unwrap_or_else(|e| {
            panic!("cannot read {golden_path}: {e} (run scripts/ast_dump.py --write)")
        });
        let src = std::fs::read_to_string(fixture).expect("fixture utf-8");
        let dumped = match parse(&src) {
            Ok(script) => dump(&script),
            Err(e) => {
                eprintln!("FAIL {stem}: parse error: {e}");
                failures += 1;
                continue;
            }
        };
        if dumped != expected {
            failures += 1;
            eprintln!("FAIL {stem}: dump differs from PYNE golden");
            // print the first divergence with context
            let e = expected.as_bytes();
            let a = dumped.as_bytes();
            let common = e.iter().zip(a.iter()).take_while(|(x, y)| x == y).count();
            let ctx = |s: &str, i: usize| {
                let lo = i.saturating_sub(60);
                let hi = (i + 80).min(s.len());
                s[lo..hi].replace('\n', "\\n")
            };
            eprintln!("  first divergence at byte {common}");
            eprintln!("  expected: …{}…", ctx(&expected, common));
            eprintln!("  actual:   …{}…", ctx(&dumped, common));
            eprintln!(
                "  expected len {}, actual len {}",
                expected.len(),
                dumped.len()
            );
        } else {
            eprintln!("ok   {stem}");
        }
    }
    assert_eq!(
        failures, 0,
        "{failures} fixture(s) diverged from PYNE goldens"
    );
}
