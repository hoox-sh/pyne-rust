// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 24a: global scalar casts `int()` / `float()` / `bool()` (PYNE
//! `numeric.py` `_builtin_int` / `_builtin_float` / `_builtin_bool`), both
//! engines (interpreter + IR).
//!
//! PYNE semantics pinned here:
//! - `int(x)`: `na`→`na`; bool→0/1; int→itself; float→truncate toward zero
//!   (NaN/±inf→na); string→`int(float(s))`, any failure → na (never errors);
//!   anything else→na. Series reads the current bar.
//! - `float(x)`: `na`→na; float→itself; bool/int→float; string→float(s),
//!   failure raises a spanned `Cannot convert '<s>' to float` error;
//!   anything else→na.
//! - `bool(x)`: na→false; bool→itself; int/float→Python truthiness
//!   (NaN→true, 0→false); str/color→true iff lowercased text is
//!   `true`/`yes`/`1`; other objects→Python truthiness (arrays by emptiness).
//! - Arity exactly 1; named args rejected; user `Function` bindings win over
//!   the builtin (PYNE `_SITE_B`); a non-function rebinding loses to it.
//!
//! Divergences (documented in `builtins.rs`): non-finite floats cast to `na`
//! for `int` (PYNE's `OverflowError` is not representable here); `float("inf")`
//! is accepted (Python-compatible); bool() on non-scalar objects uses
//! Python truthiness with arrays judged by emptiness.

use pyne::eval::{eval_bars, eval_script, Bar, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn both(src: &str) -> (Value, Value) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_script(&script).unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let ir =
        pyne::ir::eval_script_ir(&script).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    (interp, ir)
}

fn both_err(src: &str) -> (pyne::eval::EvalError, pyne::eval::EvalError) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_script(&script).expect_err("interp should fail");
    let ir = pyne::ir::eval_script_ir(&script).expect_err("ir should fail");
    (interp, ir)
}

/// Assert both engines produce `expected` for `src`.
fn both_eq(src: &str, expected: Value) {
    let (a, b) = both(src);
    let matches_expected =
        |v: &Value| matches!((v, &expected), (Value::Na, Value::Na)) || *v == expected;
    assert!(
        matches_expected(&a),
        "interp diverged for {src:?}: got {a:?}"
    );
    assert!(matches_expected(&b), "IR diverged for {src:?}: got {b:?}");
}

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 10.5, 1000.0, 1_638_316_800),
        Bar::new(10.5, 13.0, 11.0, 12.25, 1000.0, 1_638_403_200),
        Bar::new(12.25, 12.5, 0.0, 0.0, 1000.0, 1_638_489_600),
    ]
}

fn run_bars(src: &str) -> (Vec<Value>, Vec<Value>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("interp bars failed: {e}"));
    let ir = eval_bars_ir(&script, &bars())
        .unwrap_or_else(|e| panic!("ir bars failed: {e}"))
        .values;
    (interp, ir)
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        other => panic!("expected numeric value, got {other:?}"),
    }
}

// ───────────────────────────────────────────── int()

#[test]
fn int_truncates_toward_zero() {
    both_eq("int(3.7)", Value::Int(3));
    both_eq("int(-3.7)", Value::Int(-3));
    both_eq("int(2.9)", Value::Int(2));
    both_eq("int(-2.9)", Value::Int(-2));
    both_eq("int(3.0)", Value::Int(3));
    both_eq("int(-3.0)", Value::Int(-3));
}

#[test]
fn int_from_bool_and_int() {
    both_eq("int(true)", Value::Int(1));
    both_eq("int(false)", Value::Int(0));
    both_eq("int(5)", Value::Int(5));
    both_eq("int(-5)", Value::Int(-5));
}

#[test]
fn int_na_stays_na() {
    for src in ["int(na)", "int(float(\"nan\"))", "int(float(\"inf\"))"] {
        let (a, b) = both(src);
        assert!(matches!(a, Value::Na), "interp {src:?} -> {a:?}");
        assert!(matches!(b, Value::Na), "ir {src:?} -> {b:?}");
    }
}

