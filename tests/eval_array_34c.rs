// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 34c: the remaining numeric `array.*` builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/arrays.py` (`_builtin_array_abs`,
//! `_builtin_array_every`, `_builtin_array_some`,
//! `_builtin_array_percentile_nearest_rank`,
//! `_builtin_array_binary_search_rightmost`, `_builtin_array_standardize`).
//! Implemented here: `array.abs`, `array.binary_search_rightmost`,
//! `array.every`, `array.percentile_nearest_rank`, `array.some` and
//! `array.standardize`.
//!
//! Engine conventions kept from the rest of the array family: a non-array
//! receiver (including `na`) is a spanned hard error where PYNE soft-returns
//! `na`; `na` elements are skipped by the statistical helpers and preserved
//! by `array.abs`/`array.standardize` output slots. `array.every`/`array.some`
//! support PYNE's optional callable predicate (user functions and builtins);
//! a non-callable predicate keeps PYNE's fallback for `every` (truthiness)
//! and hard-errors for `some`.
//!
//! Every value and error assertion runs through BOTH engines (interpreter
//! and IR).

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

fn is_na(v: &Value) -> bool {
    matches!(v, Value::Na) || matches!(v, Value::Float(f) if f.is_nan())
}

/// Structural equality that treats two `na`/NaN payloads as equal (the
/// engine's general `Value::eq` deliberately does not).
fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Value::Series(_), _) | (_, Value::Series(_)) => false,
        _ => (is_na(a) && is_na(b)) || a == b,
    }
}

/// Both engines must agree on the value. (`na` never equals itself, so it is
/// compared structurally.)
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    assert!(
        value_eq(&a, &b),
        "engine divergence for {src:?}: {a:?} vs {b:?}"
    );
    a
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

fn run_err_ir(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_err()
}

fn check_err(src: &str, needle: &str) {
    for (engine, err) in [("interp", run_err(src)), ("ir", run_err_ir(src))] {
        assert!(
            err.message.contains(needle),
            "{engine}: expected {needle:?} in {err} for {src:?}"
        );
        assert!(
            err.span.is_some(),
            "{engine}: error must carry a span for {src:?}"
        );
    }
}

fn assert_na(v: &Value) {
    assert!(is_na(v), "expected na, got {v:?}");
}

fn assert_int(v: &Value, expected: i64) {
    assert_eq!(
        *v,
        Value::Int(expected),
        "expected int {expected}, got {v:?}"
    );
}

fn assert_bool(v: &Value, expected: bool) {
    assert_eq!(
        *v,
        Value::Bool(expected),
        "expected bool {expected}, got {v:?}"
    );
}

fn assert_close(v: &Value, expected: f64) {
    let got = match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        other => panic!("expected float ~{expected}, got {other:?}"),
    };
    assert!(
        (got - expected).abs() < 1e-9,
        "expected ~{expected}, got {got}"
    );
}

fn assert_str(v: &Value, expected: &str) {
    match v {
        Value::Str(s) => assert_eq!(&**s, expected, "unexpected string value"),
        other => panic!("expected string {expected:?}, got {other:?}"),
    }
}

/// Compare an array result element-wise; `None` means the slot must be `na`.
fn assert_array_close(v: &Value, expected: &[Option<f64>]) {
    let Value::Array(items) = v else {
        panic!("expected array, got {v:?}");
    };
    let items = items.borrow();
    assert_eq!(items.len(), expected.len(), "array length: {items:?}");
    for (i, (got, want)) in items.iter().zip(expected.iter()).enumerate() {
        match want {
            None => assert!(is_na(got), "slot {i}: expected na, got {got:?}"),
            Some(w) => {
                let got = match got {
                    Value::Float(f) => *f,
                    Value::Int(n) => *n as f64,
                    other => panic!("slot {i}: expected float ~{w}, got {other:?}"),
                };
                assert!((got - w).abs() < 1e-9, "slot {i}: expected ~{w}, got {got}");
            }
        }
    }
}

// ─────────────────────────────────────────────── abs

