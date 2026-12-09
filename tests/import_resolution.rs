// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 9a: local library resolution — `import ns/name/version [as alias]`.
//!
//! Search-path contract under test (see `library` module docs):
//!   `<path>/<namespace>/<name>/<version>.pine`, first match wins,
//!   version mismatch / missing / malformed / cycle / duplicate alias all
//!   produce span-carrying errors, and both engines (interpreter and IR)
//!   agree. Temporary directories only — no repository fixtures.

use pyne::eval::{eval_bars_full_with_options, Bar, EvalOptions, Value};
use pyne::ir::eval_bars_ir_with_options;
use pyne::parser::parse;
use std::path::{Path, PathBuf};

// ─────────────────────────────── scaffolding ───────────────────────────────

struct TempTree(PathBuf);

impl TempTree {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pyne-slice9a-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempTree(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn opts(tree: &TempTree) -> EvalOptions {
    EvalOptions::with_library_paths(vec![tree.path().to_path_buf()])
}

fn write_lib(tree: &TempTree, rel: &str, body: &str) {
    tree.write(rel, body);
}

/// Run the same source through both engines and return both outputs.
fn run_both(src: &str, tree: &TempTree) -> (pyne::eval::EvalOutput, pyne::eval::EvalOutput) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let options = opts(tree);
    let interp = eval_bars_full_with_options(&script, &bars(), &options)
        .unwrap_or_else(|e| panic!("interpreter failed: {e}"));
    let ir = eval_bars_ir_with_options(&script, &bars(), &options)
        .unwrap_or_else(|e| panic!("ir failed: {e}"));
    (interp, ir)
}

fn err_both(src: &str, tree: &TempTree) -> (pyne::eval::EvalError, pyne::eval::EvalError) {
    let script = parse(src).unwrap();
    let options = opts(tree);
    let ie = eval_bars_full_with_options(&script, &bars(), &options).unwrap_err();
    let ire = eval_bars_ir_with_options(&script, &bars(), &options).unwrap_err();
    (ie, ire)
}

fn value_key(v: &Value) -> String {
    format!("{v:?}")
}

// ───────────────────────────── happy paths ─────────────────────────────────

const MATHLIB: &str = r#"// SPDX-License-Identifier: MPL-2.0
library("MathLib", overlay=true)

export double(x) =>
    x * 2

export answer = 42
"#;

#[test]
fn import_calls_exported_function_and_reads_variable() {
    let t = TempTree::new("basic");
    write_lib(&t, "acme/mathlib/1.pine", MATHLIB);
    let (i, ir) = run_both("import acme/mathlib/1 as m\nm.double(21)\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(42); 3]);
    }
    // exported const read
    let (i, ir) = run_both("import acme/mathlib/1 as m\nm.answer\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(42); 3]);
    }
}

#[test]
fn import_default_alias_is_library_name() {
    let t = TempTree::new("defalias");
    write_lib(&t, "acme/mathlib/1.pine", MATHLIB);
    let (i, ir) = run_both("import acme/mathlib/1\nmathlib.double(4)\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(8); 3]);
    }
}

#[test]
fn unexported_helper_is_invisible_but_usable_inside_library() {
    let t = TempTree::new("helper");
    write_lib(
        &t,
        "acme/helpers/1.pine",
        "library(\"Helpers\")\n\nhelper() =>\n    21\n\nexport doubled() =>\n    helper() * 2\n",
    );
    let (i, ir) = run_both("import acme/helpers/1 as h\nh.doubled()\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(42); 3]);
    }
    // The unexported member itself is not reachable.
    let (ie, ire) = err_both("import acme/helpers/1 as h\nh.helper()\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("no exported member `helper`"), "{e}");
        assert!(e.span.is_some());
    }
}

#[test]
fn exported_type_constructible_via_namespace() {
    let t = TempTree::new("types");
    write_lib(
        &t,
        "acme/geom/1.pine",
        "library(\"Geom\")\n\nexport type Point\n    float x\n    float y\n",
    );
    let src = "import acme/geom/1 as g\np = g.Point(3.0, 4.0)\np.x + p.y\n";
    let (i, ir) = run_both(src, &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Float(7.0); 3]);
    }
    // .new() path is equivalent
    let src2 = "import acme/geom/1 as g\np = g.Point.new(1.0, 2.0)\np.y\n";
    let (i, ir) = run_both(src2, &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Float(2.0); 3]);
    }
}

#[test]
fn nested_imports_resolve_transitively() {
    let t = TempTree::new("nested");
    write_lib(
        &t,
        "acme/inner/1.pine",
        "library(\"Inner\")\n\nexport double(x) =>\n    x * 2\n",
    );
    write_lib(
        &t,
        "acme/outer/1.pine",
        "library(\"Outer\")\nimport acme/inner/1 as inner\n\nexport quad(x) =>\n    inner.double(inner.double(x))\n",
    );
    let (i, ir) = run_both("import acme/outer/1 as o\no.quad(5)\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(20); 3]);
    }
}

