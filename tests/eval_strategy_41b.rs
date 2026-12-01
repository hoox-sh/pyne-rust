// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 41b: the remaining strategy engine gaps — OCA groups spanning
//! `strategy.exit` and raw `strategy.order`, `process_orders_on_close`,
//! forced margin-call liquidation, the declaration's `pyramiding` cap,
//! `when=` gating, and `comment_profit`/`comment_loss` (plus the accepted,
//! non-delivered alert keys).
//!
//! PYNE 0.7.6 (`../pynescript`) defines the fill engine used here
//! (`process_pending_orders`, `_fill_order`, `_apply_oca_after_fill`,
//! `_open_position_qty`). PYNE does not model `process_orders_on_close`, the
//! margin call, or `when`/`comment_*`; those follow the documented
//! TradingView behaviour and are marked as such in `src/eval/strategy.rs`.
//! Both engines share the module, so each feature is pinned interpreter vs
//! IR where the script stays inside the IR's supported surface.

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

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

fn run_ir(src: &str, ohlc: &[(f64, f64, f64, f64)]) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, &bars_of(ohlc))
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        other => panic!("expected number, got {other:?}"),
    }
}

fn series(out: &EvalOutput) -> Vec<f64> {
    out.values
        .iter()
        .map(|v| match v {
            Value::Na => f64::NAN,
            other => num(other),
        })
        .collect()
}

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "expected {b}, got {a}");
}

// ────────────────────────────────────────────────── OCA spanning exit/order

/// Bar 2 trades through both the exit limit (130) and the raw short limit
/// (125), so the OCA group decides which one survives.
const OCA_TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 104.0, 98.0, 101.0),  // 0 entry placed
    (110.0, 115.0, 108.0, 112.0), // 1 entry fills @110
    (112.0, 135.0, 110.0, 130.0), // 2 both levels touched
    (130.0, 131.0, 100.0, 105.0), // 3
    (105.0, 106.0, 95.0, 96.0),   // 4
];

#[test]
fn exit_fill_cancels_raw_order_in_shared_oca_group() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=130, stop=90, oca_name="G")
    strategy.order("R", strategy.short, qty=1, limit=125, oca_name="G", oca_type=strategy.oca.cancel)
strategy.position_size
"#;
    let out = run(src, OCA_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    // The exit limit leg is inserted first and fills at 130; the raw short
    // limit in the same group is cancelled, so no short is ever opened.
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].exit_price, 130.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "X");
    assert_eq!(
        st.open_trades, 0,
        "raw order must be cancelled by the OCA fill"
    );
    approx(*series(&out).last().unwrap(), 0.0);
}

#[test]
fn raw_fill_cancels_exit_legs_in_shared_oca_group() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.order("R", strategy.short, qty=1, limit=125, oca_name="G", oca_type=strategy.oca.cancel)
    strategy.exit("X", limit=130, stop=90, oca_name="G")
strategy.position_size
"#;
    let out = run(src, OCA_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    // The raw short covers the long at 125 and cancels both exit legs.
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].exit_price, 125.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "R");
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.trades[0].exit_bar, 2);
}

#[test]
fn oca_reduce_shrinks_the_exit_leg() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.order("R", strategy.short, qty=1, limit=125, oca_name="G", oca_type=strategy.oca.reduce)
    strategy.exit("X", limit=130, stop=90, qty=2, oca_name="G")
strategy.position_size
"#;
    let out = run(src, OCA_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    // Raw cover 1 @125 reduces the 2-lot exit to 1; the limit then closes the
    // remaining lot at 130.
    assert_eq!(st.trades.len(), 2);
    approx(st.trades[0].size, 1.0);
    approx(st.trades[0].exit_price, 125.0);
    approx(st.trades[1].size, 1.0);
    approx(st.trades[1].exit_price, 130.0);
    assert_eq!(st.open_trades, 0);
}

#[test]
fn exit_without_oca_name_keeps_its_own_group() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=130, stop=90)
    strategy.order("R", strategy.short, qty=1, limit=125, oca_name="G", oca_type=strategy.oca.cancel)
strategy.position_size
"#;
    let out = run(src, OCA_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    // No shared group: the exit closes the long at 130 and the raw short
    // opens a fresh position at 125.
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].exit_price, 130.0);
    approx(*series(&out).last().unwrap(), -1.0);
}

// ──────────────────────────────────────────────── process_orders_on_close

const POC_TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 104.0, 98.0, 101.0),  // 0 entry placed → fills @101 close
    (110.0, 115.0, 108.0, 112.0), // 1
    (112.0, 116.0, 105.0, 111.0), // 2 close placed → fills @111 close
    (111.0, 118.0, 104.0, 116.0), // 3
];

#[test]
fn process_orders_on_close_fills_market_orders_at_the_close() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, process_orders_on_close=true)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#;
    let out = run(src, POC_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].entry_bar, 0);
    approx(st.trades[0].entry_price, 101.0);
    assert_eq!(st.trades[0].exit_bar, 2);
    approx(st.trades[0].exit_price, 111.0);
    approx(st.net_profit, 20.0); // (111 − 101) × 2
                                 // The body of the fill bar still reads the pre-fill snapshot; the next
                                 // bar's history sees the settled values.
    assert_eq!(series(&out), vec![0.0, 0.0, 0.0, 20.0]);
}

