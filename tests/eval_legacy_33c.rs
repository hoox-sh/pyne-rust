// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators, batch 4: `stoch_smooth`, `rsi_divergence`,
//! `momentum_divergence`, `fractal`, `zigzag`, `engulfing`, `hammer`,
//! `inside_bar_pattern`, `double_top_bottom`, `gap_detector`,
//! `cumulative_delta`, `atr_stop`.
//!
//! **Interpreter-only.** The IR lowerer has no `legacy.*` knowledge and
//! `src/ir/**` does not list these tags, so every fixture runs through
//! `eval_bars` (the VM). There is no compiled-backend comparison for these
//! names and none is claimed.
//!
//! Fixtures and expected values were derived independently from the formulas
//! (a separate Python reference implementation), not by echoing this module:
//!
//! - `bars()`: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//!   low = close - 1.5, open = close, volume = 1000.
//! - `bars_pivots()`: 16 bars with two swing highs (16 at bar 2, 17 at bar 10)
//!   and two swing lows (7 at bar 6, 9 at bar 13).
//! - `bars_mom()`: 13 bars whose swing highs rise (16.5 -> 17.5) while
//!   `ta.mom(close, 2)` falls (6 -> 3) — a bearish momentum divergence.
//! - `bars_engulf()`, `bars_hammer()`, `bars_inside()`, `bars_gap()`,
//!   `bars_zigzag()`, `bars_delta()`, `bars_double_bottom()`, `bars_vol()`:
//!   hand-crafted OHLCV for the pattern/level names.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn make(rows: &[(f64, f64, f64, f64)], volume: f64) -> Vec<Bar> {
    rows.iter()
        .enumerate()
        .map(|(i, &(o, h, l, c))| Bar::new(o, h, l, c, volume, (i as i64 + 1) * 1000))
        .collect()
}

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_pivots() -> Vec<Bar> {
    let closes = [
        10.0f64, 12.0, 15.0, 13.0, 11.0, 9.0, 8.0, 9.0, 11.0, 13.0, 16.0, 14.0, 12.0, 10.0, 11.0,
        13.0,
    ];
    let highs = [
        11.0f64, 13.0, 16.0, 14.0, 12.0, 10.0, 9.0, 10.0, 12.0, 14.0, 17.0, 15.0, 13.0, 11.0, 12.0,
        14.0,
    ];
    let lows = [
        9.0f64, 11.0, 14.0, 12.0, 10.0, 8.0, 7.0, 8.0, 10.0, 12.0, 15.0, 13.0, 11.0, 9.0, 10.0,
        12.0,
    ];
    (0..16)
        .map(|i| {
            Bar::new(
                closes[i],
                highs[i],
                lows[i],
                closes[i],
                1000.0,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_mom() -> Vec<Bar> {
    let closes = [
        10.0f64, 12.0, 16.0, 13.0, 11.0, 10.0, 14.0, 15.0, 17.0, 14.0, 12.0, 13.0, 15.0,
    ];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 0.5, c - 0.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_from_closes(closes: &[f64]) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 0.5, c - 0.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_engulf() -> Vec<Bar> {
    make(
        &[
            (10.0, 10.6, 9.4, 10.5),
            (10.4, 10.6, 10.0, 10.2),
            (9.8, 11.8, 9.7, 11.5),
            (11.5, 11.7, 10.6, 10.8),
            (10.8, 12.0, 10.7, 11.9),
            (11.6, 12.0, 11.5, 11.9),
            (12.0, 12.1, 10.0, 10.2),
        ],
        1000.0,
    )
}

fn bars_hammer() -> Vec<Bar> {
    make(
        &[
            (10.0, 10.2, 8.0, 10.1),
            (10.0, 12.0, 9.8, 11.8),
            (11.8, 11.9, 9.8, 11.7),
            (10.0, 11.0, 9.0, 10.0),
        ],
        1000.0,
    )
}

fn bars_inside() -> Vec<Bar> {
    make(
        &[
            (10.0, 12.0, 8.0, 10.0),
            (10.0, 11.0, 9.0, 10.0),
            (10.0, 13.0, 7.0, 10.0),
            (10.0, 12.5, 7.5, 10.0),
        ],
        1000.0,
    )
}

fn bars_gap() -> Vec<Bar> {
    make(
        &[
            (10.0, 10.5, 9.5, 10.0),
            (11.0, 11.5, 10.8, 11.2),
            (10.5, 11.0, 10.0, 10.5),
            (9.0, 9.5, 8.5, 9.0),
        ],
        1000.0,
    )
}

fn bars_zigzag() -> Vec<Bar> {
    let closes = [
        10.0f64, 12.0, 15.0, 14.0, 13.4, 13.5, 12.0, 11.0, 10.0, 12.0, 13.0, 14.0, 15.0,
    ];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 0.5, c - 0.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_delta() -> Vec<Bar> {
    make(
        &[
            (10.0, 11.0, 9.0, 10.5),
            (10.5, 12.0, 10.0, 10.5),
            (11.0, 13.0, 11.0, 12.5),
            (12.5, 14.0, 12.0, 13.0),
        ],
        100.0,
    )
}

fn bars_double_bottom() -> Vec<Bar> {
    let closes = [20.0f64, 15.0, 10.0, 13.0, 17.0, 13.0, 10.0, 13.0, 17.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 0.5, c - 0.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_vol() -> Vec<Bar> {
    let open = [10.0f64, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0];
    let high = [12.0f64, 13.0, 14.0, 16.0, 16.0, 17.0, 19.0, 19.0];
    let low = [9.0f64, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0];
    let close = [11.0f64, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0];
    (0..8)
        .map(|i| {
            Bar::new(
                open[i],
                high[i],
                low[i],
                close[i],
                1000.0,
                (i as i64 + 1) * 1000,
            )
        })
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
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_err()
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

/// Array-valued series. An empty `want` slice means the whole bar is `na`;
/// otherwise the bar must be an array of that arity.
fn assert_arrays(actual: &[Value], expected: &[&[&str]]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        if want.is_empty() {
            assert!(
                matches!(got, Value::Na),
                "bar {i}: expected na, got {got:?}"
            );
            continue;
        }
        match got {
            Value::Array(items) => {
                let items = items.borrow();
                assert_eq!(items.len(), want.len(), "bar {i}: arity");
                for (j, (g, w)) in items.iter().zip(want.iter()).enumerate() {
                    if *w == "na" {
                        assert!(
                            matches!(g, Value::Na),
                            "bar {i} elem {j}: expected na, got {g:?}"
                        );
                    } else {
                        let wv: f64 = w.parse().expect("bad literal");
                        let gv = num(g)
                            .unwrap_or_else(|| panic!("bar {i} elem {j}: not a number: {g:?}"));
                        assert!(
                            (gv - wv).abs() < 1e-6,
                            "bar {i} elem {j}: got {gv}, want {wv}"
                        );
                    }
                }
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

fn assert_span(err: &EvalError, needle: &str) {
    assert!(err.message.contains(needle), "{err}");
    assert!(err.span.is_some(), "error must carry a span: {err}");
}

// ─────────────────────────── stoch_smooth ───────────────────────────

#[test]
fn stoch_smooth_values() {
    // period 3, smooth_k 2, smooth_d 2 on bars_vol.
    assert_arrays(
        &run_bars("stoch_smooth(3, 2, 2)\n", &bars_vol()),
        &[
            &[],
            &[],
            &["na", "na"],
            &["73.333333", "na"],
            &["73.333333", "73.333333"],
            &["80.0", "76.666667"],
            &["73.333333", "76.666667"],
            &["73.333333", "73.333333"],
        ],
    );
}

#[test]
fn stoch_smooth_default_never_fills_on_eight_bars() {
    let na: &[&str] = &[];
    assert_arrays(&run("stoch_smooth()\n"), &[na; 8]);
}

#[test]
fn stoch_smooth_flat_window_is_fifty() {
    // A flat high/low window makes raw %K 50; the first smoothed %K is 50.
    let flat: Vec<Bar> = (0..5)
        .map(|i| Bar::new(10.0, 10.0, 10.0, 10.0, 1.0, (i as i64 + 1) * 1000))
        .collect();
    assert_arrays(
        &run_bars("stoch_smooth(2, 1, 1)\n", &flat),
        &[
            &[],
            &["50.0", "50.0"],
            &["50.0", "50.0"],
            &["50.0", "50.0"],
            &["50.0", "50.0"],
        ],
    );
}

#[test]
fn stoch_smooth_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("stoch_smooth(0)\n"), &[na; 8]);
    assert_arrays(&run("stoch_smooth(3, 0)\n"), &[na; 8]);
    assert_arrays(&run("stoch_smooth(3, 2, 0)\n"), &[na; 8]);
}

#[test]
fn stoch_smooth_arity_and_length_errors() {
    assert_span(&run_err("stoch_smooth(1, 2, 3, 4)\n"), "takes 0..=3");
    assert_span(
        &run_err("stoch_smooth(2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── divergence ───────────────────────────

#[test]
fn rsi_divergence_bearish_highs() {
    // Price makes a higher pivot high (17 > 16) while RSI(2) falls
    // (96.43 -> 52.68): bearish divergence reported at the confirming bar.
    assert_series(
        &run_bars("rsi_divergence(close, 2, 1)\n", &bars_pivots()),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "-1.0",
            "0.0", "0.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn rsi_divergence_default_never_fills_on_eight_bars() {
    assert_series(&run("rsi_divergence()\n"), &["na"; 8]);
}

#[test]
fn momentum_divergence_bearish_highs() {
    // Price higher high (17.5 > 16.5) while momentum(2) lower high (3 < 6).
    assert_series(
        &run_bars("momentum_divergence(close, 2, 1)\n", &bars_mom()),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "-1.0", "0.0", "0.0",
            "0.0",
        ],
    );
}

#[test]
fn rsi_divergence_bullish_and_bearish() {
    // Lower price low with a higher RSI low -> bullish (+1); the next pivot
    // high makes a higher high with a lower RSI high -> bearish (-1).
    let bars = bars_from_closes(&[
        6.0, 9.0, 6.0, 14.0, 19.0, 8.0, 10.0, 12.0, 8.0, 14.0, 7.0, 15.0, 10.0, 14.0,
    ]);
    assert_series(
        &run_bars("rsi_divergence(close, 2, 1)\n", &bars),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "1.0",
            "-1.0", "0.0",
        ],
    );
}

#[test]
fn momentum_divergence_bullish_lows() {
    // A lower swing low with a higher momentum low -> bullish (+1) at the
    // confirming bar.
    let bars = bars_from_closes(&[
        6.0, 19.0, 15.0, 7.0, 9.0, 16.0, 16.0, 15.0, 6.0, 15.0, 15.0, 12.0,
    ]);
    assert_series(
        &run_bars("momentum_divergence(close, 2, 1)\n", &bars),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "1.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn momentum_divergence_default_never_fills_on_eight_bars() {
    assert_series(&run("momentum_divergence()\n"), &["na"; 8]);
}

#[test]
fn divergence_zero_length_is_na_not_error() {
    assert_series(&run("rsi_divergence(close, 0, 1)\n"), &["na"; 8]);
    assert_series(&run("rsi_divergence(close, 2, 0)\n"), &["na"; 8]);
    assert_series(&run("momentum_divergence(close, 0, 1)\n"), &["na"; 8]);
    assert_series(&run("momentum_divergence(close, 2, 0)\n"), &["na"; 8]);
}

#[test]
fn divergence_arity_and_length_errors() {
    assert_span(&run_err("rsi_divergence(close, 2, 1, 1)\n"), "takes 0..=3");
    assert_span(
        &run_err("rsi_divergence(close, 2.5, 1)\n"),
        "must be a positive integer",
    );
    assert_span(
        &run_err("momentum_divergence(close, 2.5, 1)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── fractal ───────────────────────────

#[test]
fn fractal_values() {
    assert_arrays(
        &run_bars("fractal(1)\n", &bars_pivots()),
        &[
            &[],
            &[],
            &["0.0", "0.0"],
            &["1.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "1.0"],
            &["0.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "0.0"],
            &["1.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "0.0"],
            &["0.0", "1.0"],
            &["0.0", "0.0"],
        ],
    );
}

#[test]
fn fractal_default_never_fills_on_eight_bars() {
    let na: &[&str] = &[];
    assert_arrays(&run("fractal(5)\n"), &[na; 8]);
}

#[test]
fn fractal_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("fractal(0)\n"), &[na; 8]);
}

#[test]
fn fractal_arity_and_length_errors() {
    assert_span(&run_err("fractal(1, 2)\n"), "takes 0..=1");
    assert_span(&run_err("fractal(2.5)\n"), "must be a positive integer");
}

// ─────────────────────────── zigzag ───────────────────────────

#[test]
fn zigzag_values() {
    // 10% deviation: the first down reversal is at 15, the next up at 10.
    assert_series(
        &run_bars("zigzag(10)\n", &bars_zigzag()),
        &[
            "na", "na", "na", "na", "15.0", "15.0", "15.0", "15.0", "15.0", "10.0", "10.0", "10.0",
            "10.0",
        ],
    );
}

#[test]
fn zigzag_warm_up_is_na_before_first_reversal() {
    assert_series(&run_bars("zigzag(50)\n", &bars_zigzag()), &["na"; 13]);
}

#[test]
fn zigzag_invalid_deviation_is_spanned_error() {
    assert_span(&run_err("zigzag(0)\n"), "positive number");
    assert_span(&run_err("zigzag(-5)\n"), "positive number");
}

#[test]
fn zigzag_arity_error() {
    assert_span(&run_err("zigzag(1, 2)\n"), "takes 0..=1");
}

// ─────────────────────────── engulfing ───────────────────────────

#[test]
fn engulfing_values() {
    assert_series(
        &run_bars("engulfing()\n", &bars_engulf()),
        &["na", "0.0", "1.0", "0.0", "1.0", "0.0", "-1.0"],
    );
}

#[test]
fn engulfing_arity_error() {
    assert_span(&run_err("engulfing(1)\n"), "takes 0");
}

// ─────────────────────────── hammer ───────────────────────────

#[test]
fn hammer_values() {
    assert_series(
        &run_bars("hammer()\n", &bars_hammer()),
        &["1.0", "0.0", "1.0", "0.0"],
    );
}

#[test]
fn hammer_arity_error() {
    assert_span(&run_err("hammer(1)\n"), "takes 0");
}

// ─────────────────────────── inside bar ───────────────────────────

#[test]
fn inside_bar_pattern_values() {
    assert_series(
        &run_bars("inside_bar_pattern()\n", &bars_inside()),
        &["na", "1.0", "0.0", "1.0"],
    );
}

#[test]
fn inside_bar_pattern_arity_error() {
    assert_span(&run_err("inside_bar_pattern(1)\n"), "takes 0");
}

// ─────────────────────────── double top / bottom ───────────────────────────

#[test]
fn double_top_bottom_double_top() {
    // Pivot highs 16 and 17 within 10% -> double top.
    assert_series(
        &run_bars("double_top_bottom(0.1, 1)\n", &bars_pivots()),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "-1.0",
            "0.0", "0.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn double_top_bottom_double_bottom() {
    // Two pivot lows at 9.5 within 5% -> double bottom.
    assert_series(
        &run_bars("double_top_bottom(0.05, 1)\n", &bars_double_bottom()),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "1.0", "0.0"],
    );
}

#[test]
fn double_top_bottom_default_never_fills_on_eight_bars() {
    assert_series(&run("double_top_bottom(0.02, 5)\n"), &["na"; 8]);
}

#[test]
fn double_top_bottom_zero_length_is_na_not_error() {
    assert_series(&run("double_top_bottom(0.02, 0)\n"), &["na"; 8]);
}

#[test]
fn double_top_bottom_invalid_tolerance_is_spanned_error() {
    assert_span(&run_err("double_top_bottom(-0.1)\n"), "non-negative");
}

#[test]
fn double_top_bottom_arity_and_length_errors() {
    assert_span(&run_err("double_top_bottom(0.1, 1, 1)\n"), "takes 0..=2");
    assert_span(
        &run_err("double_top_bottom(0.1, 2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── gap detector ───────────────────────────

#[test]
fn gap_detector_values() {
    assert_series(
        &run_bars("gap_detector()\n", &bars_gap()),
        &["na", "1.0", "0.0", "-1.0"],
    );
}

#[test]
fn gap_detector_arity_error() {
    assert_span(&run_err("gap_detector(1)\n"), "takes 0");
}

// ─────────────────────────── cumulative delta ───────────────────────────

#[test]
fn cumulative_delta_values() {
    // close vs bar midpoint: above (+100), below (-100), above (+100), equal.
    assert_series(
        &run_bars("cumulative_delta()\n", &bars_delta()),
        &["100.0", "0.0", "100.0", "100.0"],
    );
}

#[test]
fn cumulative_delta_arity_error() {
    assert_span(&run_err("cumulative_delta(1)\n"), "takes 0");
}

// ─────────────────────────── atr_stop ───────────────────────────

#[test]
fn atr_stop_values() {
    assert_arrays(
        &run_bars("atr_stop(2, 3)\n", &bars()),
        &[
            &[],
            &[],
            &["12.666667", "47.333333"],
            &["20.777778", "59.222222"],
            &["17.851852", "52.148148"],
            &["-10.765432", "40.765432"],
            &["0.156379", "49.843621"],
            &["9.104252", "50.895748"],
        ],
    );
}

#[test]
fn atr_stop_default_never_fills_on_eight_bars() {
    let na: &[&str] = &[];
    assert_arrays(&run("atr_stop()\n"), &[na; 8]);
}

#[test]
fn atr_stop_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("atr_stop(2, 0)\n"), &[na; 8]);
}

#[test]
fn atr_stop_arity_and_length_errors() {
    assert_span(&run_err("atr_stop(1, 2, 3)\n"), "takes 0..=2");
    assert_span(&run_err("atr_stop(2, 2.5)\n"), "must be a positive integer");
}

// ─────────────────────────── wiring ───────────────────────────

#[test]
fn user_function_shadows_legacy_builtins() {
    assert_series(
        &run("stoch_smooth(a) => 42.0\nstoch_smooth(3)\n"),
        &["42.0"; 8],
    );
    assert_series(&run("fractal(a) => 7.0\nfractal(1)\n"), &["7.0"; 8]);
}

#[test]
fn legacy_rejects_named_arguments() {
    for src in [
        "stoch_smooth(period = 3)\n",
        "rsi_divergence(source = close)\n",
        "momentum_divergence(source = close)\n",
        "fractal(period = 1)\n",
        "zigzag(deviation = 10)\n",
        "double_top_bottom(tolerance = 0.1)\n",
        "atr_stop(multiplier = 2)\n",
    ] {
        let err = run_err(src);
        assert!(
            err.message.contains("does not accept named arguments"),
            "{src}: {err}"
        );
        assert!(err.span.is_some(), "{src}: missing span");
    }
}

#[test]
fn distinct_call_sites_have_independent_state() {
    assert_series(
        &run_bars("cumulative_delta() - cumulative_delta()\n", &bars_delta()),
        &["0.0", "0.0", "0.0", "0.0"],
    );
    assert_series(
        &run_bars("zigzag(10) - zigzag(10)\n", &bars_zigzag()),
        &[
            "na", "na", "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn same_site_twice_in_one_bar_is_memoized() {
    let looped = run_bars(
        "x = 0.0\nfor i = 0 to 1\n    x := cumulative_delta()\nx\n",
        &bars_delta(),
    );
    assert_series(&looped, &["100.0", "0.0", "100.0", "100.0"]);
}
