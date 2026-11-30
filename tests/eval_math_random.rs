// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 19a: `math.random` with a deterministic per-run seed.
//!
//! Contract under test (PYNE's `math.random` is unseeded; this engine fixes
//! one seed per run, `EvalOptions::random_seed`, default
//! `DEFAULT_RANDOM_SEED`):
//! - `math.random()` → `[0, 1)`; `math.random(max)` → `[0, max)`;
//!   `math.random(min, max)` → `[min, max)`.
//! - One seed per run; interpreter and IR draw from the same per-run stream.
//! - Same script + bars + seed → identical sequence, every run, both engines.
//! - A different seed → a different sequence.
//! - `na` arguments propagate without consuming the stream; >2 args is an
//!   arity error with a span; wrong types error; unknown `math.*` members
//!   still error.

use pyne::eval::{
    eval_bars_full_with_options, eval_bars_with_options, eval_script_with_options, Bar,
    EvalOptions, EvalOutput, Value, DEFAULT_RANDOM_SEED,
};
use pyne::parser::parse;
use std::path::{Path, PathBuf};

/// Minimal temp-dir tree for library-import tests (borrowed from
/// tests/import_resolution.rs).
struct TempTree(PathBuf);

impl TempTree {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pyne-19a-{tag}-{}-{}",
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

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = 100.0 + i as f64;
            Bar::new(
                c - 1.0,
                c + 1.0,
                c - 2.0,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn floats(values: &[Value]) -> Vec<f64> {
    values
        .iter()
        .map(|v| match v {
            Value::Float(f) => *f,
            other => panic!("expected Float, got {other:?}"),
        })
        .collect()
}

fn interp_vals(src: &str, n_bars: usize, options: &EvalOptions) -> Vec<f64> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    floats(&eval_bars_with_options(&script, &bars(n_bars), options).unwrap())
}

// ───────────────────────────── range checks ─────────────────────────────

#[test]
fn zero_args_in_open01() {
    let vals = interp_vals("math.random()\n", 64, &EvalOptions::default());
    assert_eq!(vals.len(), 64);
    assert!(vals.iter().all(|&v| (0.0..1.0).contains(&v)), "{vals:?}");
}

#[test]
fn one_arg_scales_to_max() {
    let vals = interp_vals("math.random(7)\n", 64, &EvalOptions::default());
    assert!(vals.iter().all(|&v| (0.0..7.0).contains(&v)), "{vals:?}");
}

#[test]
fn two_args_within_min_max() {
    let vals = interp_vals("math.random(2, 5)\n", 64, &EvalOptions::default());
    assert!(vals.iter().all(|&v| (2.0..5.0).contains(&v)), "{vals:?}");
}

#[test]
fn equal_bounds_return_the_bound() {
    let vals = interp_vals("math.random(3, 3)\n", 8, &EvalOptions::default());
    assert!(vals.iter().all(|&v| v == 3.0));
}

#[test]
fn reversed_bounds_still_within() {
    // PYNE's random.uniform tolerates min > max (result lands between them).
    let vals = interp_vals("math.random(5, 2)\n", 64, &EvalOptions::default());
    assert!(vals.iter().all(|&v| (2.0..=5.0).contains(&v)), "{vals:?}");
}

// ───────────────────── determinism / seed policy ───────────────────────

#[test]
fn same_default_seed_same_sequence_twice() {
    let src = "math.random()\n";
    let a = interp_vals(src, 32, &EvalOptions::default());
    let b = interp_vals(src, 32, &EvalOptions::default());
    assert_eq!(a, b);
}

#[test]
fn same_explicit_seed_same_sequence() {
    let opts = || EvalOptions::new().with_random_seed(42);
    let src = "math.random() + math.random(10) + math.random(1, 2)\n";
    let a = interp_vals(src, 32, &opts());
    let b = interp_vals(src, 32, &opts());
    assert_eq!(a, b);
}

#[test]
fn different_seed_different_sequence() {
    let src = "math.random()\n";
    let a = interp_vals(src, 32, &EvalOptions::new().with_random_seed(1));
    let b = interp_vals(src, 32, &EvalOptions::new().with_random_seed(2));
    assert_ne!(a, b);
}

#[test]
fn default_seed_is_pinned() {
    assert_eq!(DEFAULT_RANDOM_SEED, EvalOptions::default().random_seed);
}

#[test]
fn draws_are_not_all_identical() {
    // Two calls in one script draw successive stream values.
    let script = parse("a = math.random()\nb = math.random()\na == b\n").unwrap();
    let out = eval_script_with_options(&script, &EvalOptions::default()).unwrap();
    // Float comparisons yield float 0.0/1.0 in this engine.
    assert!(matches!(out, Value::Float(f) if f == 0.0), "got {out:?}");
}

#[test]
fn na_args_propagate_without_error() {
    let script = parse("math.random(na)\n").unwrap();
    let out = eval_script_with_options(&script, &EvalOptions::default()).unwrap();
    assert!(matches!(out, Value::Na));
    let script = parse("math.random(1, na)\n").unwrap();
    let out = eval_script_with_options(&script, &EvalOptions::default()).unwrap();
    assert!(matches!(out, Value::Na));
}

#[test]
fn na_args_do_not_consume_the_stream() {
    // A na-arg call before a real call must not shift the sequence.
    let plain = interp_vals("math.random()\n", 4, &EvalOptions::default());
    let after_na = interp_vals(
        "x = math.random(na)\nmath.random()\n",
        4,
        &EvalOptions::default(),
    );
    assert_eq!(plain, after_na);
}

// ─────────────────────── arity / type errors ───────────────────────────

fn err_of(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_with_options(&script, &EvalOptions::default()).unwrap_err()
}

#[test]
fn too_many_args_error_with_span() {
    let err = err_of("math.random(1, 2, 3)\n");
    assert!(err.message.contains("math.random"), "{}", err.message);
    assert!(err.span.is_some(), "expected a span");
}

#[test]
fn non_numeric_arg_errors() {
    let err = err_of("math.random(\"abc\")\n");
    assert!(err.message.contains("math.random"), "{}", err.message);
    assert!(err.span.is_some(), "expected a span");
}

#[test]
fn unknown_math_member_still_errors() {
    let err = err_of("math.randumb()\n");
    assert!(err.message.contains("math.randumb"), "{}", err.message);
}

// ─────────────────── interpreter / IR parity battery ───────────────────

const PARITY_CASES: &[&str] = &[
    "math.random()\n",
    "math.random(10)\n",
    "math.random(2, 7)\n",
    "a = math.random()\nb = math.random()\na + b\n",
    // 001-style: UDT constructed from two math.random() draws.
    "type complex\n    float re\n    float im\nc = complex.new(math.random(), math.random())\nc.re + c.im\n",
    // math.random with a series argument is evaluated per bar.
    "math.random(close)\n",
];

fn assert_parity(src: &str, options: &EvalOptions) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let bars = bars(16);
    let interp = eval_bars_full_with_options(&script, &bars, options);
    let ir = pyne::ir::eval_bars_ir_with_options(&script, &bars, options);
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => {
            let fa = floats(&a.values);
            let fb = floats(&b.values);
            assert_eq!(fa, fb, "values diverge for {src:?}");
        }
        _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

#[test]
fn interpreter_ir_parity_default_seed() {
    for src in PARITY_CASES {
        assert_parity(src, &EvalOptions::default());
    }
}

#[test]
fn interpreter_ir_parity_explicit_seed() {
    let options = EvalOptions::new().with_random_seed(0xC0FFEE);
    for src in PARITY_CASES {
        assert_parity(src, &options);
    }
}

#[test]
fn parity_error_cases() {
    for src in ["math.random(1, 2, 3)\n", "math.random(\"nope\")\n"] {
        let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
        let interp = eval_bars_full_with_options(&script, &bars(4), &EvalOptions::default());
        let ir = pyne::ir::eval_bars_ir_with_options(&script, &bars(4), &EvalOptions::default());
        match (&interp, &ir) {
            (Err(a), Err(b)) => {
                assert_eq!(a.message, b.message, "error message diverges for {src:?}");
                assert_eq!(a.span, b.span, "error span diverges for {src:?}");
            }
            _ => {
                panic!("expected both engines to error for {src:?}\ninterp: {interp:?}\nir: {ir:?}")
            }
        }
    }
}

#[test]
fn ir_matches_interp_exact_bits_across_bars() {
    // Bitwise equality, not just approximate: same stream, same ops.
    let src = "math.random() * 1000 + math.random(-50, 50)\n";
    let script = parse(src).unwrap();
    let opts = EvalOptions::new().with_random_seed(1234);
    let a = floats(
        &eval_bars_full_with_options(&script, &bars(32), &opts)
            .unwrap()
            .values,
    );
    let b = floats(
        &pyne::ir::eval_bars_ir_with_options(&script, &bars(32), &opts)
            .unwrap()
            .values,
    );
    assert_eq!(a.len(), 32);
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x.to_bits(), y.to_bits(), "bar {i}: {x} vs {y}");
    }
}

