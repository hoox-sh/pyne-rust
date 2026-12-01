// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 40a: the bare `legacy.*` indicators through the IR.
//!
//! The interpreter resolves a bare legacy name through
//! `legacy::builtin_tag` and dispatches the `legacy.<name>` tag to
//! `legacy::call`; the IR lowerer/VM previously knew neither. This battery
//! runs every name in `legacy::LEGACY_NAMES` (97) through both `eval_bars`
//! and `eval_bars_ir` with arguments that produce values on the same 8-bar
//! fixture, and compares per-bar values (including `na` and array-valued
//! results).
//!
//! Three names are shadowed before the legacy table is reached — in the
//! interpreter and the IR alike: `alert` is a host builtin,
//! `cmo`/`dev` are `ta.*` bare aliases. They stay in the table so the
//! precedence order is pinned; the other 94 exercise `legacy.*` dispatch.
//!
//! Spans are compared on the error paths: arity errors, an in-handler
//! length mismatch, and named-argument rejection all carry the same message
//! and the same span in both engines.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

/// Fixture shared with `tests/eval_legacy_*.rs`: close =
/// [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5, low = close - 1.5,
/// open = close, volume = 1000.
fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

/// Every bare legacy name with arguments the interpreter accepts on the
/// fixture above. Names whose handler reads a rolling window are driven for
/// all 8 bars so warm-up `na` values and post-warm-up values are both
/// compared.
const CASES: &[(&str, &str)] = &[
    // Batch 1.
    ("ao", ""),
    ("apo", "close"),
    ("aroon", ""),
    ("bb_pct", ""),
    ("cmo", "close"),
    ("dev", "close"),
    ("dpo", ""),
    ("emv", ""),
    ("stochrsi", ""),
    ("uo", ""),
    ("kst", ""),
    ("klinger", ""),
    ("donchian", ""),
    ("ichimoku", ""),
    ("cmf", ""),
    ("garman_klass", ""),
    ("parkinson", ""),
    ("atr_normalized", ""),
    ("sma_weighted", "close"),
    ("beta", "close, open"),
    ("r_squared", "close, open"),
    ("kurtosis", "close"),
    ("skewness", "close"),
    (
        "expected_value",
        "array.from(1.0, 2.0, 3.0), array.from(0.2, 0.3, 0.5)",
    ),
    ("stoch_smooth", ""),
    ("rsi_divergence", ""),
    ("momentum_divergence", ""),
    ("fractal", ""),
    ("zigzag", ""),
    ("engulfing", ""),
    ("hammer", ""),
    ("inside_bar_pattern", ""),
    ("double_top_bottom", ""),
    ("gap_detector", ""),
    ("cumulative_delta", ""),
    ("atr_stop", ""),
    // Batch 5.
    ("alert", "\"hello\""),
    ("box", "na"),
    ("adx", "14"),
    ("fixnan", "close"),
    ("tickerid", "\"NASDAQ\", \"AAPL\""),
    ("macd_signal", "close, open"),
    ("trend_strength", "20, 55, 14"),
    ("risk_reward_ratio", "100, 95, 110"),
    ("liquidity_score", "1000, 0.02, 0.05, 3"),
    ("volume_momentum", "volume, 3"),
    ("momentum_filter", "close, volume, 3"),
    ("kelly_criterion", "0.6, 2, 1"),
    ("position_sizing", "10000, 1, 100, 95"),
    ("order_flow_imbalance", "high, low, close, volume, 3"),
    ("profit_lock_level", "100, 110, 0.05, 1"),
    ("probability_of_movement", "100, 110, 2, 5"),
    ("mean_reversion_score", "close, close, 1, 3"),
    ("fear_greed_index", "50, 2, 1, 0.5"),
    ("gamma_levels", "0.02, 100, 5"),
    ("acceleration_factor", "close, 3"),
    // Batch 6.
    ("bid_ask_imbalance", "100, 80, 10, 10.1"),
    ("breakeven_level", "100, 10, 5, 0.1, 1"),
    ("pullback_bounce_level", "high, low, close, 1, 3"),
    ("risk_reward_asymmetry", "100, 95, 110, 0.6"),
    ("spread_analysis", "10, 10.1, 3"),
    ("trailing_exit_level", "100, 110, 0.05, 1, 3"),
    (
        "volume_profile_high",
        "array.from(10.0, 20.0), array.from(100.0, 200.0)",
    ),
    (
        "volume_profile_low",
        "array.from(10.0, 20.0), array.from(100.0, 200.0), 2, 4",
    ),
    ("breakout_detection", "close, 100, 1"),
    ("divergence_detector", "close, close, 1"),
    ("ema_cross_signal", "close, close, 0.1"),
    ("strategy_score", "55, 0.1, true, 60"),
    ("trend_confirmation_score", "1, 2, 3, 4, 5, 6"),
    ("volume_weighted_momentum", "close, volume, 3"),
    ("volume_thrust", "close, volume, 1, 3"),
    ("comovement", "close, open, 3"),
    ("crowd_sentiment", "0.8, 0.7, 0.9"),
    ("market_condition", "close, 2, 3, 3"),
    ("max_loss_level", "100, 10000, 2"),
    ("smart_money_flow", "0.5, 1000, 10, 20"),
    ("voi", "1000, 800"),
    ("volatility_regime", "2, 3"),
    // Batch 7.
    (
        "advanced_breakout_detector",
        "array.from(100.0, 110.0), array.from(1000.0, 2000.0), 105.0, 2, 0.5",
    ),
    ("contrarian_signal", "90, 3, 2"),
    ("correlation_filter", "1, 2, 3, 4, 0.5"),
    ("drawdown_recovery_level", "100, 90, 1, 5"),
    ("economic_impact_score", "1, 2, 3"),
    ("employment_cycle_indicator", "1, 2, 3"),
    ("gdp_growth_proxy", "1, 2, 3"),
    ("inflation_proxy_indicator", "1, 2, 3"),
    (
        "intelligent_strategy_synthesizer",
        "0.1, 0.2, 0.3, 0.4, \"ranging\", \"balanced\"",
    ),
    ("market_structure_pivot", "high, low, close, 3, 0"),
    ("market_timing_index", "1, 2, 3, 4"),
    ("mean_reversion_entry", "100, 95, 5, 3, 2"),
    ("multi_timeframe_signal", "1, 2, 3, 0.3, 0.3, 0.4"),
    ("optimal_entry_zone", "1, 2, 3, 3"),
    ("position_sizing_score", "1, 2, 3, 4"),
    ("regime_adaptive_signal", "0.7, \"normal\", \"trending\", 5"),
    ("rsi_oversold_overbought", "25, 30, 70"),
    ("signal_confluence", "array.from(1.0, -1.0)"),
    ("volatility_regime_score", "1, 2, 3, 4"),
];

