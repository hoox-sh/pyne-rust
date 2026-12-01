// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 8a: strategy core — market entry/close/close_all, position/equity
//! state reads, trade records. PYNE-parity semantics (see src/eval/strategy.rs).

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    // open=100+10i, high=open+5, low=open-5, close=open+2
    (0..6)
        .map(|i| {
            let open = 100.0 + i as f64 * 10.0;
            Bar::new(
                open,
                open + 5.0,
                open - 5.0,
                open + 2.0,
                10.0,
                1_700_000_000_000 + i as i64 * 60_000,
            )
        })
        .collect()
}

fn run(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> String {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars())
        .err()
        .map(|e| e.message)
        .unwrap_or_else(|| panic!("expected error for {src:?}"))
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        other => panic!("expected number, got {other:?}"),
    }
}

fn series_f64(out: &EvalOutput) -> Vec<f64> {
    out.values
        .iter()
        .map(|v| match v {
            Value::Na => f64::NAN,
            other => num(other),
        })
        .collect()
}

const ROUNDTRIP: &str = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.equity
"#;

#[test]
fn long_roundtrip_fills_next_bar_open() {
    let out = run(ROUNDTRIP);
    // bar0: nothing filled; bar1: fill @110; bar2: close placed; bar3: exit fill @130.
    assert_eq!(
        series_f64(&out),
        vec![10000.0, 10004.0, 10024.0, 10040.0, 10040.0, 10040.0]
    );
    let st = out.strategy.expect("strategy result recorded");
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.direction, "long");
    assert_eq!(t.entry_bar, 1);
    assert_eq!(t.exit_bar, 3);
    assert_eq!(t.entry_price, 110.0);
    assert_eq!(t.exit_price, 130.0);
    assert_eq!(t.size, 2.0);
    assert_eq!(t.profit, 40.0);
    assert_eq!(t.entry_id.as_ref(), "L");
    assert_eq!(t.exit_id.as_ref(), "L"); // the closing order's id
    assert_eq!(t.commission, 0.0);
    assert_eq!(st.net_profit, 40.0);
    assert_eq!(st.gross_profit, 40.0);
    assert_eq!(st.gross_loss, 0.0);
    assert_eq!(st.win_trades, 1);
    assert_eq!(st.loss_trades, 0);
    assert_eq!(st.closed_trades, 1);
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.initial_capital, 10000.0);
    assert_eq!(st.final_equity, 10040.0);
    assert_eq!(st.equity_curve.len(), 6);
    assert_eq!(st.open_profit, 0.0);
}

#[test]
fn short_roundtrip_loses() {
    let src = ROUNDTRIP
        .replace("strategy.long", "strategy.short")
        .replace("\"L\"", "\"S\"");
    let out = run(&src);
    assert_eq!(
        series_f64(&out),
        vec![10000.0, 9996.0, 9976.0, 9960.0, 9960.0, 9960.0]
    );
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].direction, "short");
    assert_eq!(st.trades[0].profit, -40.0);
    assert_eq!(st.net_profit, -40.0);
    assert_eq!(st.gross_loss, 40.0);
    assert_eq!(st.loss_trades, 1);
    assert_eq!(st.win_trades, 0);
}

#[test]
fn default_qty_is_one_without_declaration_kwargs() {
    let src = r#"
strategy("t")
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
    let st = out.strategy.unwrap();
    assert_eq!(st.initial_capital, 1_000_000.0);
}

#[test]
fn percent_of_equity_sizing_uses_placement_mark() {
    // PYNE sizes the default qty at placement time off the current close:
    // qty = equity * pct / close(bar0) = 1000 * 0.10 / 102.
    let src = r#"
strategy("t", initial_capital=1000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src);
    let v = series_f64(&out);
    assert_eq!(v[0], 0.0);
    assert!((v[1] - 100.0 / 102.0).abs() < 1e-9, "got {}", v[1]);
}

#[test]
fn cash_sizing() {
    let src = r#"
strategy("t", initial_capital=1000, default_qty_type="cash", default_qty_value=204)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src);
    let v = series_f64(&out);
    assert!((v[1] - 2.0).abs() < 1e-12, "got {}", v[1]); // 204 / 102
}

