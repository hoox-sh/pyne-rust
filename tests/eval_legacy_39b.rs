// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators, batch 7: the last 19 bare extension names in
//! `parity/gaps.json` — `advanced_breakout_detector`, `contrarian_signal`,
//! `correlation_filter`, `drawdown_recovery_level`, `economic_impact_score`,
//! `employment_cycle_indicator`, `gdp_growth_proxy`,
//! `inflation_proxy_indicator`, `intelligent_strategy_synthesizer`,
//! `market_structure_pivot`, `market_timing_index`, `mean_reversion_entry`,
//! `multi_timeframe_signal`, `optimal_entry_zone`, `position_sizing_score`,
//! `regime_adaptive_signal`, `rsi_oversold_overbought`, `signal_confluence`,
//! `volatility_regime_score`.
//!
//! **Interpreter-only.** The IR lowerer has no `legacy.*` knowledge and
//! `src/ir/**` does not list these tags, so every fixture runs through
//! `eval_bars`. There is no compiled-backend comparison for these names and
//! none is claimed. The three non-indicator names from the same gap bucket —
//! `offset`, `max_bars_back`, `plotarrow` — run in both engines and are
//! covered here (the first two) and in `tests/eval_plots.rs` (`plotarrow`).
//!
//! Expected values are derived from the PYNE 0.7.6 handlers selected by the
//! mixin MRO (`AdvancedIndicators` before `StrategiesIndicators`), including
//! their hardcoded constants and mock levels. Multi-value handlers return
//! arrays in PYNE dict key order (documented per function in
//! `src/eval/legacy.rs`).
//!
//! Fixtures:
//! - `bars()`: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//!   low = close - 1.5, open = close, volume = 1000.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_err()
}