#[test]
fn library_var_persists_across_bars() {
    let t = TempTree::new("counter");
    write_lib(
        &t,
        "acme/counter/1.pine",
        "library(\"Counter\")\n\nexport next() =>\n    var int c = 0\n    c := c + 1\n    c\n",
    );
    let (i, ir) = run_both("import acme/counter/1 as ctr\nctr.next()\n", &t);
    for out in [&i, &ir] {
        assert_eq!(
            out.values,
            vec![Value::Int(1), Value::Int(2), Value::Int(3)]
        );
    }
}

#[test]
fn library_body_can_use_callers_session_series() {
    // The library function receives series arguments from the caller.
    let t = TempTree::new("series");
    write_lib(
        &t,
        "acme/seriesfn/1.pine",
        "library(\"SeriesFn\")\n\nexport twice(x) =>\n    x * 2\n",
    );
    let (i, ir) = run_both("import acme/seriesfn/1 as s\ns.twice(close)\n", &t);
    for out in [&i, &ir] {
        assert_eq!(
            out.values,
            vec![Value::Float(22.0), Value::Float(28.0), Value::Float(26.0)]
        );
    }
}

#[test]
fn library_body_failure_reports_library_and_import_span() {
    let t = TempTree::new("libfail");
    write_lib(
        &t,
        "acme/broken/1.pine",
        "library(\"Broken\")\n\nexport boom() =>\n    unknown_fn_xyz()\n",
    );
    let (ie, ire) = err_both("import acme/broken/1 as b\nb.boom()\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("unknown_fn_xyz"), "{e}");
        assert!(e.message.contains("in library 'acme/broken/1'"), "{e}");
    }
}

// ───────────────────────────── error paths ─────────────────────────────────

#[test]
fn missing_library_reports_searched_paths() {
    let t = TempTree::new("missing");
    let (ie, ire) = err_both("import acme/nope/1\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("library 'acme/nope/1' not found"), "{e}");
        assert!(e.message.contains(&t.path().display().to_string()), "{e}");
        assert!(e.span.is_some());
    }
}

#[test]
fn missing_version_reports_available_versions() {
    let t = TempTree::new("vermismatch");
    write_lib(
        &t,
        "acme/tool/2.pine",
        "library(\"Tool\")\n\nexport f() =>\n    1\n",
    );
    write_lib(
        &t,
        "acme/tool/3.pine",
        "library(\"Tool\")\n\nexport f() =>\n    1\n",
    );
    let (ie, ire) = err_both("import acme/tool/1\n", &t);
    for e in [&ie, &ire] {
        assert!(
            e.message.contains("library 'acme/tool/1' has no version 1"),
            "{e}"
        );
        assert!(e.message.contains("2") && e.message.contains("3"), "{e}");
    }
}

#[test]
fn import_cycle_is_an_error() {
    let t = TempTree::new("cycle");
    write_lib(
        &t,
        "cyc/a/1.pine",
        "library(\"A\")\nimport cyc/b/1 as b\n\nexport fa() =>\n    1\n",
    );
    write_lib(
        &t,
        "cyc/b/1.pine",
        "library(\"B\")\nimport cyc/a/1 as a\n\nexport fb() =>\n    1\n",
    );
    let (ie, ire) = err_both("import cyc/a/1 as a\na.fa()\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("import cycle detected"), "{e}");
        assert!(e.message.contains("cyc/a/1"), "{e}");
        assert!(e.message.contains("cyc/b/1"), "{e}");
    }
}

#[test]
fn duplicate_alias_is_an_error() {
    let t = TempTree::new("dupalias");
    write_lib(
        &t,
        "dup/one/1.pine",
        "library(\"One\")\n\nexport v() =>\n    1\n",
    );
    write_lib(
        &t,
        "dup/two/1.pine",
        "library(\"Two\")\n\nexport v() =>\n    2\n",
    );
    let src = "import dup/one/1 as x\nimport dup/two/1 as x\n";
    let (ie, ire) = err_both(src, &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("duplicate import alias `x`"), "{e}");
        assert!(e.span.is_some());
    }
}

#[test]
fn duplicate_alias_same_library_is_not_an_error() {
    let t = TempTree::new("samealias");
    write_lib(
        &t,
        "dup/one/1.pine",
        "library(\"One\")\n\nexport v() =>\n    1\n",
    );
    let (i, ir) = run_both("import dup/one/1 as x\nimport dup/one/1 as x\nx.v()\n", &t);
    for out in [&i, &ir] {
        assert_eq!(out.values, vec![Value::Int(1); 3]);
    }
}

#[test]
fn malformed_library_syntax_error() {
    let t = TempTree::new("badsyntax");
    write_lib(
        &t,
        "bad/broken/1.pine",
        "library(\"Broken\")\n\nexport f( =>\n",
    );
    let (ie, ire) = err_both("import bad/broken/1 as b\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("malformed library"), "{e}");
        assert!(e.span.is_some());
    }
}

#[test]
fn malformed_library_without_library_declaration() {
    let t = TempTree::new("nodecl");
    write_lib(&t, "bad/plain/1.pine", "// not a library at all\nx = 1\n");
    let (ie, ire) = err_both("import bad/plain/1 as p\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("malformed library"), "{e}");
        assert!(e.message.contains("library(...)"), "{e}");
    }
}

