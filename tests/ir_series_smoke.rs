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
fn request_security_yields_na_series() {
    let script = parse("x = request.security('AAPL', '1D', close)\nx\n").unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars()).unwrap();
    assert!(
        ir.values.iter().all(|v| matches!(v, Value::Na)),
        "{:?}",
        ir.values
    );
}

#[test]
fn error_span_matches_interpreter() {
    let script = parse("ta.sma(close)\n").unwrap();
    let ir = pyne::ir::eval_bars_ir(&script, &bars()).unwrap_err();
    let ip = eval_bars_full(&script, &bars()).unwrap_err();
    // ta arg-count error: both backends report at the call site
    assert_eq!(ir.span, ip.span);
}
