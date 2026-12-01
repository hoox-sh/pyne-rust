// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 8b: `strategy.exit` — stop/limit/profit/loss brackets, qty_percent,
//! OCO cancellation between the two legs, and PYNE fill semantics (fill at the
//! level, or at the open on a gap; never on the placement bar).
//! See `src/eval/strategy.rs` for the full ruleset and documented divergences.

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

/// Bars from `(open, high, low, close)` tuples; volume 10, 1-minute spacing.
fn bars_of(ohlc: &[(f64, f64, f64, f64)]) -> Vec<Bar> {
    ohlc.iter()
        .enumerate()
        .map(|(i, &(o, h, l, c))| Bar::new(o, h, l, c, 10.0, 1_700_000_000_000 + i as i64 * 60_000))
        .collect()
}

fn run(src: &str, ohlc: &[(f64, f64, f64, f64)]) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars_of(ohlc))
        .unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str, ohlc: &[(f64, f64, f64, f64)]) -> String {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars_of(ohlc))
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

// Flat-ish 12-bar tape. Entry (market) placed on bar 0 fills bar 1 at 110.
const TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 104.0, 98.0, 101.0),  // 0
    (110.0, 115.0, 108.0, 112.0), // 1 (entry fills here @ 110)
    (112.0, 116.0, 105.0, 111.0), // 2
    (111.0, 118.0, 104.0, 116.0), // 3
    (116.0, 125.0, 114.0, 120.0), // 4
    (120.0, 128.0, 118.0, 126.0), // 5
    (126.0, 130.0, 96.0, 99.0),   // 6 (deep low)
    (99.0, 103.0, 95.0, 100.0),   // 7
];

#[test]
fn long_stop_hits_at_level() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", stop=105)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    // Bar 2 low = 105.0 touches the stop exactly.
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.direction, "long");
    assert_eq!(t.entry_bar, 1);
    assert_eq!(t.entry_price, 110.0);
    assert_eq!(t.exit_bar, 2);
    assert_eq!(t.exit_price, 105.0);
    assert_eq!(t.size, 2.0);
    assert_eq!(t.profit, -10.0);
    assert_eq!(t.exit_id.as_ref(), "X");
    assert_eq!(st.loss_trades, 1);
    assert_eq!(st.win_trades, 0);
}

#[test]
fn long_limit_hits_at_level() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", limit=112)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    // Bar 1 high = 115 >= 112, but the exit was placed on bar 0 and is live
    // from bar 1 — it fills on bar 1 at the level (not the placement bar
    // issue: the entry fills bar 1 too, but the exit was placed on bar 0).
    assert_eq!(t.exit_price, 112.0);
    assert_eq!(t.profit, 4.0);
    assert_eq!(st.win_trades, 1);
}

#[test]
fn short_stop_and_short_limit() {
    // Short: entry fills bar 1 @110. Stop is above entry; limit below.
    let stop_src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("S", strategy.short)
strategy.exit("X", stop=115)
"#;
    let out = run(stop_src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.direction, "short");
    assert_eq!(t.exit_bar, 2); // placed bar 1, fills bar 2 (high 116 >= 115)
    assert_eq!(t.exit_price, 115.0);
    assert_eq!(t.profit, -10.0);

    let limit_src = stop_src.replace("stop=115", "limit=109");
    let out = run(&limit_src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.exit_price, 109.0); // bar 1 low 108 <= 109
    assert_eq!(t.profit, 2.0);
}

#[test]
fn profit_and_loss_ticks_from_entry_avg() {
    // profit = 200 ticks * 0.01 = +2.00 over entry for a long.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", profit=200)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 112.0); // 110 + 2.00
    assert_eq!(st.trades[0].profit, 2.0);

    // loss = 100 ticks = 1.00 under entry.
    let src = src.replace("profit=200", "loss=100");
    let out = run(&src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 109.0); // 110 - 1.00
    assert_eq!(st.trades[0].profit, -1.0);
}

#[test]
fn profit_ticks_short_mirrors() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("S", strategy.short)
strategy.exit("X", profit=200)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    // short: limit = entry - ticks = 110 - 2 = 108; bar 1 low = 108 → fill
    assert_eq!(st.trades[0].exit_price, 108.0);
    assert_eq!(st.trades[0].profit, 2.0);
}

#[test]
fn absolute_limit_beats_profit_ticks() {
    // Both set: the absolute price wins (PYNE `_merge_exit_bracket_prices`).
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", profit=100, limit=120)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 120.0); // bar 4 high 125 >= 120
}

#[test]
fn qty_percent_closes_fraction_of_position() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=4)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", qty_percent=50, limit=112)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    assert_eq!(v[0], 0.0);
    assert_eq!(v[1], 4.0); // 4 opened at bar 1 open
    assert_eq!(v[2], 2.0); // 2 closed at bar 2 (limit 112 hit)
    assert_eq!(v[7], 2.0);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 2.0);
}

