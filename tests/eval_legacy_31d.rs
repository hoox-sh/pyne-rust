// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators, batch 2: `dpo`, `emv`, `stochrsi`, `uo`, `kst`,
//! `klinger`.
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5, volume = 1000, so `hl2 == hlc3 == close`. Expected
//! values are hand-derived from the PYNE 0.7.6 incremental handlers
//! (`pynescript/ast/evaluator/builtins/technical_submodules/{core,volume}.py`)
//! and the card's formula overrides:
//!   dpo      = close[t - len//2] - sma(close, len)
//!   emv      = distance * (high - low) / volume, SMA over last len valid
//!   stochrsi = Wilder RSI, %K over last stoch_length RSI values, flat -> 50
//!   uo       = 100*(4*a1 + 2*a2 + a3)/7 from bp/tr over prev close
//!   kst      = (roc1 + 2*roc2 + 3*roc3 + 4*roc4)/10, PYNE ROC lookback len-1
//!   klinger  = ema(vf, fast) - ema(vf, slow), classic CM/DM volume force
//!
//! The legacy tags are interpreter-only: the IR lowerer has no `legacy.*`
//! knowledge and `src/ir/**` is out of this card's scope, so these tests run
//! through `eval_bars` (the same wiring point batch 1 used). There is no
//! second engine to compare against for these names.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

/// Same fixture with bar 3 (index 3) na in open/high/low/close and a
/// different volume, so every na path is exercised.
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
                Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000)
            }
        })
        .collect()
}