#[test]
fn int_string_parsing() {
    both_eq("int(\"47\")", Value::Int(47));
    both_eq("int(\"47.9\")", Value::Int(47));
    both_eq("int(\"-2.5\")", Value::Int(-2));
    both_eq("int(\"  42  \")", Value::Int(42));
    both_eq("int(\"1e3\")", Value::Int(1000));
}

#[test]
fn int_string_failure_is_na_never_error() {
    for src in [
        "int(\"abc\")",
        "int(\"\")",
        "int(\"   \")",
        "int(\"nan\")",
        "int(\"--1\")",
    ] {
        let (a, b) = both(src);
        assert!(matches!(a, Value::Na), "interp {src:?} -> {a:?}");
        assert!(matches!(b, Value::Na), "ir {src:?} -> {b:?}");
    }
}

#[test]
fn int_non_scalar_is_na() {
    both_eq("int(array.from(1, 2))", Value::Na);
}

// ───────────────────────────────────────────── float()

#[test]
fn float_from_number() {
    both_eq("float(7)", Value::Float(7.0));
    both_eq("float(3.5)", Value::Float(3.5));
    both_eq("float(true)", Value::Float(1.0));
    both_eq("float(false)", Value::Float(0.0));
}

#[test]
fn float_na_stays_na() {
    let (a, b) = both("float(na)");
    assert!(matches!(a, Value::Na));
    assert!(matches!(b, Value::Na));
}

#[test]
fn float_string_parsing() {
    both_eq("float(\"2.5\")", Value::Float(2.5));
    both_eq("float(\"  1e3  \")", Value::Float(1000.0));
    both_eq("float(\"-3.25\")", Value::Float(-3.25));
    let (a, b) = both("float(\"nan\")");
    assert!(matches!(a, Value::Float(f) if f.is_nan()));
    assert!(matches!(b, Value::Float(f) if f.is_nan()));
    both_eq("float(\"inf\")", Value::Float(f64::INFINITY));
}

#[test]
fn float_string_failure_errors_with_span() {
    let (interp_err, ir_err) = both_err("x = float(\"abc\")\n");
    assert_eq!(interp_err.message, "Cannot convert 'abc' to float");
    assert_eq!(ir_err.message, "Cannot convert 'abc' to float");
    let src = "x = float(\"abc\")\n";
    let start = src.find("float").unwrap();
    let end = start + "float(\"abc\")".len();
    assert_eq!(interp_err.span, ir_err.span, "span parity");
    let span = interp_err.span.expect("span present");
    assert_eq!((span.start, span.end), (start, end), "span covers the call");
    assert_eq!(span.line, 1);
    // PYNE-divg: message text is
    // `Cannot convert '{s}' to float` (PYNE parity), the engine adds a span.
}

#[test]
fn float_non_scalar_is_na() {
    both_eq("float(array.from(1, 2))", Value::Na);
}

// ───────────────────────────────────────────── bool()

#[test]
fn bool_matrix() {
    let cases: &[(&str, bool)] = &[
        ("bool(true)", true),
        ("bool(false)", false),
        ("bool(0)", false),
        ("bool(1)", true),
        ("bool(-1)", true),
        ("bool(0.0)", false),
        ("bool(2.5)", true),
        ("bool(float(\"nan\"))", true),
        ("bool(\"true\")", true),
        ("bool(\"TRUE\")", true),
        ("bool(\"True\")", true),
        ("bool(\"yes\")", true),
        ("bool(\"YES\")", true),
        ("bool(\"1\")", true),
        ("bool(\"false\")", false),
        ("bool(\"no\")", false),
        ("bool(\"0\")", false),
        ("bool(\"banana\")", false),
        ("bool(\"\")", false),
        ("bool(\"true \")", false), // lowercased but not trimmed (PYNE parity)
        ("bool(array.from(1))", true),
    ];
    for (src, want) in cases {
        let (a, b) = both(src);
        assert_eq!(a, Value::Bool(*want), "interp {src:?}");
        assert_eq!(b, Value::Bool(*want), "ir {src:?}");
    }
}

#[test]
fn bool_na_is_false_never_na() {
    let (a, b) = both("bool(na)");
    assert_eq!(a, Value::Bool(false));
    assert_eq!(b, Value::Bool(false));
}

// ─────────────────────────────── arity / named args

