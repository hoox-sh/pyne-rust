// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36b: the `chart.point` value type and the five `chart.point.*`
//! builtins (`new`/`now`/`from_index`/`from_time`/`copy`), field access, `na`
//! fields, copy independence, and interpreter/IR agreement. Points are plain
//! values — no per-run table, no handle.

use pyne::eval::{eval_bars_full, ChartPoint, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;
use std::rc::Rc;

fn bars() -> Vec<pyne::eval::Bar> {
    vec![
        pyne::eval::Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 100_000),
        pyne::eval::Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 200_000),
        pyne::eval::Bar::new(14.0, 16.0, 13.0, 15.0, 3000.0, 300_000),
    ]
}

fn run_full(src: &str) -> pyne::eval::EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

/// Run a script through both engines and return both outcomes.
fn both(src: &str) -> (pyne::eval::EvalOutput, pyne::eval::EvalOutput) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    let a = eval_bars_full(&script, &bars())
        .unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let b = eval_bars_ir(&script, &bars()).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    (a, b)
}

fn err_both(src: &str) -> (String, String) {
    let script = parse(src).unwrap();
    let a = eval_bars_full(&script, &bars()).unwrap_err().message;
    let b = eval_bars_ir(&script, &bars()).unwrap_err().message;
    (a, b)
}

fn point(time: Value, index: Value, price: Value) -> Value {
    Value::ChartPoint(Rc::new(ChartPoint { time, index, price }))
}

fn as_point(v: &Value) -> &ChartPoint {
    match v {
        Value::ChartPoint(p) => p,
        other => panic!("expected a chart.point, got {other:?}"),
    }
}

/// `na` never equals itself (PYNE rule), so compare expected/actual with an
/// explicit both-na escape.
fn same(a: &Value, b: &Value) -> bool {
    (a.is_na() && b.is_na()) || a == b
}

/// Deep comparison for containers of points: `Value::Array` equality uses
/// `Value::eq`, under which any point with an `na` field never matches — so
/// recurse and give `na` fields the both-na escape.
fn same_deep(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| same_deep(p, q))
        }
        (Value::ChartPoint(p), Value::ChartPoint(q)) => {
            same(&p.time, &q.time) && same(&p.index, &q.index) && same(&p.price, &q.price)
        }
        _ => same(a, b),
    }
}

// ──────────────────────────── chart.point.new

#[test]
fn new_stores_time_index_and_price() {
    let out = run_full("p = chart.point.new(time, bar_index, close)\np\n");
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.time, Value::Int(300_000));
    assert_eq!(p.index, Value::Int(2));
    assert_eq!(p.price, Value::Float(15.0));
    assert_eq!(
        out.values.last(),
        Some(&point(
            Value::Int(300_000),
            Value::Int(2),
            Value::Float(15.0)
        ))
    );
}

#[test]
fn new_accepts_named_arguments() {
    let out = run_full("chart.point.new(price=2.5, index=7, time=99)\n");
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.time, Value::Int(99));
    assert_eq!(p.index, Value::Int(7));
    assert_eq!(p.price, Value::Float(2.5));
}

#[test]
fn new_all_na_is_a_point_not_na() {
    // The idiomatic `var chart.point` placeholder: a point with na fields.
    let out = run_full("p = chart.point.new(na, na, na)\np\n");
    let last = out.values.last().expect("value");
    assert!(!last.is_na(), "chart.point.new must always return a point");
    let p = as_point(last);
    assert!(p.time.is_na());
    assert!(p.index.is_na());
    assert!(p.price.is_na());
}

#[test]
fn new_accepts_omitted_arguments() {
    let out = run_full("chart.point.new()\n");
    let p = as_point(out.values.last().expect("value"));
    assert!(p.time.is_na() && p.index.is_na() && p.price.is_na());
}

// ──────────────────────────── from_index / from_time

#[test]
fn from_index_sets_index_and_leaves_time_na() {
    let out = run_full("p = chart.point.from_index(10, close)\np\n");
    let p = as_point(out.values.last().expect("value"));
    assert!(p.time.is_na());
    assert_eq!(p.index, Value::Int(10));
    assert_eq!(p.price, Value::Float(15.0));
}

#[test]
fn from_time_sets_time_and_leaves_index_na() {
    let out = run_full("p = chart.point.from_time(time, close)\np\n");
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.time, Value::Int(300_000));
    assert!(p.index.is_na());
    assert_eq!(p.price, Value::Float(15.0));
}

// ──────────────────────────── now

#[test]
fn now_reads_the_current_bar() {
    let out = run_full("p = chart.point.now(close)\np\n");
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.time, Value::Int(300_000));
    assert_eq!(p.index, Value::Int(2));
    assert_eq!(p.price, Value::Float(15.0));
}