#[test]
fn abs_known_values_and_na_slots() {
    assert_array_close(
        &check("a = array.from(-2.0, 3.0, na)\narray.abs(a)\n"),
        &[Some(2.0), Some(3.0), None],
    );
    assert_array_close(
        &check("array.abs(array.from(-1, 2))\n"),
        &[Some(1.0), Some(2.0)],
    );
    // Python `abs(bool)` is the int 0/1 (PYNE SoT).
    assert_array_close(
        &check("array.abs(array.from(true, false))\n"),
        &[Some(1.0), Some(0.0)],
    );
    // Empty array stays empty.
    assert_array_close(&check("array.abs(array.new<float>())\n"), &[]);
}

#[test]
fn abs_named_args_and_errors_have_spans() {
    assert_array_close(
        &check("a = array.from(-4.0, 5.0)\narray.abs(id=a)\n"),
        &[Some(4.0), Some(5.0)],
    );
    check_err("array.abs(1)\n", "expects an array");
    check_err("array.abs(array.from(1))\narray.abs()\n", "takes exactly 1");
    check_err(
        "array.abs(array.from(\"x\"))\n",
        "array.abs requires numeric elements (got string)",
    );
}

// ─────────────────────────────────────── binary search rightmost

#[test]
fn binary_search_rightmost_duplicates_na_and_field() {
    assert_int(
        &check("a = array.from(1, 2, 2, 2, 3)\narray.binary_search_rightmost(a, 2)\n"),
        3,
    );
    // PYNE's primitive + na soft-fail is a linear last-occurrence scan.
    assert_int(
        &check("a = array.from(1.0, na, 1.0, 2.0)\narray.binary_search_rightmost(a, 1.0)\n"),
        2,
    );
    assert_int(
        &check("a = array.from(1, 3, 5)\narray.binary_search_rightmost(a, 4)\n"),
        -1,
    );
    assert_int(
        &check("a = array.new<float>()\narray.binary_search_rightmost(a, 1)\n"),
        -1,
    );
    // UDT `sort_field` keys the search.
    assert_int(
        &check(
            "type P\n    float v\na = array.from(P.new(1.0), P.new(2.0), P.new(2.0), P.new(3.0))\narray.binary_search_rightmost(a, 2.0, \"v\")\n",
        ),
        2,
    );
}

#[test]
fn binary_search_rightmost_named_args_and_errors() {
    assert_int(
        &check("a = array.from(1, 2, 2, 3)\narray.binary_search_rightmost(id=a, value=2)\n"),
        2,
    );
    assert_int(
        &check(
            "a = array.from(1, 2, 2, 3)\narray.binary_search_rightmost(a, 2, sort_field=\"v\")\n",
        ),
        2,
    );
    check_err(
        "a = array.from(1, 2)\narray.binary_search_rightmost(a)\n",
        "takes 2–3",
    );
    check_err("array.binary_search_rightmost(1, 2)\n", "expects an array");
}

// ─────────────────────────────────── percentile nearest rank

#[test]
fn percentile_nearest_rank_known_values_and_na() {
    assert_close(
        &check("a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)\narray.percentile_nearest_rank(a, 100)\n"),
        5.0,
    );
    assert_close(
        &check("a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)\narray.percentile_nearest_rank(a, 50)\n"),
        3.0,
    );
    assert_close(
        &check("a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)\narray.percentile_nearest_rank(a, 0)\n"),
        1.0,
    );
    assert_close(
        &check("a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)\narray.percentile_nearest_rank(a, 25)\n"),
        1.0,
    );
    // na elements are dropped before ranking.
    assert_close(
        &check("a = array.from(1.0, na, 3.0)\narray.percentile_nearest_rank(a, 50)\n"),
        1.0,
    );
    assert_close(
        &check("a = array.from(1.0, na, 3.0)\narray.percentile_nearest_rank(a, 100)\n"),
        3.0,
    );
    assert_na(&check(
        "a = array.from(na, na)\narray.percentile_nearest_rank(a, 50)\n",
    ));
}

#[test]
fn percentile_nearest_rank_named_args_and_errors() {
    assert_close(
        &check(
            "a = array.from(1.0, 2.0, 3.0)\narray.percentile_nearest_rank(id=a, percentile=100)\n",
        ),
        3.0,
    );
    check_err(
        "a = array.new<float>()\narray.percentile_nearest_rank(a, 50)\n",
        "requires non-empty array",
    );
    check_err(
        "a = array.from(1.0, 2.0)\narray.percentile_nearest_rank(a, 101)\n",
        "Percentile must be between 0 and 100",
    );
    check_err(
        "a = array.from(1.0, 2.0)\narray.percentile_nearest_rank(a, na)\n",
        "Percentile must be between 0 and 100",
    );
    check_err("array.percentile_nearest_rank(1, 50)\n", "expects an array");
    check_err(
        "a = array.from(1.0)\narray.percentile_nearest_rank(a)\n",
        "takes exactly 2",
    );
}