#[test]
fn qty_percent_over_100_caps_at_full_position() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=4)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", qty_percent=150, limit=112)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 4.0);
}

#[test]
fn qty_percent_zero_is_noop() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=4)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", qty_percent=0, limit=112)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 0);
    assert_eq!(v[7], 4.0);
}

#[test]
fn absolute_qty_capped_at_position() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", qty=99, limit=112)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 2.0);
}

#[test]
fn qty_percent_wins_over_qty() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=4)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", qty=1, qty_percent=50, limit=112)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].size, 2.0); // 50% of 4, not the absolute 1
}

#[test]
fn exit_without_trigger_leaves_position_open() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", limit=200)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 0);
    assert_eq!(v[7], 2.0);
}

#[test]
fn gap_through_stop_fills_at_open() {
    // Bar 3 gaps open below the stop (110): fill must be at the open.
    let tape = [
        (100.0, 104.0, 98.0, 101.0),
        (110.0, 112.0, 108.0, 111.0),
        (111.0, 113.0, 106.0, 108.0),
        (101.0, 103.0, 96.0, 99.0), // gap down through 105 stop
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", stop=105)
"#;
    let out = run(src, &tape);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 101.0); // open of the gap bar, not 105
}

#[test]
fn gap_through_limit_fills_at_open() {
    let tape = [
        (100.0, 104.0, 98.0, 101.0),
        (110.0, 112.0, 108.0, 111.0),
        (111.0, 113.0, 109.0, 112.0),
        (125.0, 130.0, 124.0, 127.0), // gap up through 120 limit
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", limit=120)
"#;
    let out = run(src, &tape);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 125.0);
}

#[test]
fn bracket_same_bar_both_hits_limit_fills_and_stop_cancelled() {
    // Bar spans both legs: limit (120) and stop (100). Limit leg is inserted
    // first and must win the bar; the stop leg is OCA-cancelled.
    let tape = [
        (100.0, 104.0, 98.0, 101.0),
        (110.0, 112.0, 108.0, 111.0),
        (115.0, 125.0, 95.0, 118.0), // high >= 120 and low <= 100 in one bar
        (118.0, 122.0, 90.0, 95.0),  // would also hit the stop — must stay flat
        (95.0, 99.0, 80.0, 85.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", stop=100, limit=120)
"#;
    let out = run(src, &tape);
    let st = out.strategy.unwrap();
    assert_eq!(
        st.trades.len(),
        1,
        "stop leg must be OCA-cancelled by the limit fill"
    );
    assert_eq!(st.trades[0].exit_price, 120.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "X");
    assert_eq!(st.trades[0].profit, 20.0);
}

#[test]
fn bracket_gap_hits_stop_and_limit_never_fires() {
    let tape = [
        (100.0, 104.0, 98.0, 101.0),
        (110.0, 112.0, 108.0, 111.0),
        (101.0, 103.0, 96.0, 99.0), // gap through stop=105; limit=120 far away
        (99.0, 130.0, 97.0, 125.0), // would hit limit if it were alive
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", stop=105, limit=120)
"#;
    let out = run(src, &tape);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 101.0); // gap open
    assert_eq!(st.trades[0].profit, -18.0);
}

#[test]
fn replace_same_id_drops_previous_legs() {
    // Same-bar replacement: the second call replaces the first.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=112)
    strategy.exit("X", limit=125)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 125.0); // the 112 leg never fills
}

#[test]
fn replace_same_id_across_bars() {
    // Cross-bar replacement: the resting exit is replaced before it can fill.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=130)
if bar_index == 2
    strategy.exit("X", limit=125)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_price, 125.0); // bar 4 high 125; 130 never touched
    assert_eq!(st.trades[0].exit_bar, 4);
}

#[test]
fn flat_position_exit_is_noop() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.exit("X", stop=105, limit=120)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 0);
    assert_eq!(v.iter().sum::<f64>(), 0.0);
}

#[test]
fn from_entry_mismatch_is_noop() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", from_entry="nope", stop=105)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    assert_eq!(v[7], 2.0); // still long
    assert_eq!(out.strategy.unwrap().trades.len(), 0);
}

#[test]
fn from_entry_closes_only_matching_legs() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, pyramiding=2)
if bar_index == 0
    strategy.entry("A", strategy.long)
if bar_index == 2
    strategy.entry("B", strategy.long)
if bar_index == 3
    strategy.exit("X", from_entry="A", qty_percent=100)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let v = series_f64(&out);
    assert_eq!(v[1], 1.0); // A on
    assert_eq!(v[3], 2.0); // A + B
    assert_eq!(v[4], 1.0); // A closed by exit filled at bar 4 open
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].entry_id.as_ref(), "A");
    assert_eq!(st.trades[0].exit_id.as_ref(), "X");
}