#[test]
fn now_without_a_price_defaults_to_na() {
    let out = run_full("chart.point.now()\n");
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.index, Value::Int(2));
    assert!(p.price.is_na());
}

// ──────────────────────────── field access

#[test]
fn fields_are_readable_in_both_engines() {
    let cases = [
        ("time", Value::Int(5)),
        ("index", Value::Int(6)),
        ("price", Value::Float(7.5)),
    ];
    for (field, expected) in cases {
        let src = format!("p = chart.point.new(5, 6, 7.5)\np.{field}\n");
        let (x, y) = both(&src);
        assert_eq!(x.values.last(), Some(&expected), "interp {field}");
        assert_eq!(y.values.last(), Some(&expected), "ir {field}");
    }
}

#[test]
fn unknown_field_errors_in_both_engines() {
    let (a, b) = err_both("p = chart.point.new(1, 2, 3)\np.nope\n");
    for msg in [a, b] {
        assert!(
            msg.contains("unknown member `nope` on chart.point"),
            "message: {msg}"
        );
        assert!(msg.contains("time, index, price"), "message: {msg}");
    }
}

// ──────────────────────────── copy

#[test]
fn copy_is_equal_and_independent() {
    let out = run_full(
        "\
p = chart.point.new(1, 2, 3.5)
q = chart.point.copy(p)
q
",
    );
    assert_eq!(
        out.values.last(),
        Some(&point(Value::Int(1), Value::Int(2), Value::Float(3.5)))
    );
    // Equal by value (points are immutable, so "independence" is value
    // semantics: a copy compares equal and keeps the fields).
    assert_eq!(
        out.values.last(),
        Some(&point(Value::Int(1), Value::Int(2), Value::Float(3.5)))
    );
}

#[test]
fn copy_rejects_a_non_point() {
    let (a, b) = err_both("chart.point.copy(3)\n");
    for msg in [a, b] {
        assert!(msg.contains("must be a chart.point"), "message: {msg}");
        assert!(msg.contains("got int"), "message: {msg}");
    }
}

// ──────────────────────────── errors

#[test]
fn price_must_be_a_number() {
    let (a, b) = err_both("chart.point.new(0, 0, \"x\")\n");
    for msg in [a, b] {
        assert!(
            msg.contains("argument `price` must be a number"),
            "message: {msg}"
        );
    }
}

#[test]
fn too_many_arguments_error() {
    let (a, b) = err_both("chart.point.new(1, 2, 3, 4)\n");
    for msg in [a, b] {
        assert!(msg.contains("takes at most 3 arguments"), "message: {msg}");
    }
}

// ──────────────────────────── values

#[test]
fn point_has_its_own_type_and_display() {
    let p = point(Value::Int(1), Value::Int(2), Value::Float(3.5));
    assert_eq!(p.to_string(), "chart.point(time=1, index=2, price=3.5)");
    assert_eq!(p, point(Value::Int(1), Value::Int(2), Value::Float(3.5)));
    assert_ne!(p, point(Value::Int(1), Value::Int(3), Value::Float(3.5)));
    // A point with an na field never compares equal (Value rule).
    assert_ne!(
        point(Value::Na, Value::Int(2), Value::Float(3.5)),
        point(Value::Na, Value::Int(2), Value::Float(3.5))
    );
}

#[test]
fn points_live_in_arrays() {
    let out = run_full(
        "\
a = array.new_float(0)
array.push(a, chart.point.now(close))
array.get(a, 0)
",
    );
    let p = as_point(out.values.last().expect("value"));
    assert_eq!(p.index, Value::Int(2));
    assert_eq!(p.price, Value::Float(15.0));
}

#[test]
fn var_point_persists_across_bars() {
    // The initializer runs once (bar 0): price 11.0 stays for every bar.
    let out = run_full("var p = chart.point.now(close)\np.price\n");
    for v in &out.values {
        assert_eq!(v, &Value::Float(11.0));
    }
}

// ──────────────────────────── both engines

#[test]
fn interpreter_and_ir_agree_on_points() {
    let src = "\
p = chart.point.new(time, bar_index, close)
q = chart.point.from_index(bar_index + 1, low)
r = chart.point.from_time(time, high)
s = chart.point.now(close)
t = chart.point.copy(p)
a = array.new_float(0)
array.push(a, q)
array.push(a, r)
array.push(a, s)
";
    let (x, y) = both(src);
    assert_eq!(x.values.len(), y.values.len());
    for (i, (va, vb)) in x.values.iter().zip(y.values.iter()).enumerate() {
        assert!(same_deep(va, vb), "values[{i}]: {va:?} != {vb:?}");
    }
}