#[test]
fn missing_member_error_names_library_and_member() {
    let t = TempTree::new("nomember");
    write_lib(&t, "acme/math/1.pine", MATHLIB);
    let (ie, ire) = err_both("import acme/math/1 as m\nm.nope\n", &t);
    for e in [&ie, &ire] {
        assert!(e.message.contains("acme/math/1"), "{e}");
        assert!(e.message.contains("no exported member `nope`"), "{e}");
    }
}

#[test]
fn import_span_points_at_the_import_statement() {
    let t = TempTree::new("span");
    let src = "// comment line\nimport missing/nope/1\n";
    let (ie, _) = err_both(src, &t);
    let span = ie.span.unwrap();
    assert_eq!(span.line, 2);
    assert_eq!(span.column, 0);
}

#[test]
fn first_search_path_wins() {
    let t = TempTree::new("order");
    let first = t.path().join("first");
    let second = t.path().join("second");
    std::fs::create_dir_all(first.join("ord/p")).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::create_dir_all(second.join("ord/p")).unwrap();
    std::fs::write(
        first.join("ord/p/1.pine"),
        "library(\"P\")\n\nexport flavor() =>\n    \"first\"\n",
    )
    .unwrap();
    std::fs::write(
        second.join("ord/p/1.pine"),
        "library(\"P\")\n\nexport flavor() =>\n    \"second\"\n",
    )
    .unwrap();

    let script = parse("import ord/p/1 as p\np.flavor()\n").unwrap();
    let options = EvalOptions::with_library_paths(vec![first, second]);
    let out = eval_bars_full_with_options(&script, &bars(), &options).unwrap();
    assert_eq!(out.values, vec![Value::Str(std::rc::Rc::from("first")); 3]);
}

#[test]
fn interpreter_and_ir_agree_on_exports_and_values() {
    let t = TempTree::new("parity");
    write_lib(
        &t,
        "acme/parity/1.pine",
        "library(\"Parity\")\n\nexport scale(x) =>\n    x * 3\n\nexport answer = 9\n",
    );
    let src = "import acme/parity/1 as p\nexport out = p.scale(p.answer)\nplot(out)\n";
    let (i, ir) = run_both(src, &t);
    assert_eq!(i.values, ir.values);
    assert_eq!(i.exports, ir.exports);
    assert_eq!(i.exports.len(), 1);
    assert_eq!(i.exports[0].name, "out");
    assert_eq!(i.plots.len(), ir.plots.len());
}

// ──────────────────────── smoke: mirrors the corpus shape ─────────────────

/// Corpus-style smoke test: the local corpus (tests/data/set01/libraries)
/// carries libraries such as `001_lib_mathcomplexevaluate.pine` (title
/// `MathComplexEvaluate`, `export`ed switch-dispatched operator helper) and
/// `009_lib_arraystatistics.pine` (title `ArrayStatistics`, `export rms`,
/// `skewness_*`, … using `array.*` helpers). None of them are vendored into
/// the repo (license headers pending review), so this test re-creates the
/// same *shape* inline: an exported switch-driven operator helper and an
/// array-reduction export, imported from a consumer script.
#[test]
fn smoke_corpus_shaped_library() {
    let t = TempTree::new("smoke");
    write_lib(
        &t,
        "acme/mathcomplex/1.pine",
        "// mirror of corpus 001 MathComplexEvaluate shape\n\
         library(\"MathComplex\")\n\n\
         export operator(string op) =>\n\
         \x20   switch op\n\
         \x20       \"+\" => 1\n\
         \x20       \"-\" => 2\n\
         \x20       \"*\" => 3\n\
         \x20       => 0\n\n\
         export rms2(a, b) =>\n\
         \x20   math.sqrt((a * a + b * b) / 2)\n",
    );
    write_lib(
        &t,
        "acme/arraystatistics/1.pine",
        "// mirror of corpus 009 ArrayStatistics shape\n\
         library(\"ArrayStatistics\")\n\n\
         export rms(a, b, c) =>\n\
         \x20   math.sqrt((a * a + b * b + c * c) / 3)\n",
    );
    let src = "import acme/mathcomplex/1 as mc\n\
               import acme/arraystatistics/1 as stats\n\
               [mc.operator(\"*\"), stats.rms(3.0, 4.0, 0.0)]\n";
    let (i, irex) = run_both(src, &t);
    for out in [&i, &irex] {
        assert_eq!(
            out.values[0],
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
                Value::Int(3),
                Value::Float((25.0f64 / 3.0).sqrt()),
            ])))
        );
    }
}

// ─────────────────────────── parity helper sanity ──────────────────────────

#[test]
fn parity_helper_sanity() {
    let t = TempTree::new("paritysanity");
    write_lib(
        &t,
        "acme/p/1.pine",
        "library(\"P\")\n\nexport one() =>\n    1\n",
    );
    let (i, ir) = run_both("import acme/p/1 as p\np.one()\n", &t);
    assert_eq!(value_key(&i.values[0]), value_key(&ir.values[0]));
}
