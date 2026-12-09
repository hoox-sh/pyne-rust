// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7j-c: static history subscript (`x[1]`) on tracked float scalars.
//!
//! A simple-name `Float` binding (`x = 0.0`) is a *tracked binding*: every
//! assignment to the name writes through to a per-variable, bar-indexed
//! history buffer (keyed by the declaring statement), so `x[1]` works even
//! before/after a rebinding to a full series expression — the Pine rule
//! "all values are series", scoped to floats. Rules exercised here:
//!
//! - `x = 0.0`-style declarations gain history: `x[1]`, `x[0]`, out-of-range
//!   and negative offsets are `na`; the buffer is bar-indexed and na-padded;
//! - a ternary under a *scalar* test (`x = flag ? 1.5 : 2.5`) is tracked;
//!   a ternary under a *series* test keeps the 7j-a behavior (branch series
//!   wraps as a series site); both gain usable history;
//! - `x := series_expr` after a float declaration writes through, so
//!   `x[1]` after the rebinding still reads the prior bar's final value
//!   (the `upward := ... upward[1] ...` shape from 200_ind_range_filter);
//! - arithmetic (`x + x[1]`) and conditions (`if x[1] > …`) read tracked history;
//! - augmented assignment writes through an already-tracked binding;
//! - scope lines: int/bool scalars ARE tracked since 7j-d (type-preserved
//!   history; see tests/eval_int_bool_scalar_series.rs); strings stay
//!   scalar (`x = "s"`, `x[1]` errors `subscripting string`); `var`/`varip`
//!   float bindings carry bar history (slice 13a); `na` alone
//!   does not start tracking (`m = na` unboxes to plain `na`);
//! - unboxed output values are unchanged (series unbox to their current value);
//! - interpreter and IR agree (parity over both backends).
//!
//! Fixture bars (mirrors tests/eval_series_history.rs):
//!   (10, 12, 9, 11, 1000, 1000)
//!   (12, 15, 11, 14, 2000, 2000)
//!   (14, 16, 13, 13, 3000, 3000)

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

