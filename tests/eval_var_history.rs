// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 13a: `var`/`varip` scalar bindings carry bar history.
//!
//! A `var` int/float/bool binding is bound to a tracked history buffer
//! keyed by (declaration span, enclosing call site), mirroring PYNE's
//! per-call-site `__st_f_x_cN` state clones:
//!
//! - `x[1]` is the prior bar's value, `x[0]` the current one; out-of-range
//!   and negative offsets are `na`; the buffer is bar-indexed and na-padded;
//! - init-once: the initializer runs only on the first execution of the
//!   declaration; later bars re-bind the persisted value and rewrite that
//!   bar's slot (a `:=` later in the bar then overwrites the slot);
//! - history survives across bars and writes; a `var` whose initializer
//!   evaluated to `na` (`var x = na`) reads `na` until the first `:=`,
//!   matching PYNE (`var x` alone is a syntax error in PYNE and here);
//! - function-local `var` keeps per-call-site state: `f()` called at two
//!   sites does not share the counter (verified against PYNE 0.7.6:
//!   `sum = f() + f() + f()` plots 3, 6, 9, ...);
//! - `var` persists across bars, exactly like the pre-13a scalar-snapshot
//!   semantics, but the binding is now subscriptable; series initializer
//!   values (`var x = close * 2`) persist their *current* value (Pine var
//!   semantics) and still accrue bar history;
//! - the IR interpreter agrees everywhere (parity section).
//!
//! Fixture bars (mirrors tests/eval_int_bool_scalar_series.rs):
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

