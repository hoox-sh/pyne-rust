// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 34c: the remaining `strategy.*` reads.
//!
//! SoT: pynescript `ast/evaluator/builtins/strategy.py` (PYNE 0.7.6).
//! Implemented here: `strategy.opentrades.capital_held`,
//! `strategy.convert_to_account`, `strategy.convert_to_symbol` and
//! `strategy.default_entry_qty`.
//!
//! Divergences documented in `src/eval/strategy.rs`:
//! - `capital_held` is a real per-bar series (PYNE 0.7.6 answers `na` by
//!   design); the value is `Σ |entry_price * size| / leverage`.
//! - `convert_to_account` / `convert_to_symbol` are the documented identity
//!   conversion (no FX/symbol metadata); PYNE's handlers are identity mocks
//!   too.
//! - `default_entry_qty` implements the documented sizing
//!   (`fixed` → `default_qty_value`; `percent_of_equity` → equity * pct/100 *
//!   leverage / mark; `cash` → `default_qty_value * leverage / mark`).
//!   PYNE's handler is a mock (`initial_capital * pct/100 / 100`).

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

const T0: i64 = 1_700_000_000_000;

/// bar 0: 100/101/99/100   bar 1: 100/111/94/105
/// bar 2: 105/106/104/105  bar 3: 105/107/88/100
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

fn assert_series(out: &EvalOutput, expected: &[f64], what: &str) {
    let got = series_f64(out);
    assert_eq!(got.len(), expected.len(), "{what}: length");
    for (i, (g, e)) in got.iter().zip(expected.iter()).enumerate() {
        if e.is_nan() {
            assert!(g.is_nan(), "{what}: slot {i}: expected na, got {g}");
        } else {
            assert!(
                (g - e).abs() < 1e-9,
                "{what}: slot {i}: expected {e}, got {g}"
            );
        }
    }
}

/// Long entry that is never closed: fills bar 1 at 100, size 2.
fn open_trade_src(tail: &str, leverage: f64) -> String {
    format!(
        r#"
strategy("t", initial_capital=10000, default_qty_type="fixed", default_qty_value=2, leverage={leverage})
if bar_index == 0
    strategy.entry("L", strategy.long)
{tail}
"#
    )
}

// ────────────────────────────────────────────── capital held

#[test]
fn capital_held_tracks_open_notional_and_leverage() {
    let src = open_trade_src("strategy.opentrades.capital_held", 1.0);
    let out = run(&src);
    assert_series(&out, &[0.0, 200.0, 200.0, 200.0], "capital_held 1x");
    let ir = run_ir(&src);
    assert_eq!(ir.values, out.values, "IR parity for capital_held 1x");

    // 5x keeps the 90-point liquidation floor below the tape's 88 low, so the
    // position survives to bar 3 (the 10x case is covered by the margin-call
    // tests in `eval_strategy_41b.rs`).
    let src = open_trade_src("strategy.opentrades.capital_held", 5.0);
    let out = run(&src);
    assert_series(&out, &[0.0, 40.0, 40.0, 40.0], "capital_held 5x");
    let ir = run_ir(&src);
    assert_eq!(ir.values, out.values, "IR parity for capital_held 5x");
}

#[test]
fn capital_held_is_a_series_with_history() {
    let src = open_trade_src("strategy.opentrades.capital_held[1]", 1.0);
    let out = run(&src);
    // bar 0 has no prior bar; bar 1 reads bar 0 (flat), bars 2/3 read 200.
    assert_series(&out, &[f64::NAN, 0.0, 200.0, 200.0], "capital_held history");
    let ir = run_ir(&src);
    assert_series(
        &ir,
        &[f64::NAN, 0.0, 200.0, 200.0],
        "IR parity for capital_held history",
    );
}

// ─────────────────────────────────────────── convert to account/symbol

#[test]
fn convert_to_account_and_symbol_are_identity() {
    for call in [
        "strategy.convert_to_account(100, \"BTCUSD\", \"60\")",
        "strategy.convert_to_symbol(100, \"BTCUSD\", \"60\")",
    ] {
        let src = format!("strategy(\"t\", initial_capital=10000)\n{call}\n");
        let out = run(&src);
        assert_series(&out, &[100.0, 100.0, 100.0, 100.0], call);
        let ir = run_ir(&src);
        assert_eq!(ir.values, out.values, "IR parity for {call}");
    }
}