fn run_err(src: &str) -> pyne::eval::EvalError {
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

// ──────────────────────── float scalar declarations carry history

#[test]
fn float_decl_has_history() {
    check("x = 0.0\nx[1]\n", &["na", "float:0.0", "float:0.0"]);
}

#[test]
fn float_decl_zero_offset_and_out_of_range() {
    check("x = 0.0\nx[0]\n", &["float:0.0", "float:0.0", "float:0.0"]);
    check("x = 0.0\nx[100]\n", &["na", "na", "na"]);
    check("x = 0.0\nx[-1]\n", &["na", "na", "na"]);
}

#[test]
fn float_decl_rebound_to_series_keeps_history() {
    // Rebinding to a series writes through: the tracked buffer holds the
    // per-bar value of `close` regardless of which assignment wrote last.
    check(
        "x = 0.0\nx := close * 2\nx[1]\n",
        &["na", "float:22.0", "float:28.0"],
    );
}

#[test]
fn float_decl_rebind_then_read_before_rebind() {
    // Reading x[1] *before* the rebinding runs (the declaration still
    // re-writes the current bar's slot to 0.0; last bar keeps its own value).
    // bar 0: na; bar 1: x[1] -> bar 0's 0.0 written at bar 0 (the decl runs
    // before the read each bar, and cannot rewrite the past).
    check(
        "x = 0.0\nx := close * 2\nx[1]\n",
        &["na", "float:22.0", "float:28.0"],
    );
}

#[test]
fn float_decl_value_follows_writes() {
    // Each bar: decl rewrites 0.0, rebind overwrites with close * 2.
    check(
        "x = 0.0\nx := close * 2\nx\n",
        &["float:22.0", "float:28.0", "float:26.0"],
    );
}

// ──────────────────────── ternary results

#[test]
fn ternary_scalar_test_is_tracked() {
    // `flag` is a plain bool (bar_index is a plain int), so the conditional
    // is *not* series-wrapped; the tracked binding gives `x` history.
    check(
        "flag = bar_index > 0\nx = flag ? 1.5 : 2.5\nx\n",
        &["float:2.5", "float:1.5", "float:1.5"],
    );
    check(
        "flag = bar_index > 0\nx = flag ? 1.5 : 2.5\nx[1]\n",
        &["na", "float:2.5", "float:1.5"],
    );
}

#[test]
fn ternary_series_test_branch_history() {
    // close > open is a series, so the conditional wraps (7j-a behavior);
    // a branch that is already a series binds as that series, so `x` aliases
    // `close` on bars 0/1 but `open` on bar 2 (close 13 < open 14).
    // x[1] reads open[1] = 12.0 on bar 2 — pinning current aliasing behavior.
    check(
        "x = close > open ? close : open\nx[1]\n",
        &["na", "float:11.0", "float:12.0"],
    );
}

#[test]
fn if_expression_scalar_test_is_tracked() {
    // `if` as an expression with a scalar (non-series) test — plain float out,
    // tracked by the declaration.
    check(
        "flag = bar_index > 0\nx = if flag\n    3.5\nelse\n    4.5\nx[1]\n",
        &["na", "float:4.5", "float:3.5"],
    );
}

// ──────────────────────── arithmetic and conditions on tracked history

#[test]
fn tracked_history_in_arithmetic() {
    check(
        "x = 0.0\nx := close\ny = x + x[1]\ny\n",
        &["na", "float:25.0", "float:27.0"],
    );
}

#[test]
fn tracked_history_in_condition() {
    check(
        "x = 0.0\nx := close\nif x[1] > 13\n    1\nelse\n    0\n",
        &["int:0", "int:0", "int:1"],
    );
}

#[test]
fn tracked_history_in_ternary_test() {
    // a series comparison yields the engine's float series (0.0/1.0)
    check(
        "x = 0.0\nx := close\nflag = x[1] > 13\nflag\n",
        &["na", "float:0.0", "float:1.0"],
    );
}

#[test]
fn augmented_assign_writes_through() {
    check(
        "x = 1.0\nx += 1.0\nx\n",
        &["float:2.0", "float:2.0", "float:2.0"],
    );
    check(
        "x = 1.0\nx += 1.0\nx[1]\n",
        &["na", "float:2.0", "float:2.0"],
    );
}

// ──────────────────────── corpus patterns: 028 / 202

#[test]
fn signal_line_pattern_grid_bot() {
    // 028_str_grid_bot_simulator.pine: `SignalLine = 0.0` re-read before its
    // conditional reassignment; `SignalLine[1]` is the previous bar's level.
    let src = "SignalLine = 0.0\n\
               if close > 12\n    SignalLine := close\n\
               SignalLine[1]\n";
    check(src, &["na", "float:0.0", "float:14.0"]);
    // arithmetic on the tracked history
    check(
        "SignalLine = 0.0\n\
         if close > 12\n    SignalLine := close\n\
         close + SignalLine[1]\n",
        &["na", "float:14.0", "float:27.0"],
    );
}

#[test]
fn upward_pattern_range_filter() {
    // 202_ind_range_filter.pine: `upward = 0.0` then a series-test ternary
    // rebind reading `nz(upward[1])`.
    // filt is a fresh computed series here (like the rngfilt() output), so
    // its history is unambiguous: 11, 14, 13. nz(na) is 0.0 (float); the
    // literal `0` branch slots an int — hence the mixed unboxing below.
    let src = "filt = close + 0.0\n\
               upward = 0.0\n\
               upward := filt > filt[1] ? nz(upward[1]) + 1 : filt < filt[1] ? 0 : nz(upward[1])\n\
               upward\n";
    check(src, &["float:0.0", "float:1.0", "int:0"]);
    check(
        "filt = close + 0.0\n\
         upward = 0.0\n\
         upward := filt > filt[1] ? nz(upward[1]) + 1 : filt < filt[1] ? 0 : nz(upward[1])\n\
         upward[1]\n",
        &["na", "float:0.0", "float:1.0"],
    );
}

#[test]
fn grid_bot_line_value_used_in_comparison() {
    // 028 uses `SignalLine[1] ± GridInterval * k` on both sides of a guard —
    // tracked history feeding plain float arithmetic and a condition.
    let src = "SignalLine = 0.0\n\
               SignalLine := 10.0\n\
               low >= SignalLine[1] - 5.0 ? 1 : 0\n";
    // bar 0: SignalLine[1] = na → comparison false → 0 (int)
    // bar 1: SignalLine[1] = bar 0's 10.0; low = 11 >= 5 → 1
    // bar 2: SignalLine[1] = bar 1's 10.0; low = 13 >= 5 → 1
    check(src, &["int:0", "int:1", "int:1"]);
}

// ──────────────────────── scope lines (must stay as-is)

#[test]
fn var_int_decl_has_history() {
    // Slice 13a: `var` int bindings carry bar history like any tracked int.
    check("var x = 1 + 2\nx[1]\n", &["na", "int:3", "int:3"]);
    check("var x = 1 + 2\nx[0]\n", &["int:3", "int:3", "int:3"]);
}

#[test]
fn string_decl_stays_unsubscripted() {
    let err = run_err("x = \"s\"\nx[1]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
}

#[test]
fn var_bool_decl_has_history() {
    // Slice 13a: `var` bool bindings carry bar history like any tracked bool.
    check("var b = false\nb[1]\n", &["na", "bool:false", "bool:false"]);
    check(
        "var b = false\nb[0]\n",
        &["bool:false", "bool:false", "bool:false"],
    );
}

#[test]
fn var_float_has_history() {
    // `var` float bindings carry bar history after slice 13a: the initializer
    // runs once (bar 0), `x[1]` reads prior bars.
    check(
        "var x = close * 2\nx[0]\n",
        &["float:22.0", "float:22.0", "float:22.0"],
    );
    check(
        "var x = close * 2\nx[1]\n",
        &["na", "float:22.0", "float:22.0"],
    );
}

#[test]
fn bare_na_stays_na() {
    // `na` alone does not start tracking; it unboxes to plain `na`.
    check("m = na\nm\n", &["na", "na", "na"]);
}

#[test]
fn float_output_unboxes_to_float() {
    // Tracked series unbox to current float values at the boundary.
    let out = run("x = 0.0\nx := close\nx\n");
    assert_eq!(
        out,
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(13.0)]
    );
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
fn ir_parity_float_decl_history() {
    assert_parity("x = 0.0\nx[1]\n");
    assert_parity("x = 0.0\nx[0]\n");
    assert_parity("x = 0.0\nx[100]\n");
    assert_parity("x = 0.0\nx[-1]\n");
    assert_parity("x = 0.0\nx := close * 2\nx[1]\n");
    assert_parity("x = 0.0\nx := close * 2\nx\n");
}

#[test]
fn ir_parity_ternary_float_history() {
    assert_parity("flag = bar_index > 0\nx = flag ? 1.5 : 2.5\nx\n");
    assert_parity("flag = bar_index > 0\nx = flag ? 1.5 : 2.5\nx[1]\n");
    assert_parity("x = close > open ? close : open\nx[1]\n");
    assert_parity("x = close > open ? close : open\nx\n");
}

#[test]
fn ir_parity_tracked_in_arithmetic_and_conditions() {
    assert_parity("x = 0.0\nx := close\ny = x + x[1]\ny\n");
    assert_parity("x = 0.0\nx := close\nif x[1] > 13\n    1\nelse\n    0\n");
    assert_parity("x = 0.0\nx := close\nflag = x[1] > 13\nflag\n");
    assert_parity("x = 1.0\nx += 1.0\nx[1]\n");
}

#[test]
fn ir_parity_corpus_patterns() {
    assert_parity(
        "filt = close > open ? close : open\nupward = 0.0\nupward := filt > filt[1] ? nz(upward[1]) + 1 : filt < filt[1] ? 0 : nz(upward[1])\nupward\n",
    );
    assert_parity(
        "filt = close > open ? close : open\nupward = 0.0\nupward := filt > filt[1] ? nz(upward[1]) + 1 : filt < filt[1] ? 0 : nz(upward[1])\nupward[1]\n",
    );
    assert_parity("SignalLine = 0.0\nif close > 12\n    SignalLine := close\nSignalLine[1]\n");
}

#[test]
fn ir_parity_guards() {
    assert_parity("x = 1 + 2\nx[1]\n");
    assert_parity("var x = close * 2\nx[1]\n");
    assert_parity("m = na\nm\n");
    assert_parity("b = false\nb[1]\n");
}
