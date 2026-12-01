// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 32c: strategy trade-detail accessors, performance reads and the
//! `strategy.risk.*` gates. PYNE 0.7.6 parity semantics (see
//! `src/eval/strategy.rs`).

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

const T0: i64 = 1_700_000_000_000;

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
    .map(|(i, &(o, h, l, c))| Bar::new(o, h, l, c, 10.0, T0 + i as i64 * 60_000))
    .collect()
}

/// Five bars: same as [`bars`] plus a flat 105 bar for a post-close entry.
fn bars5() -> Vec<Bar> {
    let mut v = bars();
    v.push(Bar::new(105.0, 106.0, 104.0, 105.0, 10.0, T0 + 4 * 60_000));
    v
}

fn run(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run5(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars5()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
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

fn series_str(out: &EvalOutput) -> Vec<String> {
    out.values
        .iter()
        .map(|v| match v {
            Value::Str(s) => s.to_string(),
            Value::Na => String::new(),
            other => panic!("expected string, got {other:?}"),
        })
        .collect()
}

/// One long round trip: entry fills bar 1 at 100, close fills bar 3 at 105.
fn round_trip_src(tail: &str) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
{tail}
"#
    )
}

/// A short round trip (loses 10): entry bar 1 at 100, close bar 3 at 105.
fn losing_trip_src(tail: &str) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 2
    strategy.close("S")
{tail}
"#
    )
}

// ──────────────────────────────────────────────────────── fills / ledger

#[test]
fn closed_trade_ledger_records_entry_and_exit() {
    let out = run(&round_trip_src("strategy.closedtrades"));
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 1.0]);
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.entry_bar, 1);
    assert_eq!(t.entry_time, T0 + 60_000);
    assert_eq!(t.entry_price, 100.0);
    assert_eq!(t.exit_bar, 3);
    assert_eq!(t.exit_time, T0 + 180_000);
    assert_eq!(t.exit_price, 105.0);
    assert_eq!(t.direction, "long");
    assert_eq!(t.size, 2.0);
    assert_eq!(t.profit, 10.0);
    assert_eq!(t.entry_id.as_ref(), "L");
    assert_eq!(t.exit_id.as_ref(), "L");
    assert_eq!(t.commission, 0.0);
    // MAE/MFE come from the fill bar's envelope: entry at 100, bar 1
    // high 111 / low 94, size 2 → runup 22, drawdown 12 (PYNE updates the
    // extremes right after the fill and never on fill-less bars).
    assert_eq!(t.max_runup, 22.0);
    assert_eq!(t.max_drawdown, 12.0);

    assert_eq!(st.net_profit, 10.0);
    assert_eq!(st.gross_profit, 10.0);
    assert_eq!(st.gross_loss, 0.0);
    assert_eq!(st.closed_trades, 1);
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.win_trades, 1);
    assert_eq!(st.loss_trades, 0);
    assert_eq!(st.event_trades, 0);
    assert_eq!(st.max_contracts_held_all, 2.0);
    assert_eq!(st.max_contracts_held_long, 2.0);
    assert_eq!(st.max_contracts_held_short, 0.0);
    // Equity: flat 10000, open +10, then realized +10.
    assert_eq!(st.equity_curve, vec![10000.0, 10010.0, 10010.0, 10010.0]);
    assert_eq!(st.max_drawdown, 0.0);
    assert_eq!(st.max_runup, 10.0);
    assert_eq!(st.max_runup_percent, 0.1);
}

#[test]
fn ledger_and_accessors_agree_across_engines() {
    let src = round_trip_src(
        "strategy.closedtrades.profit(0) + strategy.closedtrades.size(0) \
         + strategy.closedtrades.entry_bar_index(0) + strategy.grossprofit",
    );
    let a = run(&src);
    let b = run_ir(&src);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
    // 10 + 2 + 1 + 10
    assert_eq!(series_f64(&a), vec![0.0, 0.0, 0.0, 23.0]);
}

// ──────────────────────────────────────────────── closed-trade accessors

