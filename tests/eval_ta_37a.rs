// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 37a: PYNE-extension `ta.*` batch 1 — the first 20 of the 55 names
//! missing from `parity/gaps.json` (PYNE 0.7.6).
//!
//! Every expected value is derived from the matching PYNE handler:
//! `acceleration_factor`, `comovement`, `liquidity_score`,
//! `market_condition`, `mean_reversion_score`, `momentum_filter`,
//! `order_flow_imbalance`, `rsi_divergence`, `volatility_regime` follow the
//! bar-mode `_*_inc_update` kernels; `crowd_sentiment`, `fear_greed_index`,
//! `gamma_levels`, `kelly_criterion`, `max_loss_level`, `position_sizing`,
//! `profit_lock_level`, `risk_reward_ratio`, `smart_money_flow`,
//! `trend_strength`, `voi` follow the stateless scalar path.
//!
//! Formulas:
//!   acceleration_factor = clamp((new - mean(old)) / mean(old), -2, 2) over
//!                         the last period+1 momentum samples
//!   comovement          = 100 * same-direction Δ pairs / (length - 1)
//!   crowd_sentiment     = clamp(((p+v+t)/3)*100, 0, 100)
//!   fear_greed_index    = clamp((rsi_fear+vix_fear+pc_fear+breadth_fear)/4,
//!                         -100, 100)
//!   gamma_levels        = [price + price*vol*sqrt(period),
//!                          price - price*vol*sqrt(period)]
//!   kelly_criterion     = max(0, (p*b - (1-p)*a) / b)
//!   liquidity_score     = clamp(0.4*vol_score + 0.3*volatility_score +
//!                         0.3*spread_score, 0, 100)
//!   market_condition    = volatile | trending_up | trending_down | ranging
//!   max_loss_level      = max(0, entry - (account*pct/100)/(account/entry))
//!   mean_reversion_score= clamp(min(100, |close-sma|/stdev*20), 0, 100)
//!   momentum_filter     = sum(m_i*v_i) / sum(numeric v_i)
//!   order_flow_imbalance= (buy - sell) / (buy + sell), close vs bar midpoint
//!   position_sizing     = max(0, account*risk%/|entry-stop|)
//!   profit_lock_level   = long max(entry*0.9, current*(1-trail));
//!                         short min(entry*1.1, current*(1+trail))
//!   risk_reward_ratio   = (target - entry) / (entry - stop)
//!   rsi_divergence      = (rsi - min)/(max - min)*2 - 1 over the last
//!                         period+1 samples
//!   smart_money_flow    = ±min(1, volume/5000)*0.8 when price/time agree
//!   trend_strength      = clamp(clamp(adx,0,100)*0.6 + |rsi-50|/50*40, 0, 100)
//!   voi                 = (buy - sell) / (buy + sell)
//!   volatility_regime   = low | extreme | high | medium over the last period
//!
//! Every value test runs both the interpreter and the IR engine and asserts
//! they agree. Arity errors are checked for a span in both engines.

use pyne::eval::{eval_bars, Bar, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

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

/// Same as [`bars_main`] but close is na on bar 2.
fn bars_na() -> Vec<Bar> {
    let mut rows = bars_main();
    rows[2] = Bar::new(f64::NAN, f64::NAN, f64::NAN, f64::NAN, 300.0, 3000);
    rows
}

/// One close per bar; high/low are ±0.5 around it, volume constant.
fn bars_closes(closes: &[f64]) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 0.5, c - 0.5, c, 1000.0, (i as i64 + 1) * 1000))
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

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s.as_ref()),
        _ => None,
    }
}

/// na-aware equality, recursing into Pine tuples (arrays) and strings.
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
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

fn assert_both_str_series(src: &str, bars: &[Bar], expected: &[&str]) {
    assert_str_series(&run_bars(src, bars), expected);
    assert_str_series(&run_ir_bars(src, bars), expected);
    assert_ir_agrees(src, bars);
}

