// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5g smoke: bar loop + series through the IR, checked against the
//! interpreter on the same fixture. (The full parity suite lands with 5g's
//! next increment; this file is the gate-0 smoke.)

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run_ir(src: &str) -> Result<Vec<Value>, pyne::eval::EvalError> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_bars_ir(&script, &bars()).map(|o| o.values)
}

fn run_ref(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn assert_same_values(src: &str) {
    let ir = run_ir(src).unwrap_or_else(|e| panic!("IR failed for {src:?}: {e}"));
    let interp = run_ref(src);
    assert_eq!(
        ir.len(),
        interp.len(),
        "length diverges for {src:?}\nir: {ir:?}\ninterp: {interp:?}"
    );
    for (i, (a, b)) in ir.iter().zip(interp.iter()).enumerate() {
        assert_eq!(
            format!("{a:?}"),
            format!("{b:?}"),
            "bar {i} diverges for {src:?}"
        );
    }
}

#[test]
fn ohlcv_seed_values_match() {
    assert_same_values("close\n");
    assert_same_values("open\n");
    assert_same_values("high + low\n");
    assert_same_values("volume\n");
}

#[test]
fn history_subscript() {
    assert_same_values("close[1]\n");
    assert_same_values("close[0]\n");
    assert_same_values("close[10]\n");
    assert_same_values("close - close[1]\n");
}

#[test]
fn var_persists_across_bars() {
    // na before the first crossing, then the bar_index of the first cross
    assert_same_values("var c = na\nc := nz(c, 0) + 1\nc\n");
}

#[test]
fn varip_persists_across_bars() {
    assert_same_values("varip x = 0\nx := x + 10\nx\n");
}

#[test]
fn bar_index_and_time_seed() {
    assert_same_values("bar_index\n");
    assert_same_values("time\n");
}

#[test]
fn barstate_flags() {
    assert_same_values("barstate.isfirst\n");
    assert_same_values("barstate.islast\n");
    assert_same_values("barstate.isnew\n");
    assert_same_values("barstate.ishistory\n");
    assert_same_values("barstate.isconfirmed\n");
    assert_same_values("barstate.isrealtime\n");
    assert_same_values("barstate.islastconfirmedhistory\n");
}

#[test]
fn ta_sma_matches_interpreter() {
    assert_same_values("a = ta.sma(close, 2)\na\n");
}

#[test]
fn plot_records_match_interpreter() {
    let script = parse("plot(close)\n").unwrap();
    let ir: EvalOutput = pyne::ir::eval_bars_ir(&script, &bars()).unwrap();
    let ip = eval_bars_full(&script, &bars()).unwrap();
    assert_eq!(ir.plots.len(), ip.plots.len());
    assert_eq!(ir.plots, ip.plots);
    assert_eq!(ir.values, ip.values);
}

#[test]
fn request_security_foreign_symbol_yields_na_series() {
    // no provider configured: foreign symbol -> na series
    let script = parse("x = request.security('MSFT', '1D', close)\nx\n").unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars()).unwrap();
    assert!(
        ir.values.iter().all(|v| matches!(v, Value::Na)),
        "{:?}",
        ir.values
    );
}

#[test]
fn request_security_same_symbol_is_chart_passthrough() {
    // same symbol + same timeframe: the request is the chart's own series
    let script = parse("x = request.security('AAPL', '1D', close)\nx\n").unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars()).unwrap();
    let ip = eval_bars_full(&script, &bars()).unwrap();
    assert_eq!(ir.values, ip.values);
    assert!(ir.values.iter().all(|v| !matches!(v, Value::Na)));
}

#[test]
fn error_span_matches_interpreter() {
    let script = parse("ta.sma(close)\n").unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars()).unwrap_err();
    let ip = eval_bars_full(&script, &bars()).unwrap_err();
    // ta arg-count error: both backends report at the call site
    assert_eq!(ir.span, ip.span);
}

#[test]
fn input_int_defval_named_with_ta_highest() {
    // Card slice 7b: `input.int(defval=20, ...)` must reach ta.highest's
    // length parameter; interpreter and IR must agree on every bar.
    let src = "length = input.int(defval=20, title='Length')\nta.highest(high, length)\n";
    let bars25: Vec<Bar> = (0..25)
        .map(|i| {
            let v = (i as f64 * 7.0) % 13.0 + 10.0; // deterministic, non-monotonic highs
            Bar::new(
                v,
                v + 1.0,
                v - 1.0,
                v,
                1000.0 + i as f64,
                1000 * (i as i64 + 1),
            )
        })
        .collect();
    let script = parse(src).unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars25).unwrap();
    let ip = eval_bars_full(&script, &bars25).unwrap();
    assert_eq!(ir.values.len(), 25);
    // Value::Na never equals itself; compare element-wise with na-awareness.
    assert!(ir
        .values
        .iter()
        .zip(ip.values.iter())
        .all(|(a, b)| matches!((a, b), (Value::Na, Value::Na)) || a == b));
    // Length 20 on a 25-bar run: bars 0..=18 are na (window not full); the
    // named defval must actually drive the window.
    assert!(ir.values[..19].iter().all(|v| matches!(v, Value::Na)));
    let expected19 = bars25[..=19]
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let expected24 = bars25[5..]
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(ir.values[19], Value::Float(expected19));
    assert_eq!(ir.values[24], Value::Float(expected24));
}
