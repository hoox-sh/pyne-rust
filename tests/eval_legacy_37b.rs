// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare extensions, batch 5: the 20 highest-value names from
//! `parity/gaps.json`'s bare extension bucket — `alert`, `box`, `adx`,
//! `fixnan`, `tickerid`, `macd_signal`, `trend_strength`, `risk_reward_ratio`,
//! `liquidity_score`, `volume_momentum`, `momentum_filter`, `kelly_criterion`,
//! `position_sizing`, `order_flow_imbalance`, `profit_lock_level`,
//! `probability_of_movement`, `mean_reversion_score`, `fear_greed_index`,
//! `gamma_levels`, `acceleration_factor`.
//!
//! **Interpreter-only.** `src/eval/legacy.rs` tags are not lowered by
//! `src/ir/**`; every fixture here runs through `eval_bars` and no compiled
//! parity is claimed. Expected values are hand-computed from the PYNE 0.7.6
//! handler formulas (the same formulas copied into the module), not echoed
//! from the Rust implementation.
//!
//! PYNE heuristics deliberately keep their magic constants: e.g.
//! `liquidity_score`'s 0.4/0.3/0.3 mix, `trend_strength`'s 0.6/40 weights,
//! `probability_of_movement`'s `*0.8 + 0.1`, and `fear_greed_index`'s
//! chart-adjacent blend. `box(x)` is the `_handle_type_cast` identity cast;
//! `box.new` keeps resolving through the `box` namespace.

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_from_closes_volumes(closes: &[f64], volumes: &[f64]) -> Vec<Bar> {
    closes
        .iter()
        .zip(volumes.iter())
        .enumerate()
        .map(|(i, (&c, &v))| Bar::new(c, c + 0.5, c - 0.5, c, v, (i as i64 + 1) * 1000))
        .collect()
}