#[test]
fn closed_trade_accessors_match_the_ledger() {
    let cases: &[(&str, &[f64])] = &[
        (
            "strategy.closedtrades.entry_bar_index(0)",
            &[0.0, 0.0, 0.0, 1.0],
        ),
        (
            "strategy.closedtrades.entry_time(0)",
            &[0.0, 0.0, 0.0, 60_000.0],
        ),
        (
            "strategy.closedtrades.entry_price(0)",
            &[0.0, 0.0, 0.0, 100.0],
        ),
        (
            "strategy.closedtrades.exit_bar_index(0)",
            &[0.0, 0.0, 0.0, 3.0],
        ),
        (
            "strategy.closedtrades.exit_time(0)",
            &[0.0, 0.0, 0.0, 180_000.0],
        ),
        (
            "strategy.closedtrades.exit_price(0)",
            &[0.0, 0.0, 0.0, 105.0],
        ),
        ("strategy.closedtrades.profit(0)", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.closedtrades.size(0)", &[0.0, 0.0, 0.0, 2.0]),
        ("strategy.closedtrades.commission(0)", &[0.0, 0.0, 0.0, 0.0]),
        (
            "strategy.closedtrades.max_drawdown(0)",
            &[0.0, 0.0, 0.0, 12.0],
        ),
        ("strategy.closedtrades.max_runup(0)", &[0.0, 0.0, 0.0, 22.0]),
        ("strategy.closedtrades.first_index", &[0.0, 0.0, 0.0, 0.0]),
    ];
    for (expr, expected) in cases {
        let src = round_trip_src(expr);
        let out = run(&src);
        // Times are absolute epoch ms; compare offsets for the two time reads.
        let got: Vec<f64> = if expr.contains("_time(0)") {
            let base = series_f64(&out)[3];
            let want = T0 as f64 + expected[3];
            assert_eq!(base, want, "time read {expr}");
            vec![0.0, 0.0, 0.0, base - T0 as f64]
        } else {
            series_f64(&out)
        };
        assert_eq!(got, expected.to_vec(), "accessor {expr}");
        // Same answer from the compiled/IR engine.
        let ir = run_ir(&src);
        assert_eq!(ir.values, out.values, "IR parity for {expr}");
    }
}

#[test]
fn closed_trade_string_accessors() {
    let out = run(&round_trip_src("strategy.closedtrades.entry_id(0)"));
    assert_eq!(series_str(&out), vec!["", "", "", "L"]);
    let out = run(&round_trip_src("strategy.closedtrades.exit_id(0)"));
    assert_eq!(series_str(&out), vec!["", "", "", "L"]);
    let out = run(&round_trip_src("strategy.closedtrades.entry_comment(0)"));
    assert_eq!(series_str(&out), vec!["", "", "", ""]);
}

// ────────────────────────────────────────────────── open-trade accessors

/// Long entry that is never closed: fills bar 1 at 100, size 2.
fn open_trade_src(tail: &str) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
{tail}
"#
    )
}

#[test]
fn open_trade_accessors_mark_to_market() {
    let cases: &[(&str, &[f64])] = &[
        // No open leg before the fill.
        ("strategy.opentrades.size(0)", &[0.0, 2.0, 2.0, 2.0]),
        (
            "strategy.opentrades.entry_price(0)",
            &[0.0, 100.0, 100.0, 100.0],
        ),
        (
            "strategy.opentrades.entry_bar_index(0)",
            &[0.0, 1.0, 1.0, 1.0],
        ),
        // Mark to the bar close: 105→+10, 105→+10, 100→0.
        ("strategy.opentrades.profit(0)", &[0.0, 10.0, 10.0, 0.0]),
        ("strategy.opentrades.commission(0)", &[0.0, 0.0, 0.0, 0.0]),
        // Extremes from the fill bar's envelope only (PYNE historical path).
        ("strategy.opentrades.max_runup(0)", &[0.0, 22.0, 22.0, 22.0]),
        (
            "strategy.opentrades.max_drawdown(0)",
            &[0.0, 12.0, 12.0, 12.0],
        ),
    ];
    for (expr, expected) in cases {
        let out = run(&open_trade_src(expr));
        assert_eq!(series_f64(&out), expected.to_vec(), "accessor {expr}");
        let ir = run_ir(&open_trade_src(expr));
        assert_eq!(ir.values, out.values, "IR parity for {expr}");
    }
    let out = run(&open_trade_src("strategy.opentrades.entry_id(0)"));
    assert_eq!(series_str(&out), vec!["", "L", "L", "L"]);
}