#[test]
fn convert_named_args_defaults_and_na() {
    let src = "strategy(\"t\")\nstrategy.convert_to_account(value=42.5, symbol=\"BTCUSD\", timeframe=\"60\")\n";
    assert_series(&run(src), &[42.5, 42.5, 42.5, 42.5], "named convert");

    // Missing `value` defaults to PYNE's 1.0.
    let src = "strategy(\"t\")\nstrategy.convert_to_symbol()\n";
    assert_series(&run(src), &[1.0, 1.0, 1.0, 1.0], "default value");

    // na / non-numeric value answers na.
    let src = "strategy(\"t\")\nstrategy.convert_to_account(na)\n";
    assert_series(&run(src), &[f64::NAN; 4], "na value");
    let src = "strategy(\"t\")\nstrategy.convert_to_symbol(\"garbage\")\n";
    assert_series(&run(src), &[f64::NAN; 4], "garbage value");
}

// ──────────────────────────────────────── default entry qty

#[test]
fn default_entry_qty_uses_percent_of_equity() {
    // The percent argument drives the quantity; `default_qty_type` /
    // `default_qty_value` do not (PYNE's handler is a mock of this formula).
    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"fixed\", default_qty_value=2)\nstrategy.default_entry_qty(50)\n";
    let out = run(src);
    assert_series(
        &out,
        &[50.0, 10_000.0 * 0.5 / 105.0, 10_000.0 * 0.5 / 105.0, 50.0],
        "percent over fixed declaration",
    );
    let ir = run_ir(src);
    assert_eq!(ir.values, out.values, "IR parity for percent over fixed");
}

#[test]
fn default_entry_qty_percent_of_equity_uses_equity_and_mark() {
    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"percent_of_equity\", default_qty_value=10)\nstrategy.default_entry_qty(50)\n";
    let out = run(src);
    // 10000 * 50% / close, closes 100 / 105 / 105 / 100.
    assert_series(
        &out,
        &[50.0, 10_000.0 * 0.5 / 105.0, 10_000.0 * 0.5 / 105.0, 50.0],
        "percent qty",
    );
    let ir = run_ir(src);
    assert_eq!(ir.values, out.values, "IR parity for percent qty");
}

#[test]
fn default_entry_qty_ignores_cash_and_applies_leverage() {
    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"cash\", default_qty_value=1000)\nstrategy.default_entry_qty(50)\n";
    assert_series(
        &run(src),
        &[50.0, 10_000.0 * 0.5 / 105.0, 10_000.0 * 0.5 / 105.0, 50.0],
        "percent over cash declaration",
    );

    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"percent_of_equity\", default_qty_value=10, leverage=2)\nstrategy.default_entry_qty(50)\n";
    assert_series(
        &run(src),
        &[100.0, 10_000.0 / 105.0, 10_000.0 / 105.0, 100.0],
        "leveraged percent qty",
    );
}

#[test]
fn default_entry_qty_named_default_and_na() {
    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"percent_of_equity\", default_qty_value=10)\nstrategy.default_entry_qty(percent_equity=50)\n";
    assert_series(
        &run(src),
        &[50.0, 10_000.0 * 0.5 / 105.0, 10_000.0 * 0.5 / 105.0, 50.0],
        "named percent",
    );

    // Missing percent defaults to 100 (PYNE).
    let src = "strategy(\"t\", initial_capital=10000, default_qty_type=\"percent_of_equity\", default_qty_value=10)\nstrategy.default_entry_qty()\n";
    assert_series(
        &run(src),
        &[100.0, 10_000.0 / 105.0, 10_000.0 / 105.0, 100.0],
        "default percent",
    );

    // Explicit na percent answers na.
    let src = "strategy(\"t\")\nstrategy.default_entry_qty(na)\n";
    assert_series(&run(src), &[f64::NAN; 4], "na percent");
}

#[test]
fn strategy_call_errors_carry_spans() {
    let src = "strategy(\"t\")\nstrategy.convert_to_account(bogus=1)\n";
    let err = run_err(src);
    assert!(err.message.contains("bogus"), "{}", err.message);
    assert_eq!(err.span.map(|s| s.line), Some(2), "{err}");

    let src = "strategy(\"t\")\nstrategy.default_entry_qty(bogus=1)\n";
    let err = run_err(src);
    assert!(err.message.contains("bogus"), "{}", err.message);
    assert_eq!(err.span.map(|s| s.line), Some(2), "{err}");
}
