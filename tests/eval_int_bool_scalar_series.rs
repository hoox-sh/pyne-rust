// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7j-d: static history subscript (`x[1]`) on tracked int/bool scalars.
//!
//! The 7j-c tracked-binding mechanism (a per-variable, bar-indexed history
//! buffer written through on every simple-name binding) now covers `Int` and
//! `Bool` bindings with type-preserved history, mirroring PYNE where
//! `x[1]` on an int/bool is an int/bool series:
//!
//! - `x = 0` / `b = false` declarations gain history: `x[1]`, `x[0]`,
//!   out-of-range and negative offsets are `na`; the buffer is bar-indexed
//!   and na-padded;
//! - type is preserved across history: `x[1]` on an int binding reads back an
//!   `Int`, on a bool binding a `Bool` (never a float, never na-masked);
//! - a ternary/condition under a scalar test producing an int/bool is
//!   tracked the same way;
//! - arithmetic and conditions read tracked history (`x + x[1]`,
//!   `if x[1] > …`); int arithmetic on tracked history stays int;
//! - augmented assignment writes through an already-tracked binding;
//! - `var`/`varip` bindings ARE tracked since slice 13a (init-once, history
//!   keyed by the declaration span, per call site inside functions);
//!   strings stay unsubscriptable; bare `na` stays na;
//! - the 028 `LastSignal_Index[1]` gap (grid-bot simulator) is the motivating
//!   case: an int binding rebound through a series-test ternary;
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

// ──────────────────────── int scalar declarations carry history

#[test]
fn int_decl_has_history() {
    check("x = 0\nx := x + 1\nx[1]\n", &["na", "int:1", "int:1"]);
    check("x = 5\nx[0]\n", &["int:5", "int:5", "int:5"]);
    check("x = 5\nx\n", &["int:5", "int:5", "int:5"]);
}

#[test]
fn int_decl_out_of_range_and_negative_are_na() {
    check("x = 7\nx[100]\n", &["na", "na", "na"]);
    check("x = 7\nx[-1]\n", &["na", "na", "na"]);
    // two bars of history appear by bar 2
    check("x = 7\nx[2]\n", &["na", "na", "int:7"]);
}

#[test]
fn int_binding_rebound_to_series_keeps_history() {
    // The binding switches from plain int to a series expression; the
    // per-variable buffer keeps one slot per bar regardless.
    check(
        "x = 0\nx := close\nx[1]\n",
        &["na", "float:11.0", "float:14.0"],
    );
    // int slots stay ints through the write-through
    check("x = 3\nx := x + 10\nx\n", &["int:13", "int:13", "int:13"]);
}

#[test]
fn int_arithmetic_with_tracked_history() {
    // int op int stays int; x[1] feeds arithmetic directly.
    check(
        "x = bar_index\ny = x + x[1]\ny\n",
        &["na", "int:1", "int:3"],
    );
    check("x = 10\ny = x - x[1]\ny\n", &["na", "int:0", "int:0"]);
    check("x = 2\ny = x * x[1]\ny\n", &["na", "int:4", "int:4"]);
}

#[test]
fn int_history_in_condition() {
    check(
        "x = 1\nif x[1] > 0\n    1\nelse\n    0\n",
        &["int:0", "int:1", "int:1"],
    );
    check(
        "x = 0\nx := 5\nflag = x[1] == 5\nflag\n",
        &["na", "float:1.0", "float:1.0"],
    );
}

#[test]
fn tracked_scalar_as_subscript_offset() {
    // A tracked int binding used as a history offset reads at the current
    // bar (Pine evaluates the offset at the current bar). This is the
    // `osc[lbR]` shape from 200_ind_rsi_divergence with `lbR = input.int(...)`.
    check(
        "lb = 1\nx = close\ny = x[lb]\ny\n",
        &["na", "float:11.0", "float:14.0"],
    );
    // bool offsets read as 0/1 like elsewhere in the engine
    check(
        "b = true\nx = close\ny = x[b]\ny\n",
        &["na", "float:11.0", "float:14.0"],
    );
    // na-valued offset reads na, matching a na offset scalar
    check("lb = na\nx = close\ny = x[lb]\ny\n", &["na", "na", "na"]);
}

#[test]
fn augmented_assign_writes_through() {
    check("x = 5\nx += 2\nx[1]\n", &["na", "int:7", "int:7"]);
    check("x = 5\nx += 2\nx\n", &["int:7", "int:7", "int:7"]);
}

#[test]
fn augmented_assign_on_var_int_writes_through() {
    // `var` int bindings carry history; `+=` writes through to the same buffer.
    check("var x = 5\nx += 2\nx[1]\n", &["na", "int:7", "int:9"]);
    check("var x = 5\nx += 2\nx\n", &["int:7", "int:9", "int:11"]);
}

// ──────────────────────── bool scalar declarations carry history

#[test]
fn bool_decl_has_history() {
    // slice 14a: `bar_index` is a series, so `bar_index > 0` is a float
    // 0.0/1.0 series (series-comparison semantics). The ternary form yields a
    // typed bool series through the Conditional wrap, keeping this bool.
    check(
        "flag = bar_index > 0 ? true : false\nflag[1]\n",
        &["na", "bool:false", "bool:true"],
    );
    check(
        "flag = false\nflag[0]\n",
        &["bool:false", "bool:false", "bool:false"],
    );
    check(
        "flag = false\nflag\n",
        &["bool:false", "bool:false", "bool:false"],
    );
}