#[test]
fn out_of_range_and_flat_reads_answer_the_type_zero() {
    // No closed trades at all: every accessor answers 0 / "".
    let out = run(&open_trade_src("strategy.closedtrades.profit(0)"));
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 0.0]);
    let out = run(&open_trade_src("strategy.closedtrades.entry_id(0)"));
    assert_eq!(series_str(&out), vec!["", "", "", ""]);
    // Index past the end of the list.
    let out = run(&round_trip_src("strategy.closedtrades.profit(7)"));
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 0.0]);
    // Flat: no open trade at index 0.
    let out = run(&round_trip_src("strategy.opentrades.size(0)"));
    assert_eq!(series_f64(&out), vec![0.0, 2.0, 2.0, 0.0]);
}

#[test]
fn position_entry_name_tracks_the_open_leg() {
    let out = run(&round_trip_src("strategy.position_entry_name"));
    assert_eq!(series_str(&out), vec!["", "L", "L", ""]);
}

// ────────────────────────────────────────── percentages and equity extremes

#[test]
fn performance_percentages_are_of_initial_capital() {
    let cases: &[(&str, &[f64])] = &[
        // 10 / 10000 = 0.1 %
        ("strategy.netprofit_percent", &[0.0, 0.0, 0.0, 0.1]),
        ("strategy.grossprofit_percent", &[0.0, 0.0, 0.0, 0.1]),
        ("strategy.grossloss_percent", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.avg_trade_percent", &[0.0, 0.0, 0.0, 0.1]),
        ("strategy.avg_winning_trade_percent", &[0.0, 0.0, 0.0, 0.1]),
        ("strategy.avg_losing_trade_percent", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.avg_trade", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.avg_winning_trade", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.avg_losing_trade", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.grossprofit", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.grossloss", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.eventrades", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.max_contracts_held_all", &[0.0, 2.0, 2.0, 2.0]),
        ("strategy.max_contracts_held_long", &[0.0, 2.0, 2.0, 2.0]),
        ("strategy.max_contracts_held_short", &[0.0, 0.0, 0.0, 0.0]),
        // Runup measured from the starting-capital trough.
        ("strategy.max_runup", &[0.0, 10.0, 10.0, 10.0]),
        ("strategy.max_runup_percent", &[0.0, 0.1, 0.1, 0.1]),
        ("strategy.max_drawdown", &[0.0, 0.0, 0.0, 0.0]),
    ];
    for (expr, expected) in cases {
        let out = run(&round_trip_src(expr));
        assert_eq!(series_f64(&out), expected.to_vec(), "read {expr}");
    }
}

#[test]
fn max_drawdown_tracks_the_losing_equity_curve() {
    let cases: &[(&str, &[f64])] = &[
        // Equity 10000 → 9990 (open −10) → 9990 → 9990 (realized −10).
        ("strategy.max_drawdown", &[0.0, 10.0, 10.0, 10.0]),
        ("strategy.max_drawdown_percent", &[0.0, 0.1, 0.1, 0.1]),
        ("strategy.max_runup", &[0.0, 0.0, 0.0, 0.0]),
        ("strategy.grossloss", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.avg_losing_trade", &[0.0, 0.0, 0.0, 10.0]),
        ("strategy.losstrades", &[0.0, 0.0, 0.0, 1.0]),
        ("strategy.openprofit_percent", &[0.0, -0.1, -0.1, 0.0]),
    ];
    for (expr, expected) in cases {
        let out = run(&losing_trip_src(expr));
        assert_eq!(series_f64(&out), expected.to_vec(), "read {expr}");
    }
    let out = run(&losing_trip_src("strategy.max_drawdown"));
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.max_drawdown, 10.0);
    assert_eq!(st.max_drawdown_percent, 0.1);
    assert_eq!(st.net_profit, -10.0);
}

#[test]
fn leverage_and_liquidation_price_follow_the_declaration() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.margin_liquidation_price
"#;
    // Flat → na; long at 100 with 10x → 100 * (1 − 1/10) = 90. Bar 3's low
    // (88) reaches the liquidation price, so the position is force-closed and
    // the read is na again from that bar.
    let out = run(src);
    let v = series_f64(&out);
    assert!(v[0].is_nan(), "flat liquidation price is na");
    assert_eq!(&v[1..3], &[90.0, 90.0]);
    assert!(
        v[3].is_nan(),
        "bar 3 low 88 reaches the 90 liquidation price"
    );
    let st = out.strategy.expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_id.as_ref(), "margin_call");
    assert_eq!(st.trades[0].exit_price, 90.0);

    let out = run(r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.leverage
"#);
    assert_eq!(series_f64(&out), vec![10.0, 10.0, 10.0, 10.0]);
    assert_eq!(out.strategy.expect("strategy").leverage, 10.0);
}

// ──────────────────────────────────────────────────────────────── risk gates

#[test]
fn risk_allow_entry_in_blocks_the_other_side() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.allow_entry_in(strategy.short)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src);
    assert_eq!(series_f64(&out), vec![0.0, 0.0, 0.0, 0.0]);
    assert_eq!(out.strategy.expect("strategy").trades.len(), 0);

    // The allowed side still opens.
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.allow_entry_in(strategy.short)
if bar_index == 0
    strategy.entry("S", strategy.short)
