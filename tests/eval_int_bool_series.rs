// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7j-a: static history subscript (`x[1]`) on int/bool series.
//!
//! Rules exercised here:
//! - a ternary whose condition is a series is itself a series, carrying the
//!   branch's scalar type (`? 1 : -1` → int series, `? true : false` → bool
//!   series) — the `dir = cond ? 1 : -1` / `plFound = ... ? true : false`
//!   pattern from `111_ind_parabolic_sar.pine` / `200_ind_rsi_divergence.pine`;
//! - `x[n]` (static offset) on an int/bool series yields the n-bars-ago value
//!   with the same type; `na` when out of range or before bar 0; negative
//!   offsets are `na` (PYNE); `x[0]` is the current value;
//! - int series arithmetic stays int (`dir + 1` is an int series);
//! - the unboxed output keeps `int:` / `bool:` type tags;
//! - interpreter and IR agree (parity over both backends).
//!
//! Fixture bars (mirrors tests/eval_series_history.rs):
//!   (10, 12, 9, 11, 1000, 1000)
//!   (12, 15, 11, 14, 2000, 2000)
//!   (14, 16, 13, 13, 3000, 3000)
//! so `close > open` is [true, true, false] and `close > 12` is [false, true, true].

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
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

// ──────────────────────────── int series via conditional

#[test]
fn int_conditional_series_keeps_int_type() {
    // The 111_ind_parabolic_sar.pine pattern: `dir = psar < close ? 1 : -1`
    check(
        "dir = close > open ? 1 : -1\ndir\n",
        &["int:1", "int:1", "int:-1"],
    );
}

#[test]
fn int_series_subscript_history() {
    check(
        "dir = close > open ? 1 : -1\ndir[1]\n",
        &["na", "int:1", "int:1"],
    );
}

#[test]
fn int_series_subscript_zero_and_out_of_range() {
    check(
        "dir = close > open ? 1 : -1\ndir[0]\n",
        &["int:1", "int:1", "int:-1"],
    );
    check(
        "dir = close > open ? 1 : -1\ndir[100]\n",
        &["na", "na", "na"],
    );
}

#[test]
fn int_series_subscript_negative_offset_is_na() {
    // PYNE: negative history offsets read na, never a shifted value.
    check(
        "dir = close > open ? 1 : -1\ndir[-1]\n",
        &["na", "na", "na"],
    );
}

#[test]
fn int_series_arithmetic_stays_int() {
    check(
        "dir = close > open ? 1 : -1\nsum = dir + dir[1]\nsum\n",
        &["na", "int:2", "int:0"],
    );
}

#[test]
fn int_series_usable_in_conditions() {
    // `if` on a subscripted int series — the SAR flip-detection shape.
    check(
        "dir = close > open ? 1 : -1\nif dir[1] == 1\n    111\nelse\n    222\n",
        &["int:222", "int:111", "int:111"],
    );
    // comparisons produce the engine's float series; the point is usability.
    check(
        "dir = close > open ? 1 : -1\nflip = dir != dir[1]\nflip\n",
        &["na", "float:0.0", "float:1.0"],
    );
}

// ──────────────────────────── bool series via conditional

#[test]
fn bool_conditional_series_keeps_bool_type() {
    check(
        "sig = close > 12 ? true : false\nsig\n",
        &["bool:false", "bool:true", "bool:true"],
    );
}

#[test]
fn bool_series_subscript_history() {
    check(
        "sig = close > 12 ? true : false\nsig[1]\n",
        &["na", "bool:false", "bool:true"],
    );
}

#[test]
fn bool_series_out_of_range_and_negative_are_na() {
    check(
        "sig = close > 12 ? true : false\nsig[7]\n",
        &["na", "na", "na"],
    );
    check(
        "sig = close > 12 ? true : false\nsig[-1]\n",
        &["na", "na", "na"],
    );
}

#[test]
fn bool_series_zero_offset() {
    check(
        "sig = close > 12 ? true : false\nsig[0]\n",
        &["bool:false", "bool:true", "bool:true"],
    );
}

#[test]
fn bool_series_and_wraps_in_condition() {
    // `and` over bool series values stays truthy-driven (no float leak into `if`).
    check(
        "sig = close > 12 ? true : false\nif sig and sig[1]\n    1\nelse\n    0\n",
        &["int:0", "int:0", "int:1"],
    );
}

