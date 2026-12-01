// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 38a: PYNE-extension `ta.*` batch 2 — 18 of the 35 names still
//! missing from `parity/gaps.json` (PYNE 0.7.6).
//!
//! Every expected value is derived from the matching PYNE 0.7.6 handler,
//! selected by the mixin MRO (`AdvancedIndicators` wins over the duplicated
//! strategy/economics handlers):
//!
//!   breakeven_level             cost = comm + slip*qty; impact = cost/qty;
//!                               long entry+impact, short entry-impact
//!   drawdown_recovery_level     dd = (peak-current)/peak;
//!                               recovery = dd/(1-dd); time = period*factor
//!   risk_reward_asymmetry       rr = |target-entry|/|entry-stop|;
//!                               EV = p*reward-(1-p)*risk; Kelly = p-(1-p)/rr
//!   market_timing_index         .3*trend+.3*mom+.2*vol+.2*sent with bands
//!   regime_adaptive_signal      *0.8 on "high" vol, *0.5 on "ranging"
//!   position_sizing_score       clamp(risk/(vol+.1)*conv*(1-corr)*.1, 0, 1)
//!   optimal_entry_zone          close * (0.99, 1.01), fixed 85 strength
//!   trailing_exit_level         long max(entry*1.001, current-atr*mult)
//!   mean_reversion_entry        z=(price-sma)/stdev, fixed mock levels
//!   ema_cross_signal            strict prev/current fast-slow cross
//!   rsi_oversold_overbought     rsi < oversold, rsi > overbought
//!   trend_confirmation_score    0.25/0.30/0.25/0.15 mix + 20 alignment
//!   strategy_score              rsi/macd/ema/trend score in [-100, 100]
//!   probability_of_movement     min(1, dist/(atr*sqrt(period)))*.8+.1
//!   market_structure_pivot      last-period high/low midpoint; 2/1.5/.5
//!   volatility_regime_score     .4*atr+.3*vol+.3*vix regime bands
//!   advanced_breakout_detector  gap / close / volume breakout classifier
//!   pullback_bounce_level       38.2% retracement of the last swing
//!
//! Multi-field PYNE dicts are returned as Pine maps, so tests read them by
//! key. Every value test runs both the interpreter and the IR engine and
//! asserts they agree; arity and non-integral-period errors are checked for a
//! span in both engines.

use pyne::eval::{eval_bars, Bar, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;
use std::rc::Rc;

/// Main six-bar fixture. OHLCV:
///   i:  open high low close volume
///   0:   10   11   9    10    100
///   1:   11   13  10    12    200
///   2:   12   13  10    11    300
///   3:   11   14  10    13    400
///   4:   13   16  12    15    500
///   5:   15   16  13    14    600
fn bars_main() -> Vec<Bar> {
    let open = [10.0f64, 11.0, 12.0, 11.0, 13.0, 15.0];
    let high = [11.0f64, 13.0, 13.0, 14.0, 16.0, 16.0];
    let low = [9.0f64, 10.0, 10.0, 10.0, 12.0, 13.0];
    let close = [10.0f64, 12.0, 11.0, 13.0, 15.0, 14.0];
    let volume = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0];
    (0..6)
        .map(|i| {
            Bar::new(
                open[i],
                high[i],
                low[i],
                close[i],
                volume[i],
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

/// Same as [`bars_main`] but OHLC is na on bar 2.
fn bars_na() -> Vec<Bar> {
    let mut rows = bars_main();
    rows[2] = Bar::new(f64::NAN, f64::NAN, f64::NAN, f64::NAN, 300.0, 3000);
    rows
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

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s.as_ref()),
        _ => None,
    }
}

fn is_na(v: &Value) -> bool {
    matches!(v, Value::Na) || matches!(v, Value::Float(f) if f.is_nan())
}

/// na-aware structural equality, recursing into Pine tuples and maps.
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| val_eq(a, b))
        }
        (Value::Map(x), Value::Map(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            let keys = x.keys();
            x.size() == y.size()
                && keys
                    .iter()
                    .zip(y.keys().iter())
                    .all(|(kx, ky)| val_eq(kx, ky))
                && keys.iter().all(|k| match (x.get(k), y.get(k)) {
                    (Some(a), Some(b)) => val_eq(a, b),
                    (None, None) => true,
                    _ => false,
                })
        }
        (Value::Series(_), _) | (_, Value::Series(_)) => false,
        _ => (is_na(a) && is_na(b)) || a == b,
    }
}