// ─────────────── library import seeds (slice 19a follow-up) ───────────────

const RANDLIB: &str = r#"// SPDX-License-Identifier: MPL-2.0
library("MathRand", overlay=true)

export top = math.random()

export roll() =>
    math.random()
"#;

fn run_lib_expr(tree: &TempTree, seed: u64, expr: &str) -> Vec<Value> {
    let options =
        EvalOptions::with_library_paths(vec![tree.path().to_path_buf()]).with_random_seed(seed);
    let script = parse(&format!("import rando/mathrand/1 as m\n{expr}\n")).unwrap();
    eval_bars_full_with_options(&script, &bars(1), &options)
        .unwrap()
        .values
}

#[test]
fn library_top_level_random_uses_caller_seed() {
    // `export top = math.random()` draws at import time in the library's
    // throwaway definition environment; it must still honor the caller's seed.
    let t = TempTree::new("seed-top");
    t.write("rando/mathrand/1.pine", RANDLIB);
    let a = run_lib_expr(&t, 1234, "m.top");
    let b = run_lib_expr(&t, 1234, "m.top");
    let c = run_lib_expr(&t, 4321, "m.top");
    assert_eq!(a, b, "same seed must reproduce the library top-level draw");
    assert_ne!(a, c, "different caller seed must change the top-level draw");
}