fn s(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Int(i) => format!("int:{i}"),
        Value::Float(f) => {
            let sv = format!("{f}");
            if sv.chars().any(|c| c == '.' || c == 'e' || c == 'E') {
                format!("float:{sv}")
            } else {
                format!("float:{sv}.0")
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

// ──────────────────────── int / float / bool history

#[test]
fn var_int_history() {
    check("var x = 0\nx := x + 1\nx[1]\n", &["na", "int:1", "int:2"]);
    check(
        "var x = 0\nx := x + 1\nx[0]\n",
        &["int:1", "int:2", "int:3"],
    );
}

#[test]
fn var_float_history() {
    // x[1] reads the *final* value of the prior bar's slot (post-increment).
    check(
        "var x = 0.5\nx := x + 1.5\nx[1]\n",
        &["na", "float:2.0", "float:3.5"],
    );
    check(
        "var x = 0.5\nx := x + 1.5\nx\n",
        &["float:2.0", "float:3.5", "float:5.0"],
    );
}

#[test]
fn var_bool_history() {
    // slice 14a: `bar_index` is a series, and series comparisons yield a
    // float 0.0/1.0 series; the ternary keeps a typed bool slot.
    check(
        "var b = false\nb := bar_index > 0 ? true : false\nb[1]\n",
        &["na", "bool:false", "bool:true"],
    );
    check(
        "var b = true\nb := bar_index > 0 ? true : false\nb[0]\n",
        &["bool:false", "bool:true", "bool:true"],
    );
}

#[test]
fn varip_history() {
    check("varip x = 0\nx := x + 1\nx[1]\n", &["na", "int:1", "int:2"]);
}

#[test]
fn var_history_into_arithmetic_and_conditions() {
    check(
        "var x = 10\nx := x + 1\nx + x[1]\n",
        &["na", "int:23", "int:25"],
    );
    check(
        "var x = 0\nx := x + 1\nif x[1] >= 1\n    100\nelse\n    200\n",
        &["int:200", "int:100", "int:100"],
    );
}

// ──────────────────────── init-once

#[test]
fn var_initializer_runs_once_with_series_rhs() {
    // close would be 11, 14, 13 on the three bars; a never-re-running
    // initializer keeps bar 0's 22.0.
    check(
        "var y = close * 2\ny\n",
        &["float:22.0", "float:22.0", "float:22.0"],
    );
    check(
        "var y = close * 2\ny[1]\n",
        &["na", "float:22.0", "float:22.0"],
    );
}

#[test]
fn var_rebind_then_history_keeps_rebinds() {
    // `x := y` rebinds; history holds the rebound values bar by bar.
    check(
        "var x = 0.0\nx := close\nx[1]\n",
        &["na", "float:11.0", "float:14.0"],
    );
}

// ──────────────────────── uninitialized var reads na until first write

#[test]
fn uninitialized_var_reads_na() {
    check("var x = na\nx\n", &["na", "na", "na"]);
    check("var x = na\nx[1]\n", &["na", "na", "na"]);
}

#[test]
fn uninitialized_var_fills_in_after_first_write() {
    // Mirrors PYNE: `var x = na` stays na until the first `x :=`.
    check(
        "var x = na\nif bar_index == 1\n    x := 42\nx\n",
        &["na", "int:42", "int:42"],
    );
    check(
        "var x = na\nif bar_index == 1\n    x := 42\nx[1]\n",
        &["na", "na", "int:42"],
    );
}

// ──────────────────────── out-of-range and negative offsets

#[test]
fn var_out_of_range_and_negative_are_na() {
    check("var x = 7\nx[100]\n", &["na", "na", "na"]);
    check("var x = 7\nx[-1]\n", &["na", "na", "na"]);
    check("var x = 7\nx[2]\n", &["na", "na", "int:7"]);
}

// ──────────────────────── function-local vars (per call site, PYNE-style)

#[test]
fn function_local_var_persists_across_bars_and_calls() {
    // Single call site: one shared counter across bars.
    check(
        "f() =>\n    var x = 0\n    x := x + 1\n    x\nf()\n",
        &["int:1", "int:2", "int:3"],
    );
}

#[test]
fn function_local_var_is_per_call_site() {
    // PYNE reference (verified with pynescript 0.7.6): each call site of a
    // UDF gets its own `var` state, so three sites increment independently:
    //   sum = 1+1+1, 2+2+2, 3+3+3.
    check(
        "f() =>\n    var x = 0\n    x := x + 1\n    x\nsum = f() + f() + f()\nsum\n",
        &["int:3", "int:6", "int:9"],
    );
    // Two distinct sites bound to separate names keep independent counters.
    check(
        "f() =>\n    var x = 0\n    x := x + 1\n    x\na = f()\nb = f()\na + b\n",
        &["int:2", "int:4", "int:6"],
    );
}

#[test]
fn function_local_var_history_is_per_call_site() {
    // History follows each site's own buffer: a[1] is site a's prior value.
    check(
        "f() =>\n    var x = 0\n    x := x + 1\n    x\na = f()\nb = f()\na[1]\n",
        &["na", "int:1", "int:2"],
    );
    check(
        "f() =>\n    var x = 0\n    x := x + 1\n    x\na = f()\nb = f()\nb[1]\n",
        &["na", "int:1", "int:2"],
    );
}

// ──────────────────────── corpus shapes

#[test]
fn grid_bot_last_signal_index_shape() {
    // 028_str_grid_bot_simulator: `LastSignal_Index` rebinds through a
    // series-conditional and is read one bar back.
    check(
        "var LastSignal_Index = 0\n\
         LastSignal_Index := close > open ? 7 : LastSignal_Index[1]\n\
         LastSignal_Index[1]\n",
        &["na", "int:7", "int:7"],
    );
    // The 028 plain-binding shape stays green too (7j-d boundary).
    check(
        "LastSignal_Index = 0\n\
         LastSignal_Index := close > open ? 7 : LastSignal_Index[1]\n\
         LastSignal_Index[1]\n",
        &["na", "int:7", "int:7"],
    );
}

#[test]
fn halftrend_trend_shape() {
    // 106_ind_halftrend line 60: `var int trend = 0` with `trend[1]` reads.
    check(
        "var int trend = 0\ntrend := trend + 1\nif not na(trend[1]) and trend[1] != 0\n    1\nelse\n    0\n",
        &["int:0", "int:1", "int:1"],
    );
    check(
        "var int trend = 0\ntrend := trend + 1\nna(trend[1]) ? -1 : trend[1]\n",
        &["int:-1", "int:1", "int:2"],
    );
}

// ──────────────────────── unboxing boundary

#[test]
fn var_unboxes_at_the_bar_boundary() {
    // Program-output values are scalars, not live series views.
    let out = run("var x = 5\nx\n");
    assert_eq!(out, vec![Value::Int(5), Value::Int(5), Value::Int(5)]);
}

// ──────────────────────── interpreter / IR parity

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
fn ir_parity_var_history() {
    assert_parity("var x = 0\nx := x + 1\nx[1]\n");
    assert_parity("var x = 0.5\nx := x + 1.5\nx[1]\n");
    assert_parity("var b = false\nb := bar_index > 0 ? true : false\nb[1]\n");
    assert_parity("var y = close * 2\ny[1]\n");
    assert_parity("var x = na\nx[1]\n");
    assert_parity("var x = na\nif bar_index == 1\n    x := 42\nx\n");
    assert_parity("var x = 7\nx[100]\n");
    assert_parity("var x = 7\nx[-1]\n");
    assert_parity("var x = 7\nx[2]\n");
    assert_parity("varip v = 0\nv := v + 1\nv[1]\n");
}

#[test]
fn ir_parity_var_function_local_and_call_sites() {
    assert_parity("f() =>\n    var x = 0\n    x := x + 1\n    x\nf()\n");
    assert_parity("f() =>\n    var x = 0\n    x := x + 1\n    x\nsum = f() + f() + f()\nsum\n");
    assert_parity("f() =>\n    var x = 0\n    x := x + 1\n    x\ng() =>\n    var y = 10\n    y := y + 10\n    y\na = f()\nb = g()\na + b\n");
}

#[test]
fn ir_parity_var_corpus_shapes() {
    assert_parity(
        "var LastSignal_Index = 0\nLastSignal_Index := close > open ? 7 : LastSignal_Index[1]\nLastSignal_Index[1]\n",
    );
    assert_parity(
        "var int trend = 0\ntrend := trend + 1\nif not na(trend[1]) and trend[1] != 0\n    1\nelse\n    0\n",
    );
}
