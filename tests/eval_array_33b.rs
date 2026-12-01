// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 33b: array ordering, selection, slicing and search builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/arrays.py` (`_builtin_array_sort`,
//! `_sort_with_na_last`, `_parse_sort_args`, `_binary_search_by_field`, …).
//! Implemented here: `array.sort`, `array.sort_indices`, `array.indexof`,
//! `array.lastindexof`, `array.includes`, `array.slice`, `array.fill`,
//! `array.concat`, `array.first`, `array.last`, `array.reverse`,
//! `array.percentrank`, `array.percentile_linear_interpolation`,
//! `array.binary_search`, `array.binary_search_leftmost`, `array.range` and
//! `array.variance`.
//!
//! Engine conventions kept from the rest of the array family: a non-array
//! receiver (including `na`) is a spanned hard error where PYNE soft-returns
//! `na`; `array.first`/`array.last` on an empty array keep PYNE's hard error.
//! `na` elements sort last in both directions, and membership/search treat
//! two `na` payloads as equal (`None in [None]` in PYNE).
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

// ─────────────────────────────────────────────── sort

#[test]
fn sort_ascending_known_values_and_in_place() {
    assert_str(
        &check("a = array.from(3, 1, 2)\narray.join(array.sort(a), \",\")\n"),
        "1,2,3",
    );
    // in-place: the receiver itself is sorted (Pine reference semantics)
    assert_str(
        &check("a = array.from(3, 1, 2)\narray.sort(a)\narray.join(a, \",\")\n"),
        "1,2,3",
    );
}

#[test]
fn sort_descending_forms() {
    for order in ["-1", "true", "\"descending\""] {
        let src = format!("a = array.from(1, 3, 2)\narray.join(array.sort(a, {order}), \",\")\n");
        assert_str(&check(&src), "3,2,1");
    }
    // 1 / false / "ascending" all mean ascending
    for order in ["1", "false", "\"ascending\""] {
        let src = format!("a = array.from(1, 3, 2)\narray.join(array.sort(a, {order}), \",\")\n");
        assert_str(&check(&src), "1,2,3");
    }
}

#[test]
fn sort_na_always_last() {
    assert_str(
        &check("a = array.from(3, na, 1)\narray.join(array.sort(a), \",\")\n"),
        "1,3,",
    );
    assert_str(
        &check("a = array.from(3, na, 1)\narray.join(array.sort(a, -1), \",\")\n"),
        "3,1,",
    );
}

#[test]
fn sort_floats_and_mixed_numbers() {
    assert_str(
        &check("a = array.from(2.5, 1, 3.5)\narray.join(array.sort(a), \",\")\n"),
        "1,2.5,3.5",
    );
}

#[test]
fn sort_strings() {
    assert_str(
        &check("a = array.from(\"b\", \"a\", \"c\")\narray.join(array.sort(a), \",\")\n"),
        "a,b,c",
    );
    assert_str(
        &check("a = array.from(\"b\", \"a\", \"c\")\narray.join(array.sort(a, -1), \",\")\n"),
        "c,b,a",
    );
}

#[test]
fn sort_empty_and_single() {
    assert_str(
        &check("a = array.new<float>()\narray.join(array.sort(a), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(7)\narray.join(array.sort(a), \",\")\n"),
        "7",
    );
}

#[test]
fn sort_named_args() {
    assert_str(
        &check("a = array.from(1, 3, 2)\narray.join(array.sort(id=a, order=-1), \",\")\n"),
        "3,2,1",
    );
}

#[test]
fn sort_errors_have_spans() {
    check_err("a = array.from(1, 2)\narray.sort()\n", "takes 1–3");
    check_err("array.sort(1)\n", "expects an array");
    check_err(
        "a = array.from(1, 2)\narray.sort(a, 1, \"f\", 2)\n",
        "takes 1–3",
    );
}

// ─────────────────────────────────────────── sort_indices

#[test]
fn sort_indices_known_values() {
    assert_str(
        &check("a = array.from(30, 10, 20)\narray.join(array.sort_indices(a), \",\")\n"),
        "1,2,0",
    );
    assert_str(
        &check("a = array.from(30, 10, 20)\narray.join(array.sort_indices(a, -1), \",\")\n"),
        "0,2,1",
    );
}