strategy.position_size
"#;
    assert_eq!(series_f64(&run(src)), vec![0.0, -2.0, -2.0, -2.0]);
}

#[test]
fn risk_max_position_size_caps_entry_qty() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=20)
strategy.risk.max_position_size(10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    // 10 % of 10000 = 1000 at fill price 100 → 10 contracts (not 20).
    assert_eq!(series_f64(&run(src)), vec![0.0, 10.0, 10.0, 10.0]);
}

#[test]
fn risk_max_intraday_filled_orders_blocks_later_entries() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.max_intraday_filled_orders(1)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 2
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    // One fill (bar 1) is the cap; the bar-3 reversal is blocked.
    assert_eq!(series_f64(&run(src)), vec![0.0, -2.0, -2.0, -2.0]);
}

#[test]
fn risk_max_drawdown_blocks_entries_after_the_cap() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.max_drawdown(0.05, strategy.percent_of_equity)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 2
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    // Open loss on bar 1 is 10 → 0.1 % ≥ 0.05 % → the reversal never opens.
    assert_eq!(series_f64(&run(src)), vec![0.0, -2.0, -2.0, -2.0]);
}

#[test]
fn risk_max_intraday_loss_blocks_after_the_day_loss() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.max_intraday_loss(0.05, strategy.percent_of_equity)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 2
    strategy.close("S")
if bar_index == 3
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    // The short closes on bar 3 for −10 (0.1 % ≥ 0.05 %), so the bar-4
    // re-entry is blocked and the book stays flat.
    assert_eq!(series_f64(&run5(src)), vec![0.0, -2.0, -2.0, 0.0, 0.0]);
}

#[test]
fn risk_max_cons_loss_days_blocks_after_two_losing_days() {
    // One bar per UTC day; entries fill at the next bar's open (100), closes
    // at the following open (105) → a −10 short round trip every other day.
    let opens = [
        100.0, 100.0, 105.0, 100.0, 105.0, 105.0, 105.0, 105.0, 100.0, 100.0,
    ];
    let bars: Vec<Bar> = opens
        .iter()
        .enumerate()
        .map(|(i, &o)| Bar::new(o, 106.0, 99.0, 105.0, 10.0, T0 + i as i64 * 86_400_000))
        .collect();
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
strategy.risk.max_cons_loss_days(2)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 1
    strategy.close("S")
if bar_index == 2
    strategy.entry("S2", strategy.short)
if bar_index == 3
    strategy.close("S2")
if bar_index == 8
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let script = parse(src).unwrap();
    let out = eval_bars_full(&script, &bars).expect("eval");
    // Two losing days halt entries: the bar-9 long never opens.
    assert_eq!(
        series_f64(&out),
        vec![0.0, -2.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    );
}

// ────────────────────────────────────────────────────────── errors / spans

#[test]
fn unknown_risk_member_reports_its_span() {
    let src = "strategy(\"t\")\nstrategy.risk.bogus\n";
    let err = run_err(src);
    assert!(
        err.message.contains("strategy.risk.bogus"),
        "{}",
        err.message
    );
    assert!(err.message.contains("max_drawdown"), "{}", err.message);
    assert_eq!(err.span.map(|s| s.line), Some(2), "{err}");
}

#[test]
fn trade_detail_rejects_named_arguments() {
    let src = round_trip_src("strategy.closedtrades.profit(trade_num=0)");
    let err = run_err(&src);
    assert!(err.message.contains("trade_num"), "{}", err.message);
    assert_eq!(err.span.map(|s| s.line), Some(7), "{err}");
}