fn render(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(render).collect();
            format!("[{}]", inner.join(", "))
        }
        other => format!("{other:?}"),
    }
}

fn run_interp(src: &str) -> Result<Vec<Value>, EvalError> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars())
}

fn run_ir(src: &str) -> Result<Vec<Value>, EvalError> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, &bars()).map(|out| out.values)
}

#[test]
fn every_bare_legacy_name_matches_the_interpreter() {
    // Lockstep with `legacy::LEGACY_NAMES` (97 names, batches 1–7).
    assert_eq!(
        CASES.len(),
        97,
        "the case table must cover every legacy name"
    );

    let mut with_values = 0usize;
    let mut with_na = 0usize;
    let mut with_array = 0usize;
    for (name, args) in CASES {
        let src = format!("{name}({args})\n");
        let interp = run_interp(&src)
            .unwrap_or_else(|e| panic!("interpreter rejected the {name} fixture {args:?}: {e}"));
        let ir = run_ir(&src).unwrap_or_else(|e| {
            panic!("IR rejected the {name} fixture {args:?} (legacy.* dispatch missing?): {e}")
        });
        assert_eq!(ir.len(), interp.len(), "{name}: bar count");
        for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
            assert_eq!(
                render(b),
                render(a),
                "{name} bar {i}: IR value diverges from interpreter ({args})"
            );
        }
        if interp.iter().any(|v| !matches!(v, Value::Na)) {
            with_values += 1;
        }
        if interp.iter().any(|v| matches!(v, Value::Na)) {
            with_na += 1;
        }
        if interp.iter().any(|v| matches!(v, Value::Array(_))) {
            with_array += 1;
        }
    }
    // A sample, not a hard contract on handler internals: the fixture is
    // built to exercise warm-up `na`, real values, and the array-returning
    // handlers in the same run. Many legacy handlers have windows longer
    // than the 8-bar fixture, so an all-`na` column is expected — and is
    // itself compared bar by bar above.
    eprintln!(
        "legacy IR parity: {with_values}/97 value columns, {with_na}/97 with na, \
         {with_array}/97 array-valued"
    );
    assert!(
        with_values >= 65,
        "value coverage too thin: {with_values}/97"
    );
    assert!(with_na >= 20, "na coverage too thin: {with_na}/97");
    assert!(with_array >= 15, "array coverage too thin: {with_array}/97");
}