#[test]
fn reversal_closes_and_reverses() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.entry("S", strategy.short)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 2.0, 2.0, -2.0, -2.0, -2.0]);
    let st = out.strategy.unwrap();
    assert_eq!(
        st.trades.len(),
        1,
        "the long leg must be realized at the reversal"
    );
    assert_eq!(st.trades[0].direction, "long");
    assert_eq!(st.trades[0].exit_price, 130.0);
    assert_eq!(st.trades[0].profit, 40.0);
    assert_eq!(st.open_trades, 1);
}

#[test]
fn partial_close_then_close_all() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=4)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L", qty=1)
if bar_index == 4
    strategy.close_all()
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 4.0, 4.0, 3.0, 3.0, 0.0]);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 2);
    assert_eq!(st.trades[0].size, 1.0);
    assert_eq!(st.trades[0].exit_price, 130.0); // bar 3 open (partial close fills there)
    assert_eq!(st.trades[0].profit, 20.0);
    assert_eq!(st.trades[1].size, 3.0);
    assert_eq!(st.trades[1].exit_price, 150.0); // bar 5 open
    assert_eq!(st.trades[1].profit, 120.0);
    assert_eq!(st.net_profit, 140.0);
    assert_eq!(st.open_trades, 0);
}

#[test]
fn no_trades_still_records_strategy() {
    let src = r#"
strategy("t", initial_capital=5000, currency=currency.EUR)
strategy.equity
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![5000.0; 6]);
    let st = out.strategy.expect("strategy declaration records a result");
    assert_eq!(st.trades.len(), 0);
    assert_eq!(st.closed_trades, 0);
    assert_eq!(st.equity_curve, vec![5000.0; 6]);
    assert_eq!(st.final_equity, 5000.0);
    assert_eq!(st.initial_capital, 5000.0);
    assert_eq!(st.account_currency, "EUR");
}

#[test]
fn indicator_declaration_yields_no_strategy_result() {
    let src = r#"
indicator("t")
strategy.entry("L", strategy.long)
strategy.equity
"#;
    let out = run(src);
    assert!(out.strategy.is_none());
}

#[test]
fn initial_capital_and_account_currency_reads() {
    let src = r#"
strategy("t", initial_capital=1234.5, currency=currency.JPY)
strategy.initial_capital
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![1234.5; 6]);
    let src2 = r#"
strategy("t", currency=currency.JPY)
strategy.account_currency
"#;
    let out2 = run(src2);
    assert!(out2
        .values
        .iter()
        .all(|v| matches!(v, Value::Str(s) if s.as_ref() == "JPY")));
}

#[test]
fn position_size_history_subscript() {
    let src = r#"
strategy("t", default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.position_size - strategy.position_size[1]
"#;
    let out = run(src);
    let v = series_f64(&out);
    // bar0: 0 - na = na; bar1: 2 - 0 = 2; bar2: 2 - 2 = 0; bar3: 0 - 2 = -2
    assert!(v[0].is_nan());
    assert_eq!(v[1], 2.0);
    assert_eq!(v[2], 0.0);
    assert_eq!(v[3], -2.0);
}

#[test]
fn position_avg_price_na_when_flat_then_avg() {
    let src = r#"
strategy("t", default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_avg_price
"#;
    let out = run(src);
    assert!(matches!(out.values[0], Value::Na));
    assert_eq!(num(&out.values[1]), 110.0);
    assert_eq!(num(&out.values[5]), 110.0);
}

#[test]
fn netprofit_series_matches_trades() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#;
    let out2 = run(src);
    assert_eq!(series_f64(&out2), vec![0.0, 0.0, 0.0, 40.0, 40.0, 40.0]);
}

#[test]
fn smoke_style_declaration() {
    // 047_str_rsi_plus_ema.pine / 026 pattern: declaration kwargs + `when=` ignored + percent_of_equity.
    let src = r#"
strategy("RSI + EMA [test]", shorttitle="RSI+EMA", overlay=true, pyramiding=0, currency=currency.USD, default_qty_type=strategy.percent_of_equity, initial_capital=1000, default_qty_value=20, commission_type=strategy.commission.percent, commission_value=0.01)
src = close
ema_fast = ta.ema(src, 2)
longEntry = bar_index == 0
if longEntry
    strategy.entry('Long', strategy.long, when=longEntry)
strategy.position_avg_price
"#;
    let out = run(src);
    assert!(matches!(out.values[0], Value::Na));
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.initial_capital, 1000.0);
    assert_eq!(st.account_currency, "USD");
    assert_eq!(st.open_trades, 1);
    assert_eq!(st.closed_trades, 0);
    // avg price = fill price = bar 1 open
    assert_eq!(num(&out.values[1]), 110.0);
}

