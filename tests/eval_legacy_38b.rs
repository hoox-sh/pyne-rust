// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators, batch 6: `bid_ask_imbalance`, `breakeven_level`,
//! `pullback_bounce_level`, `risk_reward_asymmetry`, `spread_analysis`,
//! `trailing_exit_level`, `volume_profile_high`, `volume_profile_low`,
//! `breakout_detection`, `divergence_detector`, `ema_cross_signal`,
//! `strategy_score`, `trend_confirmation_score`, `volume_weighted_momentum`,
//! `volume_thrust`, `comovement`, `crowd_sentiment`, `market_condition`,
//! `max_loss_level`, `smart_money_flow`, `voi`, `volatility_regime`.
//!
//! **Interpreter-only.** The IR lowerer has no `legacy.*` knowledge and
//! `src/ir/**` does not list these tags, so every fixture runs through
//! `eval_bars` (the VM). There is no compiled-backend comparison for these
//! names and none is claimed.
//!
//! Expected values are derived from the PYNE 0.7.6 handler formulas
//! (`technical_submodules/{advanced,strategies,economics,volume,
//! moving_averages}.py` and the `_*_inc_update` kernels in `core.py`),
//! including their hardcoded constants. Multi-value handlers return arrays in
//! the PYNE dict key order (documented per function in `src/eval/legacy.rs`).
//!
//! Fixtures:
//! - `bars()`: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//!   low = close - 1.5, open = close, volume = 1000.
//! - `bars_vol()`: close = [10, 20, 30], volume = [300, 50, 200].
//! - `bars_flat()`: close = 10 on every bar.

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

