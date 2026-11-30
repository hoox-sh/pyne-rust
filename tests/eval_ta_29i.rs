// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29i: ta.dema / ta.tema / ta.hma / ta.cci / ta.willr.
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5. All expected values are computed by hand from the
//! PYNE formulas:
//!   dema = 2*ema(src,P) - ema(ema(src,P),P); na until both EMAs seed
//!   tema = 3*e1 - 3*e2 + e3; na until all three EMAs seed
//!   hma  = wma(2*wma(src, max(1, P/2)) - wma(src, P), max(1, int(sqrt(P))))
//!          (strict windows: na while short or any na sample)
//!   cci  = (tp - sma(tp,P)) / (0.015 * meandev(tp,P)); tp = (h+l+c)/3
//!          (context, 4-arg) or the source (2-arg); full window required,
//!          any na sample -> na; mean_dev == 0 -> 0.0
//!   willr = -100 * (hh - c) / (hh - ll) over P bars; hh == ll -> 0.0;
//!          close na -> na; na in either window -> na
//! Length < 1 -> na; na or non-integral length -> spanned error.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars8() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                100.0 + 100.0 * i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

/// Same fixture with bar 3 (index 3) na in open/high/low/close.
fn bars_na_bar3() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, f64::NAN, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            if c.is_nan() {
                Bar::new(
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    400.0,
                    (i as i64 + 1) * 1000,
                )
            } else {
                Bar::new(
                    c,
                    c + 1.5,
                    c - 1.5,
                    c,
                    100.0 + 100.0 * i as f64,
                    (i as i64 + 1) * 1000,
                )
            }
        })
        .collect()
}

/// Bar 3 has a na close but finite high/low (isolates the close-na branch).
fn bars_na_close_only() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, f64::NAN, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            if c.is_nan() {
                Bar::new(f64::NAN, 41.5, 38.5, f64::NAN, 400.0, (i as i64 + 1) * 1000)
            } else {
                Bar::new(
                    c,
                    c + 1.5,
                    c - 1.5,
                    c,
                    100.0 + 100.0 * i as f64,
                    (i as i64 + 1) * 1000,
                )
            }
        })
        .collect()
}

/// Flat bars: open/high/low/close all 7.0.
fn flat_bars() -> Vec<Bar> {
    (0..8)
        .map(|i| Bar::new(7.0, 7.0, 7.0, 7.0, 100.0, (i as i64 + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars8()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_ir(&script, &bars8())
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars8()).unwrap_err()
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => false,
    }
}

fn assert_series(actual: &[Value], expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        if *want == "na" {
            assert!(
                matches!(got, Value::Na),
                "bar {i}: expected na, got {got:?}"
            );
            continue;
        }
        let want: f64 = want.parse().expect("bad literal");
        match num(got) {
            Some(f) => assert!((f - want).abs() < 1e-6, "bar {i}: got {f}, want {want}"),
            None => panic!("bar {i}: expected number {want}, got {got:?}"),
        }
    }
}

/// Interpreter and IR must agree, bar for bar, with na == na.
fn assert_ir_agrees(src: &str) {
    let interp = run(src);
    let ir = run_ir(src);
    assert_eq!(interp.len(), ir.len(), "length mismatch for {src:?}");
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        assert!(
            val_eq(a, b),
            "bar {i}: interpreter {a:?} != ir {b:?} for {src:?}"
        );
    }
}

