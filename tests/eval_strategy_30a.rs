// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 30a: `strategy.order` / `strategy.cancel` / `strategy.cancel_all`.
//! PYNE 0.7.6 parity semantics (see src/eval/strategy.rs).

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

/// bar 0: 100/101/99/100   bar 1: 100/111/94/105 (covers 95 and 110)
/// bar 2: 105/106/104/105  bar 3: 105/107/88/100 (covers 90 and 92)
fn bars() -> Vec<Bar> {
    [
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 111.0, 94.0, 105.0),
        (105.0, 106.0, 104.0, 105.0),
        (105.0, 107.0, 88.0, 100.0),
    ]
    .iter()
    .enumerate()
    .map(|(i, &(o, h, l, c))| Bar::new(o, h, l, c, 10.0, 1_700_000_000_000 + i as i64 * 60_000))
    .collect()
}

fn run(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, &bars()).unwrap_or_else(|e| panic!("IR eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).expect_err("expected error")
}

fn series_f64(out: &EvalOutput) -> Vec<f64> {
    out.values
        .iter()
        .map(|v| match v {
            Value::Na => f64::NAN,
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            other => panic!("expected number, got {other:?}"),
        })
        .collect()
}

#[test]
fn market_order_fills_next_bar_at_open_with_default_qty() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=3)
if bar_index == 0
    strategy.order("O", strategy.long)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 3.0, 3.0, 3.0]);
    let st = out.strategy.expect("strategy result");
    assert!(st.trades.is_empty());
    assert_eq!(st.open_trades, 1);
    // bar 1 open 100, close 105, qty 3 → equity 10000 + 15.
    assert_eq!(st.equity_curve, vec![10000.0, 10015.0, 10015.0, 10000.0]);
}

#[test]
fn explicit_qty_overrides_default() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=3)
if bar_index == 0
    strategy.order("O", strategy.long, qty=2)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 2.0, 2.0, 2.0]);
}

#[test]
fn limit_stop_and_stop_limit_trigger_prices() {
    // (order kwargs, expected entry price, expected bar-1 equity for a 1-lot)
    let cases = [
        ("limit=95", 95.0, 10010.0),
        ("stop=103", 103.0, 10002.0),
        ("limit=99, stop=101", 99.0, 10006.0),
    ];
    for (kwargs, entry_px, eq1) in cases {
        let src = format!(
            "strategy(\"t\", initial_capital=10000)\nif bar_index == 0\n    strategy.order(\"O\", strategy.long, qty=1, {kwargs})\n"
        );
        let out = run(&src);
        let st = out.strategy.expect("strategy result");
        assert_eq!(st.equity_curve[1], eq1, "case {kwargs} entry {entry_px}");
        assert!(st.trades.is_empty(), "case {kwargs}");
        assert_eq!(st.open_trades, 1, "case {kwargs}");
    }

    // Short limit (sell 110) fills at 110 on bar 1; short stop (sell 92)
    // waits for bar 3's low.
    let sell_limit = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.order("O", strategy.short, qty=1, limit=110)
"#;
    let st = run(sell_limit).strategy.unwrap();
    assert_eq!(st.equity_curve[1], 10005.0); // (110 - 105)
    let sell_stop = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.order("O", strategy.short, qty=1, stop=92)
"#;
    let st = run(sell_stop).strategy.unwrap();
    assert_eq!(st.equity_curve[1], 10000.0); // not triggered
    assert_eq!(st.equity_curve[3], 9992.0); // (92 - 100)
}

#[test]
fn cancel_removes_pending_order_and_unknown_id_is_noop() {
    let src = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.order("A", strategy.long, qty=1)
    strategy.cancel("A")
    strategy.cancel("does-not-exist")
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 0.0]);
    assert_eq!(out.strategy.unwrap().equity_curve, vec![10000.0; 4]);
}

