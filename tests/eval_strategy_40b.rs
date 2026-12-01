// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 40b: advanced `strategy.*` order arguments and costs.
//!
//! Covers `strategy.entry` limit/stop/qty_percent, `strategy.exit`
//! limit/stop/trail_price/trail_points/trail_offset, and the declaration
//! commission / slippage / margin kwargs. Fill semantics follow PYNE 0.7.6
//! (`strategy_broker` / interpret `_order_fill_price`, `_update_trail_stop`,
//! `_apply_fill`, `_calc_commission`). Both the interpreter and the IR engine
//! share `src/eval/strategy.rs`, so the parity test pins them together.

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

// Flat-ish 8-bar tape used by the level/commission tests.
const TAPE: &[(f64, f64, f64, f64)] = &[
    (100.0, 104.0, 98.0, 101.0),  // 0
    (110.0, 115.0, 108.0, 112.0), // 1 (market entry fills @110)
    (112.0, 116.0, 105.0, 111.0), // 2
    (111.0, 118.0, 104.0, 116.0), // 3
    (116.0, 125.0, 114.0, 120.0), // 4
    (120.0, 128.0, 118.0, 126.0), // 5
    (126.0, 130.0, 96.0, 99.0),   // 6
    (99.0, 103.0, 95.0, 100.0),   // 7
];

// ─────────────────────────────────────────────────────── entry limit / stop

#[test]
fn entry_limit_fills_at_level() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long, limit=105)
strategy.position_size
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 0);
    assert_eq!(st.open_trades, 1);
    assert_eq!(series(&out)[2], 2.0);
    // Buy limit rests on bar 0 (never fills its own bar), touches 105 on bar 2.
    assert_eq!(series(&out)[0], 0.0);
    assert_eq!(series(&out)[1], 0.0);
}

#[test]
fn entry_limit_gaps_to_open() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long, limit=112)
strategy.position_avg_price
"#;
    let out = run(src, TAPE);
    // Bar 1 opens at 110 (below the limit), so the buy limit fills at the open.
    approx(series(&out)[1], 110.0);
}

#[test]
fn entry_stop_fills_at_level() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long, stop=114)
strategy.position_avg_price
"#;
    let out = run(src, TAPE);
    // Bar 1 high 115 crosses the buy stop; open 110 is better, fill at 114.
    approx(series(&out)[1], 114.0);
}

#[test]
fn entry_stop_limit_fills_at_limit() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long, stop=114, limit=116)
strategy.position_avg_price
"#;
    let out = run(src, TAPE);
    // Bar 1 activates at 114 and still trades through 116: fill at the limit.
    approx(series(&out)[1], 116.0);
}

#[test]
fn entry_qty_percent_sizes_from_equity() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage=2)
if bar_index == 0
    strategy.entry("L", strategy.long, qty_percent=10)
strategy.position_size
"#;
    let out = run(src, TAPE);
    // 10% of 10000 at the placement mark (bar 0 close 101), 2x leverage.
    approx(series(&out)[1], 10000.0 * 0.10 * 2.0 / 101.0);
}

#[test]
fn entry_qty_percent_zero_is_noop() {
    let src = r#"
strategy("t", initial_capital=10000)
if bar_index == 0
    strategy.entry("L", strategy.long, qty_percent=0)
strategy.position_size
"#;
    let out = run(src, TAPE);
    assert!(series(&out).iter().all(|v| *v == 0.0));
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.open_trades, 0);
}

#[test]
fn entry_qty_percent_caps_at_100() {
    let src = r#"
strategy("t", initial_capital=10000, leverage=1)
if bar_index == 0
    strategy.entry("L", strategy.long, qty_percent=150)
strategy.position_size
"#;
    let out = run(src, TAPE);
    // Capped at 100% of equity: 10000 / 101.
    approx(series(&out)[1], 10000.0 / 101.0);
}

// ───────────────────────────────────────────────────── exit limit / stop

#[test]
fn exit_stop_and_limit_fill_at_level() {
    let stop_src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", stop=105)
"#;
    let out = run(stop_src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 105.0);

    let limit_src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=112)
"#;
    let out = run(limit_src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 112.0);
}

// ───────────────────────────────────────────────────────────── trailing

// Uptrend then a pullback: the trail ratchets up and fills on the way down.
const UP: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0),  // 0 entry placed
    (100.0, 102.0, 99.0, 101.0),  // 1 entry fills @100
    (101.0, 110.0, 100.0, 109.0), // 2 stop = 110 - 11 = 99
    (109.0, 112.0, 107.0, 108.0), // 3 stop = 112 - 11 = 101
    (108.0, 109.0, 101.0, 102.0), // 4 low touches 101 → fill
    (102.0, 103.0, 99.0, 100.0),  // 5
];

#[test]
fn exit_trailing_long_ratchets_and_fills() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", trail_offset=1100)
"#;
    let out = run(src, UP);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.entry_price, 100.0);
    assert_eq!(t.exit_bar, 4);
    assert_eq!(t.exit_price, 101.0);
}