// ─────────────────────────────────────────── standardize

#[test]
fn standardize_known_values_and_na_slots() {
    // [1,2,3] → sample stdev 1, mean 2; na slot stays na and keeps length.
    assert_array_close(
        &check("a = array.from(1.0, 2.0, 3.0, na)\narray.standardize(a)\n"),
        &[Some(-1.0), Some(0.0), Some(1.0), None],
    );
    // bool / non-numeric slots become na in the output but are not sampled.
    assert_array_close(
        &check("a = array.from(true, 1.0, 2.0, 3.0)\narray.standardize(a)\n"),
        &[None, Some(-1.0), Some(0.0), Some(1.0)],
    );
    // Fewer than two finite samples, or zero stdev → na (PYNE soft).
    assert_na(&check("array.standardize(array.from(1.0))\n"));
    assert_na(&check("array.standardize(array.from(5.0, 5.0))\n"));
    assert_na(&check("array.standardize(array.from(na, na))\n"));
}

#[test]
fn standardize_named_args_and_errors() {
    assert_array_close(
        &check("a = array.from(1.0, 2.0, 3.0)\narray.standardize(id=a)\n"),
        &[Some(-1.0), Some(0.0), Some(1.0)],
    );
    check_err("array.standardize(1)\n", "expects an array");
    check_err(
        "a = array.from(1.0)\narray.standardize(a, a)\n",
        "takes exactly 1",
    );
}

// ─────────────────────────────────────────── every / some

#[test]
fn every_some_unary_truthiness() {
    assert_bool(
        &check("a = array.from(true, true, true)\narray.every(a)\n"),
        true,
    );
    assert_bool(
        &check("a = array.from(true, false)\narray.every(a)\n"),
        false,
    );
    assert_bool(&check("a = array.from(0.0, 0.0)\narray.some(a)\n"), false);
    assert_bool(&check("a = array.from(0.0, 1.0)\narray.some(a)\n"), true);
    // Python `all([])` / `any([])`.
    assert_bool(&check("array.every(array.new<bool>())\n"), true);
    assert_bool(&check("array.some(array.new<bool>())\n"), false);
    // `na` is falsy.
    assert_bool(&check("a = array.from(na, true)\narray.every(a)\n"), false);
    assert_bool(&check("a = array.from(na, 0.0)\narray.some(a)\n"), false);
}

#[test]
fn every_some_non_callable_predicate_and_named_args() {
    // PYNE: a non-callable predicate falls back to truthiness for `every`.
    assert_bool(
        &check("a = array.from(1, 2)\narray.every(a, \"not-callable\")\n"),
        true,
    );
    assert_bool(
        &check("a = array.from(1, 2)\narray.every(id=a, predicate=\"not-callable\")\n"),
        true,
    );
    check_err(
        "a = array.from(1)\narray.some(a, \"not-callable\")\n",
        "array.some takes array and predicate",
    );
    check_err("array.every(1)\n", "expects an array");
    check_err("array.every()\n", "takes 1–2");
}

#[test]
fn every_some_callable_predicate_interpreter() {
    // PYNE's optional callable predicate extension. The IR backend does not
    // carry first-class function arguments, so this is interpreter-only.
    assert_bool(
        &run("f(x) => x > 0\na = array.from(1, 2, 3)\narray.every(a, f)\n"),
        true,
    );
    assert_bool(
        &run("f(x) => x > 0\na = array.from(1, 0, 3)\narray.every(a, f)\n"),
        false,
    );
    assert_bool(
        &run("f(x) => x > 0\na = array.from(0, 0, 1)\narray.some(a, f)\n"),
        true,
    );
    // Builtins are callable too.
    assert_bool(
        &run("a = array.from(0, 0)\narray.some(a, math.abs)\n"),
        false,
    );
    assert_str(
        &run("a = array.from(-1, 2)\nstr.tostring(array.some(a, math.abs))\n"),
        "True",
    );
}
