// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 39a: the final 17 PYNE-extension `ta.*` names missing from
//! `parity/gaps.json` (PYNE 0.7.6), closing the namespace to 165/165.
//!
//! Every expected value is derived from the matching PYNE 0.7.6 handler,
//! selected by the mixin MRO (`AdvancedIndicators` wins over the duplicated
//! economics/strategy/synthesizer handlers):
//!
//!   bid_ask_imbalance            (bid-ask)/(bid+ask); spread ask-bid when bid>0
//!   breakout_detection           close vs resistance/support, percent beyond
//!   contrarian_signal            five sentiment/volatility/time bands
//!   correlation_filter           pairwise sign agreement of three last samples
//!   divergence_detector          first/last of the last `lookback` samples
//!   economic_impact_score        mean of capped price/vol/volume-change scores
//!   employment_cycle_indicator   cyclical vs defensive perf + unemployment
//!   gdp_growth_proxy             1.5*breadth + volume% + momentum/100
//!   inflation_proxy_indicator    -USD%*.3 + commodity%*.4 + yieldΔ*.3, x10
//!   intelligent_strategy_synthesizer  .4/.35/.25 composite + fixed bands
//!   momentum_divergence          last-two-sample divergence across two legs
//!   multi_timeframe_signal       weighted alignment + agreement count
//!   signal_confluence            non-zero numeric map values + majority
//!   spread_analysis              avg spread / mid, increasing/decreasing trend
//!   volume_profile_high          price at the first strictly-highest volume
//!   volume_profile_low           lower edge of the lowest-volume bucket
//!   volume_weighted_momentum     sum(Δprice*volume)/sum(volume), last `length`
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

/// na-aware structural equality, recursing into Pine arrays and maps.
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

// ───────────────────────────── microstructure / breakouts ───────────────────

#[test]
fn bid_ask_imbalance_values_and_zero_size() {
    let src = "ta.bid_ask_imbalance(300, 100, 99, 101)\n";
    assert_both_field_series(src, &bars_main(), "imbalance_ratio", &["0.5"; 6]);
    assert_both_field_series(src, &bars_main(), "spread", &["2.0"; 6]);
    assert_eq!(map_size(&run_bars(src, &bars_main())[0]), 2);

    let sell = "ta.bid_ask_imbalance(100, 300, 99, 101)\n";
    assert_both_field_series(sell, &bars_main(), "imbalance_ratio", &["-0.5"; 6]);

    // Zero total size -> both fields zero; bid_price <= 0 -> zero spread.
    let zero = "ta.bid_ask_imbalance(0, 0, 99, 101)\n";
    assert_both_field_series(zero, &bars_main(), "imbalance_ratio", &["0.0"; 6]);
    assert_both_field_series(zero, &bars_main(), "spread", &["0.0"; 6]);
    let no_bid = "ta.bid_ask_imbalance(300, 100, 0, 101)\n";
    assert_both_field_series(no_bid, &bars_main(), "spread", &["0.0"; 6]);

    // All na -> defaults 0.0, total 0.
    let na = "ta.bid_ask_imbalance(na, na, na, na)\n";
    assert_both_field_series(na, &bars_main(), "imbalance_ratio", &["0.0"; 6]);
}

#[test]
fn breakout_detection_resistance_support_and_none() {
    let up = "ta.breakout_detection(110, 100, 90)\n";
    assert_both_field_bool(up, &bars_main(), "is_breakout", &[true; 6]);
    assert_both_field_str(up, &bars_main(), "breakout_type", &["resistance"; 6]);
    assert_both_field_series(up, &bars_main(), "breakout_strength", &["10.0"; 6]);

    let down = "ta.breakout_detection(80, 100, 90)\n";
    assert_both_field_bool(down, &bars_main(), "is_breakout", &[true; 6]);
    assert_both_field_str(down, &bars_main(), "breakout_type", &["support"; 6]);
    assert_both_field_series(
        down,
        &bars_main(),
        "breakout_strength",
        &["11.11111111111111"; 6],
    );

    let inside = "ta.breakout_detection(95, 100, 90)\n";
    assert_both_field_bool(inside, &bars_main(), "is_breakout", &[false; 6]);
    assert_both_field_str(inside, &bars_main(), "breakout_type", &["none"; 6]);
    assert_both_field_series(inside, &bars_main(), "breakout_strength", &["0.0"; 6]);

    // A non-positive level yields strength 0.0 but still a resistance breakout.
    let zero_level = "ta.breakout_detection(110, 0, 90)\n";
    assert_both_field_bool(zero_level, &bars_main(), "is_breakout", &[true; 6]);
    assert_both_field_series(zero_level, &bars_main(), "breakout_strength", &["0.0"; 6]);

    let na = "ta.breakout_detection(na, na, na)\n";
    assert_both_field_bool(na, &bars_main(), "is_breakout", &[false; 6]);
    assert_both_field_str(na, &bars_main(), "breakout_type", &["none"; 6]);
}

