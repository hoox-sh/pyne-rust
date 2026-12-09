// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4i: derived series are first-class across bars.
//!
//! Rules exercised here (see docs/port/slice-4i-handoff.md):
//! - any expression whose operands include a series is a series (site-buffered,
//!   bar-indexed absolute history, `na` = NaN slot);
//! - site buffers are keyed by full span (start, end) and padded with NaN at
//!   each bar boundary (skipped bars read `na`);
//! - same bar, same site, evaluated N times -> last write wins (loops);
//! - `x[1]` on a series yields the `n`-bars-ago value as a *series*;
//! - output boundary unboxes series -> Float (NaN -> na);
//! - `var`/`varip` persist a *scalar snapshot* of a series (`close * 2` with
//!   `var x` freezes the first bar's value) — never the series itself;
//! - scalar expressions stay scalar; subscripts on scalars are errors.
//!
//! Fixture: bars (o, h, l, c, v, t):
//!   (10, 12, 9,  11, 1000, 1000)
//!   (12, 15, 11, 14, 2000, 2000)
//!   (14, 16, 13, 13, 3000, 3000)

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

fn s(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Int(i) => format!("int:{i}"),
        Value::Float(f) => {
            let s = format!("{f}");
            if s.chars().any(|c| c == '.' || c == 'e' || c == 'E') {
                format!("float:{s}")
            } else {
                format!("float:{s}.0")
            }
        }
        Value::Bool(b) => format!("bool:{b}"),
        Value::Str(s) => format!("str:{s}"),
        Value::Series(sr) => format!("series({})", sr.current()),
        other => format!("{other:?}"),
    }
}

fn check(src: &str, expected: &[&str]) {
    let got: Vec<String> = run(src).iter().map(s).collect();
    let want: Vec<String> = expected.iter().map(|e| e.to_string()).collect();
    assert_eq!(got, want, "for {src:?}");
}

// ──────────────────────────── derivation & arithmetic

#[test]
fn derived_series_has_history() {
    check("x = close * 2\nx[1]\n", &["na", "float:22.0", "float:28.0"]);
}

#[test]
fn history_of_subscript_expression() {
    // `close[1] + 1` — site key is (start, end) of the *expression*, not the
    // subscript's start, so no collision with the subscript site itself.
    check("close[1] + 1\n", &["na", "float:12.0", "float:15.0"]);
}

#[test]
fn subscript_of_subscript_shifts_twice() {
    check("close[1][1]\n", &["na", "na", "float:11.0"]);
}

#[test]
fn derived_of_derived() {
    check(
        "h = high - low\nx = h * 2\nx[1]\n",
        &["na", "float:6.0", "float:8.0"],
    );
}

#[test]
fn chained_derived_aliasing() {
    check(
        "x = close * 2\ny = x * 2\ny[1]\n",
        &["na", "float:44.0", "float:56.0"],
    );
}

#[test]
fn self_referential_series() {
    check(
        "close + close\n",
        &["float:22.0", "float:28.0", "float:26.0"],
    );
}

#[test]
fn alias_shares_series_buffer() {
    check(
        "a = close * 2\nb = a\nb[1]\n",
        &["na", "float:22.0", "float:28.0"],
    );
    check(
        "x = close\ny = x\nz = y\nz[1]\n",
        &["na", "float:11.0", "float:14.0"],
    );
}

#[test]
fn output_unboxes_series_to_float() {
    assert_eq!(
        run("x = close * 2\nx\n"),
        vec![Value::Float(22.0), Value::Float(28.0), Value::Float(26.0)]
    );
}

// ──────────────────────────── comparisons & booleans

#[test]
fn comparison_produces_float_series() {
    check(
        "x = close > 12\nx\n",
        &["float:0.0", "float:1.0", "float:1.0"],
    );
}

#[test]
fn chained_and_produces_series() {
    check(
        "x = close > 12 and close < 100\nx\n",
        &["float:0.0", "float:1.0", "float:1.0"],
    );
}

#[test]
fn comparison_with_na_operand_is_na_series() {
    check("x = close[1] > 12\nx\n", &["na", "float:0.0", "float:1.0"]);
}

#[test]
fn bool_series_drives_if() {
    assert_eq!(
        run("if close > 12\n    1\nelse\n    0\n"),
        vec![Value::Int(0), Value::Int(1), Value::Int(1)]
    );
    assert_eq!(
        run("x = close > 12\nif x\n    100\nelse\n    200\n"),
        vec![Value::Int(200), Value::Int(100), Value::Int(100)]
    );
}

#[test]
fn na_propagates_through_arithmetic() {
    check("x = close * 0 / 0\nx\n", &["na", "na", "na"]);
    check("x = close * na\nx\n", &["na", "na", "na"]);
}

// ──────────────────────────── ta.* on derived/input series

#[test]
fn ta_result_bound_then_subscripted() {
    check("y = ta.sma(close, 2)\ny[1]\n", &["na", "na", "float:12.5"]);
}

#[test]
fn ta_result_participates_in_arithmetic() {
    check(
        "y = ta.sma(close, 2)\ny + 1\n",
        &["na", "float:13.5", "float:14.5"],
    );
}

#[test]
fn ta_on_series_parameter() {
    check(
        "f(s) => ta.sma(s, 2)\nx = f(close)\nx\n",
        &["na", "float:12.5", "float:13.5"],
    );
    check(
        "f(s) => ta.sma(s, 2)\nx = f(close)\nx[1]\n",
        &["na", "na", "float:12.5"],
    );
}

// ──────────────────────────── functions returning series

