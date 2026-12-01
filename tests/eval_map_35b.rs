// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 35b: the `map` value and the `map.*` builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/map.py` (data structure) and
//! `map_evaluator.py` (dispatch). Implemented here: `map.new`, `get`, `put`,
//! `put_all`, `remove`, `clear`, `contains`, `keys`, `values`, `size`, `copy`,
//! plus the Pine v6 method-call form (`m.put(k, v)`).
//!
//! Engine conventions kept from the `array.*`/`matrix.*` families: a non-map
//! argument (including `na`) is a spanned hard error where PYNE soft-returns
//! `na`; keys are scalars with Python dict equality (`1`, `1.0` and `true` are
//! one key); `na` is a valid key (PYNE's `None`); an array/matrix key is a
//! hard error (Python's `TypeError`).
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
/// engine's general `Value::eq` deliberately does not), compares arrays and
/// matrices structurally, and compares maps by size + key/value pairs
/// (distinct maps never compare equal through `==`).
fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Value::Matrix(x), Value::Matrix(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.rows() == y.rows()
                && x.cols() == y.cols()
                && (0..x.rows()).all(|r| (0..x.cols()).all(|c| value_eq(x.get(r, c), y.get(r, c))))
        }
        (Value::Map(x), Value::Map(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            let keys = x.keys();
            x.size() == y.size()
                && keys
                    .iter()
                    .zip(y.keys().iter())
                    .all(|(kx, ky)| value_eq(kx, ky))
                && keys.iter().all(|k| match (x.get(k), y.get(k)) {
                    (Some(a), Some(b)) => value_eq(a, b),
                    (None, None) => true,
                    _ => false,
                })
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

fn assert_float(v: &Value, want: f64) {
    match v {
        Value::Float(f) => assert!((f - want).abs() < 1e-12, "expected {want}, got {f}"),
        Value::Int(i) => assert_eq!(*i as f64, want, "expected {want}, got int {i}"),
        other => panic!("expected float {want}, got {other:?}"),
    }
}

fn assert_int(v: &Value, want: i64) {
    match v {
        Value::Int(i) => assert_eq!(*i, want),
        other => panic!("expected int {want}, got {other:?}"),
    }
}

fn assert_bool(v: &Value, want: bool) {
    match v {
        Value::Bool(b) => assert_eq!(*b, want),
        other => panic!("expected bool {want}, got {other:?}"),
    }
}

fn assert_str(v: &Value, want: &str) {
    match v {
        Value::Str(s) | Value::Color(s) => assert_eq!(&**s, want),
        other => panic!("expected string {want:?}, got {other:?}"),
    }
}

fn assert_array_str(v: &Value, want: &[&str]) {
    match v {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items.len(), want.len(), "array length: {items:?}");
            for (got, want) in items.iter().zip(want.iter()) {
                assert_str(got, want);
            }
        }
        other => panic!("expected array {want:?}, got {other:?}"),
    }
}

fn assert_array_int(v: &Value, want: &[i64]) {
    match v {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items.len(), want.len(), "array length: {items:?}");
            for (got, want) in items.iter().zip(want.iter()) {
                assert_int(got, *want);
            }
        }
        other => panic!("expected array {want:?}, got {other:?}"),
    }
}

// ───────────────────────────── construction ─────────────────────────────

#[test]
fn new_is_an_empty_map() {
    let v = check("map.new<string, float>()");
    match v {
        Value::Map(m) => assert_eq!(m.borrow().size(), 0),
        other => panic!("expected map, got {other:?}"),
    }
    assert_int(&check("map.size(map.new<string, float>())"), 0);
}

#[test]
fn display_is_map_size() {
    assert_str(&check("str.tostring(map.new<string, float>())"), "map(0)");
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
str.tostring(m)
";
    assert_str(&check(src), "map(1)");
}

#[test]
fn new_takes_no_runtime_arguments() {
    check_err("map.new<string, float>(1)", "takes exactly 0");
}

// ────────────────────────────── put / get ───────────────────────────────

#[test]
fn put_then_get_roundtrip() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.5)
map.get(m, \"a\")
";
    assert_float(&check(src), 1.5);
}