fn bars_ohlcv(rows: &[(f64, f64, f64, f64)], volume: f64) -> Vec<Bar> {
    rows.iter()
        .enumerate()
        .map(|(i, &(o, h, l, c))| Bar::new(o, h, l, c, volume, (i as i64 + 1) * 1000))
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

fn assert_arrays(actual: &[Value], expected: &[&[&str]]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        match got {
            Value::Array(items) => {
                let items = items.borrow();
                assert_eq!(items.len(), want.len(), "bar {i}: arity");
                for (j, (g, w)) in items.iter().zip(want.iter()).enumerate() {
                    let wv: f64 = w.parse().expect("bad literal");
                    let gv = num(g).unwrap_or_else(|| panic!("bar {i} elem {j}: not a number"));
                    assert!(
                        (gv - wv).abs() < 1e-6,
                        "bar {i} elem {j}: got {gv}, want {wv}"
                    );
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

fn string(v: &Value) -> &str {
    match v {
        Value::Str(s) => s,
        other => panic!("expected string, got {other:?}"),
    }
}

// ─────────────────────────── alert ───────────────────────────

#[test]
fn alert_returns_pine_void() {
    // PYNE `_builtin_alert` returns None; zero-arg is a soft no-op.
    for src in [
        "alert(\"hi\")\n",
        "alert()\n",
        "alert(\"hi\", \"once_per_bar\")\n",
    ] {
        let out = run(src);
        assert_eq!(out.len(), 8);
        assert!(out.iter().all(|v| matches!(v, Value::Na)), "{src}");
    }
}

// ─────────────────────────── box ───────────────────────────

#[test]
fn box_is_identity_type_cast() {
    assert!(run("box(na)\n").iter().all(|v| matches!(v, Value::Na)));
    let out = run("box(42)\n");
    assert!(out.iter().all(|v| matches!(v, Value::Int(42))), "{out:?}");
    let out = run("box(1.5)\n");
    assert!(out
        .iter()
        .all(|v| matches!(v, Value::Float(f) if (*f - 1.5).abs() < 1e-9)));
}

#[test]
fn box_namespace_still_resolves_for_new() {
    // The bare-call path resolves `box` to the legacy tag; `box.new` is an
    // attribute callee and must keep using the namespace.
    let script = parse("box.new(0, 10.0, 5, 20.0)\n").unwrap();
    let out = eval_bars_full(&script, &bars()).unwrap();
    // Runs on every bar: one record per bar, matching `eval_box_35c`.
    assert_eq!(
        out.boxes.len(),
        8,
        "box.new must still record a box per bar"
    );
    assert_eq!(out.values.last(), Some(&Value::Box(7)));
}

// ─────────────────────────── adx ───────────────────────────

#[test]
fn adx_matches_ta_adx_and_warms_up() {
    // Same PYNE `_adx` port as `ta.adx`; the first `period` bars report 0.0.
    let bare = run("adx(2)\n");
    let namespaced = run("ta.adx(2)\n");
    assert_eq!(bare.len(), namespaced.len());
    for (i, (a, b)) in bare.iter().zip(namespaced.iter()).enumerate() {
        let av = num(a).unwrap_or_else(|| panic!("bar {i}: bare not numeric"));
        let bv = num(b).unwrap_or_else(|| panic!("bar {i}: ta.adx not numeric"));
        assert!((av - bv).abs() < 1e-9, "bar {i}: {av} != {bv}");
    }
    assert_eq!(num(&bare[0]), Some(0.0));
    assert_eq!(num(&bare[1]), Some(0.0));
}

#[test]
fn adx_two_period_form_and_explicit_series() {
    let a = run("adx(2, 2)\n");
    let b = run("adx(high, low, close, 2)\n");
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        let xv = num(x).unwrap_or_else(|| panic!("bar {i}: not numeric"));
        let yv = num(y).unwrap_or_else(|| panic!("bar {i}: not numeric"));
        assert!((xv - yv).abs() < 1e-9, "bar {i}: {xv} != {yv}");
    }
}

// ─────────────────────────── fixnan ───────────────────────────

#[test]
fn fixnan_carries_forward_per_call_site() {
    // close == 20 only on bar 1; the value 7 then carries to every later bar.
    assert_series(
        &run("fixnan(close == 20 ? 7 : na)\n"),
        &["na", "7", "7", "7", "7", "7", "7", "7"],
    );
}

#[test]
fn fixnan_does_not_zero_seed() {
    assert_series(&run("fixnan(na)\n"), &["na"; 8]);
}

#[test]
fn fixnan_preserves_int_and_bool() {
    let out = run("fixnan(true)\n");
    assert!(out.iter().all(|v| matches!(v, Value::Bool(true))));
    let out = run("fixnan(3)\n");
    assert!(out.iter().all(|v| matches!(v, Value::Int(3))));
}

// ─────────────────────────── tickerid ───────────────────────────

#[test]
fn tickerid_builds_v4_identifiers() {
    assert_eq!(
        string(&run("tickerid(\"NASDAQ\", \"AAPL\")\n")[0]),
        "NASDAQ:AAPL"
    );
    assert_eq!(string(&run("tickerid(\"AAPL\")\n")[0]), "AAPL");
    assert_eq!(string(&run("tickerid(na)\n")[0]), "");
    assert_eq!(
        string(&run("tickerid(\"  NASDAQ \", \" AAPL \")\n")[0]),
        "NASDAQ:AAPL"
    );
}

// ─────────────────────────── macd_signal ───────────────────────────

#[test]
fn macd_signal_is_macd_minus_signal() {
    assert_series(&run("macd_signal(10, 7)\n"), &["3"; 8]);
    assert_series(&run("macd_signal(na, 7)\n"), &["na"; 8]);
    assert_series(&run("macd_signal(10, na)\n"), &["na"; 8]);
}

// ─────────────────────────── trend_strength ───────────────────────────

#[test]
fn trend_strength_weights_are_pyne_parity() {
    // 50*0.6 + (|70-50|/50)*40 = 30 + 16 = 46.
    assert_series(&run("trend_strength(14, 50, 70)\n"), &["46"; 8]);
    // ADX clamps at 100: 100*0.6 + (|100-50|/50)*40 = 60 + 40 = 100.
    assert_series(&run("trend_strength(14, 200, 100)\n"), &["100"; 8]);
    assert_series(&run("trend_strength(14, 0, 50)\n"), &["0"; 8]);
    // Non-numeric defaults: ADX 20, RSI 50 -> 12.
    assert_series(&run("trend_strength(14, na, na)\n"), &["12"; 8]);
}

// ─────────────────────────── risk_reward_ratio ───────────────────────────

#[test]
fn risk_reward_ratio_values_and_zero_risk_na() {
    // (110 - 100) / (100 - 95) = 2.
    assert_series(&run("risk_reward_ratio(100, 95, 110)\n"), &["2"; 8]);
    assert_series(&run("risk_reward_ratio(100, 100, 110)\n"), &["na"; 8]);
    // Negative risk keeps PYNE's sign.
    assert_series(&run("risk_reward_ratio(100, 105, 110)\n"), &["-2"; 8]);
}

// ─────────────────────────── liquidity_score ───────────────────────────

#[test]
fn liquidity_score_warmup_and_pyne_mix() {
    // closes 1,2; volumes 1000,3000; volatility = close; spread = 0.1.
    // Bar 1: warm-up -> 50.
    // Bar 2: vol_avg 2000 -> 20; vola_avg 1.5 -> 25; spread 0.1 -> 90;
    //        20*0.4 + 25*0.3 + 90*0.3 = 8 + 7.5 + 27 = 42.5.
    let bars = bars_from_closes_volumes(&[1.0, 2.0], &[1000.0, 3000.0]);
    assert_series(
        &run_bars("liquidity_score(volume, close, 0.1, 2)\n", &bars),
        &["50", "42.5"],
    );
}

#[test]
fn liquidity_score_zero_period_is_fifty() {
    assert_series(&run("liquidity_score(1, 1, 1, 0)\n"), &["50"; 8]);
}

// ─────────────────────────── volume_momentum ───────────────────────────

#[test]
fn volume_momentum_is_sma_roc() {
    // volumes 100,100,200,400; period 2.
    // Bar 3: old mean(100,100)=100, new mean(100,200)=150 -> +50%.
    // Bar 4: old mean(100,200)=150, new mean(200,400)=300 -> +100%.
    let bars = bars_from_closes_volumes(&[1.0, 2.0, 3.0, 4.0], &[100.0, 100.0, 200.0, 400.0]);
    assert_series(
        &run_bars("volume_momentum(volume, 2)\n", &bars),
        &["0", "0", "50", "100"],
    );
}

#[test]
fn volume_momentum_zero_period_is_zero() {
    assert_series(&run("volume_momentum(volume, 0)\n"), &["0"; 8]);
}

// ─────────────────────────── momentum_filter ───────────────────────────

#[test]
fn momentum_filter_is_volume_weighted_mean() {
    // closes 1,2,3; volumes 100,300,100; period 2.
    // Bar 2: (1*100 + 2*300) / 400 = 1.75.
    // Bar 3: (2*300 + 3*100) / 400 = 2.25.
    let bars = bars_from_closes_volumes(&[1.0, 2.0, 3.0], &[100.0, 300.0, 100.0]);
    assert_series(
        &run_bars("momentum_filter(close, volume, 2)\n", &bars),
        &["0", "1.75", "2.25"],
    );
}

// ─────────────────────────── kelly_criterion ───────────────────────────

#[test]
fn kelly_criterion_values() {
    // (0.6*2 - 0.4*1) / 2 = 0.4.
    assert_series(&run("kelly_criterion(0.6, 2, 1)\n"), &["0.4"; 8]);
    // Zero avg win -> 0; negative Kelly floors at 0.
    assert_series(&run("kelly_criterion(0.6, 0, 1)\n"), &["0"; 8]);
    assert_series(&run("kelly_criterion(0.2, 1, 5)\n"), &["0"; 8]);
}

// ─────────────────────────── position_sizing ───────────────────────────

#[test]
fn position_sizing_values() {
    // 10000 * 1% / |100 - 95| = 20.
    assert_series(&run("position_sizing(10000, 1, 100, 95)\n"), &["20"; 8]);
    assert_series(&run("position_sizing(10000, 1, 100, 100)\n"), &["0"; 8]);
    // Non-numeric defaults: 10000 / 0.01% / 100 / 95 -> 0.2.
    assert_series(&run("position_sizing(na, na, na, na)\n"), &["0.2"; 8]);
}

// ─────────────────────────── order_flow_imbalance ───────────────────────────

#[test]
fn order_flow_imbalance_values() {
    // Both closes above the bar midpoint -> all buy -> 1.0 after warm-up.
    let bars = bars_ohlcv(&[(10.0, 11.0, 9.0, 10.5), (10.0, 12.0, 10.0, 11.5)], 100.0);
    assert_series(
        &run_bars("order_flow_imbalance(high, low, close, volume, 2)\n", &bars),
        &["0", "1"],
    );
}

#[test]
fn order_flow_imbalance_mixed_is_zero() {
    // One buy and one sell of equal volume -> 0.
    let bars = bars_ohlcv(&[(10.0, 11.0, 9.0, 10.5), (10.0, 12.0, 10.0, 10.5)], 100.0);
    assert_series(
        &run_bars("order_flow_imbalance(high, low, close, volume, 2)\n", &bars),
        &["0", "0"],
    );
}

// ─────────────────────────── profit_lock_level ───────────────────────────

#[test]
fn profit_lock_level_long_and_short() {
    // Long: max(100*0.9, 110*(1-0.05)) = max(90, 104.5) = 104.5.
    assert_series(
        &run("profit_lock_level(100, 110, 0.05, 1)\n"),
        &["104.5"; 8],
    );
    // Short: min(100*1.1, 90*(1+0.05)) = min(110, 94.5) = 94.5.
    assert_series(&run("profit_lock_level(100, 90, 0.05, -1)\n"), &["94.5"; 8]);
}

// ─────────────────────────── probability_of_movement ───────────────────────────

#[test]
fn probability_of_movement_values() {
    // |110-100| / (5*sqrt(4)) = 1 -> 1*0.8 + 0.1 = 0.9.
    assert_series(
        &run("probability_of_movement(100, 110, 5, 4)\n"),
        &["0.9"; 8],
    );
    assert_series(&run("probability_of_movement(0, 110, 5, 4)\n"), &["0.5"; 8]);
    assert_series(
        &run("probability_of_movement(100, 110, 0, 4)\n"),
        &["0.5"; 8],
    );
    // period 0 -> expected move 0 -> 0.5.
    assert_series(
        &run("probability_of_movement(100, 110, 5, 0)\n"),
        &["0.5"; 8],
    );
}

// ─────────────────────────── mean_reversion_score ───────────────────────────

#[test]
fn mean_reversion_score_warmup_and_score() {
    // period 2: bar 1 warm-up 50; bar 2 |110-100|/2*20 = 100.
    let bars = bars_from_closes_volumes(&[10.0, 110.0], &[1000.0, 1000.0]);
    assert_series(
        &run_bars("mean_reversion_score(close, 100, 2, 2)\n", &bars),
        &["50", "100"],
    );
}

#[test]
fn mean_reversion_score_zero_stdev_is_fifty() {
    assert_series(&run("mean_reversion_score(close, 100, 0, 1)\n"), &["50"; 8]);
}

// ─────────────────────────── fear_greed_index ───────────────────────────

#[test]
fn fear_greed_index_pyne_blend() {
    // (20 + 10 + 10 + 10) / 4 = 12.5.
    assert_series(&run("fear_greed_index(70, 3, 0.8, 0.6)\n"), &["12.5"; 8]);
    // All defaults -> 0.
    assert_series(&run("fear_greed_index(na, na, na, na)\n"), &["0"; 8]);
    // (0, 0, 3, 0) -> (-50 - 20 - 100 - 50) / 4 = -55 (not clamped).
    assert_series(&run("fear_greed_index(0, 0, 3, 0)\n"), &["-55"; 8]);
    // Extreme inputs clamp to -100 / 100.
    assert_series(&run("fear_greed_index(-1000, -100, 3, 0)\n"), &["-100"; 8]);
    assert_series(&run("fear_greed_index(1000, 100, 0, 1)\n"), &["100"; 8]);
}

// ─────────────────────────── gamma_levels ───────────────────────────

#[test]
fn gamma_levels_is_pyne_volatility_band() {
    // 0.02 * sqrt(4) = 0.04; 100 * 0.04 = 4 -> [104, 96].
    let band_row: &[&str] = &["104", "96"];
    let band: &[&[&str]] = &[band_row; 8];
    assert_arrays(&run("gamma_levels(0.02, 100, 4)\n"), band);
    let flat_row: &[&str] = &["100", "100"];
    let flat: &[&[&str]] = &[flat_row; 8];
    assert_arrays(&run("gamma_levels(0.02, 100, 0)\n"), flat);
}

// ─────────────────────────── acceleration_factor ───────────────────────────

#[test]
fn acceleration_factor_values() {
    // closes 1,1,2; period 2. Bar 3: old mean(1,1)=1, new 2 -> 1.0.
    let bars = bars_from_closes_volumes(&[1.0, 1.0, 2.0], &[1000.0; 3]);
    assert_series(
        &run_bars("acceleration_factor(close, 2)\n", &bars),
        &["0", "0", "1"],
    );
}

#[test]
fn acceleration_factor_zero_period_is_zero() {
    assert_series(&run("acceleration_factor(close, 0)\n"), &["0"; 8]);
}

// ─────────────────────────── spans ───────────────────────────

#[test]
fn arity_errors_carry_spans() {
    assert_span(&run_err("macd_signal(1)\n"), "takes 2");
    assert_span(&run_err("trend_strength(1, 2)\n"), "takes 3");
    assert_span(&run_err("risk_reward_ratio(1, 2)\n"), "takes 3");
    assert_span(&run_err("liquidity_score(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("volume_momentum(1)\n"), "takes 2");
    assert_span(&run_err("momentum_filter(1, 2)\n"), "takes 3");
    assert_span(&run_err("kelly_criterion(1, 2)\n"), "takes 3");
    assert_span(&run_err("position_sizing(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("order_flow_imbalance(1, 2, 3, 4)\n"), "takes 5");
    assert_span(&run_err("profit_lock_level(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("probability_of_movement(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("mean_reversion_score(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("fear_greed_index(1, 2, 3)\n"), "takes 4");
    assert_span(&run_err("gamma_levels(1, 2)\n"), "takes 3");
    assert_span(&run_err("acceleration_factor(1)\n"), "takes 2");
    assert_span(&run_err("tickerid(1, 2, 3)\n"), "takes 0..=2");
    assert_span(&run_err("box(1, 2)\n"), "takes 0..=1");
}

#[test]
fn non_integral_period_errors_with_span() {
    assert_span(
        &run_err("liquidity_score(1, 1, 1, 1.5)\n"),
        "must be a positive integer",
    );
    assert_span(
        &run_err("volume_momentum(volume, 1.5)\n"),
        "must be a positive integer",
    );
}

#[test]
fn adx_type_error_carries_span() {
    assert_span(&run_err("adx(\"nope\")\n"), "adx");
}