#[test]
fn sort_indices_na_last_and_stable_duplicates() {
    assert_str(
        &check("a = array.from(3, na, 1)\narray.join(array.sort_indices(a), \",\")\n"),
        "2,0,1",
    );
    assert_str(
        &check("a = array.from(3, na, 1)\narray.join(array.sort_indices(a, -1), \",\")\n"),
        "0,2,1",
    );
    assert_str(
        &check("a = array.from(2, 1, 2, 1)\narray.join(array.sort_indices(a), \",\")\n"),
        "1,3,0,2",
    );
}

#[test]
fn sort_indices_empty_and_named() {
    assert_str(
        &check("a = array.new<int>()\narray.join(array.sort_indices(a), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(3, 1, 2)\narray.join(array.sort_indices(id=a, order=1), \",\")\n"),
        "1,2,0",
    );
}

// ─────────────────────────────────── indexof / lastindexof / includes

#[test]
fn indexof_and_lastindexof_known_values() {
    assert_int(
        &check("a = array.from(10, 20, 20, 30)\narray.indexof(a, 20)\n"),
        1,
    );
    assert_int(
        &check("a = array.from(10, 20, 20, 30)\narray.lastindexof(a, 20)\n"),
        2,
    );
    assert_int(
        &check("a = array.from(10, 20, 20, 30)\narray.indexof(a, 99)\n"),
        -1,
    );
    assert_int(
        &check("a = array.from(10, 20, 20, 30)\narray.lastindexof(a, 99)\n"),
        -1,
    );
    assert_int(
        &check("a = array.from(\"a\", \"b\", \"c\")\narray.indexof(a, \"b\")\n"),
        1,
    );
}

#[test]
fn indexof_treats_na_as_equal() {
    assert_int(
        &check("a = array.from(na, 1, na)\narray.indexof(a, na)\n"),
        0,
    );
    assert_int(
        &check("a = array.from(na, 1, na)\narray.lastindexof(a, na)\n"),
        2,
    );
}

#[test]
fn includes_known_values_and_na() {
    assert_eq!(
        check("a = array.from(10, 20, 30)\narray.includes(a, 20)\n"),
        Value::Bool(true)
    );
    assert_eq!(
        check("a = array.from(10, 20, 30)\narray.includes(a, 99)\n"),
        Value::Bool(false)
    );
    assert_eq!(
        check("a = array.from(na, 1)\narray.includes(a, na)\n"),
        Value::Bool(true)
    );
}

#[test]
fn membership_named_args_and_errors() {
    assert_int(
        &check("a = array.from(1, 2, 3)\narray.indexof(id=a, value=2)\n"),
        1,
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.includes(id=a, value=2)\n"),
        Value::Bool(true)
    );
    check_err("array.indexof(1, 2)\n", "expects an array");
    check_err("a = array.from(1)\narray.includes(a)\n", "takes exactly 2");
}

// ─────────────────────────────────────────────── slice

#[test]
fn slice_half_open_known_values() {
    assert_str(
        &check("a = array.from(10, 20, 30, 40, 50)\narray.join(array.slice(a, 1, 4), \",\")\n"),
        "20,30,40",
    );
    assert_str(
        &check("a = array.from(10, 20, 30, 40, 50)\narray.join(array.slice(a, 0, 0), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(10, 20, 30, 40, 50)\narray.join(array.slice(a, 2, 99), \",\")\n"),
        "30,40,50",
    );
}

#[test]
fn slice_na_bounds_are_empty_and_negative_start_clamps() {
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.slice(a, na, 2), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.slice(a, 1, na), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.slice(a, -2, 99), \",\")\n"),
        "1,2,3",
    );
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.slice(a, 2, 1), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.slice(a, 0, -1), \",\")\n"),
        "",
    );
}

#[test]
fn slice_float_bounds_truncate_and_named_args() {
    assert_str(
        &check("a = array.from(10, 20, 30, 40)\narray.join(array.slice(a, 1.9, 3.9), \",\")\n"),
        "20,30",
    );
    assert_str(
        &check(
            "a = array.from(10, 20, 30, 40)\narray.join(array.slice(id=a, index_from=1, index_to=3), \",\")\n",
        ),
        "20,30",
    );
}