// ───────────────────── the 200_ind_rsi_divergence.pine shape

#[test]
fn pl_found_pattern_runs_and_types_bool() {
    // `plFound = na(ta.sma(x, 2)) ? false : true` — a na-aware bool series;
    // `plFound[1]` must be a bool series, not an error, not a float.
    check(
        "plFound = na(ta.sma(close, 2)) ? false : true\nplFound\n",
        &["bool:false", "bool:true", "bool:true"],
    );
    check(
        "plFound = na(ta.sma(close, 2)) ? false : true\nplFound[1]\n",
        &["na", "bool:false", "bool:true"],
    );
}

#[test]
fn pl_found_passes_through_user_function() {
    // `_inRange(cond) => ...` receiving `plFound[1]` (a bool series).
    check(
        "passthrough(c) => c\nplFound = na(ta.sma(close, 2)) ? false : true\npassthrough(plFound[1])\n",
        &["na", "bool:false", "bool:true"],
    );
}

#[test]
fn nan_branch_conditional_is_series() {
    // One branch is scalar `na`, the other a literal — still a series.
    check(
        "x = na(close[1]) ? 10 : 20\nx\n",
        &["int:10", "int:20", "int:20"],
    );
    check(
        "x = na(close[1]) ? 10 : 20\nx[1]\n",
        &["na", "int:10", "int:20"],
    );
}

// ───────────────────── corpus-shaped programs (no external data)

#[test]
fn parabolic_sar_flip_detection_runs() {
    // 111_ind_parabolic_sar.pine shape: dir from a series comparison,
    // flip detection via `dir[1]`.
    let src = "psar = ta.sar(0.02, 0.02, 0.2)\n\
               dir = psar < close ? 1 : -1\n\
               buySignal = dir == 1 and dir[1] == -1\n\
               sellSignal = dir == -1 and dir[1] == 1\n\
               buySignal\n";
    let out = run(src);
    assert_eq!(out.len(), 3);
    // No assertion on flip timings (engine-specific); the point is that the
    // program evaluates and produces per-bar series values.
    for v in &out {
        assert!(
            matches!(v, Value::Float(_) | Value::Int(_) | Value::Na),
            "got {v:?}"
        );
    }
}

// ───────────────────── interpreter / IR parity

fn norm_val(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(norm_val).collect();
            format!("[{}]", inner.join(","))
        }
        other => format!("{other}"),
    }
}

fn norm_out(o: &EvalOutput) -> String {
    let vals: Vec<String> = o.values.iter().map(norm_val).collect();
    format!(
        "values={:?} plots={:?} library={:?} exports={:?}",
        vals, o.plots, o.library, o.exports
    )
}

fn assert_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "{src:?}"),
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

#[test]
fn ir_parity_int_conditional_series_subscripts() {
    assert_parity("dir = close > open ? 1 : -1\ndir\n");
    assert_parity("dir = close > open ? 1 : -1\ndir[1]\n");
    assert_parity("dir = close > open ? 1 : -1\ndir + dir[1]\n");
    assert_parity("dir = close > open ? 1 : -1\ndir[0]\n");
    assert_parity("dir = close > open ? 1 : -1\ndir[100]\n");
    assert_parity("dir = close > open ? 1 : -1\ndir[-1]\n");
}

#[test]
fn ir_parity_bool_conditional_series_subscripts() {
    assert_parity("sig = close > 12 ? true : false\nsig\n");
    assert_parity("sig = close > 12 ? true : false\nsig[1]\n");
    assert_parity("sig = close > 12 ? true : false\nsig[1] ? 10 : 20\n");
}

#[test]
fn ir_parity_pl_found_pattern() {
    assert_parity("plFound = na(ta.sma(close, 2)) ? false : true\nplFound[1]\n");
    assert_parity("plFound = na(ta.sma(close, 2)) ? true : false\nplFound\n");
}

#[test]
fn ir_parity_corpus_flip_detection() {
    assert_parity(
        "psar = ta.sar(0.02, 0.02, 0.2)\ndir = psar < close ? 1 : -1\nbuy = dir == 1 and dir[1] == -1\nbuy\n",
    );
}

#[test]
fn ir_parity_mixed_branch_na() {
    assert_parity("x = na(close[1]) ? 10 : 20\nx[1]\n");
    assert_parity("x = na(close[1]) ? 10 : 20\nx\n");
}