#[test]
fn commission_kwargs_are_applied() {
    // Commission is charged on entry and exit fills (PYNE `_calc_commission`).
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, commission_type=strategy.commission.percent, commission_value=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#;
    let out = run(src);
    // Entry 2@110 → 22; exit 2@130 → 26; (130-110)*2 - 48 = -8.
    assert_eq!(*series_f64(&out).last().unwrap(), -8.0);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].commission, 48.0);
}

#[test]
fn strategy_exit_trailing_is_implemented() {
    // Flat: a trailing exit is a soft no-op, not an error.
    let src = r#"
strategy("t")
strategy.exit("X", "from", trail_offset=5)
"#;
    let out = run(src);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.closed_trades, 0);
}

#[test]
fn strategy_order_is_implemented() {
    let src = r#"
strategy("t")
if bar_index == 0
    strategy.order("X", strategy.long)
"#;
    let out = run(src);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.open_trades, 1);
}

#[test]
fn unknown_strategy_member_errors() {
    let src = "strategy(\"t\")\nstrategy.bogus\n";
    let msg = run_err(src);
    assert!(msg.contains("strategy.bogus"), "{msg}");
}

#[test]
fn unknown_named_argument_errors() {
    let src = r#"
strategy("t")
strategy.entry("L", strategy.long, bogus=1)
"#;
    let msg = run_err(src);
    assert!(msg.contains("bogus"), "{msg}");
}

#[test]
fn entry_limit_is_implemented() {
    let src = r#"
strategy("t", default_qty_type="fixed", default_qty_value=2)
strategy.entry("L", strategy.long, limit=95)
"#;
    let out = run(src);
    let st = out.strategy.expect("strategy result");
    // Placed on bar 0 (low 95) it cannot fill that bar; later lows stay above
    // 95, so the limit rests without opening a position.
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.closed_trades, 0);
}

#[test]
fn close_when_flat_is_noop() {
    let src = r#"
strategy("t")
if bar_index == 2
    strategy.close("L")
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0; 6]);
    assert_eq!(out.strategy.unwrap().trades.len(), 0);
}

#[test]
fn close_with_excess_qty_closes_whole_position() {
    let src = r#"
strategy("t", default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L", qty=99)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 2.0, 2.0, 0.0, 0.0, 0.0]);
    let st = out.strategy.as_ref().unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 2.0);
}

#[test]
fn ir_parity_roundtrip_and_results() {
    let script = parse(ROUNDTRIP).unwrap();
    let interpreter = eval_bars_full(&script, &bars()).unwrap();
    let ir = eval_bars_ir(&script, &bars()).unwrap();
    assert_eq!(interpreter.values, ir.values);
    assert_eq!(interpreter.strategy, ir.strategy);
    assert_eq!(interpreter.library, ir.library);
}

#[test]
fn ir_parity_error_messages() {
    for src in [
        "strategy(\"t\")\nstrategy.exit(\"X\", qty=-1)\n",
        "strategy(\"t\")\nstrategy.bogus\n",
        "strategy(\"t\")\nstrategy.entry(\"L\", strategy.long, bogus=1)\n",
    ] {
        let script = parse(src).unwrap();
        let a = eval_bars_full(&script, &bars())
            .map(|_| ())
            .err()
            .map(|e| e.message);
        let b = eval_bars_ir(&script, &bars())
            .map(|_| ())
            .err()
            .map(|e| e.message);
        assert_eq!(a, b, "engine divergence for {src:?}");
        assert!(a.is_some());
    }
}

#[test]
fn ir_parity_equity_series() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, currency=currency.EUR)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 3
    strategy.close_all()
strategy.equity
"#;
    let script = parse(src).unwrap();
    let a = eval_bars_full(&script, &bars()).unwrap();
    let b = eval_bars_ir(&script, &bars()).unwrap();
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}