// A trail only arms once `trail_price` is reached.
const UP_ACT: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0),
    (100.0, 102.0, 99.0, 101.0),  // 1 entry @100
    (101.0, 105.0, 100.0, 104.0), // 2 high 105 < 109: not armed
    (104.0, 108.0, 103.0, 107.0), // 3 high 108 < 109: not armed
    (107.0, 110.0, 106.0, 109.0), // 4 arms; stop 110 - 2 = 108, low 106 → fill
    (109.0, 110.0, 100.0, 101.0),
];

#[test]
fn exit_trailing_activation_delays_fill() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", trail_offset=200, trail_price=109)
"#;
    let out = run(src, UP_ACT);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 4);
    assert_eq!(st.trades[0].exit_price, 107.0);

    // Without the activation level the same offset fills on bar 2.
    let src_no_act = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", trail_offset=200)
"#;
    let out = run(src_no_act, UP_ACT);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 101.0);
}

// Downtrend for a short: the buy stop trails down and fills on the bounce.
const DOWN: &[(f64, f64, f64, f64)] = &[
    (100.0, 101.0, 99.0, 100.0),
    (100.0, 101.0, 99.0, 100.0), // 1 short entry @100
    (99.0, 100.0, 90.0, 91.0),   // 2 stop = 90 + 11 = 101
    (91.0, 92.0, 88.0, 89.0),    // 3 stop = 88 + 11 = 99
    (89.0, 94.0, 88.0, 93.0),    // 4 high 94 < 99
    (93.0, 100.0, 92.0, 99.0),   // 5 high 100 >= 99 → fill
];

#[test]
fn exit_trailing_short_ratchets_down() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("S", strategy.short)
if bar_index == 1
    strategy.exit("X", trail_offset=1100)
"#;
    let out = run(src, DOWN);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    let t = &st.trades[0];
    assert_eq!(t.direction, "short");
    assert_eq!(t.exit_bar, 5);
    assert_eq!(t.exit_price, 99.0);
}

#[test]
fn exit_trailing_positional_points() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", "L", na, na, na, na, na, na, na, 1100)
"#;
    let out = run(src, UP);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 4);
    assert_eq!(st.trades[0].exit_price, 101.0);
}

#[test]
fn exit_limit_wins_over_trail_same_bar() {
    let tape = &[
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 102.0, 99.0, 101.0),  // 1 entry @100, exit placed
        (101.0, 125.0, 100.0, 124.0), // 2 limit 120 and trail both touch
        (124.0, 126.0, 120.0, 125.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120, trail_offset=1100)
"#;
    let out = run(src, tape);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 120.0);
}

#[test]
fn exit_trail_with_fixed_stop_floor() {
    let tape = &[
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 102.0, 99.0, 101.0),  // 1 entry @100, exit placed
        (101.0, 105.0, 100.0, 104.0), // 2 trail stop 105 - 4 = 101 → fill
        (104.0, 108.0, 103.0, 107.0),
    ];
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", stop=98, trail_offset=400)
"#;
    let out = run(src, tape);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    assert_eq!(st.trades[0].exit_price, 101.0);
}

// ─────────────────────────────────────────────────── commission / slippage

const ROUND: &[(f64, f64, f64, f64)] = &[
    (100.0, 105.0, 95.0, 101.0),  // 0 entry placed
    (110.0, 115.0, 108.0, 112.0), // 1 entry fills @110
    (112.0, 116.0, 105.0, 111.0), // 2 close placed
    (130.0, 135.0, 125.0, 131.0), // 3 close fills @130
];

fn roundtrip(decl_extra: &str) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2{decl_extra})
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.netprofit
"#
    )
}

#[test]
fn commission_percent_charges_entry_and_exit() {
    let out = run(
        &roundtrip(", commission_type=strategy.commission.percent, commission_value=10"),
        ROUND,
    );
    // Entry 2@110 → 22; exit 2@130 → 26; (130-110)*2 - 48 = -8.
    approx(series(&out).last().copied().unwrap(), -8.0);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    approx(st.trades[0].commission, 48.0);
    approx(st.trades[0].profit, -8.0);
}

#[test]
fn commission_cash_per_order() {
    let out = run(
        &roundtrip(", commission_type=strategy.commission.cash_per_order, commission_value=5"),
        ROUND,
    );
    // Flat 5 per fill, entry + exit = 10; 40 - 10 = 30.
    approx(series(&out).last().copied().unwrap(), 30.0);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.trades[0].commission, 10.0);
}

#[test]
fn commission_cash_per_contract() {
    let out = run(
        &roundtrip(", commission_type=strategy.commission.cash_per_contract, commission_value=1.5"),
        ROUND,
    );
    // 1.5 * 2 = 3 per fill, entry + exit = 6; 40 - 6 = 34.
    approx(series(&out).last().copied().unwrap(), 34.0);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.trades[0].commission, 6.0);
}