#[test]
fn bool_decl_out_of_range_and_negative_are_na() {
    check("flag = true\nflag[100]\n", &["na", "na", "na"]);
    check("flag = true\nflag[-1]\n", &["na", "na", "na"]);
    check("flag = true\nflag[2]\n", &["na", "na", "bool:true"]);
}

#[test]
fn bool_rebind_keeps_history() {
    check(
        "flag = false\nflag := bar_index > 0 ? true : false\nflag[1]\n",
        &["na", "bool:false", "bool:true"],
    );
    check(
        "flag = false\nflag := true\nflag[1]\n",
        &["na", "bool:true", "bool:true"],
    );
}

#[test]
fn bool_used_in_condition() {
    check(
        "flag = bar_index > 0\nif flag[1]\n    1\nelse\n    0\n",
        &["int:0", "int:0", "int:1"],
    );
}

#[test]
fn bool_and_int_types_do_not_bleed() {
    // A bool binding reads back as bool even next to int bindings.
    check("n = 1\nb = true\nn[0]\n", &["int:1", "int:1", "int:1"]);
    check(
        "n = 1\nb = true\nb[0]\n",
        &["bool:true", "bool:true", "bool:true"],
    );
}

// ──────────────────────── 028_str_grid_bot_simulator shape

#[test]
fn grid_bot_last_signal_index_shape() {
    // The 7j-d gap in 028: `LastSignal_Index = 0` (int) was rebindable only
    // from bar 2 on via a series-test ternary, and `LastSignal_Index[1]`
    // errored `subscripting int`. With tracked int bindings the first-bar
    // read of the prior value is `na`.
    let src = "LastSignal_Index = 0\n\
               LastSignal_Index := close > open ? 7 : LastSignal_Index[1]\n\
               LastSignal_Index\n";
    // bar 0: close(11) > open(10) → 7; bar 1: → 7; bar 2: close<open → prior 7
    check(src, &["int:7", "int:7", "int:7"]);
    // …and the [1] read itself:
    let src2 = "LastSignal_Index = 0\n\
                LastSignal_Index := close > open ? 7 : LastSignal_Index[1]\n\
                LastSignal_Index[1]\n";
    check(src2, &["na", "int:7", "int:7"]);
}

#[test]
fn literal_bool_flag_from_comparison_stays_scalar() {
    // A comparison of two scalars is a scalar bool; it binds and tracks.
    check(
        "flag = 3 > 2\nflag\n",
        &["bool:true", "bool:true", "bool:true"],
    );
}

// ──────────────────────── scope lines (must stay as-is)

#[test]
fn string_decl_stays_unsubscripted() {
    let err = run_err("x = \"s\"\nx[1]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
}

#[test]
fn var_int_and_bool_have_history() {
    check("var x = 5\nx[1]\n", &["na", "int:5", "int:5"]);
    check("var x = 5\nx\n", &["int:5", "int:5", "int:5"]);
    check("var b = true\nb[1]\n", &["na", "bool:true", "bool:true"]);
    check(
        "var b = true\nb\n",
        &["bool:true", "bool:true", "bool:true"],
    );
}

#[test]
fn bare_na_stays_na() {
    check("m = na\nm\n", &["na", "na", "na"]);
}

#[test]
fn int_output_unboxes_to_int() {
    let out = run("x = 41\nx\n");
    assert_eq!(out, vec![Value::Int(41), Value::Int(41), Value::Int(41)]);
    let out = run("b = true\nb\n");
    assert_eq!(
        out,
        vec![Value::Bool(true), Value::Bool(true), Value::Bool(true)]
    );
}

// ──────────────────────── untyped ternary binding is tracked

#[test]
fn ternary_scalar_test_int_binding_is_tracked() {
    check(
        "flag = bar_index > 0\nx = flag ? 1 : -1\nx[1]\n",
        &["na", "int:-1", "int:1"],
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
fn ir_parity_int_history() {
    assert_parity("x = 0\nx := x + 1\nx[1]\n");
    assert_parity("x = 0\nx := x + 1\nx[0]\n");
    assert_parity("x = 5\nx[100]\n");
    assert_parity("x = 5\nx[-1]\n");
    assert_parity("x = bar_index\ny = x + x[1]\ny\n");
    assert_parity("x = 5\nx += 2\nx[1]\n");
}

#[test]
fn ir_parity_bool_history() {
    assert_parity("flag = bar_index > 0\nflag[1]\n");
    assert_parity("flag = false\nflag[0]\n");
    assert_parity("flag = false\nflag := true\nflag[1]\n");
    assert_parity("flag = bar_index > 0\nif flag[1]\n    1\nelse\n    0\n");
}

#[test]
fn ir_parity_grid_bot_shape() {
    assert_parity(
        "LastSignal_Index = 0\nLastSignal_Index := close > open ? 7 : LastSignal_Index[1]\nLastSignal_Index\n",
    );
    assert_parity(
        "LastSignal_Index = 0\nLastSignal_Index := close > open ? 7 : LastSignal_Index[1]\nLastSignal_Index[1]\n",
    );
}

#[test]
fn ir_parity_mixed_and_guards() {
    assert_parity("lb = 1\nx = close\ny = x[lb]\ny\n");
    assert_parity("flag = bar_index > 0\nx = flag ? 1 : -1\nx[1]\n");
    assert_parity("x = \"s\"\nx[1]\n");
    assert_parity("var x = 5\nx[1]\n");
    assert_parity("var b = true\nb[1]\n");
    assert_parity("m = na\nm\n");
}
