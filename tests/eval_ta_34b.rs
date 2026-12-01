// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 34b: the PYNE-extension `ta.*` remainder —
//! `ta.ad`, `ta.zigzag`, `ta.fractal`, `ta.engulfing`, `ta.hammer`,
//! `ta.stoch_smooth`, `ta.atr_stop`, `ta.double_top_bottom`,
//! `ta.inside_bar_pattern`, `ta.gap_detector`, `ta.cumulative_delta`,
//! `ta.expected_value`, `ta.macd_signal`, `ta.volume_momentum`,
//! `ta.volume_thrust`.
//!
//! Every expected value is copied from the matching bare-legacy test
//! (`tests/eval_legacy_33c.rs`, `tests/eval_legacy_32b.rs`) or derived
//! independently from the documented formula. The pattern/volume names also
//! cross-check against the bare legacy implementation bar for bar (the bare
//! tags are interpreter-only, so that cross-check is interpreter-only too).
//! Every value test runs both the interpreter and the IR engine and asserts
//! they agree.
//!
//! Formulas:
//!   ad               = running sum of CLV * volume, CLV=((c-l)-(h-c))/(h-l)
//!   zigzag           = percentage-deviation swing staircase
//!   fractal          = [1,0]/[0,1] when the centre of the 2p+1 window is a
//!                      strict high/low
//!   engulfing        = 1 bullish / -1 bearish / 0 none
//!   hammer           = 1 shape-only hammer / 0
//!   stoch_smooth     = [SMA(raw %K, k), SMA(%K, d)], flat window raw 50
//!   atr_stop         = [close - m*atr, close + m*atr]
//!   double_top_bottom= -1 double top / 1 double bottom / 0
//!   inside_bar       = 1 when high < prev_high && low > prev_low
//!   gap_detector     = 1 gap up / -1 gap down / 0
//!   cumulative_delta = running signed volume (close vs bar midpoint)
//!   expected_value   = sum(r_i*p_i) / sum(p_i)
//!   macd_signal      = EMA(fast EMA - slow EMA, signal)
//!   volume_momentum  = 100*(volume - volume[n]) / volume[n]
//!   volume_thrust    = volume / SMA(volume, n)

use pyne::eval::{eval_bars, Bar, Value};
use pyne::ir::eval_bars_ir;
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

fn bars_ad() -> Vec<Bar> {
    make(
        &[
            (10.0, 11.0, 9.0, 10.0),
            (10.0, 12.0, 10.0, 12.0),
            (11.0, 13.0, 11.0, 11.0),
        ],
        100.0,
    )
}

fn bars_volume() -> Vec<Bar> {
    let volumes = [100.0f64, 100.0, 200.0, 300.0];
    volumes
        .iter()
        .enumerate()
        .map(|(i, &v)| Bar::new(10.0, 11.0, 9.0, 10.0, v, (i as i64 + 1) * 1000))
        .collect()
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_ir(&script, bars)
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// na-aware equality, recursing into Pine tuples (arrays).
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| val_eq(a, b))
        }
        _ => false,
    }
}

fn arr(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.borrow().clone(),
        other => panic!("expected a Pine tuple (array), got {other:?}"),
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

/// Array-valued series. An empty `want` slice means the whole bar is `na`.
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
        let items = arr(got);
        assert_eq!(items.len(), want.len(), "bar {i}: array length mismatch");
        for (j, (v, w)) in items.iter().zip(want.iter()).enumerate() {
            if *w == "na" {
                assert!(
                    matches!(v, Value::Na),
                    "bar {i}[{j}]: expected na, got {v:?}"
                );
                continue;
            }
            let w: f64 = w.parse().expect("bad literal");
            match num(v) {
                Some(f) => assert!((f - w).abs() < 1e-6, "bar {i}[{j}]: got {f}, want {w}"),
                None => panic!("bar {i}[{j}]: expected number {w}, got {v:?}"),
            }
        }
    }
}

fn assert_ir_agrees_bars(src: &str, bars: &[Bar]) {
    let interp = run_bars(src, bars);
    let ir = run_ir_bars(src, bars);
    assert_eq!(interp.len(), ir.len(), "length mismatch for {src:?}");
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        assert!(
            val_eq(a, b),
            "bar {i}: interpreter {a:?} != ir {b:?} for {src:?}"
        );
    }
}