#[test]
fn commission_drags_openprofit_and_equity() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, commission_type=strategy.commission.percent, commission_value=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 2
    strategy.close("L")
strategy.equity
"#;
    let out = run(src, ROUND);
    let eq = series(&out);
    // Bar 1: (112-110)*2 - 22 = -18. Bar 2: (111-110)*2 - 22 = -20.
    approx(eq[1], 9982.0);
    approx(eq[2], 9980.0);
    // Bar 3: close at 130 realizes -8.
    approx(eq[3], 9992.0);
}

#[test]
fn slippage_shifts_entry_and_exit() {
    let out = run(&roundtrip(", slippage=2"), ROUND);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.trades[0].entry_price, 110.02);
    approx(st.trades[0].exit_price, 129.98);
    approx(series(&out).last().copied().unwrap(), 39.92);
}

#[test]
fn slippage_shifts_stop_fill() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, slippage=2)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", stop=105)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    assert_eq!(st.trades[0].exit_bar, 2);
    approx(st.trades[0].exit_price, 104.98);
}

// ─────────────────────────────────────────────────────── margin / leverage

#[test]
fn leverage_sets_liquidation_and_capital_held() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.margin_liquidation_price
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.leverage, 10.0);
    let liq = series(&out);
    assert!(liq[0].is_nan(), "flat liquidation price is na");
    // Entry @110: 110 * (1 - 1/10).
    approx(liq[1], 99.0);

    let src_held = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.opentrades.capital_held
"#;
    let out = run(src_held, TAPE);
    approx(series(&out)[1], 22.0); // 110 * 2 / 10
}

#[test]
fn margin_long_derives_leverage() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, margin_long=20)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.margin_liquidation_price
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.leverage, 5.0);
    approx(series(&out)[1], 88.0); // 110 * (1 - 0.2)
}

#[test]
fn margin_short_derives_leverage() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, margin_short=25)
if bar_index == 0
    strategy.entry("S", strategy.short)
strategy.margin_liquidation_price
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    approx(st.leverage, 4.0);
    // Short entry @110: 110 * (1 + 1/4).
    approx(series(&out)[1], 137.5);
}

#[test]
fn margin_pair_uses_the_wider_margin() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, margin_long=20, margin_short=25)
if bar_index == 0
    strategy.entry("L", strategy.long)
strategy.leverage
"#;
    let out = run(src, TAPE);
    // leverage = max(1, 100 / max(20, 25)) = 4.
    approx(series(&out)[1], 4.0);
}

// ─────────────────────────────────────────────────────────── tick rounding

#[test]
fn exit_limit_rounds_outward_to_the_tick() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=1)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", limit=120.004)
"#;
    let out = run(src, TAPE);
    let st = out.strategy.as_ref().expect("strategy result");
    assert_eq!(st.trades.len(), 1);
    // 120.004 ceils to 120.01; the bar-4 high (125) reaches it.
    assert_eq!(st.trades[0].exit_bar, 4);
    approx(st.trades[0].exit_price, 120.01);
}

// ─────────────────────────────────────────────────── both-engine parity

#[test]
fn ir_parity_advanced_exit_and_costs() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, commission_type=strategy.commission.percent, commission_value=0.5, slippage=1, leverage=10)
if bar_index == 0
    strategy.entry("L", strategy.long)
if bar_index == 1
    strategy.exit("X", trail_offset=1100)
strategy.equity
"#;
    let a = run(src, UP);
    let b = run_ir(src, UP);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

#[test]
fn ir_parity_entry_limit_and_costs() {
    let src = r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, commission_type=strategy.commission.cash_per_order, commission_value=3, slippage=2)
if bar_index == 0
    strategy.entry("L", strategy.long, limit=105)
strategy.position_size
"#;
    let a = run(src, TAPE);
    let b = run_ir(src, TAPE);
    assert_eq!(a.values, b.values);
    assert_eq!(a.strategy, b.strategy);
}

// ──────────────────────────────────────────────────────────────── spans

#[test]
fn advanced_arg_errors_carry_spans() {
    for (src, line, needle) in [
        (
            "strategy(\"t\")\nstrategy.entry(\"L\", strategy.long, qty=-1)\n",
            2,
            "qty",
        ),
        ("strategy(\"t\")\nstrategy.exit(\"X\", qty=-1)\n", 2, "qty"),
        (
            "strategy(\"t\")\nstrategy.entry(\"L\", strategy.long, bogus=1)\n",
            2,
            "bogus",
        ),
    ] {
        let script = parse(src).unwrap();
        let err = eval_bars_full(&script, &bars_of(TAPE)).unwrap_err();
        assert!(err.message.contains(needle), "{err}");
        assert_eq!(err.span.map(|s| s.line), Some(line), "{err}");
        // The IR engine reports the same spanned error.
        let ir_err = eval_bars_ir(&script, &bars_of(TAPE)).unwrap_err();
        assert_eq!(ir_err.message, err.message);
        assert_eq!(ir_err.span, err.span);
    }
}