#[test]
fn cast_arity_errors_carry_span() {
    for name in ["int", "float", "bool"] {
        for (src, got) in [(format!("{name}()"), "0"), (format!("{name}(1, 2)"), "2")] {
            let (a, b) = both_err(&src);
            let want = format!("{name} takes exactly 1 argument(s), got {got}");
            assert_eq!(a.message, want, "interp {src:?}");
            assert_eq!(b.message, a.message, "span/message parity for {src:?}");
            assert_eq!(a.span, b.span, "span parity for {src:?}");
        }
    }
}

#[test]
fn cast_named_args_rejected() {
    for name in ["int", "float", "bool"] {
        let (a, b) = both_err(&format!("{name}(x=1)"));
        assert!(
            a.message.contains("named arguments"),
            "interp {name}: {}",
            a.message
        );
        assert_eq!(a.message, b.message, "message parity for {name}");
        assert_eq!(a.span, b.span, "span parity for {name}");
    }
}

// ─────────────────────────────── 009 snippet (range_int / _h == 47)

#[test]
fn niner_arraystatistics_int_cast() {
    // The exact shape from `009_lib_arraystatistics.pine::range_int`:
    // histogram total = 54, percent = 0.75 → int(54 * 0.875) = 47.
    let src = "range_int(sample, percent) =>\n    total = array.sum(sample)\n    _h = int(total * (percent + (1 - percent) / 2))\n    _h\nrange_int(array.from(1, 1, 2, 3, 6, 8, 11, 12, 7, 3), 0.75)\n";
    both_eq(src, Value::Int(47));
}

#[test]
fn niner_arraystatistics_full_histogram() {
    let src = "hst = array.from(1, 1, 2, 3, 6, 8, 11, 12, 7, 3)\ntotal = array.sum(hst)\nh = int(total * (0.75 + (1 - 0.75) / 2))\nh\n";
    both_eq(src, Value::Int(47));
}

// ─────────────────────────────── series args read the current bar

#[test]
fn cast_series_args_use_current_bar() {
    let (interp, ir) = run_bars("int(close)\n");
    let got_i: Vec<f64> = interp.iter().map(num).collect();
    let got_ir: Vec<f64> = ir.iter().map(num).collect();
    assert_eq!(got_i, vec![10.0, 12.0, 0.0]);
    assert_eq!(got_ir, got_i, "IR diverges from interpreter");

    let (interp, ir) = run_bars("float(close)\n");
    let got_i: Vec<f64> = interp.iter().map(num).collect();
    let got_ir: Vec<f64> = ir.iter().map(num).collect();
    assert_eq!(got_i, vec![10.5, 12.25, 0.0]);
    assert_eq!(got_ir, got_i, "IR diverges from interpreter");

    let (interp, ir) = run_bars("bool(close)\n");
    let got_i: Vec<f64> = interp.iter().map(num).collect();
    let got_ir: Vec<f64> = ir.iter().map(num).collect();
    assert_eq!(got_i, vec![1.0, 1.0, 0.0]);
    assert_eq!(got_ir, got_i, "IR diverges from interpreter");
}

// ─────────────────────────────── user-function shadowing (PYNE `_SITE_B`)

#[test]
fn user_function_named_cast_wins_over_builtin() {
    both_eq("int(x) => x + 100\nint(5)\n", Value::Int(105));
    both_eq("float(x) => x + 100.0\nfloat(2.5)\n", Value::Float(102.5));
    both_eq("bool(x) => true\nbool(false)\n", Value::Bool(true));
}

#[test]
fn non_function_binding_loses_to_builtin() {
    both_eq("int = 5\nint(3)\n", Value::Int(3));
    both_eq("float = 5\nfloat(2)\n", Value::Float(2.0));
    both_eq("bool = 7\nbool(0)\n", Value::Bool(false));
}

#[test]
fn rebinding_a_function_slot_restores_builtin_resolution() {
    // Function first, then shadow with a non-function value: calls resolve to
    // the builtin again (IR: the function-binding mark is cleared by the
    // non-function store).
    both_eq("int(x) => x * 10\nint = 7\nint(3)\n", Value::Int(3));
    // …and declaring the function *after* the plain binding still installs it.
    both_eq("int = 7\nint(x) => x * 10\nint(3)\n", Value::Int(30));
}