#[test]
fn contrarian_signal_bands() {
    let strong = "ta.contrarian_signal(90, 3, 2)\n";
    assert_both_field_str(strong, &bars_main(), "signal", &["strong_contrarian"; 6]);
    assert_both_field_series(strong, &bars_main(), "strength", &["0.9"; 6]);
    assert_both_field_series(strong, &bars_main(), "confidence", &["0.8"; 6]);

    let strong_low = "ta.contrarian_signal(10, 3, 2)\n";
    assert_both_field_str(
        strong_low,
        &bars_main(),
        "signal",
        &["strong_contrarian"; 6],
    );

    let mild = "ta.contrarian_signal(70, 1, 10)\n";
    assert_both_field_str(mild, &bars_main(), "signal", &["mild_contrarian"; 6]);
    assert_both_field_series(mild, &bars_main(), "strength", &["0.6"; 6]);
    assert_both_field_series(mild, &bars_main(), "confidence", &["0.6"; 6]);

    let mild_low = "ta.contrarian_signal(30, 1, 10)\n";
    assert_both_field_str(mild_low, &bars_main(), "signal", &["mild_contrarian"; 6]);

    let crowd = "ta.contrarian_signal(50, 1, 10)\n";
    assert_both_field_str(crowd, &bars_main(), "signal", &["follow_crowd"; 6]);
    assert_both_field_series(crowd, &bars_main(), "strength", &["0.3"; 6]);
    assert_both_field_series(crowd, &bars_main(), "confidence", &["0.4"; 6]);

    let neutral = "ta.contrarian_signal(60, 1, 10)\n";
    assert_both_field_str(neutral, &bars_main(), "signal", &["neutral"; 6]);
    assert_both_field_series(neutral, &bars_main(), "strength", &["0.5"; 6]);

    // na -> 50 / 1 / 10 -> follow_crowd.
    let na = "ta.contrarian_signal(na, na, na)\n";
    assert_both_field_str(na, &bars_main(), "signal", &["follow_crowd"; 6]);
}

// ───────────────────────────── economics / scoring ──────────────────────────