#[test]
fn call_result_is_series_subscriptable() {
    check(
        "f() => close * 2\nf()[1]\n",
        &["na", "float:22.0", "float:28.0"],
    );
    check(
        "f() => close * 2\ny = f()\ny[1]\n",
        &["na", "float:22.0", "float:28.0"],
    );
}

#[test]
fn function_called_twice_per_bar_is_consistent() {
    check(
        "f() => close * 2\ny = f() + f()\ny\n",
        &["float:44.0", "float:56.0", "float:52.0"],
    );
}

// ──────────────────────────── loops: last write wins within a bar

#[test]
fn loop_rebinding_uses_last_write() {
    check(
        "t = 0.0\nfor i = 1 to 2\n    t := close * i\nt\n",
        &["float:22.0", "float:28.0", "float:26.0"],
    );
}

#[test]
fn loop_accumulator_with_history() {
    check(
        "t = 0.0\nfor i = 1 to 2\n    t := t + close[i]\nt\n",
        &["na", "na", "float:25.0"],
    );
}

// ──────────────────────────── bars where the site is skipped

#[test]
fn skipped_bars_read_as_na() {
    // Slice 7j-c: `y` is a tracked float scalar, so `y[1]` reads the variable's
    // own history (Pine semantics): bar 0 -> na, bar 1 -> bar 0's 44.0,
    // bar 2 -> bar 1's 42.0. (Before 7j-c this read the two branch sites'
    // buffers and produced [na, na, 42.0].)
    check(
        "y = 0.0\nif close > 12\n    y := close * 3\nelse\n    y := close * 4\ny[1]\n",
        &["na", "float:44.0", "float:42.0"],
    );
}

// ──────────────────────────── var / varip snapshot semantics

#[test]
fn var_series_initializer_snapshots_first_value() {
    assert_eq!(
        run("var x = close * 2\nx\n"),
        vec![Value::Float(22.0), Value::Float(22.0), Value::Float(22.0)]
    );
}

#[test]
fn varip_series_initializer_snapshots_first_value() {
    assert_eq!(
        run("varip x = close * 2\nx\n"),
        vec![Value::Float(22.0), Value::Float(22.0), Value::Float(22.0)]
    );
}

#[test]
fn var_accumulator_series_rhs_accumulates() {
    assert_eq!(
        run("var total = 0\ntotal := total + close\ntotal\n"),
        vec![Value::Float(11.0), Value::Float(25.0), Value::Float(38.0)]
    );
}

#[test]
fn var_rebinding_to_series_each_bar() {
    assert_eq!(
        run("var v = 0\nv := close\nv\n"),
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(13.0)]
    );
}

#[test]
fn var_snapshot_of_series_has_history() {
    // slice 13a: `var` float bindings carry bar history (init-once).
    check(
        "var x = close * 2\nx\n",
        &["float:22.0", "float:22.0", "float:22.0"],
    );
    check(
        "var x = close * 2\nx[1]\n",
        &["na", "float:22.0", "float:22.0"],
    );
}

// ──────────────────────────── out-of-bound history

#[test]
fn out_of_bounds_and_negative_subscripts_are_na() {
    check("close[100]\n", &["na", "na", "na"]);
    check("close[-1]\n", &["na", "na", "na"]);
    check("close[0]\n", &["float:11.0", "float:14.0", "float:13.0"]);
    check("close[1]\n", &["na", "float:11.0", "float:14.0"]);
}

// ──────────────────────────── scalars stay scalar

#[test]
fn scalar_arithmetic_is_not_series() {
    assert_eq!(
        run("x = 1 + 2\nx\n"),
        vec![Value::Int(3), Value::Int(3), Value::Int(3)]
    );
}

#[test]
fn scalar_subscript_errors_with_span() {
    let err = run_err("var x = \"s\"\nx[1]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("x = \"s\"\nx[0]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn subscript_index_must_be_numeric() {
    let err = run_err("x = close * 2\nx[\"s\"]\n");
    assert!(err.message.contains("index must be a number"), "{err}");
    assert!(err.span.is_some());
}

// ──────────────────────────── builtins on series

#[test]
fn nz_on_series_produces_floats() {
    check(
        "nz(close[1], 0)\n",
        &["float:0.0", "float:11.0", "float:14.0"],
    );
    check(
        "nz(close * 2)\n",
        &["float:22.0", "float:28.0", "float:26.0"],
    );
}

#[test]
fn na_predicate_on_series() {
    check("na(close[1])\n", &["float:1.0", "float:0.0", "float:0.0"]);
}

#[test]
fn scalar_series_unboxed_at_output_boundary() {
    // An array of series unboxes element-wise at the boundary.
    let out = run("x = close * 2\n[x, x + 1]\n");
    match &out[0] {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items[0], Value::Float(22.0));
            assert_eq!(items[1], Value::Float(23.0));
        }
        other => panic!("expected array, got {other:?}"),
    }
    match &out[1] {
        Value::Array(items) => assert_eq!(items.borrow()[0], Value::Float(28.0)),
        other => panic!("expected array, got {other:?}"),
    }
}

// ──────────────────────────── regression: site-key collision

#[test]
fn parent_expression_and_child_do_not_share_a_site() {
    // `close[1] + 1`: the binop span and the subscript span share `start`.
    // Sites are keyed by (start, end); both must keep independent buffers.
    check("close[1] + 1\n", &["na", "float:12.0", "float:15.0"]);
    // and inside a loop (many evaluations of one site per bar)
    check(
        "t = 0.0\nfor i = 1 to 2\n    t := t + close[i]\nt\n",
        &["na", "na", "float:25.0"],
    );
}

#[test]
fn high_low_derived_history() {
    check("x = high - low\nx[1]\n", &["na", "float:3.0", "float:4.0"]);
}