#[test]
fn process_orders_on_close_off_fills_next_open() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#;
    let out = run(src, POC_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades[0].entry_bar, 1);
    approx(st.trades[0].entry_price, 110.0);
    assert_eq!(st.trades[0].exit_bar, 3);
    approx(st.trades[0].exit_price, 111.0);
    approx(st.net_profit, 2.0);
}

#[test]
fn process_orders_on_close_only_fills_market_orders() {
    let tape = [
        (100.0, 104.0, 98.0, 101.0),  // 0 entry placed → fills @101 close
        (110.0, 130.0, 108.0, 112.0), // 1 exit limit 120 placed; high crosses it
        (112.0, 116.0, 105.0, 111.0), // 2 limit still above the range
        (111.0, 118.0, 104.0, 116.0), // 3
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, process_orders_on_close=true)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120)
strategy.position_size
"#;
    let out = run(src, &tape);
    let st = out.strategy.as_ref().expect("strategy result");
    // The limit is not a market order: it must not fill on its placement bar
    // (bar 1's high touches it) nor at bar 1's close, and bars 2–3 never
    // reach 120.
    assert_eq!(st.trades.len(), 0);
    assert_eq!(st.open_trades, 1);
    assert_eq!(series(&out)[3], 1.0);
}

#[test]
fn process_orders_on_close_ir_parity() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, process_orders_on_close=true)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#;
    let a = run(src, POC_TAPE);
    let b = run_ir(src, POC_TAPE);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

// ───────────────────────────────────────────────────────── margin call

const MARGIN_TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0), // 0 entry placed
    (100.0, 105.0, 99.0, 104.0), // 1 entry fills @100
    (104.0, 106.0, 40.0, 45.0),  // 2 low 40 ≤ 10x? no — 2x liq = 50
    (45.0, 50.0, 44.0, 46.0),    // 3
];

#[test]
fn margin_call_closes_the_position_at_the_liquidation_price() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, leverage=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src, MARGIN_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    // 2x long @100 → liquidation at 50. Bar 2 opens at 104, so the fill is 50.
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    approx(st.trades[0].exit_price, 50.0);
    assert_eq!(st.trades[0].exit_id.as_ref(), "margin_call");
    approx(st.trades[0].profit, -50.0);
    assert_eq!(st.open_trades, 0);
    assert_eq!(series(&out), vec![0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn margin_call_gaps_to_the_open() {
    let tape = [
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 105.0, 99.0, 104.0),
        (45.0, 46.0, 40.0, 41.0), // opens below the 50 liquidation price
        (41.0, 42.0, 40.0, 41.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, leverage=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
"#;
    let out = run(src, &tape);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].exit_price, 45.0);
    approx(st.trades[0].profit, -55.0);
}

#[test]
fn no_margin_call_at_one_x() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let out = run(src, MARGIN_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 0);
    assert_eq!(st.open_trades, 1);
    assert_eq!(series(&out), vec![0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn margin_call_cancels_resting_orders() {
    let tape = [
        (100.0, 101.0, 99.0, 100.0), // 0 entry placed
        (100.0, 105.0, 99.0, 104.0), // 1 entry fills @100; bracket placed
        (104.0, 106.0, 40.0, 45.0),  // 2 margin call @50, bracket cancelled
        (45.0, 50.0, 44.0, 46.0),    // 3 re-entry placed
        (46.0, 48.0, 44.0, 45.0),    // 4 re-entry fills @46
        (45.0, 46.0, 25.0, 26.0),    // 5 stale stop 30 would hit here
        (26.0, 27.0, 24.0, 25.0),    // 6
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, leverage=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=200, stop=30)
if bar_index == 3
    strategy.entry("L2", strategy.long)
strategy.position_size
"#;
    let out = run(src, &tape);
    let st = out.strategy.as_ref().expect("strategy result");
    // Only the margin call closes a trade; the cancelled stop must not close
    // the re-entry when bar 5 trades down to 20.
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_id.as_ref(), "margin_call");
    assert_eq!(st.open_trades, 1);
    assert_eq!(series(&out)[6], 1.0);
}

#[test]
fn margin_call_ir_parity() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1, leverage=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.position_size
"#;
    let a = run(src, MARGIN_TAPE);
    let b = run_ir(src, MARGIN_TAPE);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

// ─────────────────────────────────────────────────────────── pyramiding

const PYRAMID_TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0),
    (100.0, 102.0, 99.0, 101.0),
    (101.0, 103.0, 100.0, 102.0),
    (102.0, 104.0, 101.0, 103.0),
    (103.0, 105.0, 102.0, 104.0),
    (104.0, 106.0, 103.0, 105.0),
    (105.0, 107.0, 104.0, 106.0),
    (106.0, 108.0, 105.0, 107.0),
];

fn pyramid_src(decl: &str) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1{decl})
if bar_index == 0
    strategy.entry("A", strategy.long)