#[test]
fn slice_errors_have_spans() {
    check_err(
        "a = array.from(1, 2)\narray.slice(a, 0)\n",
        "takes exactly 3",
    );
    check_err("array.slice(1, 0, 1)\n", "expects an array");
    check_err(
        "a = array.from(1, 2)\narray.slice(a, \"x\", 1)\n",
        "index must be a number",
    );
}

// ─────────────────────────────────────────────── fill

#[test]
fn fill_whole_and_range() {
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9), \",\")\n"),
        "9,9,9,9",
    );
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, 1, 3), \",\")\n"),
        "1,9,9,4",
    );
    // 3-arg form fills from index_from to the end
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, 2), \",\")\n"),
        "1,2,9,9",
    );
}

#[test]
fn fill_na_bounds_and_clamping() {
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, na, 2), \",\")\n"),
        "9,9,3,4",
    );
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, 1, na), \",\")\n"),
        "1,9,9,9",
    );
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, -5, 99), \",\")\n"),
        "9,9,9,9",
    );
    // end < start leaves the array untouched
    assert_str(
        &check("a = array.from(1, 2, 3, 4)\narray.join(array.fill(a, 9, 3, 1), \",\")\n"),
        "1,2,3,4",
    );
}

#[test]
fn fill_named_args_and_errors() {
    assert_str(
        &check(
            "a = array.from(1, 2, 3)\narray.join(array.fill(id=a, value=9, index_from=1, index_to=2), \",\")\n",
        ),
        "1,9,3",
    );
    check_err("a = array.from(1, 2)\narray.fill(a)\n", "takes 2–4");
    check_err("array.fill(1, 9)\n", "expects an array");
}

// ─────────────────────────────────────────────── concat

#[test]
fn concat_known_values_and_copy_semantics() {
    assert_str(
        &check(
            "a = array.from(1, 2)\nb = array.from(3, 4)\narray.join(array.concat(a, b), \",\")\n",
        ),
        "1,2,3,4",
    );
    assert_str(
        &check(
            "a = array.from(1, 2)\nb = array.new<int>()\narray.join(array.concat(a, b), \",\")\n",
        ),
        "1,2",
    );
    // result is a new array; later mutation of the source is not visible
    assert_str(
        &check(
            "a = array.from(1, 2)\nb = array.from(3)\nc = array.concat(a, b)\narray.push(a, 9)\narray.join(c, \",\")\n",
        ),
        "1,2,3",
    );
}

#[test]
fn concat_named_args_and_errors() {
    assert_str(
        &check(
            "a = array.from(1)\nb = array.from(2)\narray.join(array.concat(id1=a, id2=b), \",\")\n",
        ),
        "1,2",
    );
    check_err("array.concat(array.from(1), 2)\n", "expects an array");
    check_err("array.concat(array.from(1))\n", "takes exactly 2");
}

// ─────────────────────────────────────────── first / last

#[test]
fn first_and_last_known_values() {
    assert_int(&check("a = array.from(10, 20, 30)\narray.first(a)\n"), 10);
    assert_int(&check("a = array.from(10, 20, 30)\narray.last(a)\n"), 30);
    assert_na(&check("a = array.from(na, 20)\narray.first(a)\n"));
    assert_int(&check("a = array.from(1, 2, 3)\narray.first(id=a)\n"), 1);
    assert_int(&check("a = array.from(1, 2, 3)\narray.last(id=a)\n"), 3);
}

#[test]
fn first_and_last_empty_errors() {
    check_err(
        "a = array.new<int>()\narray.first(a)\n",
        "array.first takes non-empty array",
    );
    check_err(
        "a = array.new<int>()\narray.last(a)\n",
        "array.last takes non-empty array",
    );
    check_err("array.first(1)\n", "expects an array");
}

// ─────────────────────────────────────────────── reverse