fn bars_vol() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0];
    let volumes = [300.0f64, 50.0, 200.0];
    closes
        .iter()
        .zip(volumes.iter())
        .enumerate()
        .map(|(i, (&c, &v))| Bar::new(c, c + 0.5, c - 0.5, c, v, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_flat() -> Vec<Bar> {
    (0..4)
        .map(|i| Bar::new(10.0, 10.5, 9.5, 10.0, 1000.0, (i as i64 + 1) * 1000))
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

fn assert_cell(got: &Value, want: &str, ctx: &str) {
    match want {
        "na" => assert!(matches!(got, Value::Na), "{ctx}: expected na, got {got:?}"),
        "true" => assert!(
            matches!(got, Value::Bool(true)),
            "{ctx}: expected true, got {got:?}"
        ),
        "false" => assert!(
            matches!(got, Value::Bool(false)),
            "{ctx}: expected false, got {got:?}"
        ),
        _ => match want.parse::<f64>() {
            Ok(w) => {
                let g =
                    num(got).unwrap_or_else(|| panic!("{ctx}: expected number {w}, got {got:?}"));
                assert!((g - w).abs() < 1e-6, "{ctx}: got {g}, want {w}");
            }
            Err(_) => match got {
                Value::Str(s) => assert_eq!(s.as_ref(), want, "{ctx}"),
                other => panic!("{ctx}: expected string {want}, got {other:?}"),
            },
        },
    }
}

fn assert_series(actual: &[Value], expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_cell(got, want, &format!("bar {i}"));
    }
}

/// Array-valued series: every bar must be an array of `N` cells.
fn assert_arrays<const N: usize>(actual: &[Value], expected: &[&[&str; N]]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        match got {
            Value::Array(items) => {
                let items = items.borrow();
                assert_eq!(items.len(), want.len(), "bar {i}: arity");
                for (j, (g, w)) in items.iter().zip(want.iter()).enumerate() {
                    assert_cell(g, w, &format!("bar {i} elem {j}"));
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

// ─────────────────────── bid_ask_imbalance ───────────────────────

#[test]
fn bid_ask_imbalance_values() {
    // (100 - 50) / 150 = 1/3; spread 11 - 10 = 1. Constant arguments, so every
    // bar reports the same pair.
    assert_arrays(
        &run("bid_ask_imbalance(100, 50, 10, 11)\n"),
        &[&["0.333333", "1.0"]; 8],
    );
    // Zero total size is the handler's `[0, 0]` early return.
    assert_arrays(
        &run("bid_ask_imbalance(0, 0, 10, 11)\n"),
        &[&["0.0", "0.0"]; 8],
    );
    // `bid_price <= 0` reports spread 0 even with a non-zero imbalance.
    assert_arrays(
        &run("bid_ask_imbalance(100, 50, 0, 11)\n"),
        &[&["0.333333", "0.0"]; 8],
    );
}

// ───────────────────────── breakeven_level ─────────────────────────

#[test]
fn breakeven_level_values() {
    // cost = 5 + 1 * 10 = 15; impact = 15 / 10 = 1.5; move = 1.5%.
    assert_arrays(
        &run("breakeven_level(100, 10, 5, 1, 1)\n"),
        &[&["101.5", "15.0", "1.5"]; 8],
    );
    // Short side mirrors the impact.
    assert_arrays(
        &run("breakeven_level(100, 10, 5, 1, -1)\n"),
        &[&["98.5", "15.0", "1.5"]; 8],
    );
    // quantity 0 → no per-unit impact (cost = commission + slippage * 0).
    assert_arrays(
        &run("breakeven_level(100, 0, 5, 1, 1)\n"),
        &[&["100.0", "5.0", "0.0"]; 8],
    );
}

// ────────────────────── pullback_bounce_level ──────────────────────

#[test]
fn pullback_bounce_level_values() {
    // Bar 2, lookback 3: highs [11.5, 21.5, 31.5], lows [8.5, 18.5, 28.5];
    // range 23; fib = 8.5 + 23 * 0.382 = 17.286; bounce caps at 0.95;
    // support = 23 / 31.5 * 100 = 73.015873.
    let up = run("pullback_bounce_level(high, low, close, 1, 3)\n");
    // Bar 0 has a single sample: range 3, fib 8.5 + 1.146 = 9.646.
    assert_arrays(&up[0..1], &[&["9.646", "0.76087", "26.086957"]]);
    assert_arrays(&up[2..3], &[&["17.286", "0.95", "73.015873"]]);
    // Downtrend mirrors around the swing high: 31.5 - 8.786 = 22.714.
    let down = run("pullback_bounce_level(high, low, close, -1, 3)\n");
    assert_arrays(&down[2..3], &[&["22.714", "0.95", "73.015873"]]);
    // A non-positive lookback is the handler's documented default tuple.
    assert_arrays(
        &run("pullback_bounce_level(high, low, close, 1, 0)\n"),
        &[&["100.0", "0.5", "50.0"]; 8],
    );
}

// ───────────────────── risk_reward_asymmetry ─────────────────────

#[test]
fn risk_reward_asymmetry_values() {
    // risk 5, reward 10 → rr 2, EV 2.5, kelly 0.25 → 25%.
    assert_arrays(
        &run("risk_reward_asymmetry(100, 95, 110, 0.5)\n"),
        &[&["2.0", "2.5", "25.0", "true"]; 8],
    );
    // Zero risk → rr 0 and kelly 0; EV is still positive.
    assert_arrays(
        &run("risk_reward_asymmetry(100, 100, 110, 0.5)\n"),
        &[&["0.0", "5.0", "0.0", "true"]; 8],
    );
    // reward 2, risk 5, p 0.2 → EV -3.6, kelly 0.2 - 0.8/0.4 = -1.8 → -180%.
    assert_arrays(
        &run("risk_reward_asymmetry(100, 95, 102, 0.2)\n"),
        &[&["0.4", "-3.6", "-180.0", "false"]; 8],
    );
}

// ───────────────────────── spread_analysis ─────────────────────────

#[test]
fn spread_analysis_values() {
    // Warm-up: fewer than `period` samples → the handler's default tuple.
    let flat = run("spread_analysis(close - 0.5, close + 0.5, 3)\n");
    assert_arrays(
        &flat[0..2],
        &[&["0.0", "0.0", "stable"], &["0.0", "0.0", "stable"]],
    );
    // Bar 2: spreads [1, 1, 1]; avg 1; mid 30 → 3.333333%.
    assert_arrays(&flat[2..3], &[&["1.0", "3.333333", "stable"]]);
    // Widening spreads: n = 1, 1.2, 1.4 → spreads 2, 2.4, 2.8; avg 2.4,
    // mid 30 → 8.0%, last (2.8) > first (2) * 1.1 → increasing.
    let widening = run("n = 1 + bar_index * 0.2\nspread_analysis(close - n, close + n, 3)\n");
    assert_arrays(&widening[2..3], &[&["2.4", "8.0", "increasing"]]);
    // Tightening spreads: 6, 5, 4 → last 4 < 6 * 0.9 → decreasing.
    let tightening = run("n = 3 - bar_index * 0.5\nspread_analysis(close - n, close + n, 3)\n");
    assert_arrays(&tightening[2..3], &[&["5.0", "16.666667", "decreasing"]]);
    // A flat tape (bid == ask) has no valid spread.
    assert_arrays(
        &run("spread_analysis(close, close, 2)\n"),
        &[&["0.0", "0.0", "stable"]; 8],
    );
}

// ─────────────────────── trailing_exit_level ───────────────────────

#[test]
fn trailing_exit_level_values() {
    // In profit: stop = max(100 * 1.001, 105 - 10) = 100.1; +5 protected.
    assert_arrays(
        &run("trailing_exit_level(100, 105, 10, 1, 1.5)\n"),
        &[&["100.1", "5.0", "0.5"]; 8],
    );
    // Out of profit: stop = current + atr * mult = 105, nothing protected.
    assert_arrays(
        &run("trailing_exit_level(100, 95, 10, 1, 1.5)\n"),
        &[&["105.0", "0.0", "0.5"]; 8],
    );
    // atr 0 → the stop is the current price and risk/reward is 0.
    assert_arrays(
        &run("trailing_exit_level(100, 105, 0, 1, 1)\n"),
        &[&["105.0", "5.0", "0.0"]; 8],
    );
}

// ────────────────────── volume_profile_high ──────────────────────

#[test]
fn volume_profile_high_values() {
    // Volumes [300, 50, 200]: the 300 print sits at close 10, so the POC is
    // 10 on every bar (strictly-greater comparison, first max wins).
    assert_series(
        &run_bars("volume_profile_high(close, volume)\n", &bars_vol()),
        &["10.0", "10.0", "10.0"],
    );
    // Array arguments are used as the whole history (no call-site ring).
    assert_series(
        &run("volume_profile_high(array.from(10, 20, 30), array.from(100, 300, 200))\n"),
        &["20.0"; 8],
    );
    // Unequal lengths are the handler's 0.0 early return.
    assert_series(
        &run("volume_profile_high(array.from(10, 20), array.from(100))\n"),
        &["0.0"; 8],
    );
}

// ────────────────────── volume_profile_low ──────────────────────

#[test]
fn volume_profile_low_values() {
    // period 3, levels 2 on [10, 20, 30] with volumes [300, 50, 200]:
    // bucket 0 (10..20) = 300, bucket 1 (20..30] = 50 + 200 = 250 → LVN 20.
    assert_series(
        &run_bars("volume_profile_low(close, volume, 3, 2)\n", &bars_vol()),
        &["10.0", "20.0", "20.0"],
    );
    // Warm-up reports the last close, not a bucket edge.
    assert_series(
        &run_bars("volume_profile_low(close, volume, 4, 2)\n", &bars_vol()),
        &["10.0", "20.0", "30.0"],
    );
    // A flat window returns the min price.
    assert_series(
        &run_bars("volume_profile_low(close, volume, 2, 3)\n", &bars_flat()),
        &["10.0"; 4],
    );
}

// ─────────────────────── breakout_detection ───────────────────────

#[test]
fn breakout_detection_values() {
    assert_arrays(
        &run("breakout_detection(105, 100, 90)\n"),
        &[&["true", "resistance", "5.0"]; 8],
    );
    // (90 - 85) / 90 * 100 = 5.555556.
    assert_arrays(
        &run("breakout_detection(85, 100, 90)\n"),
        &[&["true", "support", "5.555556"]; 8],
    );
    assert_arrays(
        &run("breakout_detection(95, 100, 90)\n"),
        &[&["false", "none", "0.0"]; 8],
    );
    // Non-positive resistance yields strength 0, not a division error.
    assert_arrays(
        &run("breakout_detection(5, 0, -1)\n"),
        &[&["true", "resistance", "0.0"]; 8],
    );
}

// ─────────────────────── divergence_detector ───────────────────────

#[test]
fn divergence_detector_values() {
    // Price up, indicator down → bearish; strength |(-30) - (-10)| / 100.
    let bearish = run("divergence_detector(close, -close, 3)\n");
    assert_arrays(&bearish[2..3], &[&["false", "true", "0.2"]]);
    // Fewer than `lookback` samples → the neutral tuple.
    assert_arrays(&bearish[0..1], &[&["false", "false", "0.0"]]);
    // Price down, indicator up → bullish.
    let bullish = run("divergence_detector(-close, close, 3)\n");
    assert_arrays(&bullish[2..3], &[&["true", "false", "0.2"]]);
    // Array arguments: 30 → 10 while 1 → 3.
    assert_arrays(
        &run("divergence_detector(array.from(30, 20, 10), array.from(1, 2, 3), 3)\n")[0..1],
        &[&["true", "false", "0.02"]],
    );
}

// ─────────────────────── ema_cross_signal ───────────────────────

#[test]
fn ema_cross_signal_values() {
    // slow = 25: diffs -15, -5, 5, 15, 10, -10, 0, 5.
    let out = run("ema_cross_signal(close, 25, 0)\n");
    assert_arrays(
        &out[0..2],
        &[&["neutral", "0.0", "0"], &["neutral", "5.0", "-1"]],
    );
    // -5 → 5 crosses above zero → buy.
    assert_arrays(&out[2..3], &[&["buy", "5.0", "1"]]);
    assert_arrays(&out[3..4], &[&["neutral", "15.0", "1"]]);
    // 10 → -10 crosses below zero → sell.
    assert_arrays(&out[5..6], &[&["sell", "10.0", "-1"]]);
    // 0 → 5 crosses above zero again → buy.
    assert_arrays(&out[7..8], &[&["buy", "5.0", "1"]]);
    // A threshold above the cross strength suppresses the signal.
    let filtered = run("ema_cross_signal(close, 25, 6)\n");
    assert_arrays(&filtered[2..3], &[&["neutral", "5.0", "1"]]);
}

// ─────────────────────── strategy_score ───────────────────────

#[test]
fn strategy_score_values() {
    // (60-50)/50*25 = 5; clamp(0.2*50) = 10; +25; (70-50)/50*25 = 10 → 50.
    assert_series(&run("strategy_score(60, 0.2, true, 70)\n"), &["50.0"; 8]);
    // No cross → -25; neutral rsi/trend contribute nothing.
    assert_series(&run("strategy_score(50, 0, false, 50)\n"), &["-25.0"; 8]);
    // A non-bool third argument counts as false (PYNE `isinstance(bool)`).
    assert_series(&run("strategy_score(50, 0, 1, 50)\n"), &["-25.0"; 8]);
}

// ─────────────────── trend_confirmation_score ───────────────────

#[test]
fn trend_confirmation_score_values() {
    // 20*0.25 + 75*0.3 + 50*0.25 + 40*0.15 + 20 = 66.
    assert_series(
        &run("trend_confirmation_score(1, 0.5, 1, 70, 0.6, 0)\n"),
        &["66.0"; 8],
    );
    // All-na defaults (0 / 0 / 1 / 50 / 0) score 33.5.
    assert_series(
        &run("trend_confirmation_score(na, na, na, na, na, 0)\n"),
        &["33.5"; 8],
    );
    // The score is clamped to 100.
    assert_series(
        &run("trend_confirmation_score(10, 5, 5, 100, 1, 0)\n"),
        &["100.0"; 8],
    );
}

// ──────────────── volume_weighted_momentum ────────────────

#[test]
fn volume_weighted_momentum_values() {
    // n = 2: one bar of warm-up (the volume ring needs two samples), then
    // Δprice * volume / Σvolume over the last two deltas. closes
    // 10,20,30,40,35,15,25,30 → deltas +10,+10,+10,-5,-20,+10,+5.
    assert_series(
        &run("volume_weighted_momentum(close, volume, 2)\n"),
        &["na", "10.0", "10.0", "10.0", "2.5", "-12.5", "-5.0", "7.5"],
    );
    // length 1 is the last delta: bar 0 has no previous price → 0.0, then
    // Δclose (the volume cancels in the ratio).
    assert_series(
        &run("volume_weighted_momentum(close, volume, 1)\n"),
        &[
            "0.0", "10.0", "10.0", "10.0", "-5.0", "-20.0", "10.0", "5.0",
        ],
    );
    // Zero volume sums to 0.0 (the handler's guard), after the same warm-up.
    assert_series(
        &run("volume_weighted_momentum(close, 0, 2)\n"),
        &["na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

// ─────────────────────── volume_thrust ───────────────────────

#[test]
fn volume_thrust_values() {
    // A bool result over series arguments is stored as a 0/1 series by the
    // engine's `maybe_wrap_series` (same as `ta.crossover`), so the per-bar
    // values read 1.0/0.0.
    //
    // Volume 1000 > 500 * 1.3 and every close moves > 1% (the first bar uses
    // PYNE's 100.0 placeholder previous close).
    assert_series(
        &run("volume_thrust(close, volume, 500, 0.3)\n"),
        &["1.0"; 8],
    );
    // No volume spike → false everywhere.
    assert_series(
        &run("volume_thrust(close, volume, 1000, 0.3)\n"),
        &["0.0"; 8],
    );
    // Flat tape: the placeholder first bar still moves 90%, the rest do not.
    assert_series(
        &run_bars("volume_thrust(close, volume, 500, 0.3)\n", &bars_flat()),
        &["1.0", "0.0", "0.0", "0.0"],
    );
    // Scalar arguments keep the raw bool.
    assert_series(&run("volume_thrust(1, 2, 3, 4)\n"), &["false"; 8]);
    // The bare name is PYNE's 4-argument spike predicate, not the 1-argument
    // `ta.volume_thrust` ratio.
    assert_span(&run_err("volume_thrust(2)\n"), "takes 4");
    assert_series(
        &run("ta.volume_thrust(2)\n"),
        &["na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
}

// ─────────────────────── ta-backed aliases ───────────────────────

#[test]
fn comovement_values() {
    // close and high move together → 100% at bar 2.
    assert_series(
        &run("comovement(close, high, 3)\n"),
        &[
            "na", "na", "100.0", "100.0", "100.0", "100.0", "100.0", "100.0",
        ],
    );
    // Inverted high → no bar agrees.
    assert_series(
        &run("comovement(close, -high, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn crowd_sentiment_values() {
    assert_series(&run("crowd_sentiment(0.5, 0.5, 0.5)\n"), &["50.0"; 8]);
    assert_series(&run("crowd_sentiment(0.6, 0.8, 1.0)\n"), &["80.0"; 8]);
    // Clamped to 100.
    assert_series(&run("crowd_sentiment(2, 2, 2)\n"), &["100.0"; 8]);
}

#[test]
fn market_condition_values() {
    // atr 1: stdev(10, 20, 30) = 8.164966 > 1 * 1.5 → volatile.
    assert_series(
        &run("market_condition(close, 1.0, 3, 3)\n"),
        &[
            "ranging", "ranging", "volatile", "volatile", "volatile", "volatile", "volatile",
            "volatile",
        ],
    );
    // atr 100 keeps the classifier in the trend branches.
    let trending = run("market_condition(close, 100.0, 3, 3)\n");
    assert_cell(&trending[2], "trending_up", "bar 2");
    assert_cell(&trending[5], "trending_down", "bar 5");
}

#[test]
fn max_loss_level_values() {
    // 10000 * 1% = 100 risk over 100 shares → stop 99.
    assert_series(&run("max_loss_level(100, 10000, 1)\n"), &["99.0"; 8]);
    // entry 0 has no shares → 0.
    assert_series(&run("max_loss_level(0, 10000, 1)\n"), &["0.0"; 8]);
}

#[test]
fn smart_money_flow_values() {
    // volume / 5000 capped at 1 → ±0.8.
    assert_series(&run("smart_money_flow(1, 5000, 5, 10)\n"), &["0.8"; 8]);
    assert_series(&run("smart_money_flow(-1, 5000, 10, 5)\n"), &["-0.8"; 8]);
    // volume 1000 → 0.2 * 0.8 = 0.16.
    assert_series(&run("smart_money_flow(1, 1000, 5, 10)\n"), &["0.16"; 8]);
    // Disagreeing price/time → 0.
    assert_series(&run("smart_money_flow(1, 5000, 10, 5)\n"), &["0.0"; 8]);
}

#[test]
fn voi_values() {
    assert_series(&run("voi(300, 100)\n"), &["0.5"; 8]);
    assert_series(&run("voi(100, 300)\n"), &["-0.5"; 8]);
    assert_series(&run("voi(0, 0)\n"), &["0.0"; 8]);
}

#[test]
fn volatility_regime_values() {
    // atr samples close/10 = 1, 2, 3: 3 > mean 2 * 1.3 → high.
    let out = run("volatility_regime(close / 10, 3)\n");
    assert_series(&out[0..2], &["medium", "medium"]);
    assert_cell(&out[2], "high", "bar 2");
    // [3, 4, 3.5] averages 3.5 → medium.
    assert_cell(&out[4], "medium", "bar 4");
}

// ─────────────────────────── spans ───────────────────────────

#[test]
fn batch6_arity_errors_carry_spans() {
    assert_span(&run_err("bid_ask_imbalance(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("breakeven_level(1, 2, 3, 4, 5, 6)\n"), "takes 5");
    assert_span(
        &run_err("pullback_bounce_level(1, 2, 3, 4, 5, 6)\n"),
        "takes 5",
    );
    assert_span(&run_err("risk_reward_asymmetry(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("spread_analysis(1, 2)\n"), "takes 3");
    assert_span(&run_err("trailing_exit_level(1, 2, 3, 4)\n"), "takes 5");
    assert_span(&run_err("volume_profile_high(1)\n"), "takes 2");
    assert_span(&run_err("volume_profile_low(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("breakout_detection(1, 2)\n"), "takes 3");
    assert_span(
        &run_err("divergence_detector(1, 2, 2.5)\n"),
        "must be an integer",
    );
    assert_span(&run_err("ema_cross_signal(1, 2)\n"), "takes 3");
    assert_span(&run_err("strategy_score(1, 2, 3)\n"), "takes 4");
    assert_span(
        &run_err("trend_confirmation_score(1, 2, 3, 4, 5)\n"),
        "takes 6",
    );
    assert_span(&run_err("volume_weighted_momentum(1, 2)\n"), "takes 3");
    assert_span(&run_err("volume_thrust(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("comovement(1, 2)\n"), "takes 3");
    assert_span(&run_err("crowd_sentiment(1, 2)\n"), "takes 3");
    assert_span(&run_err("market_condition(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("max_loss_level(1, 2)\n"), "takes 3");
    assert_span(&run_err("smart_money_flow(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("voi(1)\n"), "takes 2");
    assert_span(&run_err("volatility_regime(1)\n"), "takes 2");
}

#[test]
fn batch6_zero_periods_are_na_not_errors() {
    // A non-positive length is the handler's neutral/na result, not a span
    // error.
    assert_series(
        &run("volume_weighted_momentum(close, volume, 0)\n"),
        &["na"; 8],
    );
    assert_arrays(
        &run("divergence_detector(close, -close, 0)\n"),
        &[&["false", "false", "0.0"]; 8],
    );
}