#[test]
fn legacy_errors_match_with_spans() {
    // Wrong arity (all checked inside `legacy::call`), an in-handler length
    // mismatch, and named-argument rejection: the interpreter and the IR must
    // agree on message *and* span.
    let cases = [
        "ao(1, 2, 3)\n",
        "aroon(1, 2)\n",
        "expected_value(array.from(1.0), array.from(1.0, 2.0))\n",
        "signal_confluence(1, 2)\n",
        "advanced_breakout_detector(1, 2, 3, 4, 5, 6)\n",
        "intelligent_strategy_synthesizer(1, 2, 3, 4, 5, 6, 7)\n",
        "ao(fast=5)\n",
    ];
    for src in cases {
        let interp = run_interp(src);
        let ir = run_ir(src);
        match (interp, ir) {
            (Err(a), Err(b)) => {
                assert_eq!(a.message, b.message, "{src:?}: message diverges");
                assert_eq!(a.span, b.span, "{src:?}: span diverges");
                assert!(a.span.is_some(), "{src:?}: interpreter error lost its span");
            }
            (a, b) => panic!("{src:?}: expected both to error, interp={a:?} ir={b:?}"),
        }
    }
}

#[test]
fn user_function_still_wins_over_a_legacy_name() {
    // PYNE `_SITE_B`: a `FunctionDef` binding beats the bare builtin. The
    // legacy fallback must sit *after* that check, not replace it.
    let src = "ao(x) => x + 1\nao(41)\n";
    let interp = run_interp(src).expect("interpreter");
    let ir = run_ir(src).expect("IR");
    assert_eq!(
        interp.iter().map(render).collect::<Vec<_>>(),
        ir.iter().map(render).collect::<Vec<_>>(),
    );
    assert_eq!(render(&interp[0]), "Int(42)");
}

#[test]
fn qualified_legacy_member_is_not_invented() {
    // There is no `legacy` namespace: `legacy.ao(...)` is an unknown name in
    // both engines, and the IR must not paper over it with the bare-name
    // fallback.
    let src = "legacy.ao(1)\n";
    let interp = run_interp(src);
    let ir = run_ir(src);
    assert!(interp.is_err(), "interpreter should reject `legacy.ao`");
    match ir {
        Err(e) => assert!(e.span.is_some(), "IR error lost its span: {e}"),
        Ok(v) => panic!("IR accepted `legacy.ao`: {v:?}"),
    }
}