#[test]
fn reverse_known_values_and_in_place() {
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.join(array.reverse(a), \",\")\n"),
        "3,2,1",
    );
    assert_str(
        &check("a = array.from(1, 2, 3)\narray.reverse(a)\narray.join(a, \",\")\n"),
        "3,2,1",
    );
    assert_str(
        &check("a = array.new<int>()\narray.join(array.reverse(a), \",\")\n"),
        "",
    );
    assert_str(
        &check("a = array.from(1, 2)\narray.join(array.reverse(id=a), \",\")\n"),
        "2,1",
    );
}

#[test]
fn reverse_errors_have_spans() {
    check_err("a = array.from(1)\narray.reverse()\n", "takes exactly 1");
    check_err("array.reverse(1)\n", "expects an array");
}

// ─────────────────────────────────────────────── percentrank

#[test]
fn percentrank_known_values() {
    // (count - 1) / (n - 1) * 100, PYNE's formula
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentrank(a, 3)\n"),
        200.0 / 3.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentrank(a, 2.5)\n"),
        100.0 / 3.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentrank(a, 1)\n"),
        0.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentrank(a, 4)\n"),
        100.0,
    );
    // SoT formula: a value below every element gives a negative rank.
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentrank(a, 0)\n"),
        -100.0 / 3.0,
    );
}

#[test]
fn percentrank_na_and_short_arrays() {
    assert_na(&check(
        "a = array.from(1, 2, 3)\narray.percentrank(a, na)\n",
    ));
    assert_close(&check("a = array.from(5)\narray.percentrank(a, 5)\n"), 0.0);
    // na elements are filtered out of n and the count
    assert_close(
        &check("a = array.from(1, na, 3)\narray.percentrank(a, 3)\n"),
        100.0,
    );
    assert_na(&check("a = array.from(na, na)\narray.percentrank(a, 1)\n"));
}

#[test]
fn percentrank_named_args_and_errors() {
    assert_close(
        &check("a = array.from(1, 2, 3)\narray.percentrank(id=a, value=2)\n"),
        50.0,
    );
    check_err(
        "a = array.new<int>()\narray.percentrank(a, 1)\n",
        "requires non-empty array",
    );
    check_err("array.percentrank(1, 1)\n", "expects an array");
}

// ────────────────────────────── percentile_linear_interpolation

#[test]
fn percentile_linear_interpolation_known_values() {
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentile_linear_interpolation(a, 50)\n"),
        2.5,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentile_linear_interpolation(a, 0)\n"),
        1.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentile_linear_interpolation(a, 100)\n"),
        4.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.percentile_linear_interpolation(a, 25)\n"),
        1.75,
    );
    assert_close(
        &check("a = array.from(1, 2, 3)\narray.percentile_linear_interpolation(a, 50)\n"),
        2.0,
    );
}

#[test]
fn percentile_linear_interpolation_skips_na() {
    assert_close(
        &check("a = array.from(1, na, 3, 4)\narray.percentile_linear_interpolation(a, 50)\n"),
        3.0,
    );
    assert_na(&check(
        "a = array.from(na, na)\narray.percentile_linear_interpolation(a, 50)\n",
    ));
}

#[test]
fn percentile_linear_interpolation_named_args_and_errors() {
    assert_close(
        &check(
            "a = array.from(1, 2, 3, 4)\narray.percentile_linear_interpolation(id=a, percentile=50)\n",
        ),
        2.5,
    );
    check_err(
        "a = array.new<int>()\narray.percentile_linear_interpolation(a, 50)\n",
        "requires non-empty array",
    );
    check_err(
        "a = array.from(1, 2)\narray.percentile_linear_interpolation(a, -1)\n",
        "Percentile must be between 0 and 100",
    );
    check_err(
        "a = array.from(1, 2)\narray.percentile_linear_interpolation(a, 101)\n",
        "Percentile must be between 0 and 100",
    );
    check_err(
        "a = array.from(1, 2)\narray.percentile_linear_interpolation(a, na)\n",
        "Percentile must be between 0 and 100",
    );
}

// ─────────────────────────────────────── binary search

#[test]
fn binary_search_known_values() {
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 5)\n"),
        2,
    );
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 1)\n"),
        0,
    );
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 7)\n"),
        3,
    );
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 4)\n"),
        -1,
    );
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 0)\n"),
        -1,
    );
    assert_int(
        &check("a = array.from(1, 3, 5, 7)\narray.binary_search(a, 8)\n"),
        -1,
    );
}