#[test]
fn economic_impact_score_values() {
    assert_both_series(
        "ta.economic_impact_score(1, 1, 1)\n",
        &bars_main(),
        &["25.0"; 6],
    );
    assert_both_series(
        "ta.economic_impact_score(10, 10, 10)\n",
        &bars_main(),
        &["100.0"; 6],
    );
    assert_both_series(
        "ta.economic_impact_score(0, 0, 0)\n",
        &bars_main(),
        &["0.0"; 6],
    );
    // Negative volatility is not abs()-ed; the final mean is clamped at 0.
    assert_both_series(
        "ta.economic_impact_score(-1, -1, -1)\n",
        &bars_main(),
        &["0.0"; 6],
    );
    // (20 - 30 + 25) / 3 = 5.
    assert_both_series(
        "ta.economic_impact_score(1, -1, 1)\n",
        &bars_main(),
        &["5.0"; 6],
    );
    assert_both_series(
        "ta.economic_impact_score(na, na, na)\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn employment_cycle_indicator_branches() {
    let early =
        "ta.employment_cycle_indicator(array.from(10, 20), array.from(10, 15), array.from(0.03))\n";
    let got = run_bars(early, &bars_main());
    for v in &got {
        assert_eq!(text(v), Some("early_cycle"), "got {v:?}");
    }
    assert_ir_agrees(early, &bars_main());

    let mid =
        "ta.employment_cycle_indicator(array.from(10, 20), array.from(10, 15), array.from(0.05))\n";
    for v in &run_bars(mid, &bars_main()) {
        assert_eq!(text(v), Some("mid_cycle"), "got {v:?}");
    }
    assert_ir_agrees(mid, &bars_main());

    let late =
        "ta.employment_cycle_indicator(array.from(10, 15), array.from(10, 20), array.from(0.06))\n";
    for v in &run_bars(late, &bars_main()) {
        assert_eq!(text(v), Some("late_cycle"), "got {v:?}");
    }
    assert_ir_agrees(late, &bars_main());

    let recession =
        "ta.employment_cycle_indicator(array.from(10, 15), array.from(10, 20), array.from(0.03))\n";
    for v in &run_bars(recession, &bars_main()) {
        assert_eq!(text(v), Some("recession"), "got {v:?}");
    }
    assert_ir_agrees(recession, &bars_main());

    // cyc > def but unemployment == 0.06 -> not < 0.06 -> recession.
    let boundary =
        "ta.employment_cycle_indicator(array.from(10, 20), array.from(10, 15), array.from(0.06))\n";
    for v in &run_bars(boundary, &bars_main()) {
        assert_eq!(text(v), Some("recession"), "got {v:?}");
    }
    assert_ir_agrees(boundary, &bars_main());

    // Empty histories -> mid_cycle.
    let empty = "ta.employment_cycle_indicator(array.from(), array.from(), array.from())\n";
    for v in &run_bars(empty, &bars_main()) {
        assert_eq!(text(v), Some("mid_cycle"), "got {v:?}");
    }
    assert_ir_agrees(empty, &bars_main());
}

#[test]
fn gdp_growth_proxy_values_and_clamps() {
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(0.8), array.from(100, 110), array.from(50))\n",
        &bars_main(),
        &["1.5"; 6],
    );
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(0.2), array.from(100, 90), array.from(-50))\n",
        &bars_main(),
        &["-1.5"; 6],
    );
    // 1.5 + 2 + 1 = 4.5 -> clamp 4.
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(1), array.from(100, 300), array.from(100))\n",
        &bars_main(),
        &["4.0"; 6],
    );
    // -1.5 - 0.5 - 1 = -3 -> clamp -2.
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(0), array.from(100, 50), array.from(-100))\n",
        &bars_main(),
        &["-2.0"; 6],
    );
    // na breadth -> 0.5 default, na volume/momentum -> 0 -> 0.0.
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(na), array.from(na, na), array.from(na))\n",
        &bars_main(),
        &["0.0"; 6],
    );
    assert_both_series(
        "ta.gdp_growth_proxy(array.from(), array.from(), array.from())\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn inflation_proxy_indicator_values_and_clamps() {
    // -((90-100)/100*100)*.3 + 10*.4 + 1*.3 = 3 + 4 + 0.3 = 7.3 -> 73.
    assert_both_series(
        "ta.inflation_proxy_indicator(array.from(100, 90), array.from(100, 110), array.from(2, 3))\n",
        &bars_main(),
        &["73.0"; 6],
    );
    // Reverse -> -73.
    assert_both_series(
        "ta.inflation_proxy_indicator(array.from(100, 110), array.from(100, 90), array.from(3, 2))\n",
        &bars_main(),
        &["-73.0"; 6],
    );
    // Pressure -10.6 -> -106 -> clamp -100.
    assert_both_series(
        "ta.inflation_proxy_indicator(array.from(100, 0), array.from(100, 0), array.from(2, 0))\n",
        &bars_main(),
        &["-100.0"; 6],
    );
    assert_both_series(
        "ta.inflation_proxy_indicator(array.from(na), array.from(na), array.from(na))\n",
        &bars_main(),
        &["0.0"; 6],
    );
    assert_both_series(
        "ta.inflation_proxy_indicator(array.from(), array.from(), array.from())\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn intelligent_strategy_synthesizer_long_case() {
    let src = "ta.intelligent_strategy_synthesizer(array.from(1), array.from(1), array.from(0.2), array.from(1), \"trending_up\", \"balanced\")\n";
    assert_both_field_series(src, &bars_main(), "composite_signal", &["1.0"; 6]);
    assert_both_field_series(src, &bars_main(), "confidence_level", &["0.94"; 6]);
    assert_both_field_str(
        src,
        &bars_main(),
        "strategy_recommendation",
        &["conservative_long"; 6],
    );
    assert_both_field_series(src, &bars_main(), "risk_level", &["10.0"; 6]);
    assert_both_field_series(src, &bars_main(), "expected_return", &["3.0"; 6]);
    assert_both_field_str(src, &bars_main(), "holding_period", &["swing"; 6]);
    assert_both_field_series(src, &bars_main(), "stop_loss_priority", &["-0.2"; 6]);
    assert_both_field_series(src, &bars_main(), "take_profit_priority", &["1.0"; 6]);
    assert_both_field_series(src, &bars_main(), "regime_alignment", &["90.0"; 6]);
    assert_eq!(map_size(&run_bars(src, &bars_main())[0]), 9);
}

#[test]
fn intelligent_strategy_synthesizer_short_and_hold_cases() {
    let short = "ta.intelligent_strategy_synthesizer(array.from(-1), array.from(-1), array.from(0.2), array.from(-1), \"trending_down\", \"aggressive\")\n";
    assert_both_field_series(short, &bars_main(), "composite_signal", &["-1.0"; 6]);
    assert_both_field_str(
        short,
        &bars_main(),
        "strategy_recommendation",
        &["aggressive_short"; 6],
    );
    assert_both_field_series(short, &bars_main(), "risk_level", &["15.0"; 6]);
    assert_both_field_series(short, &bars_main(), "stop_loss_priority", &["-0.7"; 6]);
    assert_both_field_series(short, &bars_main(), "take_profit_priority", &["1.5"; 6]);
    assert_both_field_series(short, &bars_main(), "regime_alignment", &["90.0"; 6]);

    // Flat signal -> hold; volatile regime, conservative sizing.
    let hold = "ta.intelligent_strategy_synthesizer(array.from(0), array.from(0), array.from(0.5), array.from(0), \"volatile\", \"conservative\")\n";
    assert_both_field_str(hold, &bars_main(), "strategy_recommendation", &["hold"; 6]);
    assert_both_field_series(hold, &bars_main(), "confidence_level", &["0.1"; 6]);
    assert_both_field_series(hold, &bars_main(), "risk_level", &["12.5"; 6]);
    assert_both_field_series(hold, &bars_main(), "expected_return", &["0.0"; 6]);
    assert_both_field_str(hold, &bars_main(), "holding_period", &["position"; 6]);
    assert_both_field_series(hold, &bars_main(), "stop_loss_priority", &["-0.15"; 6]);
    assert_both_field_series(hold, &bars_main(), "take_profit_priority", &["0.5"; 6]);
    assert_both_field_series(hold, &bars_main(), "regime_alignment", &["30.0"; 6]);
}

#[test]
fn intelligent_strategy_synthesizer_defaults_and_ranging() {
    // Non-string condition/profile fall back to "ranging"/"balanced"; with a
    // full composite the ranging alignment is 50 + (1-1)*30 = 50.
    let src = "ta.intelligent_strategy_synthesizer(array.from(1), array.from(1), array.from(0.2), array.from(1), 0, 0)\n";
    assert_both_field_str(
        src,
        &bars_main(),
        "strategy_recommendation",
        &["conservative_long"; 6],
    );
    assert_both_field_series(src, &bars_main(), "regime_alignment", &["50.0"; 6]);

    // Empty histories -> trend/momentum/volume 0, volatility 0.5 -> hold,
    // ranging alignment 50 + (1-0)*30 = 80.
    let empty = "ta.intelligent_strategy_synthesizer(array.from(), array.from(), array.from(), array.from(), \"ranging\", \"balanced\")\n";
    assert_both_field_str(empty, &bars_main(), "strategy_recommendation", &["hold"; 6]);
    assert_both_field_series(empty, &bars_main(), "confidence_level", &["0.1"; 6]);
    assert_both_field_series(empty, &bars_main(), "risk_level", &["25.0"; 6]);
    assert_both_field_series(empty, &bars_main(), "regime_alignment", &["80.0"; 6]);
}

// ───────────────────────────── divergence / alignment ───────────────────────

#[test]
fn correlation_filter_agreement_and_divergence() {
    let mixed =
        "ta.correlation_filter(array.from(1, 1), array.from(1, 1), array.from(-1, -1), 3, 0.7)\n";
    assert_both_field_bool(mixed, &bars_main(), "is_correlated", &[false; 6]);
    assert_both_field_series(
        mixed,
        &bars_main(),
        "signal_agreement",
        &["33.333333333333336"; 6],
    );
    assert_both_field_series(mixed, &bars_main(), "divergence_count", &["2"; 6]);

    let aligned = "ta.correlation_filter(array.from(1), array.from(1), array.from(1), 3, 0.7)\n";
    assert_both_field_bool(aligned, &bars_main(), "is_correlated", &[true; 6]);
    assert_both_field_series(aligned, &bars_main(), "signal_agreement", &["100.0"; 6]);
    assert_both_field_series(aligned, &bars_main(), "divergence_count", &["0"; 6]);

    // na third signal -> only two valid last samples -> one pair, 100%.
    let two = "ta.correlation_filter(array.from(1), array.from(1), na, 3, 0.7)\n";
    assert_both_field_bool(two, &bars_main(), "is_correlated", &[true; 6]);
    assert_both_field_series(two, &bars_main(), "signal_agreement", &["100.0"; 6]);

    // Fewer than two valid signals -> zero.
    let one = "ta.correlation_filter(array.from(1), na, na, 3, 0.7)\n";
    assert_both_field_bool(one, &bars_main(), "is_correlated", &[false; 6]);
    assert_both_field_series(one, &bars_main(), "signal_agreement", &["0.0"; 6]);

    // Threshold 1.1 rejects a perfect agreement.
    let strict = "ta.correlation_filter(array.from(1), array.from(1), array.from(1), 3, 1.1)\n";
    assert_both_field_bool(strict, &bars_main(), "is_correlated", &[false; 6]);
}

#[test]
fn divergence_detector_arrays_and_warmup() {
    let bull = "ta.divergence_detector(array.from(30, 25, 20), array.from(1, 2, 3), 3)\n";
    assert_both_field_bool(bull, &bars_main(), "is_bullish", &[true; 6]);
    assert_both_field_bool(bull, &bars_main(), "is_bearish", &[false; 6]);
    assert_both_field_series(bull, &bars_main(), "strength", &["0.02"; 6]);

    let bear = "ta.divergence_detector(array.from(20, 25, 30), array.from(3, 2, 1), 3)\n";
    assert_both_field_bool(bear, &bars_main(), "is_bullish", &[false; 6]);
    assert_both_field_bool(bear, &bars_main(), "is_bearish", &[true; 6]);
    assert_both_field_series(bear, &bars_main(), "strength", &["0.02"; 6]);

    let none = "ta.divergence_detector(array.from(20, 25, 30), array.from(1, 2, 3), 3)\n";
    assert_both_field_bool(none, &bars_main(), "is_bullish", &[false; 6]);
    assert_both_field_bool(none, &bars_main(), "is_bearish", &[false; 6]);

    // Short history -> neutral; lookback <= 0 -> neutral.
    let short = "ta.divergence_detector(array.from(30, 25), array.from(1, 2), 3)\n";
    assert_both_field_bool(short, &bars_main(), "is_bullish", &[false; 6]);
    assert_both_field_series(short, &bars_main(), "strength", &["0.0"; 6]);
    let zero = "ta.divergence_detector(array.from(30, 25, 20), array.from(1, 2, 3), 0)\n";
    assert_both_field_series(zero, &bars_main(), "strength", &["0.0"; 6]);

    // Series warm-up: the first two bars have fewer than `lookback` samples.
    let warm = "ta.divergence_detector(close, open, 3)\n";
    assert_both_field_bool(
        warm,
        &bars_main(),
        "is_bullish",
        &[false, false, false, false, false, false],
    );
    assert_both_field_series(
        warm,
        &bars_main(),
        "strength",
        &["0.0", "0.0", "0.02", "0.0", "0.01", "0.04"],
    );
}

#[test]
fn momentum_divergence_arrays_and_warmup() {
    let bull = "ta.momentum_divergence(array.from(20, 10), array.from(1, 2), array.from(3, 4))\n";
    assert_both_field_str(bull, &bars_main(), "divergence_type", &["bullish"; 6]);
    assert_both_field_series(bull, &bars_main(), "strength", &["0.01"; 6]);
    assert_both_field_series(bull, &bars_main(), "bars_since", &["1"; 6]);

    let bear = "ta.momentum_divergence(array.from(10, 20), array.from(2, 1), array.from(4, 3))\n";
    assert_both_field_str(bear, &bars_main(), "divergence_type", &["bearish"; 6]);

    let none = "ta.momentum_divergence(array.from(10, 20), array.from(1, 2), array.from(3, 4))\n";
    assert_both_field_str(none, &bars_main(), "divergence_type", &["none"; 6]);

    // Short history -> neutral with bars_since 0.
    let short = "ta.momentum_divergence(array.from(10), array.from(1), array.from(3))\n";
    assert_both_field_str(short, &bars_main(), "divergence_type", &["none"; 6]);
    assert_both_field_series(short, &bars_main(), "bars_since", &["0"; 6]);

    // Series warm-up: bar 0 has one sample -> neutral.
    let warm = "ta.momentum_divergence(close, open, high)\n";
    assert_both_field_str(
        warm,
        &bars_main(),
        "divergence_type",
        &["none", "none", "none", "none", "none", "none"],
    );
    assert_both_field_series(
        warm,
        &bars_main(),
        "strength",
        &["0.0", "0.01", "0.01", "0.01", "0.02", "0.02"],
    );
}

#[test]
fn multi_timeframe_signal_values() {
    let up = "ta.multi_timeframe_signal(1, 1, 1, 0.33, 0.33, 0.34)\n";
    assert_both_field_series(up, &bars_main(), "combined_signal", &["1.0"; 6]);
    assert_both_field_series(up, &bars_main(), "signal_agreement", &["3"; 6]);
    assert_both_field_series(up, &bars_main(), "alignment_quality", &["100.0"; 6]);

    let down = "ta.multi_timeframe_signal(-1, -1, -1, 0.33, 0.33, 0.34)\n";
    assert_both_field_series(down, &bars_main(), "combined_signal", &["-1.0"; 6]);
    assert_both_field_series(down, &bars_main(), "signal_agreement", &["3"; 6]);

    let two = "ta.multi_timeframe_signal(1, 1, -1, 0.5, 0.3, 0.2)\n";
    assert_both_field_series(two, &bars_main(), "combined_signal", &["0.6"; 6]);
    assert_both_field_series(two, &bars_main(), "signal_agreement", &["2"; 6]);
    assert_both_field_series(
        two,
        &bars_main(),
        "alignment_quality",
        &["66.66666666666667"; 6],
    );

    let outer = "ta.multi_timeframe_signal(1, -1, 1, 0.5, 0.3, 0.2)\n";
    assert_both_field_series(outer, &bars_main(), "combined_signal", &["0.4"; 6]);
    assert_both_field_series(outer, &bars_main(), "signal_agreement", &["2"; 6]);

    let flat = "ta.multi_timeframe_signal(0, 0, 0, 0.33, 0.33, 0.34)\n";
    assert_both_field_series(flat, &bars_main(), "combined_signal", &["0.0"; 6]);
    assert_both_field_series(flat, &bars_main(), "signal_agreement", &["0"; 6]);
    assert_both_field_series(flat, &bars_main(), "alignment_quality", &["0.0"; 6]);

    let na = "ta.multi_timeframe_signal(na, na, na, na, na, na)\n";
    assert_both_field_series(na, &bars_main(), "combined_signal", &["0.0"; 6]);
    assert_both_field_series(na, &bars_main(), "signal_agreement", &["0"; 6]);
}

#[test]
fn signal_confluence_map_values() {
    let mixed = "m = map.new<string, float>()\nmap.put(m, \"a\", 1.0)\nmap.put(m, \"b\", -1.0)\nmap.put(m, \"c\", 0.0)\nta.signal_confluence(m)\n";
    assert_both_field_series(mixed, &bars_main(), "signal_count", &["2"; 6]);
    assert_both_field_series(
        mixed,
        &bars_main(),
        "confluence_level",
        &["0.6666666666666666"; 6],
    );
    assert_both_field_str(mixed, &bars_main(), "primary_signal", &["neutral"; 6]);

    let buy = "m = map.new<string, float>()\nmap.put(m, \"a\", 1.0)\nmap.put(m, \"b\", 2.0)\nmap.put(m, \"c\", 3.0)\nta.signal_confluence(m)\n";
    assert_both_field_series(buy, &bars_main(), "signal_count", &["3"; 6]);
    assert_both_field_series(buy, &bars_main(), "confluence_level", &["1.0"; 6]);
    assert_both_field_str(buy, &bars_main(), "primary_signal", &["buy"; 6]);

    let sell = "m = map.new<string, float>()\nmap.put(m, \"a\", -1.0)\nmap.put(m, \"b\", -2.0)\nta.signal_confluence(m)\n";
    assert_both_field_series(sell, &bars_main(), "signal_count", &["2"; 6]);
    assert_both_field_series(sell, &bars_main(), "confluence_level", &["1.0"; 6]);
    assert_both_field_str(sell, &bars_main(), "primary_signal", &["sell"; 6]);

    let zeros = "m = map.new<string, float>()\nmap.put(m, \"a\", 0.0)\nmap.put(m, \"b\", 0.0)\nta.signal_confluence(m)\n";
    assert_both_field_series(zeros, &bars_main(), "signal_count", &["0"; 6]);
    assert_both_field_series(zeros, &bars_main(), "confluence_level", &["0.0"; 6]);
    assert_both_field_str(zeros, &bars_main(), "primary_signal", &["neutral"; 6]);

    // Empty map and non-map argument -> empty signal set.
    let empty = "ta.signal_confluence(map.new<string, float>())\n";
    assert_both_field_series(empty, &bars_main(), "signal_count", &["0"; 6]);
    assert_both_field_series(empty, &bars_main(), "confluence_level", &["0.0"; 6]);
    let scalar = "ta.signal_confluence(5)\n";
    assert_both_field_series(scalar, &bars_main(), "signal_count", &["0"; 6]);
    assert_both_field_str(scalar, &bars_main(), "primary_signal", &["neutral"; 6]);
}

// ───────────────────────────── spreads / volume profile ─────────────────────

#[test]
fn spread_analysis_arrays_and_warmup() {
    let increasing =
        "ta.spread_analysis(array.from(100, 101, 102), array.from(102, 104, 107), 3)\n";
    assert_both_field_series(
        increasing,
        &bars_main(),
        "avg_spread",
        &["3.3333333333333335"; 6],
    );
    assert_both_field_series(
        increasing,
        &bars_main(),
        "spread_percent",
        &["3.1897926634768745"; 6],
    );
    assert_both_field_str(increasing, &bars_main(), "spread_trend", &["increasing"; 6]);

    let decreasing =
        "ta.spread_analysis(array.from(100, 101, 102), array.from(102, 102, 102), 3)\n";
    assert_both_field_series(decreasing, &bars_main(), "avg_spread", &["1.5"; 6]);
    assert_both_field_series(
        decreasing,
        &bars_main(),
        "spread_percent",
        &["1.4705882352941178"; 6],
    );
    assert_both_field_str(decreasing, &bars_main(), "spread_trend", &["decreasing"; 6]);

    let stable = "ta.spread_analysis(array.from(100, 101, 102), array.from(102, 103, 104), 3)\n";
    assert_both_field_series(stable, &bars_main(), "avg_spread", &["2.0"; 6]);
    assert_both_field_series(
        stable,
        &bars_main(),
        "spread_percent",
        &["1.941747572815534"; 6],
    );
    assert_both_field_str(stable, &bars_main(), "spread_trend", &["stable"; 6]);

    // No valid `ask > bid > 0` pair -> defaults.
    let invalid = "ta.spread_analysis(array.from(0, 0, 0), array.from(1, 1, 1), 3)\n";
    assert_both_field_series(invalid, &bars_main(), "avg_spread", &["0.0"; 6]);
    assert_both_field_str(invalid, &bars_main(), "spread_trend", &["stable"; 6]);

    // Series warm-up: bars 0-1 have fewer than `period` samples.
    let warm = "ta.spread_analysis(close, high, 3)\n";
    assert_both_field_series(
        warm,
        &bars_main(),
        "avg_spread",
        &[
            "0.0",
            "0.0",
            "1.3333333333333333",
            "1.3333333333333333",
            "1.3333333333333333",
            "1.3333333333333333",
        ],
    );
    assert_both_field_series(
        warm,
        &bars_main(),
        "spread_percent",
        &[
            "0.0",
            "0.0",
            "11.11111111111111",
            "9.876543209876543",
            "8.602150537634408",
            "8.88888888888889",
        ],
    );
    assert_both_field_str(
        warm,
        &bars_main(),
        "spread_trend",
        &[
            "stable",
            "stable",
            "increasing",
            "stable",
            "decreasing",
            "increasing",
        ],
    );
}

#[test]
fn volume_profile_high_values_and_na() {
    let src = "ta.volume_profile_high(array.from(10, 20, 30), array.from(100, 300, 200))\n";
    assert_both_series(src, &bars_main(), &["20.0"; 6]);

    // Ties keep the first strictly-highest sample.
    let tie = "ta.volume_profile_high(array.from(10, 20, 30), array.from(100, 100, 100))\n";
    assert_both_series(tie, &bars_main(), &["10.0"; 6]);

    // The highest-volume price is na -> 0.0.
    let na_price = "ta.volume_profile_high(array.from(10, na, 30), array.from(100, 200, 50))\n";
    assert_both_series(na_price, &bars_main(), &["0.0"; 6]);

    // Unequal / empty lists -> 0.0.
    let unequal = "ta.volume_profile_high(array.from(10, 20), array.from(100))\n";
    assert_both_series(unequal, &bars_main(), &["0.0"; 6]);
    let empty = "ta.volume_profile_high(array.from(), array.from())\n";
    assert_both_series(empty, &bars_main(), &["0.0"; 6]);

    // Series: the max-volume bar is the current bar (volumes rise every bar).
    assert_both_series(
        "ta.volume_profile_high(close, volume)\n",
        &bars_main(),
        &["10.0", "12.0", "11.0", "13.0", "15.0", "14.0"],
    );
}

#[test]
fn volume_profile_low_arrays_and_warmup() {
    let src = "ta.volume_profile_low(array.from(10, 12, 11), array.from(100, 200, 300), 3, 2)\n";
    assert_both_series(src, &bars_main(), &["10.0"; 6]);

    // Flat window -> min price.
    let flat = "ta.volume_profile_low(array.from(10, 10, 10), array.from(100, 200, 300), 3, 2)\n";
    assert_both_series(flat, &bars_main(), &["10.0"; 6]);

    // na pairs are dropped; 10 (bucket 0, 100) beats 12 (bucket 1, 300).
    let na_pair =
        "ta.volume_profile_low(array.from(10, na, 12), array.from(100, 200, 300), 3, 2)\n";
    assert_both_series(na_pair, &bars_main(), &["10.0"; 6]);

    // period <= 0 / levels <= 0 / short history -> the last close.
    let zero_period =
        "ta.volume_profile_low(array.from(10, 12, 11), array.from(100, 200, 300), 0, 2)\n";
    assert_both_series(zero_period, &bars_main(), &["11.0"; 6]);
    let zero_levels =
        "ta.volume_profile_low(array.from(10, 12, 11), array.from(100, 200, 300), 3, 0)\n";
    assert_both_series(zero_levels, &bars_main(), &["11.0"; 6]);
    let short = "ta.volume_profile_low(array.from(10, 12), array.from(100, 200), 3, 2)\n";
    assert_both_series(short, &bars_main(), &["12.0"; 6]);

    // Series warm-up: bars 0-1 short, then the LVN of the last three closes.
    assert_both_series(
        "ta.volume_profile_low(close, volume, 3, 2)\n",
        &bars_main(),
        &["10.0", "12.0", "10.0", "11.0", "11.0", "13.0"],
    );
}

#[test]
fn volume_weighted_momentum_values_and_na() {
    assert_both_series(
        "ta.volume_weighted_momentum(close, volume, 2)\n",
        &bars_main(),
        &[
            "na",
            "2.0",
            "0.2",
            "0.7142857142857143",
            "2.0",
            "0.36363636363636365",
        ],
    );

    // length <= 0 -> na.
    assert_both_series(
        "ta.volume_weighted_momentum(close, volume, 0)\n",
        &bars_main(),
        &["na"; 6],
    );

    // na price on bar 2 poisons the next three windows; bar 5 recovers.
    assert_both_series(
        "ta.volume_weighted_momentum(close, volume, 2)\n",
        &bars_na(),
        &["na", "2.0", "na", "na", "na", "0.36363636363636365"],
    );

    // length 1 on the first bar has no previous price -> 0.0 (zero sums).
    assert_both_series(
        "ta.volume_weighted_momentum(close, volume, 1)\n",
        &bars_main(),
        &["0.0", "2.0", "-1.0", "2.0", "2.0", "-1.0"],
    );
}

// ───────────────────────────── arity / spans ────────────────────────────────

#[test]
fn arity_errors_carry_spans() {
    let cases: &[(&str, usize)] = &[
        ("ta.bid_ask_imbalance(1, 2, 3)\n", 4),
        ("ta.breakout_detection(1, 2)\n", 3),
        ("ta.contrarian_signal(1, 2)\n", 3),
        ("ta.correlation_filter(1, 2, 3, 4)\n", 5),
        ("ta.divergence_detector(1, 2)\n", 3),
        ("ta.economic_impact_score(1, 2)\n", 3),
        ("ta.employment_cycle_indicator(1, 2)\n", 3),
        ("ta.gdp_growth_proxy(1, 2)\n", 3),
        ("ta.inflation_proxy_indicator(1, 2)\n", 3),
        ("ta.intelligent_strategy_synthesizer(1, 2, 3, 4, 5)\n", 6),
        ("ta.momentum_divergence(1, 2)\n", 3),
        ("ta.multi_timeframe_signal(1, 2, 3, 4, 5)\n", 6),
        ("ta.signal_confluence()\n", 1),
        ("ta.spread_analysis(1, 2)\n", 3),
        ("ta.volume_profile_high(1)\n", 2),
        ("ta.volume_profile_low(1, 2, 3)\n", 4),
        ("ta.volume_weighted_momentum(1, 2)\n", 3),
    ];
    for (src, want) in cases {
        assert_err_both(src, &format!("takes {want} argument"));
    }
}

#[test]
fn arity_rejects_extra_arguments() {
    assert_err_both("ta.bid_ask_imbalance(1, 2, 3, 4, 5)\n", "takes 4 argument");
    assert_err_both("ta.signal_confluence(1, 2)\n", "takes 1 argument");
    assert_err_both(
        "ta.intelligent_strategy_synthesizer(1, 2, 3, 4, 5, 6, 7)\n",
        "takes 6 argument",
    );
    assert_err_both("ta.volume_profile_low(1, 2, 3, 4, 5)\n", "takes 4 argument");
}

#[test]
fn non_integral_period_is_a_spanned_error() {
    assert_err_both(
        "ta.correlation_filter(1, 2, 3, 2.5, 0.7)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.divergence_detector(array.from(1, 2), array.from(1, 2), 2.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.spread_analysis(array.from(1), array.from(2), 2.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.volume_profile_low(array.from(1), array.from(2), 2.5, 2)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.volume_profile_low(array.from(1), array.from(2), 2, 2.5)\n",
        "must be an integer",
    );
    assert_err_both(
        "ta.volume_weighted_momentum(close, volume, 2.5)\n",
        "must be an integer",
    );
}