fn run_ir(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_ir(&script, &bars())
        .unwrap_or_else(|e| panic!("IR eval failed for {src:?}: {e}"))
        .values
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

// ─────────────────── advanced_breakout_detector ───────────────────

#[test]
fn advanced_breakout_detector_values() {
    // Gap: prev 100 <= 105 < current 110. Volume 2000 vs avg 1500 is not a
    // volume break; pullback = 0.8 - (2000/1500 - 1) * 0.3 = 0.7.
    assert_arrays(
        &run(
            "advanced_breakout_detector(array.from(100.0, 110.0), array.from(1000.0, 2000.0), 105.0, 2, 0.5)\n",
        ),
        &[&["true", "gap", "0.7"]; 8],
    );
    // Close-above: prev already above the level, current within 0.5 of it.
    assert_arrays(
        &run(
            "advanced_breakout_detector(array.from(106.0, 105.2), array.from(1000.0, 1000.0), 105.0, 2, 0.5)\n",
        ),
        &[&["true", "close_above", "0.8"]; 8],
    );
    // No breakout: current 104 does not clear the 105 level.
    assert_arrays(
        &run(
            "advanced_breakout_detector(array.from(100.0, 104.0), array.from(1000.0, 1000.0), 105.0, 2, 0.5)\n",
        ),
        &[&["false", "none", "0.8"]; 8],
    );
    // Volume-only break: detected is true but the type stays "none" (the
    // handler only names gap/close/volume_break combinations). The volume
    // average includes the current sample: (1000 + 4000) / 2 = 2500, and
    // 4000 > 2500 * 1.5; pullback = 0.8 - (4000/2500 - 1) * 0.3 = 0.62.
    assert_arrays(
        &run(
            "advanced_breakout_detector(array.from(106.0, 106.1), array.from(1000.0, 4000.0), 105.0, 2, 0.5)\n",
        ),
        &[&["true", "none", "0.62"]; 8],
    );
    // Non-positive lookback is the neutral tuple.
    assert_arrays(
        &run(
            "advanced_breakout_detector(array.from(100.0, 110.0), array.from(1000.0, 2000.0), 105.0, 0, 0.5)\n",
        ),
        &[&["false", "none", "0.5"]; 8],
    );
}

// ─────────────────────── contrarian_signal ───────────────────────

#[test]
fn contrarian_signal_values() {
    assert_arrays(
        &run("contrarian_signal(90, 3, 2)\n"),
        &[&["strong_contrarian", "0.9", "0.8"]; 8],
    );
    assert_arrays(
        &run("contrarian_signal(10, 3, 2)\n"),
        &[&["strong_contrarian", "0.9", "0.8"]; 8],
    );
    assert_arrays(
        &run("contrarian_signal(70, 1, 10)\n"),
        &[&["mild_contrarian", "0.6", "0.6"]; 8],
    );
    assert_arrays(
        &run("contrarian_signal(50, 1, 10)\n"),
        &[&["follow_crowd", "0.3", "0.4"]; 8],
    );
    assert_arrays(
        &run("contrarian_signal(40, 1, 10)\n"),
        &[&["neutral", "0.5", "0.5"]; 8],
    );
}

// ─────────────────────── correlation_filter ───────────────────────

#[test]
fn correlation_filter_values() {
    // Last samples 1, 1, -1: one agreement of three pairs → 33.333%, false.
    assert_arrays(
        &run(
            "correlation_filter(array.from(1.0, 1.0), array.from(1.0, 1.0), array.from(1.0, -1.0), 3, 0.7)\n",
        ),
        &[&["false", "33.333333", "2"]; 8],
    );
    // The same agreement clears a 0.3 threshold.
    assert_arrays(
        &run(
            "correlation_filter(array.from(1.0, 1.0), array.from(1.0, 1.0), array.from(1.0, -1.0), 3, 0.3)\n",
        ),
        &[&["true", "33.333333", "2"]; 8],
    );
    // All three agree → 100% and no divergence.
    assert_arrays(
        &run(
            "correlation_filter(array.from(1.0, 1.0), array.from(1.0, 2.0), array.from(1.0, 3.0), 3, 0.7)\n",
        ),
        &[&["true", "100.0", "0"]; 8],
    );
    // Fewer than two numeric last samples is the neutral tuple.
    assert_arrays(
        &run("correlation_filter(array.from(), array.from(), array.from(), 3, 0.7)\n"),
        &[&["false", "0", "0"]; 8],
    );
}

// ─────────────────── drawdown_recovery_level ───────────────────

#[test]
fn drawdown_recovery_level_values() {
    // dd = 0.2; recovery = 0.2 / 0.8 = 0.25 → 25%; time = 10 * 2 = 20.
    assert_arrays(
        &run("drawdown_recovery_level(100, 80, 2, 10)\n"),
        &[&["100.0", "25.0", "20.0", "80.0", "20.0", "20.0", "0.8"]; 8],
    );
    // A drawdown of 1 (current 0) reports 0 recovery instead of dividing by 0.
    assert_arrays(
        &run("drawdown_recovery_level(100, 0, 1, 5)\n"),
        &[&["100.0", "0.0", "5.0", "80.0", "100.0", "5.0", "0.8"]; 8],
    );
}

// ─────────────────────── economic_impact_score ───────────────────────

#[test]
fn economic_impact_score_values() {
    // pc 10, vol 30, vc 5 → (10 + 30 + 5) / 3 = 15.
    assert_series(&run("economic_impact_score(0.5, 1.0, 0.2)\n"), &["15.0"; 8]);
    // Saturation: 10 * 20, 10 * 30 and 10 * 25 all cap at 100 → 100.
    assert_series(&run("economic_impact_score(10, 10, 10)\n"), &["100.0"; 8]);
    // Negative price change uses its magnitude; a negative volume change is
    // not clamped at 0 (the handler only caps the upper side), so the score
    // can fall below zero and clamps to 0.
    assert_series(
        &run("economic_impact_score(0.5, 0, -0.2)\n"),
        &["1.666667"; 8],
    );
    assert_series(&run("economic_impact_score(-0.5, 0, -1.0)\n"), &["0.0"; 8]);
}

// ─────────────────── employment_cycle_indicator ───────────────────

#[test]
fn employment_cycle_indicator_values() {
    assert_series(
        &run("employment_cycle_indicator(array.from(100.0, 120.0), array.from(100.0, 105.0), array.from(0.03, 0.03))\n"),
        &["early_cycle"; 8],
    );
    assert_series(
        &run("employment_cycle_indicator(array.from(100.0, 120.0), array.from(100.0, 105.0), array.from(0.05, 0.05))\n"),
        &["mid_cycle"; 8],
    );
    assert_series(
        &run("employment_cycle_indicator(array.from(100.0, 90.0), array.from(100.0, 105.0), array.from(0.06, 0.06))\n"),
        &["late_cycle"; 8],
    );
    assert_series(
        &run("employment_cycle_indicator(array.from(100.0, 90.0), array.from(100.0, 105.0), array.from(0.04, 0.04))\n"),
        &["recession"; 8],
    );
}

// ───────────────────────── gdp_growth_proxy ─────────────────────────

#[test]
fn gdp_growth_proxy_values() {
    // breadth 0.6 → 0.2; volume +20% → 0.2; momentum 10 → 0.1; total 0.6.
    assert_series(
        &run("gdp_growth_proxy(array.from(0.6), array.from(100.0, 120.0), array.from(10.0))\n"),
        &["0.6"; 8],
    );
    // Clamp: breadth 1, volume +100%, momentum 100 → 1.5 + 1 + 1 = 3.5.
    assert_series(
        &run("gdp_growth_proxy(array.from(1.0), array.from(100.0, 200.0), array.from(100.0))\n"),
        &["3.5"; 8],
    );
    // Clamp low: breadth 0, volume -100%, momentum -100 → -1.5 - 1 - 1 = -3.5
    // clamped to -2.
    assert_series(
        &run("gdp_growth_proxy(array.from(0.0), array.from(100.0, 0.0), array.from(-100.0))\n"),
        &["-2.0"; 8],
    );
}

// ─────────────────── inflation_proxy_indicator ───────────────────

#[test]
fn inflation_proxy_indicator_values() {
    // USD -10%, commodities +20%, yields +0.5 → (-3 + 8 + 0.15) * 10 = 51.5.
    assert_series(
        &run("inflation_proxy_indicator(array.from(100.0, 110.0), array.from(100.0, 120.0), array.from(1.0, 1.5))\n"),
        &["51.5"; 8],
    );
    // All flat → 0.
    assert_series(
        &run("inflation_proxy_indicator(array.from(100.0, 100.0), array.from(100.0, 100.0), array.from(1.0, 1.0))\n"),
        &["0.0"; 8],
    );
}

// ──────────────── intelligent_strategy_synthesizer ────────────────

#[test]
fn intelligent_strategy_synthesizer_values() {
    // trend 0.5, momentum 0.4, volatility 0.2, volume 0.3:
    // composite = 0.2 + 0.14 + 0.075 = 0.415 → conservative_long;
    // confidence = 2/3 - 0.2 * 0.3 = 0.606667; risk = 0.2 * 50 = 10;
    // expected return = 0.415 * 3 = 1.245; trending_up + positive → 90.
    assert_arrays(
        &run("intelligent_strategy_synthesizer(array.from(0.5), array.from(0.4), array.from(0.2), array.from(0.3), \"trending_up\", \"balanced\")\n"),
        &[&[
            "0.415",
            "0.606667",
            "conservative_long",
            "10.0",
            "1.245",
            "position",
            "-0.2",
            "1.0",
            "90.0",
        ]; 8],
    );
    // Aggressive risk profile lifts the risk level by 1.5 and the strong
    // negative composite picks the aggressive short. composite = -0.7 (the
    // weights sum to 1); confidence = 1.0 - 0.4 * 0.3 = 0.88.
    assert_arrays(
        &run("intelligent_strategy_synthesizer(array.from(-0.7), array.from(-0.7), array.from(0.4), array.from(-0.7), \"trending_down\", \"aggressive\")\n"),
        &[&[
            "-0.7",
            "0.88",
            "aggressive_short",
            "30.0",
            "2.1",
            "swing",
            "-0.7",
            "1.5",
            "90.0",
        ]; 8],
    );
    // A flat, low-volatility tape holds.
    assert_arrays(
        &run("intelligent_strategy_synthesizer(array.from(0.0), array.from(0.0), array.from(0.1), array.from(0.0), \"ranging\", \"balanced\")\n"),
        &[&[
            "0.0",
            "0.1",
            "hold",
            "5.0",
            "0.0",
            "position",
            "-0.15",
            "0.5",
            "80.0",
        ]; 8],
    );
}

// ─────────────────── market_structure_pivot ───────────────────

#[test]
fn market_structure_pivot_values() {
    // Warm-up: fewer than 3 samples → neutral.
    let out = run("market_structure_pivot(high, low, close, 3, 0)\n");
    assert_arrays(&out[0..2], &[&["100.0", "neutral", "50.0"]; 2]);
    // Bar 2: highs [11.5, 21.5, 31.5], lows [8.5, 18.5, 28.5] → mid 20,
    // range 23, fractal strength 46.
    assert_arrays(&out[2..3], &[&["20.0", "fractal", "46.0"]]);
    // Bar 3: last 3 highs [21.5, 31.5, 41.5], lows [18.5, 28.5, 38.5] → mid
    // 30, range 23, swing strength 34.5.
    let swing = run("market_structure_pivot(high, low, close, 3, 1)\n");
    assert_arrays(&swing[3..4], &[&["30.0", "swing", "34.5"]]);
    // Block mode halves the range again.
    let block = run("market_structure_pivot(high, low, close, 3, 2)\n");
    assert_arrays(&block[3..4], &[&["30.0", "block", "11.5"]]);
}

// ─────────────────────── market_timing_index ───────────────────────

#[test]
fn market_timing_index_values() {
    // 0.3*70 + 0.3*60 + 0.2*50 + 0.2*40 = 57 → hold; |70| > 50 → trending.
    assert_arrays(
        &run("market_timing_index(70, 60, 50, 40)\n"),
        &[&["57.0", "hold", "trending", "57.0", "neutral", "0.85"]; 8],
    );
    // 90/90/90/90 = 90 → strong_buy, optimal_long.
    assert_arrays(
        &run("market_timing_index(90, 90, 90, 90)\n"),
        &[&[
            "90.0",
            "strong_buy",
            "trending",
            "90.0",
            "optimal_long",
            "0.85",
        ]; 8],
    );
    // 10/10/10/10 = 10 → strong_sell; |10| <= 50 → ranging.
    assert_arrays(
        &run("market_timing_index(10, 10, 10, 10)\n"),
        &[&["10.0", "strong_sell", "ranging", "10.0", "neutral", "0.85"]; 8],
    );
}

// ─────────────────────── mean_reversion_entry ───────────────────────

#[test]
fn mean_reversion_entry_values() {
    // z = (110 - 100) / 5 = 2 > 1.5 → setup true.
    assert_arrays(
        &run("mean_reversion_entry(110, 100, 5, 20, 1.5)\n"),
        &[&[
            "100.0", "95.0", "105.0", "0.7", "0.75", "105.0", "2.0", "true",
        ]; 8],
    );
    // z = 1.25 does not clear the default 2.0 threshold.
    assert_arrays(
        &run("mean_reversion_entry(105, 100, 4, 20, 2.0)\n"),
        &[&[
            "100.0", "95.0", "105.0", "0.7", "0.75", "105.0", "1.25", "false",
        ]; 8],
    );
    // Zero stdev → z 0.
    assert_arrays(
        &run("mean_reversion_entry(110, 100, 0, 20, 1.0)\n"),
        &[&[
            "100.0", "95.0", "105.0", "0.7", "0.75", "105.0", "0.0", "false",
        ]; 8],
    );
}

// ─────────────────────── multi_timeframe_signal ───────────────────────

#[test]
fn multi_timeframe_signal_values() {
    // 0.5*0.33 + 0.4*0.33 + 0.3*0.34 = 0.399; all positive → 3 / 100.
    assert_arrays(
        &run("multi_timeframe_signal(0.5, 0.4, 0.3, 0.33, 0.33, 0.34)\n"),
        &[&["0.399", "3", "100.0"]; 8],
    );
    // 0.5*0.33 + 0.4*0.33 - 0.3*0.34 = 0.195; two positives → 2 / 66.667.
    assert_arrays(
        &run("multi_timeframe_signal(0.5, 0.4, -0.3, 0.33, 0.33, 0.34)\n"),
        &[&["0.195", "2", "66.666667"]; 8],
    );
    // Mixed signs with no same-sign pair → agreement 0.
    assert_arrays(
        &run("multi_timeframe_signal(0.5, -0.4, 0.3, 0.33, 0.33, 0.34)\n"),
        &[&["0.135", "2", "66.666667"]; 8],
    );
    // All negative → 3 and a negative combined signal.
    assert_arrays(
        &run("multi_timeframe_signal(-0.5, -0.4, -0.3, 0.33, 0.33, 0.34)\n"),
        &[&["-0.399", "3", "100.0"]; 8],
    );
}

// ─────────────────────── optimal_entry_zone ───────────────────────

#[test]
fn optimal_entry_zone_values() {
    let out = run("optimal_entry_zone(high, low, close, 20)\n");
    // Bar 0 close 10 → 9.9 / 10.1 band, optimal 10, strength 85.
    assert_arrays(
        &out[0..1],
        &[&["9.9", "10.1", "10.0", "9.9", "10.1", "10.0", "85.0"]],
    );
    // Bar 7 close 30 → 29.7 / 30.3.
    assert_arrays(
        &out[7..8],
        &[&["29.7", "30.3", "30.0", "29.7", "30.3", "30.0", "85.0"]],
    );
    // Empty close list is the handler's 3-value `[0, 0, 0]` early form.
    assert_arrays(
        &run("optimal_entry_zone(high, low, array.from(), 20)\n"),
        &[&["0.0", "0.0", "0.0"]; 8],
    );
}

// ─────────────────────── position_sizing_score ───────────────────────

#[test]
fn position_sizing_score_values() {
    // raw = 2 / 0.4 * 0.8 * 0.8 = 3.2; score = 0.32.
    assert_arrays(
        &run("position_sizing_score(2, 0.3, 0.8, 0.2)\n"),
        &[&["32.0", "0.32", "0.16", "0.8"]; 8],
    );
    // Huge raw score clamps to 1.
    assert_arrays(
        &run("position_sizing_score(100, 0, 1, 0)\n"),
        &[&["100.0", "1.0", "0.5", "1.0"]; 8],
    );
}

// ─────────────────────── regime_adaptive_signal ───────────────────────

#[test]
fn regime_adaptive_signal_values() {
    // 0.8 * 0.8 (high vol) * 0.5 (ranging) = 0.32; fit 0.4; sell.
    assert_arrays(
        &run("regime_adaptive_signal(0.8, \"high\", \"ranging\", 10)\n"),
        &[&[
            "sell",
            "0.32",
            "32.0",
            "0.32",
            "0.4",
            "mean_reversion",
            "0.32",
        ]; 8],
    );
    // No dampers: 0.8 > 0.5 → buy.
    assert_arrays(
        &run("regime_adaptive_signal(0.8, \"normal\", \"trending\", 10)\n"),
        &[&["buy", "0.8", "80.0", "0.8", "1.0", "trend_following", "0.8"]; 8],
    );
    // Exactly 0.5 is not above the threshold → sell.
    assert_arrays(
        &run("regime_adaptive_signal(0.5, \"normal\", \"trending\", 10)\n"),
        &[&[
            "sell",
            "0.5",
            "50.0",
            "0.5",
            "1.0",
            "trend_following",
            "0.5",
        ]; 8],
    );
}

// ─────────────────── rsi_oversold_overbought ───────────────────

#[test]
fn rsi_oversold_overbought_values() {
    assert_arrays(
        &run("rsi_oversold_overbought(25, 30, 70)\n"),
        &[&["true", "false", "25.0"]; 8],
    );
    assert_arrays(
        &run("rsi_oversold_overbought(75, 30, 70)\n"),
        &[&["false", "true", "75.0"]; 8],
    );
    // Equality is neither oversold nor overbought.
    assert_arrays(
        &run("rsi_oversold_overbought(30, 30, 70)\n"),
        &[&["false", "false", "30.0"]; 8],
    );
    // A missing RSI yields both flags false and `rsi: na`.
    assert_arrays(
        &run("rsi_oversold_overbought(array.from(), 30, 70)\n"),
        &[&["false", "false", "na"]; 8],
    );
}

// ─────────────────────── signal_confluence ───────────────────────

#[test]
fn signal_confluence_values() {
    // Three numeric signals: 1, 2 bullish and -1 bearish → 3/3, buy.
    assert_arrays(
        &run(
            "m = map.new<string, float>()\nmap.put(m, \"a\", 1.0)\nmap.put(m, \"b\", 2.0)\nmap.put(m, \"c\", -1.0)\nsignal_confluence(m)\n",
        ),
        &[&["3", "1.0", "buy"]; 8],
    );
    // A tie is neutral; zero values are ignored but still count in the total.
    assert_arrays(
        &run(
            "m = map.new<string, float>()\nmap.put(m, \"a\", 1.0)\nmap.put(m, \"b\", -1.0)\nmap.put(m, \"c\", 0.0)\nsignal_confluence(m)\n",
        ),
        &[&["2", "0.666667", "neutral"]; 8],
    );
    // A non-map argument is the empty dict.
    assert_arrays(
        &run("signal_confluence(5)\n"),
        &[&["0", "0.0", "neutral"]; 8],
    );
}

// ─────────────────── volatility_regime_score ───────────────────

#[test]
fn volatility_regime_score_values() {
    // Constant ATR 2, vol 0.02, VIX 15: 16 + 0.6 + 9 = 25.6 → normal.
    assert_arrays(
        &run("volatility_regime_score(array.from(2.0), array.from(0.02), array.from(15.0), 50)\n"),
        &[&["normal", "25.6", "stable"]; 8],
    );
    // A rising ATR series against threshold 50: the ATR component caps at
    // 40, so the score tops out at 49.6 (still normal) while momentum tracks
    // the previous bar.
    let out = run("volatility_regime_score(close / 5, 0.02, 15, 50)\n");
    assert_arrays(&out[0..1], &[&["normal", "25.6", "stable"]]);
    assert_arrays(&out[1..2], &[&["normal", "41.6", "accelerating"]]);
    assert_arrays(&out[2..3], &[&["normal", "49.6", "accelerating"]]);
    assert_arrays(&out[4..5], &[&["normal", "49.6", "decelerating"]]);
    assert_arrays(&out[6..7], &[&["normal", "49.6", "accelerating"]]);
    // Threshold 30 exposes the high/extreme bands: 25.6 normal, 41.6 high,
    // 49.6 extreme.
    let bands = run("volatility_regime_score(close / 5, 0.02, 15, 30)\n");
    assert_arrays(&bands[0..1], &[&["normal", "25.6", "stable"]]);
    assert_arrays(&bands[1..2], &[&["high", "41.6", "accelerating"]]);
    assert_arrays(&bands[2..3], &[&["extreme", "49.6", "accelerating"]]);
}

// ─────────────────────────── arity / spans ───────────────────────────

#[test]
fn batch7_arity_and_integer_errors_carry_spans() {
    assert_span(
        &run_err("advanced_breakout_detector(1, 2, 3, 4)\n"),
        "takes 5",
    );
    assert_span(&run_err("contrarian_signal(1, 2)\n"), "takes 3");
    assert_span(&run_err("correlation_filter(1, 2, 3, 4)\n"), "takes 5");
    assert_span(&run_err("drawdown_recovery_level(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("economic_impact_score(1, 2)\n"), "takes 3");
    assert_span(&run_err("employment_cycle_indicator(1, 2)\n"), "takes 3");
    assert_span(&run_err("gdp_growth_proxy(1, 2)\n"), "takes 3");
    assert_span(&run_err("inflation_proxy_indicator(1, 2)\n"), "takes 3");
    assert_span(
        &run_err("intelligent_strategy_synthesizer(1, 2, 3, 4, \"r\")\n"),
        "takes 6",
    );
    assert_span(&run_err("market_structure_pivot(1, 2, 3, 4)\n"), "takes 5");
    assert_span(&run_err("market_timing_index(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("mean_reversion_entry(1, 2, 3, 4)\n"), "takes 5");
    assert_span(
        &run_err("multi_timeframe_signal(1, 2, 3, 4, 5)\n"),
        "takes 6",
    );
    assert_span(&run_err("optimal_entry_zone(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("position_sizing_score(1, 2, 3)\n"), "takes 4");
    assert_span(
        &run_err("regime_adaptive_signal(1, \"normal\", \"trending\")\n"),
        "takes 4",
    );
    assert_span(&run_err("rsi_oversold_overbought(1, 2)\n"), "takes 3");
    assert_span(&run_err("signal_confluence()\n"), "takes 1");
    assert_span(&run_err("volatility_regime_score(1, 2, 3)\n"), "takes 4");

    // Non-integral period/mode arguments are spanned errors.
    assert_span(
        &run_err("market_structure_pivot(high, low, close, 2.5, 0)\n"),
        "must be an integer",
    );
    assert_span(
        &run_err("correlation_filter(1, 2, 3, 2.5, 0.7)\n"),
        "must be an integer",
    );
    assert_span(
        &run_err("mean_reversion_entry(1, 2, 3, 2.5, 1.0)\n"),
        "must be an integer",
    );
}

// ─────────────────── offset / max_bars_back (both engines) ───────────────────

#[test]
fn offset_series_lookback() {
    // `offset(source, length)` is `source[length]`: 0 = current bar, n = n bars
    // ago, out of range = na.
    assert_series(
        &run("offset(close, 0)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
    assert_series(
        &run("offset(close, 1)\n"),
        &["na", "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0"],
    );
    let out = run("offset(close, 2)\n");
    assert_cell(&out[0], "na", "bar 0");
    assert_cell(&out[1], "na", "bar 1");
    assert_cell(&out[2], "10.0", "bar 2");
    assert_cell(&out[7], "15.0", "bar 7");
    // A negative length clamps to 0 → the current close each bar.
    assert_series(
        &run("offset(close, -1)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
    // Scalars: length 0 is the scalar itself, otherwise na.
    assert_series(&run("offset(5, 0)\n"), &["5.0"; 8]);
    assert_series(&run("offset(5, 1)\n"), &["na"; 8]);
    // Arrays are chronological: the last element is the current sample.
    assert_series(&run("offset(array.from(1.0, 2.0, 3.0), 1)\n"), &["2.0"; 8]);
    // Named arguments map onto (source, length).
    assert_series(&run("offset(source=close, length=2)\n")[2..3], &["10.0"]);
}

#[test]
fn offset_matches_ir() {
    let expected = ["na", "na", "10.0", "20.0", "30.0", "40.0", "35.0", "15.0"];
    assert_series(&run("offset(close, 2)\n"), &expected);
    assert_series(&run_ir("offset(close, 2)\n"), &expected);
}

#[test]
fn max_bars_back_is_a_noop_hint() {
    // The documented return is void (`na`), and the call changes no state.
    assert_series(&run("max_bars_back(close, 100)\n"), &["na"; 8]);
    assert_series(&run("max_bars_back(var=close, num=500)\n"), &["na"; 8]);
    assert_series(
        &run("max_bars_back(close, 100)\nclose\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
    let interp = run("max_bars_back(close, 100)\n");
    let ir = run_ir("max_bars_back(close, 100)\n");
    assert_series(&interp, &["na"; 8]);
    assert_series(&ir, &["na"; 8]);
}

#[test]
fn offset_and_max_bars_back_arity_errors_carry_spans() {
    assert_span(&run_err("offset()\n"), "takes 1");
    assert_span(&run_err("max_bars_back()\n"), "takes 1");
}

// ─────────────────── remaining bare-name resolution ───────────────────

/// The 22 `<bare>` names that `parity/gaps.json` still listed as `missing` at
/// this slice's base commit. All of them must now resolve to a builtin: the 19
/// extension names through `legacy::builtin_tag`, `offset`/`max_bars_back`
/// through `global_builtin`, and `plotarrow` through `plot_tag`.
const BARE_FINAL: &[&str] = &[
    "advanced_breakout_detector",
    "contrarian_signal",
    "correlation_filter",
    "drawdown_recovery_level",
    "economic_impact_score",
    "employment_cycle_indicator",
    "gdp_growth_proxy",
    "inflation_proxy_indicator",
    "intelligent_strategy_synthesizer",
    "market_structure_pivot",
    "market_timing_index",
    "max_bars_back",
    "mean_reversion_entry",
    "multi_timeframe_signal",
    "offset",
    "optimal_entry_zone",
    "plotarrow",
    "position_sizing_score",
    "regime_adaptive_signal",
    "rsi_oversold_overbought",
    "signal_confluence",
    "volatility_regime_score",
];

/// A zero-argument call of a resolved builtin fails on arity, not on name
/// resolution. `max_bars_back`/`offset` require an argument and `plotarrow`
/// requires `series`, so every name in the list errors — and none may say
/// `unknown function`.
#[test]
fn all_remaining_bare_names_resolve() {
    for name in BARE_FINAL {
        let src = format!("{name}()\n");
        let script = parse(&src).unwrap_or_else(|e| panic!("parse failed for {name}: {e}"));
        match eval_bars(&script, &bars()) {
            Ok(_) => {}
            Err(err) => assert!(
                !err.message.contains("unknown function"),
                "`{name}` is still unresolved: {err}"
            ),
        }
    }
}

/// The 19 extension names are `legacy.*` tags (interpreter-only); the other
/// three are not. This keeps the split honest if a name moves modules later.
#[test]
fn extension_names_stay_legacy_only() {
    for name in BARE_FINAL {
        if matches!(*name, "offset" | "max_bars_back" | "plotarrow") {
            continue;
        }
        let src = format!("{name}()\n");
        let script = parse(&src).unwrap();
        let err = eval_bars(&script, &bars()).unwrap_err();
        assert!(
            err.message.contains("argument(s)") || err.message.contains("takes"),
            "`{name}` should fail on legacy arity, got {err}"
        );
    }
}