fn map_get(v: &Value, key: &str) -> Value {
    match v {
        Value::Map(m) => m
            .borrow()
            .get(&Value::Str(Rc::from(key)))
            .cloned()
            .unwrap_or(Value::Na),
        other => panic!("expected a Pine map, got {other:?}"),
    }
}

fn map_size(v: &Value) -> usize {
    match v {
        Value::Map(m) => m.borrow().size(),
        other => panic!("expected a Pine map, got {other:?}"),
    }
}

fn field_series(actual: &[Value], key: &str) -> Vec<Value> {
    actual.iter().map(|v| map_get(v, key)).collect()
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

fn assert_str_series(actual: &[Value], expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            text(got),
            Some(*want),
            "bar {i}: expected {want:?}, got {got:?}"
        );
    }
}

fn assert_bool_series(actual: &[Value], expected: &[bool]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            matches!(got, Value::Bool(true)),
            *want,
            "bar {i}: expected {want}, got {got:?}"
        );
    }
}

fn assert_ir_agrees(src: &str, bars: &[Bar]) {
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

fn assert_both_series(src: &str, bars: &[Bar], expected: &[&str]) {
    assert_series(&run_bars(src, bars), expected);
    assert_series(&run_ir_bars(src, bars), expected);
    assert_ir_agrees(src, bars);
}

fn assert_both_field_series(src: &str, bars: &[Bar], key: &str, expected: &[&str]) {
    assert_series(&field_series(&run_bars(src, bars), key), expected);
    assert_series(&field_series(&run_ir_bars(src, bars), key), expected);
    assert_ir_agrees(src, bars);
}

fn assert_both_field_str(src: &str, bars: &[Bar], key: &str, expected: &[&str]) {
    assert_str_series(&field_series(&run_bars(src, bars), key), expected);
    assert_str_series(&field_series(&run_ir_bars(src, bars), key), expected);
    assert_ir_agrees(src, bars);
}

fn assert_both_field_bool(src: &str, bars: &[Bar], key: &str, expected: &[bool]) {
    assert_bool_series(&field_series(&run_bars(src, bars), key), expected);
    assert_bool_series(&field_series(&run_ir_bars(src, bars), key), expected);
    assert_ir_agrees(src, bars);
}

/// Both engines reject with a spanned error mentioning `needle`.
fn assert_err_both(src: &str, needle: &str) {
    for engine in ["interp", "ir"] {
        let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
        let err = match engine {
            "interp" => eval_bars(&script, &bars_main()).unwrap_err(),
            _ => eval_bars_ir(&script, &bars_main()).unwrap_err(),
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

// ───────────────────────────── risk / position levels ───────────────────────

#[test]
fn breakeven_level_long_short_and_zero_qty() {
    let src = "ta.breakeven_level(100, 10, 5, 0.5, 1)\n";
    assert_both_field_series(src, &bars_main(), "breakeven_price", &["101.0"; 6]);
    assert_both_field_series(src, &bars_main(), "total_cost", &["10.0"; 6]);
    assert_both_field_series(src, &bars_main(), "move_required_percent", &["1.0"; 6]);
    // Three fields, named exactly as the PYNE dict.
    assert_eq!(map_size(&run_bars(src, &bars_main())[0]), 3);

    let short = "ta.breakeven_level(100, 10, 5, 0.5, -1)\n";
    assert_both_field_series(short, &bars_main(), "breakeven_price", &["99.0"; 6]);
    assert_both_field_series(short, &bars_main(), "move_required_percent", &["1.0"; 6]);

    // qty <= 0 has no per-unit impact; the breakeven stays at entry.
    let zero = "ta.breakeven_level(100, 0, 5, 0.5, 1)\n";
    assert_both_field_series(zero, &bars_main(), "breakeven_price", &["100.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "total_cost", &["5.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "move_required_percent", &["0.0"; 6]);
}

#[test]
fn drawdown_recovery_level_values() {
    let src = "ta.drawdown_recovery_level(100, 80, 2, 10)\n";
    assert_both_field_series(src, &bars_main(), "recovery_level", &["100.0"; 6]);
    assert_both_field_series(src, &bars_main(), "percent_needed", &["25.0"; 6]);
    assert_both_field_series(src, &bars_main(), "estimated_time", &["20.0"; 6]);
    assert_both_field_series(src, &bars_main(), "confidence", &["80.0"; 6]);
    assert_both_field_series(src, &bars_main(), "drawdown_percent", &["20.0"; 6]);
    assert_both_field_series(src, &bars_main(), "recovery_timeframe", &["20.0"; 6]);
    assert_both_field_series(src, &bars_main(), "recovery_confidence", &["0.8"; 6]);

    // No drawdown -> no recovery needed.
    let flat = "ta.drawdown_recovery_level(100, 100, 2, 10)\n";
    assert_both_field_series(flat, &bars_main(), "percent_needed", &["0.0"; 6]);
    assert_both_field_series(flat, &bars_main(), "drawdown_percent", &["0.0"; 6]);
}

#[test]
fn risk_reward_asymmetry_values_and_favorability() {
    let src = "ta.risk_reward_asymmetry(100, 95, 110, 0.5)\n";
    assert_both_field_series(src, &bars_main(), "ratio", &["2.0"; 6]);
    assert_both_field_series(src, &bars_main(), "risk_reward_ratio", &["2.0"; 6]);
    assert_both_field_series(src, &bars_main(), "expected_value", &["2.5"; 6]);
    assert_both_field_series(src, &bars_main(), "kelly_percent", &["25.0"; 6]);
    assert_both_field_series(src, &bars_main(), "kelly_percentage", &["25.0"; 6]);
    assert_both_field_bool(src, &bars_main(), "is_favorable", &[true; 6]);

    // A 40% win rate still leaves positive EV at 2R.
    let weak = "ta.risk_reward_asymmetry(100, 95, 110, 0.4)\n";
    assert_both_field_series(weak, &bars_main(), "expected_value", &["1.0"; 6]);
    assert_both_field_series(weak, &bars_main(), "kelly_percent", &["10.0"; 6]);

    // Zero risk -> rr 0, kelly 0; EV is still p*reward.
    let zero = "ta.risk_reward_asymmetry(100, 100, 110, 0.5)\n";
    assert_both_field_series(zero, &bars_main(), "ratio", &["0.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "kelly_percent", &["0.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "expected_value", &["5.0"; 6]);
}

#[test]
fn market_timing_index_bands() {
    let buy = "ta.market_timing_index(90, 80, 70, 60)\n";
    assert_both_field_series(buy, &bars_main(), "score", &["77.0"; 6]);
    assert_both_field_series(buy, &bars_main(), "timing_index", &["77.0"; 6]);
    assert_both_field_str(buy, &bars_main(), "recommendation", &["buy"; 6]);
    assert_both_field_str(buy, &bars_main(), "regime", &["trending"; 6]);
    assert_both_field_str(buy, &bars_main(), "market_condition", &["neutral"; 6]);
    assert_both_field_series(buy, &bars_main(), "confidence", &["0.85"; 6]);

    let strong = "ta.market_timing_index(100, 100, 100, 100)\n";
    assert_both_field_str(strong, &bars_main(), "recommendation", &["strong_buy"; 6]);
    assert_both_field_str(
        strong,
        &bars_main(),
        "market_condition",
        &["optimal_long"; 6],
    );

    let weak = "ta.market_timing_index(10, 10, 10, 10)\n";
    assert_both_field_str(weak, &bars_main(), "recommendation", &["strong_sell"; 6]);
    assert_both_field_str(weak, &bars_main(), "regime", &["ranging"; 6]);
}

#[test]
fn regime_adaptive_signal_dampers() {
    let high = "ta.regime_adaptive_signal(0.8, \"high\", \"trending\", 14)\n";
    assert_both_field_str(high, &bars_main(), "signal", &["buy"; 6]);
    assert_both_field_series(high, &bars_main(), "strength", &["0.64"; 6]);
    assert_both_field_series(high, &bars_main(), "confidence", &["64.0"; 6]);
    assert_both_field_series(high, &bars_main(), "adapted_signal", &["0.64"; 6]);
    assert_both_field_series(high, &bars_main(), "regime_fit", &["0.8"; 6]);
    assert_both_field_str(
        high,
        &bars_main(),
        "strategy_recommendation",
        &["trend_following"; 6],
    );
    assert_both_field_series(high, &bars_main(), "signal_confidence", &["0.64"; 6]);

    let ranging = "ta.regime_adaptive_signal(0.8, \"normal\", \"ranging\", 14)\n";
    assert_both_field_str(ranging, &bars_main(), "signal", &["sell"; 6]);
    assert_both_field_series(ranging, &bars_main(), "strength", &["0.4"; 6]);
    assert_both_field_series(ranging, &bars_main(), "regime_fit", &["0.5"; 6]);
    assert_both_field_str(
        ranging,
        &bars_main(),
        "strategy_recommendation",
        &["mean_reversion"; 6],
    );

    // Both dampers compose: 0.6 * 0.8 * 0.5 = 0.24.
    let both = "ta.regime_adaptive_signal(0.6, \"high\", \"ranging\", 14)\n";
    assert_both_field_series(both, &bars_main(), "strength", &["0.24"; 6]);
    assert_both_field_series(both, &bars_main(), "regime_fit", &["0.4"; 6]);
}

#[test]
fn position_sizing_score_values() {
    let src = "ta.position_sizing_score(0.02, 0.1, 0.8, 0.2)\n";
    assert_both_field_series(src, &bars_main(), "score", &["0.64"; 6]);
    assert_both_field_series(src, &bars_main(), "position_size_ratio", &["0.0064"; 6]);
    assert_both_field_series(src, &bars_main(), "kelly_fraction", &["0.0032"; 6]);
    assert_both_field_series(src, &bars_main(), "correlation_adjustment", &["0.8"; 6]);

    // Above 1 after scaling clamps to 1 -> score 100.
    let capped = "ta.position_sizing_score(100, 0.0, 1.0, 0.0)\n";
    assert_both_field_series(capped, &bars_main(), "score", &["100.0"; 6]);
    assert_both_field_series(capped, &bars_main(), "position_size_ratio", &["1.0"; 6]);
}

#[test]
fn optimal_entry_zone_tracks_close() {
    let src = "ta.optimal_entry_zone(high, low, close, 5)\n";
    assert_both_field_series(
        src,
        &bars_main(),
        "min",
        &["9.9", "11.88", "10.89", "12.87", "14.85", "13.86"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "max",
        &["10.1", "12.12", "11.11", "13.13", "15.15", "14.14"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "optimal",
        &["10.0", "12.0", "11.0", "13.0", "15.0", "14.0"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "entry_zone_low",
        &["9.9", "11.88", "10.89", "12.87", "14.85", "13.86"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "entry_zone_high",
        &["10.1", "12.12", "11.11", "13.13", "15.15", "14.14"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "best_entry",
        &["10.0", "12.0", "11.0", "13.0", "15.0", "14.0"],
    );
    assert_both_field_series(src, &bars_main(), "zone_strength", &["85.0"; 6]);
}

#[test]
fn trailing_exit_level_long_short_and_flat() {
    let long = "ta.trailing_exit_level(100, 105, 10, 1, 1.5)\n";
    assert_both_field_series(long, &bars_main(), "trail_stop", &["100.1"; 6]);
    assert_both_field_series(long, &bars_main(), "protected_profit", &["5.0"; 6]);
    assert_both_field_series(long, &bars_main(), "risk_reward_current", &["0.5"; 6]);

    let short = "ta.trailing_exit_level(100, 95, 10, 1, 1.5)\n";
    assert_both_field_series(short, &bars_main(), "trail_stop", &["105.0"; 6]);
    assert_both_field_series(short, &bars_main(), "protected_profit", &["0.0"; 6]);
    assert_both_field_series(short, &bars_main(), "risk_reward_current", &["0.5"; 6]);

    let flat = "ta.trailing_exit_level(100, 100, 10, 1, 1.5)\n";
    assert_both_field_series(flat, &bars_main(), "trail_stop", &["110.0"; 6]);
    assert_both_field_series(flat, &bars_main(), "protected_profit", &["0.0"; 6]);
    assert_both_field_series(flat, &bars_main(), "risk_reward_current", &["0.0"; 6]);
}

#[test]
fn mean_reversion_entry_z_score_and_setup() {
    let src = "ta.mean_reversion_entry(105, 100, 2, 20, 2.0)\n";
    assert_both_field_series(src, &bars_main(), "z_score", &["2.5"; 6]);
    assert_both_field_bool(src, &bars_main(), "is_mean_reversion_setup", &[true; 6]);
    assert_both_field_series(src, &bars_main(), "entry_price", &["100.0"; 6]);
    assert_both_field_series(src, &bars_main(), "stop_loss", &["95.0"; 6]);
    assert_both_field_series(src, &bars_main(), "take_profit", &["105.0"; 6]);
    assert_both_field_series(src, &bars_main(), "probability", &["0.7"; 6]);
    assert_both_field_series(src, &bars_main(), "reversion_probability", &["0.75"; 6]);
    assert_both_field_series(src, &bars_main(), "target_price", &["105.0"; 6]);

    let inside = "ta.mean_reversion_entry(101, 100, 2, 20, 2.0)\n";
    assert_both_field_series(inside, &bars_main(), "z_score", &["0.5"; 6]);
    assert_both_field_bool(inside, &bars_main(), "is_mean_reversion_setup", &[false; 6]);

    // Zero stdev -> z 0, no setup.
    let flat = "ta.mean_reversion_entry(100, 100, 0, 20, 2.0)\n";
    assert_both_field_series(flat, &bars_main(), "z_score", &["0.0"; 6]);
    assert_both_field_bool(flat, &bars_main(), "is_mean_reversion_setup", &[false; 6]);
}

// ───────────────────────────── signal confirmation ──────────────────────────

#[test]
fn ema_cross_signal_warmup_and_crosses() {
    // close vs a constant 12: the diff crosses zero down on bar 2 and up on
    // bar 3. Bar 0 is the two-sample warm-up.
    let src = "ta.ema_cross_signal(close, 12, 0)\n";
    assert_both_field_str(
        src,
        &bars_main(),
        "signal",
        &["neutral", "neutral", "sell", "buy", "neutral", "neutral"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "strength",
        &["0.0", "0.0", "1.0", "1.0", "3.0", "2.0"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "trend_direction",
        &["0", "-1", "-1", "1", "1", "1"],
    );

    // A threshold above the cross strength suppresses the signal.
    let high = "ta.ema_cross_signal(close, 12, 1.5)\n";
    assert_both_field_str(high, &bars_main(), "signal", &["neutral"; 6]);
}

#[test]
fn ema_cross_signal_na_coerces_to_zero() {
    // Bar 2 close is na -> 0; the diff is -12, a crossunder, so "sell" with
    // strength 12.
    let src = "ta.ema_cross_signal(close, 12, 0)\n";
    assert_both_field_str(
        src,
        &bars_na(),
        "signal",
        &["neutral", "neutral", "sell", "buy", "neutral", "neutral"],
    );
    assert_both_field_series(
        src,
        &bars_na(),
        "strength",
        &["0.0", "0.0", "12.0", "1.0", "3.0", "2.0"],
    );
}

#[test]
fn rsi_oversold_overbought_strict_thresholds() {
    let src = "ta.rsi_oversold_overbought(close, 11, 13)\n";
    assert_both_field_bool(
        src,
        &bars_main(),
        "is_oversold",
        &[true, false, false, false, false, false],
    );
    assert_both_field_bool(
        src,
        &bars_main(),
        "is_overbought",
        &[false, false, false, false, true, true],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "rsi",
        &["10.0", "12.0", "11.0", "13.0", "15.0", "14.0"],
    );

    // na RSI -> rsi: na and both flags false.
    let na = "ta.rsi_oversold_overbought(na, 30, 70)\n";
    assert_both_field_bool(na, &bars_main(), "is_oversold", &[false; 6]);
    assert_both_field_bool(na, &bars_main(), "is_overbought", &[false; 6]);
    assert_both_field_series(na, &bars_main(), "rsi", &["na"; 6]);
}

#[test]
fn trend_confirmation_score_values_and_na() {
    // 0.8 momentum, 0.5 alignment, 1.0 strength, 70 RSI, 0.8 rsi alignment:
    // 16*.25 + 75*.3 + 50*.25 + 40*.15 + 20 = 65.
    let src = "ta.trend_confirmation_score(0.8, 0.5, 1.0, 70, 0.8, 0)\n";
    assert_both_series(src, &bars_main(), &["65.0"; 6]);

    // Neutral alignment/strength defaults: 50*.3 + 50*.25 + 40*.15 = 33.5.
    let neutral = "ta.trend_confirmation_score(0, 0, 1, 50, 0, 0)\n";
    assert_both_series(neutral, &bars_main(), &["33.5"; 6]);

    // All-na uses the source defaults 0 / 0 / 1 / 50 / 0.
    let na = "ta.trend_confirmation_score(na, na, na, na, na, na)\n";
    assert_both_series(na, &bars_main(), &["33.5"; 6]);
}

#[test]
fn strategy_score_values_and_na() {
    // 10 + 10 + 25 + 5 = 50.
    assert_both_series(
        "ta.strategy_score(70, 0.2, true, 60)\n",
        &bars_main(),
        &["50.0"; 6],
    );
    // -10 - 10 - 25 - 5 = -50.
    assert_both_series(
        "ta.strategy_score(30, -0.2, false, 40)\n",
        &bars_main(),
        &["-50.0"; 6],
    );
    assert_both_series(
        "ta.strategy_score(50, 0, true, 50)\n",
        &bars_main(),
        &["25.0"; 6],
    );
    // na -> rsi 50, macd 0, ema_cross false, trend 50 -> -25.
    assert_both_series(
        "ta.strategy_score(na, na, na, na)\n",
        &bars_main(),
        &["-25.0"; 6],
    );
}

#[test]
fn probability_of_movement_values() {
    assert_both_series(
        "ta.probability_of_movement(100, 110, 5, 4)\n",
        &bars_main(),
        &["0.9"; 6],
    );
    assert_both_series(
        "ta.probability_of_movement(100, 105, 5, 4)\n",
        &bars_main(),
        &["0.5"; 6],
    );
    assert_both_series(
        "ta.probability_of_movement(100, 100, 5, 4)\n",
        &bars_main(),
        &["0.1"; 6],
    );
    // Zero current / zero atr -> 0.5 prior.
    assert_both_series(
        "ta.probability_of_movement(0, 100, 5, 4)\n",
        &bars_main(),
        &["0.5"; 6],
    );
    assert_both_series(
        "ta.probability_of_movement(100, 110, 0, 4)\n",
        &bars_main(),
        &["0.5"; 6],
    );
}

// ───────────────────────────── market structure ─────────────────────────────

#[test]
fn market_structure_pivot_warmup_and_modes() {
    let src = "ta.market_structure_pivot(high, low, close, 3, 0)\n";
    assert_both_field_series(
        src,
        &bars_main(),
        "pivot_price",
        &["100.0", "100.0", "11.0", "12.0", "13.0", "13.0"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "strength",
        &["50.0", "50.0", "8.0", "8.0", "12.0", "12.0"],
    );
    assert_both_field_str(
        src,
        &bars_main(),
        "structure",
        &[
            "neutral", "neutral", "fractal", "fractal", "fractal", "fractal",
        ],
    );

    // mode 1 (swing) and mode 2 (block) scale the same 4-point range.
    let swing = "ta.market_structure_pivot(high, low, close, 3, 1)\n";
    assert_both_field_str(
        swing,
        &bars_main(),
        "structure",
        &["neutral", "neutral", "swing", "swing", "swing", "swing"],
    );
    assert_both_field_series(
        swing,
        &bars_main(),
        "strength",
        &["50.0", "50.0", "6.0", "6.0", "9.0", "9.0"],
    );

    let block = "ta.market_structure_pivot(high, low, close, 3, 2)\n";
    assert_both_field_str(
        block,
        &bars_main(),
        "structure",
        &["neutral", "neutral", "block", "block", "block", "block"],
    );
    assert_both_field_series(
        block,
        &bars_main(),
        "strength",
        &["50.0", "50.0", "2.0", "2.0", "3.0", "3.0"],
    );

    // period <= 0 -> the source default.
    let zero = "ta.market_structure_pivot(high, low, close, 0, 0)\n";
    assert_both_field_series(zero, &bars_main(), "pivot_price", &["100.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "strength", &["50.0"; 6]);
    assert_both_field_str(zero, &bars_main(), "structure", &["neutral"; 6]);
}

#[test]
fn volatility_regime_score_bands_and_momentum() {
    // atr = close (10..15) saturates atr_score at 100; vol 0.02 -> 2;
    // vix 20 -> 40; score = 40 + 0.6 + 12 = 52.6.
    let high = "ta.volatility_regime_score(close, 0.02, 20, 50)\n";
    assert_both_field_str(high, &bars_main(), "regime", &["high"; 6]);
    assert_both_field_series(high, &bars_main(), "volatility_score", &["52.6"; 6]);
    assert_both_field_str(
        high,
        &bars_main(),
        "momentum",
        &[
            "stable",
            "accelerating",
            "decelerating",
            "accelerating",
            "accelerating",
            "decelerating",
        ],
    );

    let extreme = "ta.volatility_regime_score(close, 0.02, 20, 30)\n";
    assert_both_field_str(extreme, &bars_main(), "regime", &["extreme"; 6]);
    let normal = "ta.volatility_regime_score(close, 0.02, 20, 100)\n";
    assert_both_field_str(normal, &bars_main(), "regime", &["normal"; 6]);
    let low = "ta.volatility_regime_score(close, 0.02, 20, 150)\n";
    assert_both_field_str(low, &bars_main(), "regime", &["low"; 6]);

    // All-na inputs use 2.0 / 0.02 / 15.0 -> 25.6, normal at threshold 50.
    let na = "ta.volatility_regime_score(na, na, na, 50)\n";
    assert_both_field_series(na, &bars_main(), "volatility_score", &["25.6"; 6]);
    assert_both_field_str(na, &bars_main(), "regime", &["normal"; 6]);
}

#[test]
fn advanced_breakout_detector_gap_and_volume() {
    // Volume multiplier 0 makes every rising-volume bar a volume break; the
    // bar-3 gap (13 > 12, previous 11 <= 12) wins the type classification.
    let src = "ta.advanced_breakout_detector(close, volume, 12, 3, 0.0)\n";
    assert_both_field_bool(
        src,
        &bars_main(),
        "breakout_detected",
        &[false, true, true, true, true, true],
    );
    assert_both_field_str(
        src,
        &bars_main(),
        "breakout_type",
        &["none", "none", "none", "gap", "none", "none"],
    );
    assert_both_field_series(
        src,
        &bars_main(),
        "pullback_probability",
        &["0.5", "0.7", "0.65", "0.7", "0.725", "0.74"],
    );

    // lookback <= 0 -> source default.
    let zero = "ta.advanced_breakout_detector(close, volume, 12, 0, 0.0)\n";
    assert_both_field_bool(zero, &bars_main(), "breakout_detected", &[false; 6]);
    assert_both_field_str(zero, &bars_main(), "breakout_type", &["none"; 6]);
    assert_both_field_series(zero, &bars_main(), "pullback_probability", &["0.5"; 6]);
}

#[test]
fn pullback_bounce_level_warmup_and_fib() {
    // The source has no `len < lookback` gate: bar 0 uses its single sample,
    // and the swing window grows until `lookback` samples are available.
    let up = "ta.pullback_bounce_level(high, low, close, 1, 3)\n";
    assert_both_field_series(
        up,
        &bars_main(),
        "primary_level",
        &["9.764", "10.528", "10.528", "11.528", "12.292", "12.292"],
    );
    assert_both_field_series(
        up,
        &bars_main(),
        "bounce_probability",
        &[
            "0.6818182",
            "0.8076923",
            "0.8076923",
            "0.7857143",
            "0.875",
            "0.875",
        ],
    );
    assert_both_field_series(
        up,
        &bars_main(),
        "support_strength",
        &[
            "18.181818",
            "30.769231",
            "30.769231",
            "28.571429",
            "37.5",
            "37.5",
        ],
    );

    // Downtrend uses the 38.2% retracement from the swing high.
    let down = "ta.pullback_bounce_level(high, low, close, -1, 3)\n";
    assert_both_field_series(
        down,
        &bars_main(),
        "primary_level",
        &["10.236", "11.472", "11.472", "12.472", "13.708", "13.708"],
    );

    // lookback <= 0 -> source default.
    let zero = "ta.pullback_bounce_level(high, low, close, 1, 0)\n";
    assert_both_field_series(zero, &bars_main(), "primary_level", &["100.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "bounce_probability", &["0.5"; 6]);
    assert_both_field_series(zero, &bars_main(), "support_strength", &["50.0"; 6]);
}

// ───────────────────────────── arity / spans ────────────────────────────────

#[test]
fn arity_errors_carry_spans() {
    let cases: &[(&str, usize)] = &[
        ("ta.breakeven_level(1, 2, 3, 4)\n", 5),
        ("ta.drawdown_recovery_level(1, 2, 3)\n", 4),
        ("ta.risk_reward_asymmetry(1, 2, 3)\n", 4),
        ("ta.market_timing_index(1, 2, 3)\n", 4),
        ("ta.regime_adaptive_signal(1, \"high\", \"trending\")\n", 4),
        ("ta.position_sizing_score(1, 2, 3)\n", 4),
        ("ta.optimal_entry_zone(1, 2, 3)\n", 4),
        ("ta.trailing_exit_level(1, 2, 3, 4)\n", 5),
        ("ta.mean_reversion_entry(1, 2, 3, 4)\n", 5),
        ("ta.ema_cross_signal(1, 2)\n", 3),
        ("ta.rsi_oversold_overbought(50, 30)\n", 3),
        ("ta.trend_confirmation_score(1, 2, 3, 4, 5)\n", 6),
        ("ta.strategy_score(1, 2, 3)\n", 4),
        ("ta.probability_of_movement(1, 2, 3)\n", 4),
        ("ta.market_structure_pivot(high, low, close, 3)\n", 5),
        ("ta.volatility_regime_score(1, 2, 3)\n", 4),
        ("ta.advanced_breakout_detector(1, 2, 3, 4)\n", 5),
        ("ta.pullback_bounce_level(high, low, close, 1)\n", 5),
    ];
    for (src, want) in cases {
        assert_err_both(src, &format!("takes {want} argument"));
    }
}

#[test]
fn arity_rejects_extra_arguments() {
    assert_err_both("ta.breakeven_level(1, 2, 3, 4, 5, 6)\n", "takes 5 argument");
    assert_err_both("ta.ema_cross_signal(1, 2, 3, 4)\n", "takes 3 argument");
    assert_err_both(
        "ta.market_structure_pivot(high, low, close, 3, 0, 1)\n",
        "takes 5 argument",
    );
}

#[test]
fn non_integral_period_is_a_spanned_error() {
    assert_err_both(
        "ta.breakeven_level(100, 10, 5, 0.5, 1.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.probability_of_movement(100, 110, 5, 2.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.market_structure_pivot(high, low, close, 2.5, 0)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.advanced_breakout_detector(close, volume, 12, 2.5, 0.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.pullback_bounce_level(high, low, close, 1, 2.5)\n",
        "must be an integer",
    );
}