#[test]
fn put_overwrites_in_place() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
map.put(m, \"a\", 2.0)
map.size(m)
";
    assert_int(&check(src), 1);
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
map.put(m, \"a\", 2.0)
map.get(m, \"a\")
";
    assert_float(&check(src), 2.0);
}

#[test]
fn get_missing_key_is_na() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.get(m, \"nope\")
";
    assert_na(&check(src));
}

#[test]
fn put_na_value_is_present_but_reads_na() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"k\", na)
map.contains(m, \"k\")
";
    assert_bool(&check(src), true);
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"k\", na)
map.get(m, \"k\")
";
    assert_na(&check(src));
}

#[test]
fn map_has_reference_semantics() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
n = m
map.put(n, \"a\", 9.0)
map.get(m, \"a\")
";
    assert_float(&check(src), 9.0);
}

#[test]
fn stores_arbitrary_values() {
    let src = "\
var map<string, int[]> m = map.new<string, int[]>()
map.put(m, \"a\", array.from(1, 2, 3))
array.size(map.get(m, \"a\"))
";
    assert_int(&check(src), 3);
}

#[test]
fn nested_map_values() {
    let src = "\
var outer = map.new<string, float>()
var inner = map.new<string, float>()
map.put(inner, \"x\", 2.0)
map.put(outer, \"inner\", inner)
map.get(map.get(outer, \"inner\"), \"x\")
";
    assert_float(&check(src), 2.0);
}

// ──────────────────────────── remove / clear ────────────────────────────

#[test]
fn remove_returns_prior_value() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 4.0)
map.remove(m, \"a\")
";
    assert_float(&check(src), 4.0);
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 4.0)
map.remove(m, \"a\")
map.size(m)
";
    assert_int(&check(src), 0);
}

#[test]
fn remove_missing_key_is_na() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.remove(m, \"nope\")
";
    assert_na(&check(src));
}

#[test]
fn clear_empties_the_map() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
map.put(m, \"b\", 2.0)
map.clear(m)
map.size(m)
";
    assert_int(&check(src), 0);
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
map.clear(m)
map.get(m, \"a\")
";
    assert_na(&check(src));
}

// ───────────────────────────── put_all / copy ───────────────────────────

#[test]
fn put_all_merges_and_overwrites() {
    let src = "\
var map<string, int> a = map.new<string, int>()
map.put(a, \"x\", 1)
map.put(a, \"y\", 2)
var map<string, int> b = map.new<string, int>()
map.put(b, \"y\", 20)
map.put(b, \"z\", 30)
map.put_all(a, b)
map.size(a)
";
    assert_int(&check(src), 3);
    for (key, want) in [("x", 1), ("y", 20), ("z", 30)] {
        let src = format!(
            "\
var map<string, int> a = map.new<string, int>()
map.put(a, \"x\", 1)
map.put(a, \"y\", 2)
var map<string, int> b = map.new<string, int>()
map.put(b, \"y\", 20)
map.put(b, \"z\", 30)
map.put_all(a, b)
map.get(a, \"{key}\")
"
        );
        assert_int(&check(&src), want);
    }
}

#[test]
fn put_all_with_self_is_a_noop() {
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.put_all(m, m)
map.size(m)
";
    assert_int(&check(src), 1);
}

#[test]
fn copy_is_a_shallow_independent_map() {
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
c = map.copy(m)
map.put(c, \"a\", 2.0)
map.get(m, \"a\")
";
    assert_float(&check(src), 1.0);
    let src = "\
var map<string, float> m = map.new<string, float>()
map.put(m, \"a\", 1.0)
c = map.copy(m)
map.put(c, \"a\", 2.0)
map.get(c, \"a\")
";
    assert_float(&check(src), 2.0);
}

#[test]
fn copy_aliases_nested_containers() {
    // Python `dict.copy`: the map is new, nested arrays are shared.
    let src = "\
var map<string, int[]> m = map.new<string, int[]>()
map.put(m, \"a\", array.from(1))
c = map.copy(m)
array.push(map.get(c, \"a\"), 2)
array.size(map.get(m, \"a\"))
";
    assert_int(&check(src), 2);
}

// ──────────────────────────────── keys ──────────────────────────────────

#[test]
fn keys_and_values_preserve_insertion_order() {
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.put(m, \"b\", 2)
map.put(m, \"c\", 3)
map.keys(m)
";
    assert_array_str(&check(src), &["a", "b", "c"]);
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.put(m, \"b\", 2)
map.put(m, \"c\", 3)
map.values(m)
";
    assert_array_int(&check(src), &[1, 2, 3]);
}

#[test]
fn overwrite_keeps_original_key_position() {
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.put(m, \"b\", 2)
map.put(m, \"a\", 9)
map.keys(m)
";
    assert_array_str(&check(src), &["a", "b"]);
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.put(m, \"b\", 2)
map.put(m, \"a\", 9)
map.values(m)
";
    assert_array_int(&check(src), &[9, 2]);
}

#[test]
fn contains_reports_presence() {
    let src = "\
var map<string, int> m = map.new<string, int>()
map.put(m, \"a\", 1)
map.contains(m, \"a\")
";
    assert_bool(&check(src), true);
    let src = "\
var map<string, int> m = map.new<string, int>()
map.contains(m, \"a\")
";
    assert_bool(&check(src), false);
}

// ─────────────────────────────── key types ──────────────────────────────

#[test]
fn int_bool_and_float_keys() {
    assert_float(
        &check(
            "\
var map<int, float> m = map.new<int, float>()
map.put(m, 7, 1.5)
map.get(m, 7)
",
        ),
        1.5,
    );
    assert_int(
        &check(
            "\
var map<bool, int> m = map.new<bool, int>()
map.put(m, true, 5)
map.get(m, true)
",
        ),
        5,
    );
    assert_int(
        &check(
            "\
var map<float, int> m = map.new<float, int>()
map.put(m, 1.5, 6)
map.get(m, 1.5)
",
        ),
        6,
    );
}

#[test]
fn numeric_keys_cross_compare_like_python() {
    // `{1: ...}` answers to `1.0` and `True`.
    let src = "\
var map<float, int> m = map.new<float, int>()
map.put(m, 1, 10)
map.get(m, 1.0)
";
    assert_int(&check(src), 10);
    let src = "\
var map<float, int> m = map.new<float, int>()
map.put(m, 1, 10)
map.contains(m, true)
";
    assert_bool(&check(src), true);
    let src = "\
var map<int, int> m = map.new<int, int>()
map.put(m, true, 10)
map.get(m, 1)
";
    assert_int(&check(src), 10);
}

#[test]
fn na_is_a_valid_key() {
    let src = "\
var map<float, int> m = map.new<float, int>()
map.put(m, na, 4)
map.get(m, na)
";
    assert_int(&check(src), 4);
    let src = "\
var map<float, int> m = map.new<float, int>()
map.put(m, na, 4)
map.contains(m, na)
";
    assert_bool(&check(src), true);
}

#[test]
fn color_and_string_keys_intercompare() {
    let src = "\
var map<color, int> m = map.new<color, int>()
map.put(m, #ff0000, 3)
map.get(m, \"#ff0000\")
";
    assert_int(&check(src), 3);
}

#[test]
fn array_key_is_a_hard_error() {
    check_err(
        "var m = map.new<string, int>()\nmap.put(m, array.from(1), 1)",
        "map key must be",
    );
}

#[test]
fn matrix_key_is_a_hard_error() {
    check_err(
        "var m = map.new<string, int>()\nmap.put(m, matrix.new<float>(1, 1), 1)",
        "map key must be",
    );
}

// ──────────────────────────────── na map ────────────────────────────────

#[test]
fn na_map_is_a_hard_error() {
    for src in [
        "map.size(na)",
        "map.get(na, \"k\")",
        "map.put(na, \"k\", 1)",
        "map.clear(na)",
        "map.contains(na, \"k\")",
        "map.keys(na)",
        "map.values(na)",
        "map.copy(na)",
    ] {
        check_err(src, "expects a map");
    }
    check_err(
        "var m = map.new<string, int>()\nmap.put_all(m, na)",
        "expects a map",
    );
}

// ─────────────────────────────── arity ──────────────────────────────────

#[test]
fn arity_errors_are_spanned() {
    check_err("map.get(map.new<string, float>())", "takes exactly 2");
    check_err(
        "map.put(map.new<string, float>(), \"k\")",
        "takes exactly 3",
    );
    check_err("map.put_all(map.new<string, float>())", "takes exactly 2");
    check_err("map.size()", "takes exactly 1");
}

// ──────────────────────────── method-call form ──────────────────────────

#[test]
fn method_call_form_matches_namespace_form() {
    let src = "\
var map<string, float> m = map.new<string, float>()
m.put(\"a\", 1.5)
m.get(\"a\")
";
    assert_float(&check(src), 1.5);
    let src = "\
var map<string, float> m = map.new<string, float>()
m.put(\"a\", 1.0)
m.size()
";
    assert_int(&check(src), 1);
    let src = "\
var map<string, float> m = map.new<string, float>()
m.put(\"a\", 1.0)
m.contains(\"a\")
";
    assert_bool(&check(src), true);
    let src = "\
var map<string, float> m = map.new<string, float>()
m.put(\"a\", 1.0)
m.remove(\"a\")
";
    assert_float(&check(src), 1.0);
    let src = "\
var map<string, int> m = map.new<string, int>()
m.put(\"a\", 1)
m.keys()
";
    assert_array_str(&check(src), &["a"]);
    let src = "\
var map<string, int> m = map.new<string, int>()
m.put(\"a\", 1)
m.values()
";
    assert_array_int(&check(src), &[1]);
    let src = "\
var map<string, int> m = map.new<string, int>()
m.put(\"a\", 1)
m.clear()
m.size()
";
    assert_int(&check(src), 0);
}

#[test]
fn method_call_on_unknown_member_errors() {
    check_err(
        "var m = map.new<string, int>()\nm.nope()",
        "no method or property",
    );
}