#[test]
fn cancel_all_clears_every_pending_order() {
    let src = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.order("A", strategy.long, qty=1)
    strategy.order("B", strategy.short, qty=1, limit=110)
    strategy.cancel_all()
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn oca_cancel_drops_the_sibling() {
    // Both legs would trigger on bar 1; insertion order fills the buy limit
    // first and cancels the sell limit, so the position stays open.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.order("buy", strategy.long, limit=95, oca_name="g", oca_type=strategy.oca.cancel)
    strategy.order("sell", strategy.short, limit=110, oca_name="g", oca_type=strategy.oca.cancel)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 1.0, 1.0, 1.0]);
    let st = out.strategy.unwrap();
    assert!(st.trades.is_empty());
    assert_eq!(st.equity_curve[1], 10010.0);
}

#[test]
fn oca_reduce_shrinks_the_sibling() {
    // `a` (qty 1) fills on bar 1 and reduces `b` (qty 3) to 2; `b` then
    // fills on bar 3 at 90, giving a 3-lot merged leg.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.order("a", strategy.long, qty=1, limit=95, oca_name="g", oca_type=strategy.oca.reduce)
    strategy.order("b", strategy.long, qty=3, limit=90, oca_name="g", oca_type=strategy.oca.reduce)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 1.0, 1.0, 3.0]);
    assert_eq!(out.strategy.unwrap().open_trades, 1);
}

#[test]
fn raw_order_covers_then_opens_leftover() {
    // Short 2 filled at bar 1 open; raw buy 3 at bar 3 open 105 covers 2
    // (realizing -10) and opens a 1-lot long — unlike entry's target sizing.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 2
    strategy.order("B", strategy.long, qty=3)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, -2.0, -2.0, 1.0]);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 2.0);
    assert_eq!(st.trades[0].entry_price, 100.0);
    assert_eq!(st.trades[0].exit_price, 105.0);
    assert_eq!(st.trades[0].profit, -10.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "B");
    assert_eq!(st.open_trades, 1);
}

#[test]
fn invalid_direction_or_qty_places_no_order() {
    for call in [
        r#"strategy.order("X", "sideways", qty=1)"#,
        r#"strategy.order("X", strategy.long, qty=-1)"#,
        r#"strategy.order("X", strategy.long, qty="abc")"#,
        r#"strategy.order("X", strategy.long, qty=0)"#,
    ] {
        let src = format!(
            "strategy(\"t\", initial_capital=10000)\nif bar_index == 0\n    {call}\nstrategy.position_size\n"
        );
        let out = run(&src);
        assert_eq!(
            series_f64(&out),
            vec![0.0, 0.0, 0.0, 0.0],
            "call {call} must not place an order"
        );
    }
}

#[test]
fn alert_message_and_disable_alert_are_accepted() {
    let src = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.order("O", strategy.long, qty=1, comment="c", alert_message="a", disable_alert=true)
strategy.position_size
"#;
    assert_eq!(series_f64(&run(src)), vec![0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn both_engines_agree_on_order_cancel_and_oca() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.order("A", strategy.long, limit=95, oca_name="g", oca_type=strategy.oca.cancel)
    strategy.order("B", strategy.short, qty=1, limit=110, oca_name="g", oca_type=strategy.oca.cancel)
if bar_index == 1
    strategy.cancel("B")
    strategy.order("C", strategy.long, qty=1, stop=106)
strategy.position_size
"#;
    let a = run(src);
    let b = run_ir(src);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
    assert_eq!(series_f64(&a), vec![0.0, 2.0, 3.0, 3.0]);
}

#[test]
fn unknown_named_argument_reports_the_call_span() {
    let src =
        "strategy(\"t\")\nif bar_index == 0\n    strategy.order(\"x\", strategy.long, bogus=1)\n";
    let err = run_err(src);
    assert!(err.message.contains("bogus"), "{}", err.message);
    assert_eq!(err.span.map(|s| s.line), Some(3), "{err}");
    assert_eq!(err.span.map(|s| s.column), Some(4), "{err}");

    let script = parse(src).unwrap();
    let ir_err = eval_bars_ir(&script, &bars()).expect_err("IR must error too");
    assert!(ir_err.message.contains("bogus"), "{}", ir_err.message);
}