#[test]
fn exit_placed_on_entry_bar_cannot_fill_that_bar() {
    let tape = [
        (100.0, 104.0, 98.0, 101.0), // 0: entry placed
        (110.0, 115.0, 88.0, 90.0),  // 1: entry fills @110; exit placed this bar; low 88 < stop
        (103.0, 106.0, 88.0, 90.0),  // 2: stop must fill here, not bar 1
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", stop=105)
"#;
    let out = run(src, &tape);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 103.0); // gap open below stop fills at open
}

#[test]
fn market_exit_fills_next_bar_open() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.exit("X")
"#;
    let out = run(src, TAPE);
    let st = out.strategy.unwrap();
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 3);
    assert_eq!(st.trades[0].exit_price, 111.0); // bar 3 open
    assert_eq!(st.trades[0].exit_id.as_ref(), "X");
}

#[test]
fn smoke_039_style_tick_exit_runs() {
    // 039_str_macd_long_strategy pattern: percent_of_equity sizing, tick-based
    // profit/loss via `close * pct / syminfo.mintick`, alert_message.
    let src = r#"
strategy("t", initial_capital=1000, default_qty_type=strategy.percent_of_equity, default_qty_value=20, currency=currency.USD, commission_type=strategy.commission.percent, commission_value=0.1)
long_stoploss_percentage = close * (50 / 100) / syminfo.mintick
long_takeprofit_percentage = close * (50 / 100) / syminfo.mintick
longCondition = bar_index == 0
if longCondition
    strategy.entry("Long", strategy.long)
strategy.exit("Long SL/TP", from_entry="Long", loss=long_stoploss_percentage, profit=long_takeprofit_percentage, alert_message="SL/TP")
"#;
    let out = run(src, TAPE);
    let st = out.strategy.expect("strategy result");
    // 50% stop never triggers on this tape; the trade stays open, script runs.
    assert_eq!(st.open_trades, 1);
    assert!(st.equity_curve.iter().all(|e| e.is_finite()));
}

#[test]
fn smoke_048_style_positional_exit_runs() {
    // 048_str_ttm_squeeze pattern: `stop=na, limit=<px>` positional from_entry,
    // limit derived from position_avg_price with na-while-flat semantics.
    let src = r#"
strategy("t", initial_capital=1000, default_qty_type=strategy.percent_of_equity, default_qty_value=10, currency=currency.USD)
longTP = strategy.position_avg_price * 1.012
if bar_index == 0
    strategy.entry("Long", strategy.long)
strategy.exit("Exit", "Long", stop=na, limit=longTP)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert!(st.trades[0].exit_price > 110.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "Exit");
}

#[test]
fn smoke_026_style_optional_bracket_runs() {
    // 026_str_macd_plus_bb_plus_rsi pattern: `stop=useSL ? stop : na,
    // limit=useTP ? limit : na`, when= ignored, entry while flat only.
    let src = r#"
strategy("t", initial_capital=1000, default_qty_type=strategy.percent_of_equity, default_qty_value=10, currency=currency.USD)
useSL = false
useTP = true
longTP = strategy.position_avg_price * 1.01
longStop = strategy.position_avg_price * 0.90
if bar_index == 0
    strategy.entry("Long", strategy.long, when=bar_index == 0)
strategy.exit("Exit", "Long", stop=useSL ? longStop : na, limit=useTP ? longTP : na)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_id.as_ref(), "Exit");
}

#[test]
fn ir_parity_values_and_strategy_result() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.exit("X", stop=105, limit=120)
strategy.position_size
"#;
    let script = parse(src).unwrap();
    let bars = bars_of(TAPE);
    let a = eval_bars_full(&script, &bars).unwrap();
    let b = eval_bars_ir(&script, &bars).unwrap();
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

#[test]
fn ir_parity_error_messages() {
    let src = "strategy(\"t\")\nstrategy.exit(\"X\", qty=-1)\n";
    let script = parse(src).unwrap();
    let a = eval_bars_full(&script, &bars_of(TAPE))
        .map(|_| ())
        .err()
        .map(|e| e.message);
    let b = eval_bars_ir(&script, &bars_of(TAPE))
        .map(|_| ())
        .err()
        .map(|e| e.message);
    assert_eq!(a, b);
    assert!(a.unwrap().contains("qty"));
}

#[test]
fn trail_offset_is_accepted_with_position() {
    let src = r#"
strategy("t")
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", trail_offset=5)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.expect("strategy result");
    // Bar 2 ratchets the sell stop to high - 5 ticks (115.95) and the low
    // crosses it, filling at the open (112).
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 112.0);
}

#[test]
fn exit_qty_invalid_is_hard_error() {
    let src = r#"
strategy("t", default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
    strategy.exit("X", qty=-1)
"#;
    let msg = run_err(src, TAPE);
    assert!(msg.contains("qty"), "{msg}");
}