#[test]
fn library_function_random_uses_caller_seed() {
    // Library function calls share the caller's session, so `math.random`
    // inside a library function is on the caller's stream.
    let t = TempTree::new("seed-fn");
    t.write("rando/mathrand/1.pine", RANDLIB);
    let a = run_lib_expr(&t, 1234, "m.roll()");
    let b = run_lib_expr(&t, 1234, "m.roll()");
    let c = run_lib_expr(&t, 4321, "m.roll()");
    assert_eq!(a, b, "same seed must reproduce the library function draw");
    assert_ne!(a, c, "different caller seed must change the function draw");
}

// ───────────────────── 001-style UDT construction ──────────────────────

#[test]
fn complex_new_with_math_random_001_style() {
    // Mirrors 001_lib_mathcomplexevaluate.pine: `complex.new(math.random(),
    // math.random())` builds a UDT whose fields come from the run's PRNG.
    let src = "type complex\n    float re\n    float im\nc = complex.new(math.random(), math.random())\nc.re\n";
    let script = parse(src).unwrap();
    let out: EvalOutput =
        eval_bars_full_with_options(&script, &bars(1), &EvalOptions::default()).unwrap();
    let re = match &out.values[0] {
        Value::Float(f) => *f,
        other => panic!("expected Float, got {other:?}"),
    };
    assert!((0.0..1.0).contains(&re), "re out of range: {re}");

    // Both engines agree on the exact construction.
    let opts = EvalOptions::new().with_random_seed(99);
    let interp = eval_bars_full_with_options(&script, &bars(1), &opts)
        .unwrap()
        .values[0]
        .clone();
    let ir = pyne::ir::eval_bars_ir_with_options(&script, &bars(1), &opts)
        .unwrap()
        .values[0]
        .clone();
    assert_eq!(format!("{interp:?}"), format!("{ir:?}"));
}