if bar_index == 2
    strategy.entry("B", strategy.long)
if bar_index == 4
    strategy.entry("C", strategy.long)
if bar_index == 6
    strategy.entry("D", strategy.long)
strategy.position_size
"#
    )
}

#[test]
fn pyramiding_declaration_caps_same_direction_legs() {
    let out = run(&pyramid_src(", pyramiding=2"), PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.open_trades, 3, "pyramiding=2 allows 3 legs");
    assert_eq!(series(&out)[7], 3.0);
    approx(st.max_contracts_held_all, 3.0);
}

#[test]
fn pyramiding_one_allows_two_legs() {
    let out = run(&pyramid_src(", pyramiding=1"), PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.open_trades, 2);
    assert_eq!(series(&out)[7], 2.0);
}

#[test]
fn pyramiding_zero_keeps_a_single_leg() {
    let out = run(&pyramid_src(""), PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.open_trades, 1);
    assert_eq!(series(&out)[7], 1.0);
}

#[test]
fn pyramiding_ir_parity() {
    let src = pyramid_src(", pyramiding=2");
    let a = run(&src, PYRAMID_TAPE);
    let b = run_ir(&src, PYRAMID_TAPE);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

// ───────────────────────────────────────────────────────────── when=

#[test]
fn when_false_blocks_entry_close_order_and_exit() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long, when=false)
if bar_index == 2
    strategy.order("R", strategy.long, qty=1, when=0)
strategy.position_size
"#;
    let out = run(src, PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.open_trades, 0);
    assert_eq!(st.trades.len(), 0);
    assert_eq!(series(&out), vec![0.0; 8]);
}

#[test]
fn when_true_places_the_order() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long, when=bar_index == 0)
strategy.position_size
"#;
    let out = run(src, PYRAMID_TAPE);
    assert_eq!(series(&out)[7], 1.0);
}

#[test]
fn when_gates_exit_and_close() {
    let exit_false = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", stop=101, when=false)
if bar_index == 3
    strategy.close("L", when=false)
strategy.position_size
"#;
    let out = run(exit_false, PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 0);
    assert_eq!(st.open_trades, 1);

    let close_true = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 3
    strategy.close("L", when=true)
strategy.position_size
"#;
    let out = run(close_true, PYRAMID_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 4);
}

#[test]
fn when_gates_cancel_calls() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long, limit=99, when=bar_index == 0)
if bar_index == 1
    strategy.cancel("L", when=false)
if bar_index == 2
    strategy.cancel_all(when=false)
strategy.position_size
"#;
    // Bar 1 low 99 touches the limit, so the cancel must not run.
    let out = run(src, PYRAMID_TAPE);
    assert_eq!(series(&out)[7], 1.0);
}

// ────────────────────────────────────────────── comments / alert messages

const COMMENT_TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0), // 0 entry placed
    (100.0, 105.0, 99.0, 104.0), // 1 entry fills @100; bracket placed
    (104.0, 106.0, 95.0, 96.0),  // 2 low 95 → stop 98 fills
    (96.0, 97.0, 95.0, 96.0),
];

#[test]
fn comment_loss_labels_the_stop_leg() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120, stop=98, comment="C", comment_profit="TP", comment_loss="SL", alert_profit="AP", alert_loss="AL")
strategy.position_size
"#;
    let out = run(src, COMMENT_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_comment.as_ref(), "SL");
    assert_eq!(st.trades[0].exit_id.as_ref(), "X");
}

#[test]
fn comment_profit_labels_the_limit_leg() {
    let tape = [
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 105.0, 99.0, 104.0),
        (104.0, 125.0, 103.0, 121.0), // high 125 → limit 120 fills
        (121.0, 122.0, 120.0, 121.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120, stop=98, comment="C", comment_profit="TP", comment_loss="SL")
strategy.position_size
"#;
    let out = run(src, &tape);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].exit_price, 120.0);
    assert_eq!(st.trades[0].exit_comment.as_ref(), "TP");
}

#[test]
fn comment_is_the_fallback_for_both_legs() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120, stop=98, comment="C")
strategy.position_size
"#;
    let out = run(src, COMMENT_TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades[0].exit_comment.as_ref(), "C");
}

#[test]
fn comment_profit_applies_to_a_single_limit_leg() {
    let tape = [
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 105.0, 99.0, 104.0),
        (104.0, 125.0, 103.0, 121.0),
        (121.0, 122.0, 120.0, 121.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120, comment="C", comment_profit="TP")
strategy.position_size
"#;
    let out = run(src, &tape);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades[0].exit_comment.as_ref(), "TP");
}

#[test]
fn oca_when_comments_ir_parity() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long, when=true)
if bar_index == 1
    strategy.exit("X", limit=130, stop=90, oca_name="G", comment_profit="TP", comment_loss="SL", when=true)
    strategy.order("R", strategy.short, qty=1, limit=125, oca_name="G", oca_type=strategy.oca.cancel, when=true)
strategy.position_size
"#;
    let a = run(src, OCA_TAPE);
    let b = run_ir(src, OCA_TAPE);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}