/// Both engines return the expected scalar series (and agree with each other).
fn assert_both_series(src: &str, bars: &[Bar], expected: &[&str]) {
    let interp = run_bars(src, bars);
    let ir = run_ir_bars(src, bars);
    assert_series(&interp, expected);
    assert_series(&ir, expected);
    assert_ir_agrees_bars(src, bars);
}

/// Both engines return the expected tuple series (and agree with each other).
fn assert_both_arrays(src: &str, bars: &[Bar], expected: &[&[&str]]) {
    let interp = run_bars(src, bars);
    let ir = run_ir_bars(src, bars);
    assert_arrays(&interp, expected);
    assert_arrays(&ir, expected);
    assert_ir_agrees_bars(src, bars);
}

/// Both engines reject with a spanned error mentioning `needle`.
fn assert_err_both(src: &str, needle: &str) {
    for engine in ["interp", "ir"] {
        let script = parse(src).unwrap();
        let err = match engine {
            "interp" => eval_bars(&script, &bars()).unwrap_err(),
            _ => eval_bars_ir(&script, &bars()).unwrap_err(),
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

/// `ta.X(...)` matches bare legacy `X(...)` bar for bar (interpreter only:
/// the bare legacy tags are not known to the IR lowerer).
fn assert_matches_legacy_bars(ta_src: &str, bare_src: &str, bars: &[Bar]) {
    let ta = run_bars(ta_src, bars);
    let bare = run_bars(bare_src, bars);
    assert_eq!(ta.len(), bare.len());
    for (i, (a, b)) in ta.iter().zip(bare.iter()).enumerate() {
        assert!(
            val_eq(a, b),
            "bar {i}: {ta_src} -> {a:?} != {bare_src} -> {b:?}"
        );
    }
}

// ───────────────────────────── ta.ad ─────────────────────────────

#[test]
fn ad_values() {
    // CLV 0, +1, -1 at volume 100.
    assert_both_series("ta.ad()\n", &bars_ad(), &["0.0", "100.0", "0.0"]);
}

#[test]
fn ad_explicit_args_and_legacy_alias() {
    assert_both_series(
        "ta.ad(high, low, close, volume)\n",
        &bars_ad(),
        &["0.0", "100.0", "0.0"],
    );
    // Bare `ad` resolves to the same accumulation/distribution line.
    assert_matches_legacy_bars("ta.ad()\n", "ad()\n", &bars_ad());
}

#[test]
fn ad_arity_error() {
    assert_err_both("ta.ad(1, 2)\n", "takes no arguments or");
}

// ───────────────────────────── ta.zigzag ─────────────────────────────

#[test]
fn zigzag_values() {
    // 10% deviation: the first down reversal is at 15, the next up at 10.
    assert_both_series(
        "ta.zigzag(10)\n",
        &bars_zigzag(),
        &[
            "na", "na", "na", "na", "15.0", "15.0", "15.0", "15.0", "15.0", "10.0", "10.0", "10.0",
            "10.0",
        ],
    );
}

#[test]
fn zigzag_warm_up_is_na_before_first_reversal() {
    assert_both_series("ta.zigzag(50)\n", &bars_zigzag(), &["na"; 13]);
}

#[test]
fn zigzag_matches_legacy() {
    assert_matches_legacy_bars("ta.zigzag(10)\n", "zigzag(10)\n", &bars_zigzag());
}

#[test]
fn zigzag_invalid_deviation_is_spanned_error() {
    assert_err_both("ta.zigzag(0)\n", "positive number");
    assert_err_both("ta.zigzag(-5)\n", "positive number");
}

#[test]
fn zigzag_arity_error() {
    assert_err_both("ta.zigzag(1, 2)\n", "takes 0..=1");
}

// ───────────────────────────── ta.fractal ─────────────────────────────

#[test]
fn fractal_values() {
    assert_both_arrays(
        "ta.fractal(1)\n",
        &bars_pivots(),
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
fn fractal_warm_up_and_zero_length() {
    let na: &[&str] = &[];
    assert_both_arrays("ta.fractal(5)\n", &bars(), &[na; 8]);
    assert_both_arrays("ta.fractal(0)\n", &bars(), &[na; 8]);
}

#[test]
fn fractal_matches_legacy() {
    assert_matches_legacy_bars("ta.fractal(1)\n", "fractal(1)\n", &bars_pivots());
}

#[test]
fn fractal_arity_and_length_errors() {
    assert_err_both("ta.fractal(1, 2)\n", "takes 0..=1");
    assert_err_both("ta.fractal(2.5)\n", "must be a positive integer");
}

// ───────────────────────────── ta.engulfing ─────────────────────────────

#[test]
fn engulfing_values() {
    assert_both_series(
        "ta.engulfing()\n",
        &bars_engulf(),
        &["na", "0.0", "1.0", "0.0", "1.0", "0.0", "-1.0"],
    );
}

#[test]
fn engulfing_matches_legacy() {
    assert_matches_legacy_bars("ta.engulfing()\n", "engulfing()\n", &bars_engulf());
}

#[test]
fn engulfing_arity_error() {
    assert_err_both("ta.engulfing(1)\n", "takes 0");
}

// ───────────────────────────── ta.hammer ─────────────────────────────

#[test]
fn hammer_values() {
    assert_both_series(
        "ta.hammer()\n",
        &bars_hammer(),
        &["1.0", "0.0", "1.0", "0.0"],
    );
}

#[test]
fn hammer_matches_legacy() {
    assert_matches_legacy_bars("ta.hammer()\n", "hammer()\n", &bars_hammer());
}

#[test]
fn hammer_arity_error() {
    assert_err_both("ta.hammer(1)\n", "takes 0");
}

// ───────────────────────────── ta.stoch_smooth ─────────────────────────────

#[test]
fn stoch_smooth_values() {
    assert_both_arrays(
        "ta.stoch_smooth(3, 2, 2)\n",
        &bars_vol(),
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
fn stoch_smooth_warm_up_flat_and_zero_length() {
    let na: &[&str] = &[];
    assert_both_arrays("ta.stoch_smooth()\n", &bars(), &[na; 8]);
    assert_both_arrays("ta.stoch_smooth(0)\n", &bars(), &[na; 8]);
    assert_both_arrays("ta.stoch_smooth(3, 0)\n", &bars(), &[na; 8]);
    assert_both_arrays("ta.stoch_smooth(3, 2, 0)\n", &bars(), &[na; 8]);

    // A flat high/low window makes raw %K 50; the first smoothed %K is 50.
    let flat: Vec<Bar> = (0..5)
        .map(|i| Bar::new(10.0, 10.0, 10.0, 10.0, 1.0, (i as i64 + 1) * 1000))
        .collect();
    assert_both_arrays(
        "ta.stoch_smooth(2, 1, 1)\n",
        &flat,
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
fn stoch_smooth_matches_legacy() {
    assert_matches_legacy_bars(
        "ta.stoch_smooth(3, 2, 2)\n",
        "stoch_smooth(3, 2, 2)\n",
        &bars_vol(),
    );
}

#[test]
fn stoch_smooth_arity_and_length_errors() {
    assert_err_both("ta.stoch_smooth(1, 2, 3, 4)\n", "takes 0..=3");
    assert_err_both("ta.stoch_smooth(2.5)\n", "must be a positive integer");
}

// ───────────────────────────── ta.atr_stop ─────────────────────────────

#[test]
fn atr_stop_values() {
    assert_both_arrays(
        "ta.atr_stop(2, 3)\n",
        &bars(),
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
fn atr_stop_warm_up_and_zero_length() {
    let na: &[&str] = &[];
    assert_both_arrays("ta.atr_stop()\n", &bars(), &[na; 8]);
    assert_both_arrays("ta.atr_stop(2, 0)\n", &bars(), &[na; 8]);
}

#[test]
fn atr_stop_na_bar_is_na_and_does_not_advance() {
    let bars = bars_na_bar3();
    let interp = run_bars("ta.atr_stop(2, 3)\n", &bars);
    let ir = run_ir_bars("ta.atr_stop(2, 3)\n", &bars);
    assert!(
        matches!(interp[3], Value::Na),
        "bar 3 interpreter: expected na, got {:?}",
        interp[3]
    );
    assert!(
        matches!(ir[3], Value::Na),
        "bar 3 ir: expected na, got {:?}",
        ir[3]
    );
    assert_ir_agrees_bars("ta.atr_stop(2, 3)\n", &bars);
}

#[test]
fn atr_stop_matches_legacy() {
    assert_matches_legacy_bars("ta.atr_stop(2, 3)\n", "atr_stop(2, 3)\n", &bars());
}

#[test]
fn atr_stop_arity_and_length_errors() {
    assert_err_both("ta.atr_stop(1, 2, 3)\n", "takes 0..=2");
    assert_err_both("ta.atr_stop(2, 2.5)\n", "must be a positive integer");
}

// ──────────────────────── ta.double_top_bottom ────────────────────────

#[test]
fn double_top_bottom_double_top() {
    // Pivot highs 16 and 17 within 10% -> double top.
    assert_both_series(
        "ta.double_top_bottom(0.1, 1)\n",
        &bars_pivots(),
        &[
            "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "-1.0",
            "0.0", "0.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn double_top_bottom_double_bottom() {
    // Two pivot lows at 9.5 within 5% -> double bottom.
    assert_both_series(
        "ta.double_top_bottom(0.05, 1)\n",
        &bars_double_bottom(),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "1.0", "0.0"],
    );
}

#[test]
fn double_top_bottom_warm_up_and_zero_length() {
    assert_both_series("ta.double_top_bottom(0.02, 5)\n", &bars(), &["na"; 8]);
    assert_both_series("ta.double_top_bottom(0.02, 0)\n", &bars(), &["na"; 8]);
}

#[test]
fn double_top_bottom_matches_legacy() {
    assert_matches_legacy_bars(
        "ta.double_top_bottom(0.1, 1)\n",
        "double_top_bottom(0.1, 1)\n",
        &bars_pivots(),
    );
    assert_matches_legacy_bars(
        "ta.double_top_bottom(0.05, 1)\n",
        "double_top_bottom(0.05, 1)\n",
        &bars_double_bottom(),
    );
}

#[test]
fn double_top_bottom_invalid_tolerance_and_errors() {
    assert_err_both("ta.double_top_bottom(-0.1)\n", "non-negative");
    assert_err_both("ta.double_top_bottom(0.1, 1, 1)\n", "takes 0..=2");
    assert_err_both(
        "ta.double_top_bottom(0.1, 2.5)\n",
        "must be a positive integer",
    );
}

// ──────────────────────── ta.inside_bar_pattern ────────────────────────

#[test]
fn inside_bar_pattern_values() {
    assert_both_series(
        "ta.inside_bar_pattern()\n",
        &bars_inside(),
        &["na", "1.0", "0.0", "1.0"],
    );
}

#[test]
fn inside_bar_pattern_matches_legacy() {
    assert_matches_legacy_bars(
        "ta.inside_bar_pattern()\n",
        "inside_bar_pattern()\n",
        &bars_inside(),
    );
}

#[test]
fn inside_bar_pattern_arity_error() {
    assert_err_both("ta.inside_bar_pattern(1)\n", "takes 0");
}

// ───────────────────────────── ta.gap_detector ─────────────────────────────

#[test]
fn gap_detector_values() {
    assert_both_series(
        "ta.gap_detector()\n",
        &bars_gap(),
        &["na", "1.0", "0.0", "-1.0"],
    );
}

#[test]
fn gap_detector_matches_legacy() {
    assert_matches_legacy_bars("ta.gap_detector()\n", "gap_detector()\n", &bars_gap());
}

#[test]
fn gap_detector_arity_error() {
    assert_err_both("ta.gap_detector(1)\n", "takes 0");
}

// ───────────────────────────── ta.cumulative_delta ─────────────────────────────

#[test]
fn cumulative_delta_values() {
    // close vs bar midpoint: above (+100), below (-100), above (+100), equal.
    assert_both_series(
        "ta.cumulative_delta()\n",
        &bars_delta(),
        &["100.0", "0.0", "100.0", "100.0"],
    );
}

#[test]
fn cumulative_delta_matches_legacy() {
    assert_matches_legacy_bars(
        "ta.cumulative_delta()\n",
        "cumulative_delta()\n",
        &bars_delta(),
    );
}

#[test]
fn cumulative_delta_arity_error() {
    assert_err_both("ta.cumulative_delta(1)\n", "takes 0");
}

// ───────────────────────────── ta.expected_value ─────────────────────────────

#[test]
fn expected_value_values() {
    // 10*0.2 + 20*0.3 + 30*0.5 = 23.
    assert_both_series(
        "ta.expected_value(array.from(10.0, 20.0, 30.0), array.from(0.2, 0.3, 0.5))\n",
        &bars(),
        &["23.0"; 8],
    );
}

#[test]
fn expected_value_normalizes_probabilities() {
    // (10*2 + 20*3) / (2 + 3) = 16.
    assert_both_series(
        "ta.expected_value(array.from(10.0, 20.0), array.from(2.0, 3.0))\n",
        &bars(),
        &["16.0"; 8],
    );
}

#[test]
fn expected_value_zero_total_probability_is_zero() {
    assert_both_series(
        "ta.expected_value(array.from(10.0, 20.0), array.from(0.0, 0.0))\n",
        &bars(),
        &["0.0"; 8],
    );
}

#[test]
fn expected_value_scalar_inputs_are_wrapped() {
    assert_both_series("ta.expected_value(10.0, 2.0)\n", &bars(), &["10.0"; 8]);
}

#[test]
fn expected_value_mismatched_lengths_is_spanned_error() {
    assert_err_both(
        "ta.expected_value(array.from(1.0, 2.0), array.from(1.0))\n",
        "same length",
    );
}

#[test]
fn expected_value_arity_error() {
    assert_err_both("ta.expected_value(array.from(1.0))\n", "takes 2");
}

// ───────────────────────────── ta.macd_signal ─────────────────────────────

#[test]
fn macd_signal_values() {
    // fast=2, slow=3, signal=2 on closes [10,20,30,40,35,15,25,30].
    assert_both_series(
        "ta.macd_signal(close, 2, 3, 2)\n",
        &bars(),
        &[
            "na",
            "na",
            "na",
            "5.0",
            "3.333333",
            "-0.277778",
            "-0.416667",
            "0.378086",
        ],
    );
}

#[test]
fn macd_signal_warm_up_and_zero_length() {
    assert_both_series("ta.macd_signal(close, 0)\n", &bars(), &["na"; 8]);
    assert_both_series("ta.macd_signal(close, 12, 26, 0)\n", &bars(), &["na"; 8]);
}

#[test]
fn macd_signal_arity_and_length_errors() {
    assert_err_both("ta.macd_signal()\n", "takes 1..=4");
    assert_err_both("ta.macd_signal(close, 2.5)\n", "must be a positive integer");
}

// ───────────────────────────── ta.volume_momentum ─────────────────────────────

#[test]
fn volume_momentum_values() {
    // volumes [100, 100, 200, 300], length 2: 100*(200-100)/100, 100*(300-100)/100.
    assert_both_series(
        "ta.volume_momentum(2)\n",
        &bars_volume(),
        &["na", "na", "100.0", "200.0"],
    );
}

#[test]
fn volume_momentum_warm_up_and_zero_length() {
    assert_both_series("ta.volume_momentum()\n", &bars_volume(), &["na"; 4]);
    assert_both_series("ta.volume_momentum(0)\n", &bars_volume(), &["na"; 4]);
}

#[test]
fn volume_momentum_arity_and_length_errors() {
    assert_err_both("ta.volume_momentum(1, 2)\n", "takes 0..=1");
    assert_err_both("ta.volume_momentum(2.5)\n", "must be a positive integer");
}

// ───────────────────────────── ta.volume_thrust ─────────────────────────────

#[test]
fn volume_thrust_values() {
    // volume / SMA(volume, 2): 100/100, 200/150, 300/250.
    assert_both_series(
        "ta.volume_thrust(2)\n",
        &bars_volume(),
        &["na", "1.0", "1.333333", "1.2"],
    );
}

#[test]
fn volume_thrust_warm_up_and_zero_length() {
    assert_both_series("ta.volume_thrust()\n", &bars_volume(), &["na"; 4]);
    assert_both_series("ta.volume_thrust(0)\n", &bars_volume(), &["na"; 4]);
}

#[test]
fn volume_thrust_arity_and_length_errors() {
    assert_err_both("ta.volume_thrust(1, 2)\n", "takes 0..=1");
    assert_err_both("ta.volume_thrust(2.5)\n", "must be a positive integer");
}

// ───────────────────────────── state isolation ─────────────────────────────

#[test]
fn distinct_call_sites_have_independent_state() {
    assert_both_series(
        "ta.cumulative_delta() - ta.cumulative_delta()\n",
        &bars_delta(),
        &["0.0", "0.0", "0.0", "0.0"],
    );
    assert_both_series(
        "ta.zigzag(10) - ta.zigzag(10)\n",
        &bars_zigzag(),
        &[
            "na", "na", "na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0",
        ],
    );
}

#[test]
fn same_site_twice_in_one_bar_is_memoized() {
    let looped = run_bars(
        "x = 0.0\nfor i = 0 to 1\n    x := ta.cumulative_delta()\nx\n",
        &bars_delta(),
    );
    assert_series(&looped, &["100.0", "0.0", "100.0", "100.0"]);

    let ir_looped = run_ir_bars(
        "x = 0.0\nfor i = 0 to 1\n    x := ta.cumulative_delta()\nx\n",
        &bars_delta(),
    );
    assert_series(&ir_looped, &["100.0", "0.0", "100.0", "100.0"]);
}