/// Both engines reject with a spanned error mentioning `needle`.
fn assert_err_both(src: &str, needle: &str) {
    for (engine, script) in [("interp", src), ("ir", src)] {
        let script = parse(script).unwrap();
        let err = match engine {
            "interp" => eval_bars(&script, &bars8()).unwrap_err(),
            _ => eval_bars_ir(&script, &bars8()).unwrap_err(),
        };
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

// ── dema ────────────────────────────────────────────────────

#[test]
fn dema_values() {
    assert_series(
        &run("ta.dema(close, 2)\n"),
        &[
            "na",
            "na",
            "30.0",
            "40.0",
            "36.666667",
            "17.777778",
            "23.333333",
            "29.135802",
        ],
    );
}

#[test]
fn dema_length_one_is_identity() {
    assert_series(
        &run("ta.dema(close, 1)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
}

#[test]
fn dema_na_bar_poisons_then_recovers() {
    assert_series(
        &run_bars("ta.dema(close, 2)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "30.0",
            "na",
            "35.555556",
            "18.148148",
            "23.703704",
            "29.341564",
        ],
    );
}

#[test]
fn dema_zero_length_is_na_not_error() {
    assert_series(&run("ta.dema(close, 0)\n"), &["na"; 8]);
    assert_series(&run("ta.dema(close, -2)\n"), &["na"; 8]);
}

#[test]
fn dema_state_across_bars_differs_by_length() {
    // different lengths must not share state
    let two = run("ta.dema(close, 2)\n");
    let three = run("ta.dema(close, 3)\n");
    let two7 = num(&two[7]).expect("bar 7 dema(2) is numeric");
    assert!((two7 - 29.135802).abs() < 1e-6);
    assert_ne!(num(&two[7]), num(&three[7]));
}

// ── tema ────────────────────────────────────────────────────

#[test]
fn tema_values() {
    assert_series(
        &run("ta.tema(close, 2)\n"),
        &[
            "na",
            "na",
            "na",
            "40.0",
            "35.555556",
            "15.555556",
            "23.703704",
            "29.835391",
        ],
    );
}

#[test]
fn tema_length_one_is_identity() {
    assert_series(
        &run("ta.tema(close, 1)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
}

#[test]
fn tema_na_bar_poisons_then_recovers() {
    assert_series(
        &run_bars("ta.tema(close, 2)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "na",
            "na",
            "35.555556",
            "16.049383",
            "23.868313",
            "29.835391",
        ],
    );
}

#[test]
fn tema_zero_length_is_na_not_error() {
    assert_series(&run("ta.tema(close, 0)\n"), &["na"; 8]);
}

// ── hma ─────────────────────────────────────────────────────

#[test]
fn hma_4_values() {
    assert_series(
        &run("ta.hma(close, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "na",
            "40.666667",
            "23.666667",
            "17.166667",
            "26.388889",
        ],
    );
}

#[test]
fn hma_3_values_sqrt_floors_to_one() {
    assert_series(
        &run("ta.hma(close, 3)\n"),
        &[
            "na",
            "na",
            "36.666667",
            "46.666667",
            "34.166667",
            "4.166667",
            "26.666667",
            "34.166667",
        ],
    );
}

#[test]
fn hma_length_one_is_identity() {
    assert_series(
        &run("ta.hma(close, 1)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
}

#[test]
fn hma_na_bar_poisons_outer_window() {
    // bar 3 is na; both WMA legs push na into the outer window, so the
    // output stays na for the rest of the 8-bar fixture (sqrt(4) = 2).
    assert_series(
        &run_bars("ta.hma(close, 4)\n", &bars_na_bar3()),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn hma_zero_length_is_na_not_error() {
    assert_series(&run("ta.hma(close, 0)\n"), &["na"; 8]);
}

// ── cci ─────────────────────────────────────────────────────

#[test]
fn cci_context_values() {
    // high = close + 1.5, low = close - 1.5 → tp == close
    assert_series(
        &run("ta.cci(3)\n"),
        &["na", "na", "100.0", "100.0", "0.0", "-100.0", "0.0", "80.0"],
    );
}

#[test]
fn cci_two_arg_source_form() {
    // close^2 is not an affine transform of close, so tp != context tp
    assert_series(
        &run("ta.cci(close * close, 3)\n"),
        &[
            "na",
            "na",
            "100.0",
            "100.0",
            "-4.651163",
            "-100.0",
            "-12.5",
            "88.372093",
        ],
    );
}

#[test]
fn cci_four_arg_matches_context() {
    assert_series(
        &run("ta.cci(high, low, close, 3)\n"),
        &["na", "na", "100.0", "100.0", "0.0", "-100.0", "0.0", "80.0"],
    );
}

#[test]
fn cci_length_two() {
    assert_series(
        &run("ta.cci(2)\n"),
        &[
            "na",
            "66.666667",
            "66.666667",
            "66.666667",
            "-66.666667",
            "-66.666667",
            "66.666667",
            "66.666667",
        ],
    );
}

#[test]
fn cci_flat_window_gives_zero() {
    assert_series(
        &run_bars("ta.cci(3)\n", &flat_bars()),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn cci_na_in_window_poisons_until_clean() {
    assert_series(
        &run_bars("ta.cci(3)\n", &bars_na_bar3()),
        &["na", "na", "100.0", "na", "na", "na", "0.0", "80.0"],
    );
}

#[test]
fn cci_zero_length_is_na_not_error() {
    assert_series(&run("ta.cci(0)\n"), &["na"; 8]);
    assert_series(&run("ta.cci(close, 0)\n"), &["na"; 8]);
    assert_series(&run("ta.cci(high, low, close, 0)\n"), &["na"; 8]);
}

// ── willr ───────────────────────────────────────────────────

#[test]
fn willr_values() {
    assert_series(
        &run("ta.willr(3)\n"),
        &[
            "na",
            "na",
            "-6.521739",
            "-6.521739",
            "-50.0",
            "-94.642857",
            "-50.0",
            "-8.333333",
        ],
    );
}

#[test]
fn willr_two() {
    assert_series(
        &run("ta.willr(2)\n"),
        &[
            "na",
            "-11.538462",
            "-11.538462",
            "-11.538462",
            "-81.25",
            "-93.478261",
            "-11.538462",
            "-18.75",
        ],
    );
}

#[test]
fn willr_four_arg_matches_context() {
    assert_series(
        &run("ta.willr(high, low, close, 3)\n"),
        &[
            "na",
            "na",
            "-6.521739",
            "-6.521739",
            "-50.0",
            "-94.642857",
            "-50.0",
            "-8.333333",
        ],
    );
}

#[test]
fn willr_flat_yields_zero() {
    // hh == ll -> 0.0 (not na, not a division)
    assert_series(
        &run_bars("ta.willr(3)\n", &flat_bars()),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn willr_na_high_low_poisons_then_recovers() {
    assert_series(
        &run_bars("ta.willr(3)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "-6.521739",
            "na",
            "na",
            "na",
            "-50.0",
            "-8.333333",
        ],
    );
}

#[test]
fn willr_na_close_only_yields_na_close_bars() {
    // high/low finite: the window is clean, but a na close still yields na
    assert_series(
        &run_bars("ta.willr(3)\n", &bars_na_close_only()),
        &[
            "na",
            "na",
            "-6.521739",
            "na",
            "-50.0",
            "-94.642857",
            "-50.0",
            "-8.333333",
        ],
    );
}

#[test]
fn willr_zero_length_is_na_not_error() {
    assert_series(&run("ta.willr(0)\n"), &["na"; 8]);
    assert_series(&run("ta.willr(high, low, close, 0)\n"), &["na"; 8]);
}

// ── call-site independence ──────────────────────────────────

#[test]
fn two_call_sites_same_args_are_independent() {
    let out = run("a = ta.dema(close, 2)\nb = ta.dema(close, 2)\n(na(a) and na(b)) or a == b\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
    let out = run("a = ta.hma(close, 4)\nb = ta.hma(close, 4)\n(na(a) and na(b)) or a == b\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
    let out = run("a = ta.willr(3)\nb = ta.willr(3)\n(na(a) and na(b)) or a == b\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
    let out = run("a = ta.tema(close, 2)\nb = ta.tema(close, 2)\n(na(a) and na(b)) or a == b\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
    let out = run("a = ta.cci(3)\nb = ta.cci(3)\n(na(a) and na(b)) or a == b\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
}

#[test]
fn two_call_sites_different_lengths_are_independent() {
    // site with length 3 must not observe the state of site with length 2
    let two = run("ta.dema(close, 2)\n");
    let in_combo = run("a = ta.dema(close, 3)\nb = ta.dema(close, 2)\nb\n");
    for (i, (a, b)) in two.iter().zip(in_combo.iter()).enumerate() {
        assert!(val_eq(a, b), "bar {i}: {a:?} vs {b:?}");
    }
}

// ── interpreter vs IR ───────────────────────────────────────

#[test]
fn ir_matches_interpreter() {
    for src in [
        "ta.dema(close, 2)\n",
        "ta.tema(close, 2)\n",
        "ta.dema(close, 3)\n",
        "ta.hma(close, 3)\n",
        "ta.hma(close, 4)\n",
        "ta.hma(close, 1)\n",
        "ta.cci(3)\n",
        "ta.cci(2)\n",
        "ta.cci(close * close, 3)\n",
        "ta.cci(high, low, close, 3)\n",
        "ta.willr(3)\n",
        "ta.willr(2)\n",
        "ta.willr(high, low, close, 3)\n",
    ] {
        assert_ir_agrees(src);
    }
}

// ── arity and length errors carry spans ─────────────────────

#[test]
fn dema_arity_and_length_errors() {
    assert_err_both("ta.dema(close)\n", "ta.dema");
    assert_err_both("ta.dema(close, 2, 3)\n", "ta.dema");
    assert_err_both("ta.tema(close)\n", "ta.tema");
    assert_err_both("ta.tema(close, 2, 3)\n", "ta.tema");
    assert_err_both("ta.hma(close)\n", "ta.hma");
    assert_err_both("ta.hma(close, 2, 3)\n", "ta.hma");
    assert_err_both("ta.dema(close, 2.5)\n", "length");
    assert_err_both("ta.tema(close, 2.5)\n", "length");
    assert_err_both("ta.hma(close, 2.5)\n", "length");
    assert_err_both("ta.dema(close, na)\n", "length");
    assert_err_both("ta.tema(close, na)\n", "length");
    assert_err_both("ta.hma(close, na)\n", "length");
}

#[test]
fn cci_arity_and_length_errors() {
    assert_err_both("ta.cci()\n", "ta.cci");
    assert_err_both("ta.cci(close, 2, 3)\n", "ta.cci");
    assert_err_both("ta.cci(close, 2, 3, 4, 5)\n", "ta.cci");
    assert_err_both("ta.cci(2.5)\n", "length");
    assert_err_both("ta.cci(close, 2.5)\n", "length");
    assert_err_both("ta.cci(high, low, close, 2.5)\n", "length");
    assert_err_both("ta.cci(na)\n", "length");
    assert_err_both("ta.cci(close, na)\n", "length");
    assert_err_both("ta.cci(high, low, close, na)\n", "length");
}

#[test]
fn willr_arity_and_length_errors() {
    assert_err_both("ta.willr()\n", "ta.willr");
    assert_err_both("ta.willr(close, 3)\n", "ta.willr");
    assert_err_both("ta.willr(high, low, close)\n", "ta.willr");
    assert_err_both("ta.willr(high, low, close, 3, 1)\n", "ta.willr");
    assert_err_both("ta.willr(2.5)\n", "length");
    assert_err_both("ta.willr(high, low, close, 2.5)\n", "length");
    assert_err_both("ta.willr(na)\n", "length");
    assert_err_both("ta.willr(high, low, close, na)\n", "length");
}

#[test]
fn plain_errors_carry_spans() {
    for src in [
        "ta.dema(close)\n",
        "ta.tema(close, 2, 3)\n",
        "ta.hma(close)\n",
        "ta.cci()\n",
        "ta.willr()\n",
        "ta.dema(close, 2.5)\n",
        "ta.cci(close, 2.5)\n",
        "ta.willr(high, low, close, 2.5)\n",
    ] {
        let err = run_err(src);
        assert!(err.span.is_some(), "span missing for {src:?}: {err}");
    }
}