fn assert_both_arrays(src: &str, bars: &[Bar], expected: &[&[&str]]) {
    assert_arrays(&run_bars(src, bars), expected);
    assert_arrays(&run_ir_bars(src, bars), expected);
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

// ───────────────────────────── stateless scalars ─────────────────────────────

#[test]
fn voi_values_and_na() {
    // (30-10)/40 = 0.5 every bar.
    assert_both_series("ta.voi(30, 10)\n", &bars_main(), &["0.5"; 6]);
    // na operands fall back to 0 -> zero total -> 0.
    assert_both_series("ta.voi(na, na)\n", &bars_main(), &["0.0"; 6]);
    // Only sell volume -> -1.
    assert_both_series("ta.voi(0, 5)\n", &bars_main(), &["-1.0"; 6]);
}

#[test]
fn kelly_criterion_values_and_na() {
    // (0.6*2 - 0.4*1) / 2 = 0.4.
    assert_both_series(
        "ta.kelly_criterion(0.6, 2.0, 1.0)\n",
        &bars_main(),
        &["0.4"; 6],
    );
    // na -> defaults (0.5, 1, 1) -> 0.
    assert_both_series(
        "ta.kelly_criterion(na, na, na)\n",
        &bars_main(),
        &["0.0"; 6],
    );
    // avg_win == 0 -> 0 (PYNE guard).
    assert_both_series("ta.kelly_criterion(0.6, 0, 1)\n", &bars_main(), &["0.0"; 6]);
}

#[test]
fn position_sizing_values_and_na() {
    // 10000*1% / |100-95| = 20.
    assert_both_series(
        "ta.position_sizing(10000, 1, 100, 95)\n",
        &bars_main(),
        &["20.0"; 6],
    );
    // PYNE quirk: the na default for risk_pct is 0.01, then the formula divides
    // by 100 again -> 10000*(0.01/100)/5 = 0.2.
    assert_both_series(
        "ta.position_sizing(na, na, na, na)\n",
        &bars_main(),
        &["0.2"; 6],
    );
    // Zero stop distance -> 0.
    assert_both_series(
        "ta.position_sizing(10000, 1, 100, 100)\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn risk_reward_ratio_values_and_na() {
    // (110-100)/(100-95) = 2.
    assert_both_series(
        "ta.risk_reward_ratio(100, 95, 110)\n",
        &bars_main(),
        &["2.0"; 6],
    );
    // Zero risk -> na.
    assert_both_series(
        "ta.risk_reward_ratio(100, 100, 110)\n",
        &bars_main(),
        &["na"; 6],
    );
    // na -> defaults all 0 -> zero risk -> na.
    assert_both_series(
        "ta.risk_reward_ratio(na, na, na)\n",
        &bars_main(),
        &["na"; 6],
    );
}

#[test]
fn max_loss_level_values_and_na() {
    // 100 - (10000*1%/100 shares) = 99.
    assert_both_series(
        "ta.max_loss_level(100, 10000, 1)\n",
        &bars_main(),
        &["99.0"; 6],
    );
    // na -> defaults (100, 10000, 1) -> 99.
    assert_both_series(
        "ta.max_loss_level(na, na, na)\n",
        &bars_main(),
        &["99.0"; 6],
    );
    // entry <= 0 -> 0.
    assert_both_series(
        "ta.max_loss_level(0, 10000, 1)\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn profit_lock_level_values_and_na() {
    // Long: max(90, 105*0.95) = 99.75.
    assert_both_series(
        "ta.profit_lock_level(100, 105, 0.05, 1)\n",
        &bars_main(),
        &["99.75"; 6],
    );
    // Short: min(110, 95*1.05) = 99.75.
    assert_both_series(
        "ta.profit_lock_level(100, 95, 0.05, -1)\n",
        &bars_main(),
        &["99.75"; 6],
    );
    // na -> defaults (100, 100, 0.05, 1) -> max(90, 95) = 95.
    assert_both_series(
        "ta.profit_lock_level(na, na, na, na)\n",
        &bars_main(),
        &["95.0"; 6],
    );
}

#[test]
fn trend_strength_values_and_na() {
    // clamp(60*0.6 + 0*40) = 36.
    assert_both_series("ta.trend_strength(0, 60, 50)\n", &bars_main(), &["36.0"; 6]);
    // clamp(20*0.6 + 1.0*40) = 52.
    assert_both_series(
        "ta.trend_strength(0, 20, 100)\n",
        &bars_main(),
        &["52.0"; 6],
    );
    // na -> defaults (20, 50) -> 12.
    assert_both_series(
        "ta.trend_strength(na, na, na)\n",
        &bars_main(),
        &["12.0"; 6],
    );
}

#[test]
fn crowd_sentiment_values_and_na() {
    // ((0.5+0.5+0.5)/3)*100 = 50.
    assert_both_series(
        "ta.crowd_sentiment(0.5, 0.5, 0.5)\n",
        &bars_main(),
        &["50.0"; 6],
    );
    // na -> 0.5 each -> 50.
    assert_both_series(
        "ta.crowd_sentiment(na, na, na)\n",
        &bars_main(),
        &["50.0"; 6],
    );
    // Clamp above 100.
    assert_both_series("ta.crowd_sentiment(2, 2, 2)\n", &bars_main(), &["100.0"; 6]);
}

#[test]
fn fear_greed_index_values_and_na() {
    // Neutral inputs -> 0.
    assert_both_series(
        "ta.fear_greed_index(50, 2, 1, 0.5)\n",
        &bars_main(),
        &["0.0"; 6],
    );
    // (20 + 10 + 10 + 20) / 4 = 15.
    assert_both_series(
        "ta.fear_greed_index(70, 3, 0.8, 0.7)\n",
        &bars_main(),
        &["15.0"; 6],
    );
    // na -> defaults (50, 2, 1, 0.5) -> 0.
    assert_both_series(
        "ta.fear_greed_index(na, na, na, na)\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn smart_money_flow_values_and_na() {
    // min(1, 2500/5000)*0.8 = 0.4.
    assert_both_series(
        "ta.smart_money_flow(1, 2500, 2, 5)\n",
        &bars_main(),
        &["0.4"; 6],
    );
    // Negative price change with time_low < time_high -> -0.4.
    assert_both_series(
        "ta.smart_money_flow(-1, 2500, 5, 2)\n",
        &bars_main(),
        &["-0.4"; 6],
    );
    // na -> defaults -> 0.
    assert_both_series(
        "ta.smart_money_flow(na, na, na, na)\n",
        &bars_main(),
        &["0.0"; 6],
    );
}

#[test]
fn gamma_levels_shape_and_values() {
    // 100 * 0.02 * sqrt(25) = 10 -> [110, 90] on every bar.
    let expected: &[&[&str]] = &[
        &["110.0", "90.0"],
        &["110.0", "90.0"],
        &["110.0", "90.0"],
        &["110.0", "90.0"],
        &["110.0", "90.0"],
        &["110.0", "90.0"],
    ];
    assert_both_arrays("ta.gamma_levels(0.02, 100, 25)\n", &bars_main(), expected);

    // na volatility/price -> defaults (0.02, 100); period 1 -> [102, 98].
    let defaults: &[&[&str]] = &[
        &["102.0", "98.0"],
        &["102.0", "98.0"],
        &["102.0", "98.0"],
        &["102.0", "98.0"],
        &["102.0", "98.0"],
        &["102.0", "98.0"],
    ];
    assert_both_arrays("ta.gamma_levels(na, na, 1)\n", &bars_main(), defaults);

    // Shape check: exactly two elements.
    let out = run_bars("ta.gamma_levels(0.02, 100, 25)\n", &bars_main());
    assert_eq!(arr(&out[0]).len(), 2);
}

// ───────────────────────────── windowed / stateful ───────────────────────────

#[test]
fn acceleration_factor_warmup_and_values() {
    // Last period+1 = 3 momentum samples; first two bars warm up to 0.
    // bar 3: (13 - mean(12,11)) / 11.5 = 1.5/11.5; bar 4: (15-12)/12 = 0.25;
    // bar 5: (14-14)/14 = 0.
    assert_both_series(
        "ta.acceleration_factor(close, 2)\n",
        &bars_main(),
        &["0.0", "0.0", "0.0", "0.13043478", "0.25", "0.0"],
    );
}

#[test]
fn comovement_warmup_na_and_values() {
    // length 3: first two bars na; then same-direction Δ pairs.
    assert_both_series(
        "ta.comovement(close, open, 3)\n",
        &bars_main(),
        &["na", "na", "50.0", "0.0", "50.0", "50.0"],
    );

    // A na close inside the window yields na for that window.
    assert_both_series(
        "ta.comovement(close, open, 3)\n",
        &bars_na(),
        &["na", "na", "na", "na", "na", "50.0"],
    );
}

#[test]
fn liquidity_score_warmup_and_values() {
    // 0.4*vol_score + 0.3*volatility_score + 0.3*spread_score, clamped.
    assert_both_series(
        "ta.liquidity_score(volume, close, high - low, 3)\n",
        &bars_main(),
        &["50.0", "50.0", "0.8", "1.2", "1.6", "2.0"],
    );
}

#[test]
fn market_condition_warmup_and_regimes() {
    // sma_period=2, stdev_period=2, atr = high-low.
    assert_both_str_series(
        "ta.market_condition(close, high - low, 2, 2)\n",
        &bars_main(),
        &[
            "ranging",
            "trending_up",
            "trending_down",
            "trending_up",
            "trending_up",
            "trending_down",
        ],
    );

    // A tiny ATR makes the 1.0 stdev dominate -> volatile after warm-up.
    assert_both_str_series(
        "ta.market_condition(close, 0.1, 2, 2)\n",
        &bars_main(),
        &[
            "ranging", "volatile", "volatile", "volatile", "volatile", "volatile",
        ],
    );
}

#[test]
fn mean_reversion_score_warmup_and_values() {
    // Period is a warm-up gate; then min(100, |close-10|/1*20).
    assert_both_series(
        "ta.mean_reversion_score(close, 10, 1, 3)\n",
        &bars_main(),
        &["50.0", "50.0", "20.0", "60.0", "100.0", "80.0"],
    );
}

#[test]
fn momentum_filter_warmup_and_values() {
    // sum(m_i*v_i) / sum(v_i) over the last 3 bars.
    assert_both_series(
        "ta.momentum_filter(close, volume, 3)\n",
        &bars_main(),
        &[
            "0.0",
            "0.0",
            "11.1666667",
            "12.1111111",
            "13.3333333",
            "14.0666667",
        ],
    );
}

#[test]
fn order_flow_imbalance_warmup_and_values() {
    // Close above the bar midpoint = buy volume, otherwise sell.
    assert_both_series(
        "ta.order_flow_imbalance(high, low, close, volume, 3)\n",
        &bars_main(),
        &["0.0", "0.0", "-0.3333333", "0.3333333", "0.5", "0.2"],
    );
}

#[test]
fn rsi_divergence_warmup_and_values() {
    // Last period+1 = 4 samples scaled to [-1, 1]; first period bars are 0.
    assert_both_series(
        "ta.rsi_divergence(close, 3)\n",
        &bars_main(),
        &["0.0", "0.0", "0.0", "1.0", "1.0", "0.5"],
    );
}

#[test]
fn volatility_regime_warmup_and_values() {
    // Flat-ish closes stay medium; first two bars warm up.
    assert_both_str_series(
        "ta.volatility_regime(close, 3)\n",
        &bars_main(),
        &["medium", "medium", "medium", "medium", "medium", "medium"],
    );

    // Current ATR > 2x the average -> extreme.
    assert_both_str_series(
        "ta.volatility_regime(close, 3)\n",
        &bars_closes(&[10.0, 10.0, 10.0, 50.0]),
        &["medium", "medium", "medium", "extreme"],
    );
    // Current ATR > 1.3x the average -> high.
    assert_both_str_series(
        "ta.volatility_regime(close, 3)\n",
        &bars_closes(&[10.0, 10.0, 10.0, 40.0]),
        &["medium", "medium", "medium", "high"],
    );
    // Current ATR < 0.5x the average -> low.
    assert_both_str_series(
        "ta.volatility_regime(close, 3)\n",
        &bars_closes(&[10.0, 10.0, 10.0, 2.0]),
        &["medium", "medium", "medium", "low"],
    );
}

// ───────────────────────────── arity / spans ─────────────────────────────────

#[test]
fn arity_errors_carry_spans() {
    // One fewer argument than each handler requires; `check_arity` must name
    // the required count and carry a span in both engines.
    let cases: &[(&str, usize)] = &[
        ("ta.voi(1)\n", 2),
        ("ta.rsi_divergence(close)\n", 2),
        ("ta.volatility_regime(close)\n", 2),
        ("ta.acceleration_factor(close)\n", 2),
        ("ta.comovement(close, open)\n", 3),
        ("ta.crowd_sentiment(1, 2)\n", 3),
        ("ta.gamma_levels(1, 2)\n", 3),
        ("ta.kelly_criterion(1, 2)\n", 3),
        ("ta.max_loss_level(1, 2)\n", 3),
        ("ta.momentum_filter(1, 2)\n", 3),
        ("ta.risk_reward_ratio(1, 2)\n", 3),
        ("ta.trend_strength(1, 2)\n", 3),
        ("ta.fear_greed_index(1, 2, 3)\n", 4),
        ("ta.liquidity_score(1, 2, 3)\n", 4),
        ("ta.market_condition(1, 2, 3)\n", 4),
        ("ta.mean_reversion_score(1, 2, 3)\n", 4),
        ("ta.position_sizing(1, 2, 3)\n", 4),
        ("ta.profit_lock_level(1, 2, 3)\n", 4),
        ("ta.smart_money_flow(1, 2, 3)\n", 4),
        ("ta.order_flow_imbalance(1, 2, 3, 4)\n", 5),
    ];
    for (src, want) in cases {
        assert_err_both(src, &format!("takes {want} argument"));
    }
}

#[test]
fn arity_rejects_extra_arguments() {
    // The handlers are exact-arity; one extra argument is a spanned error.
    assert_err_both("ta.voi(1, 2, 3)\n", "takes 2 argument");
    assert_err_both("ta.gamma_levels(1, 2, 3, 4)\n", "takes 3 argument");
    assert_err_both(
        "ta.order_flow_imbalance(1, 2, 3, 4, 5, 6)\n",
        "takes 5 argument",
    );
}

#[test]
fn non_integral_period_is_a_spanned_error() {
    // `int_any` mirrors PYNE `_expect_int`: a non-integral period errors.
    assert_err_both("ta.acceleration_factor(close, 2.5)\n", "must be an integer");
    assert_err_both("ta.volatility_regime(close, 2.5)\n", "must be an integer");
    assert_err_both("ta.gamma_levels(0.02, 100, 2.5)\n", "must be an integer");
}