/// Constant close so every delta is 0 (flat RSI / flat %K range).
fn bars_flat() -> Vec<Bar> {
    (0..8)
        .map(|i| Bar::new(5.0, 6.5, 3.5, 5.0, 1000.0, (i + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    run_bars(src, &bars())
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    run_err_bars(src, &bars())
}

fn run_err_bars(src: &str, bars: &[Bar]) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_err()
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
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

// ─────────────────────────── dpo ───────────────────────────

#[test]
fn dpo_values() {
    // close[t-1] - sma(close, 3)
    assert_series(
        &run("dpo(3)\n"),
        &["na", "na", "0.0", "0.0", "5.0", "5.0", "-10.0", "1.666667"],
    );
}

#[test]
fn dpo_length_one_is_always_zero() {
    // close[t] - sma(close, 1) == 0 once warm (first bar).
    assert_series(&run("dpo(1)\n"), &["0.0"; 8]);
}

#[test]
fn dpo_default_never_fills_on_eight_bars() {
    assert_series(&run("dpo()\n"), &["na"; 8]);
}

#[test]
fn dpo_strict_on_na_window() {
    // length 3: bar 3 poisons the window until it falls out at bar 6.
    assert_series(
        &run_bars("dpo(3)\n", &bars_na_bar3()),
        &["na", "na", "0.0", "na", "na", "na", "-10.0", "1.666667"],
    );
}

#[test]
fn dpo_zero_length_is_na_not_error() {
    assert_series(&run("dpo(0)\n"), &["na"; 8]);
    assert_series(&run("dpo(-3)\n"), &["na"; 8]);
}

#[test]
fn dpo_arity_and_length_errors() {
    let err = run_err("dpo(1, 2)\n");
    assert!(err.message.contains("takes 0..=1"), "{err}");
    assert!(err.span.is_some(), "arity error must carry a span");

    let err = run_err("dpo(2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── emv ───────────────────────────

#[test]
fn emv_values() {
    // sample = (c - prev_c) * 3 / 1000, SMA over the last 2 valid samples.
    assert_series(
        &run("emv(2)\n"),
        &[
            "na", "na", "0.03", "0.03", "0.0075", "-0.0375", "-0.015", "0.0225",
        ],
    );
}

#[test]
fn emv_skips_na_samples_and_holds_last_value() {
    // Bar 3 is skipped; the SMA keeps the last two valid samples, so it holds
    // at bar 3 and resumes at bar 4 (prev high/low stay at bar 2).
    assert_series(
        &run_bars("emv(2)\n", &bars_na_bar3()),
        &[
            "na", "na", "0.03", "0.03", "0.0225", "-0.0225", "-0.015", "0.0225",
        ],
    );
}

#[test]
fn emv_default_never_fills_on_eight_bars() {
    assert_series(&run("emv()\n"), &["na"; 8]);
}

#[test]
fn emv_zero_length_is_na_not_error() {
    assert_series(&run("emv(0)\n"), &["na"; 8]);
    assert_series(&run("emv(-2)\n"), &["na"; 8]);
}

#[test]
fn emv_arity_and_length_errors() {
    let err = run_err("emv(1, 2)\n");
    assert!(err.message.contains("takes 0..=1"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("emv(2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── stochrsi ───────────────────────────

#[test]
fn stochrsi_values() {
    // Wilder RSI(2) = [na, na, 100, 100, 66.6667, 18.1818, 52.6316, 66.6667]
    // then %K over the last 2 RSI values; flat range -> 50.
    assert_series(
        &run("stochrsi(2, 2)\n"),
        &["na", "na", "na", "50.0", "0.0", "0.0", "100.0", "100.0"],
    );
}

#[test]
fn stochrsi_flat_range_is_fifty() {
    assert_series(
        &run_bars("stochrsi(2, 2)\n", &bars_flat()),
        &["na", "na", "na", "50.0", "50.0", "50.0", "50.0", "50.0"],
    );
}

#[test]
fn stochrsi_default_never_fills_on_eight_bars() {
    assert_series(&run("stochrsi()\n"), &["na"; 8]);
}

#[test]
fn stochrsi_na_close_recovers_like_ta_rsi() {
    // The na bar and the next bar yield na (rsi_step carries the na sample
    // one bar), then RSI resumes at 33.3333 / 60 / 71.4286.
    assert_series(
        &run_bars("stochrsi(2, 2)\n", &bars_na_bar3()),
        &["na", "na", "na", "na", "na", "0.0", "100.0", "100.0"],
    );
}

#[test]
fn stochrsi_zero_length_is_na_not_error() {
    assert_series(&run("stochrsi(0, 2)\n"), &["na"; 8]);
    assert_series(&run("stochrsi(2, 0)\n"), &["na"; 8]);
    assert_series(&run("stochrsi(-2, 2)\n"), &["na"; 8]);
}

#[test]
fn stochrsi_arity_and_length_errors() {
    let err = run_err("stochrsi(1, 2, 3)\n");
    assert!(err.message.contains("takes 0..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("stochrsi(2.5, 2)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── uo ───────────────────────────

#[test]
fn uo_values() {
    // na until more than max(n1,n2,n3) samples (bar 4 here), then the
    // 4/2/1 weighted BP/TR blend.
    assert_series(
        &run("uo(2, 3, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "na",
            "68.306791",
            "21.968280",
            "35.759252",
            "65.144010",
        ],
    );
}

#[test]
fn uo_default_never_fills_on_eight_bars() {
    assert_series(&run("uo()\n"), &["na"; 8]);
}

#[test]
fn uo_na_bar_breaks_the_window() {
    // n=2: the na bar plus the following bar (prev close na) leave the window
    // dirty; it recovers at bar 6.
    assert_series(
        &run_bars("uo(2, 2, 2)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "86.956522",
            "na",
            "na",
            "na",
            "34.848485",
            "83.333333",
        ],
    );
}

#[test]
fn uo_zero_length_is_na_not_error() {
    assert_series(&run("uo(0, 2, 3)\n"), &["na"; 8]);
    assert_series(&run("uo(2, 0, 3)\n"), &["na"; 8]);
    assert_series(&run("uo(2, 3, 0)\n"), &["na"; 8]);
}

#[test]
fn uo_arity_and_length_errors() {
    let err = run_err("uo(1, 2, 3, 4)\n");
    assert!(err.message.contains("takes 0..=3"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("uo(2, 2.5, 3)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── kst ───────────────────────────

#[test]
fn kst_values() {
    // PYNE ROC lookback is len-1; weighted 1/2/3/4 then /10.
    assert_series(
        &run("kst(2, 3, 4, 5)\n"),
        &[
            "na",
            "na",
            "na",
            "na",
            "124.583333",
            "-43.214286",
            "-16.964286",
            "7.714286",
        ],
    );
}

#[test]
fn kst_default_never_fills_on_eight_bars() {
    assert_series(&run("kst()\n"), &["na"; 8]);
}

#[test]
fn kst_na_in_any_base_is_na() {
    // With keep=5 the na bar never leaves the 8-bar fixture, so every output
    // after warm-up is na.
    assert_series(&run_bars("kst(2, 3, 4, 5)\n", &bars_na_bar3()), &["na"; 8]);
}

#[test]
fn kst_zero_length_is_na_not_error() {
    assert_series(&run("kst(0, 3, 4, 5)\n"), &["na"; 8]);
    assert_series(&run("kst(2, 0, 4, 5)\n"), &["na"; 8]);
}

#[test]
fn kst_arity_and_length_errors() {
    let err = run_err("kst(1, 2, 3, 4, 5)\n");
    assert!(err.message.contains("takes 0..=4"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("kst(2, 3, 4, 5.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── klinger ───────────────────────────

#[test]
fn klinger_values() {
    // hlc3 == close, dm == 3; canonical vf = 1000*|2*(3/cm - 1)|*trend*100
    // with KO = ema(vf,2) - ema(vf,3).
    assert_series(
        &run("klinger(2, 3)\n"),
        &[
            "na",
            "na",
            "27777.777778",
            "21296.296296",
            "-28549.382716",
            "-32896.090535",
            "16233.710562",
            "24566.329447",
        ],
    );
}

#[test]
fn klinger_default_never_fills_on_eight_bars() {
    assert_series(&run("klinger()\n"), &["na"; 8]);
}

#[test]
fn klinger_na_bar_does_not_advance_state() {
    // The na bar returns na and leaves the CM/EMA recurrence untouched; the
    // next bar compares against bar 2, so the force jumps to +150000.
    assert_series(
        &run_bars("klinger(2, 3)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "27777.777778",
            "na",
            "21296.296296",
            "-28549.382716",
            "5992.798354",
            "15307.784636",
        ],
    );
}

#[test]
fn klinger_zero_length_is_na_not_error() {
    assert_series(&run("klinger(0, 3)\n"), &["na"; 8]);
    assert_series(&run("klinger(2, 0)\n"), &["na"; 8]);
    assert_series(&run("klinger(-2, 3)\n"), &["na"; 8]);
}

#[test]
fn klinger_arity_and_length_errors() {
    let err = run_err("klinger(1, 2, 3)\n");
    assert!(err.message.contains("takes 0..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("klinger(2.5, 3)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── wiring ───────────────────────────

#[test]
fn user_function_shadows_legacy_builtins() {
    assert_series(&run("dpo(a) => 42.0\ndpo(3)\n"), &["42.0"; 8]);
    assert_series(&run("klinger(a, b) => 7.0\nklinger(2, 3)\n"), &["7.0"; 8]);
}

#[test]
fn non_function_binding_loses_to_legacy_builtin() {
    assert_series(
        &run("dpo = 7.0\ndpo(3)\n"),
        &["na", "na", "0.0", "0.0", "5.0", "5.0", "-10.0", "1.666667"],
    );
}

#[test]
fn legacy_rejects_named_arguments() {
    for src in [
        "dpo(length = 3)\n",
        "emv(length = 2)\n",
        "stochrsi(rsi_length = 2)\n",
        "uo(n1 = 2)\n",
        "kst(l1 = 2)\n",
        "klinger(fast = 2)\n",
    ] {
        let err = run_err(src);
        assert!(
            err.message.contains("does not accept named arguments"),
            "{src}: {err}"
        );
        assert!(err.span.is_some());
    }
}

#[test]
fn distinct_call_sites_have_independent_state() {
    assert_series(
        &run("dpo(3) - dpo(3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_series(
        &run("kst(2, 3, 4, 5) - kst(2, 3, 4, 5)\n"),
        &["na", "na", "na", "na", "0.0", "0.0", "0.0", "0.0"],
    );
}