#[test]
fn binary_search_leftmost_duplicates_and_na() {
    assert_int(
        &check("a = array.from(1, 2, 2, 2, 3)\narray.binary_search_leftmost(a, 2)\n"),
        1,
    );
    assert_int(
        &check("a = array.from(1, 2, 2, 2, 3)\narray.binary_search(a, 2)\n"),
        2,
    );
    assert_int(
        &check("a = array.from(1, 2, na, na)\narray.binary_search_leftmost(a, na)\n"),
        2,
    );
    assert_int(
        &check("a = array.from(1, 2, na, na)\narray.binary_search(a, 2)\n"),
        1,
    );
    assert_int(
        &check("a = array.from(1, 2, na, na)\narray.binary_search(a, 3)\n"),
        -1,
    );
}

#[test]
fn binary_search_empty_float_and_named_args() {
    assert_int(
        &check("a = array.new<float>()\narray.binary_search(a, 1)\n"),
        -1,
    );
    assert_int(
        &check("a = array.from(1.0, 2.5, 3.0)\narray.binary_search(a, 2.5)\n"),
        1,
    );
    assert_int(
        &check("a = array.from(1, 3, 5)\narray.binary_search(id=a, value=3)\n"),
        1,
    );
    assert_int(
        &check("a = array.from(1, 3, 5)\narray.binary_search_leftmost(id=a, value=3)\n"),
        1,
    );
}

#[test]
fn binary_search_errors_have_spans() {
    check_err(
        "a = array.from(1, 2)\narray.binary_search(a)\n",
        "takes 2–3",
    );
    check_err("array.binary_search(1, 2)\n", "expects an array");
}

// ─────────────────────────────────────────────── range

#[test]
fn range_known_values_and_na() {
    assert_close(&check("a = array.from(1, 5, 3)\narray.range(a)\n"), 4.0);
    assert_close(&check("a = array.from(1, na, 4)\narray.range(a)\n"), 3.0);
    assert_close(&check("a = array.from(7)\narray.range(a)\n"), 0.0);
    assert_na(&check("a = array.from(na, na)\narray.range(a)\n"));
    assert_na(&check("a = array.new<int>()\narray.range(a)\n"));
    assert_close(&check("a = array.from(1, 5, 3)\narray.range(id=a)\n"), 4.0);
}

#[test]
fn range_errors_have_spans() {
    check_err("array.range(1)\n", "expects an array");
    check_err("a = array.from(1)\narray.range(a, 2)\n", "takes exactly 1");
}

// ─────────────────────────────────────────────── variance

#[test]
fn variance_biased_default_and_sample() {
    // population variance of 1..4 = 1.25; sample = 5/3
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.variance(a)\n"),
        1.25,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.variance(a, true)\n"),
        1.25,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.variance(a, false)\n"),
        5.0 / 3.0,
    );
    assert_close(&check("a = array.from(1, 2)\narray.variance(a)\n"), 0.25);
    assert_close(
        &check("a = array.from(1, 2)\narray.variance(a, false)\n"),
        0.5,
    );
}

#[test]
fn variance_skips_na_and_excludes_bools() {
    // na dropped: nums = [1, 3] → population variance 1.0
    assert_close(&check("a = array.from(1, na, 3)\narray.variance(a)\n"), 1.0);
    // bools excluded (SoT filter): nums = [1, 2] → 0.25
    assert_close(
        &check("a = array.from(true, 1, 2)\narray.variance(a)\n"),
        0.25,
    );
    assert_na(&check("a = array.from(1)\narray.variance(a)\n"));
    assert_na(&check("a = array.new<int>()\narray.variance(a)\n"));
}

#[test]
fn variance_named_args_and_errors() {
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.variance(id=a, biased=false)\n"),
        5.0 / 3.0,
    );
    check_err("array.variance(1)\n", "expects an array");
    check_err(
        "a = array.from(1, 2)\narray.variance(a, true, 3)\n",
        "takes 1–2",
    );
}
