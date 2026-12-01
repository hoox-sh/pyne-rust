// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Tier-1 compiled backend: scalar `legacy.*` indicators and the advanced
//! `strategy.*` family (`entry` limit/stop, `exit` limit/stop/trail).
//!
//! `PYNE_BACKEND=compiled` / `auto` map to [`pyne::eval::Backend::Compiled`] /
//! [`pyne::eval::Backend::Auto`]; the tests drive those directly so they do
//! not race on a process-global environment variable.
//!
//! Contract under test:
//! * scalar legacy handlers compile and are bit-identical to the VM (which is
//!   itself bit-identical to the interpreter for these names);
//! * advanced strategy commands compile and produce the same ledger;
//! * array/string/bool legacy handlers stay ineligible: `compiled` errors and
//!   `auto` falls back to the VM with identical output (never a wrong value).
//!
//! Run with: cargo test --features jit --test jit_legacy_41c -- --nocapture

#![cfg(feature = "jit")]

use pyne::eval::{eval_bars_full, Backend, Bar, EvalOptions, EvalOutput, Value};
use pyne::ir::{eval_bars_ir_with_options, eval_bars_ir_with_timeframe_and_options};
use pyne::parser::parse;

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let i = i as f64;
            let close = 100.0 + 10.0 * (i * 0.3).sin() + (i % 5.0) * 0.4;
            let open = close - 0.5 + (i % 3.0) * 0.25;
            let high = close.max(open) + 1.0;
            let low = close.min(open) - 1.0;
            let volume = 1_000.0 + (i % 10.0) * 10.0;
            Bar::new(open, high, low, close, volume, (i as i64 + 1) * 86_400_000)
        })
        .collect()
}

fn opts(backend: Backend) -> EvalOptions {
    EvalOptions {
        backend,
        ..Default::default()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum N {
    Na,
    Bits(u64),
    Int(i64),
    Bool(bool),
    Other(String),
}

fn norm(v: &Value) -> N {
    match v {
        Value::Na => N::Na,
        Value::Float(f) if f.is_nan() => N::Na,
        Value::Float(f) => N::Bits(f.to_bits()),
        Value::Int(i) => N::Int(*i),
        Value::Bool(b) => N::Bool(*b),
        other => N::Other(format!("{other:?}")),
    }
}

fn values(o: &EvalOutput) -> Vec<N> {
    o.values.iter().map(norm).collect()
}

fn vm(src: &str, bars: &[Bar]) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir_with_options(&script, bars, &opts(Backend::Vm))
        .unwrap_or_else(|e| panic!("vm failed for {src:?}: {e}"))
}

fn compiled(src: &str, bars: &[Bar]) -> Result<EvalOutput, String> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir_with_timeframe_and_options(&script, bars, "D", &opts(Backend::Compiled))
        .map_err(|e| e.to_string())
}

fn auto(src: &str, bars: &[Bar]) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir_with_timeframe_and_options(&script, bars, "D", &opts(Backend::Auto))
        .unwrap_or_else(|e| panic!("auto failed for {src:?}: {e}"))
}

/// Scalar legacy names the tier-1 shim supports. Kept small on purpose: one
/// no-arg handler, one const-period handler, one series-arg handler, and the
/// handlers that read `close[1]` / high/low/volume history.
const SCALAR_SCRIPTS: &[&str] = &[
    "ao()\n",
    "ao(2, 3)\n",
    "bb_pct(20, 2.0)\n",
    "dpo(20)\n",
    "atr_normalized(14)\n",
    "klinger(34, 55)\n",
    "emv(14)\n",
    "uo(7, 14, 28)\n",
    "stochrsi(14, 14)\n",
    "cmf(20)\n",
    "parkinson(20)\n",
    "sma_weighted(close, 20)\n",
    "rsi_divergence(close, 14, 5)\n",
    "engulfing()\n",
    "cumulative_delta()\n",
];

#[test]
fn scalar_legacy_compiled_matches_vm() {
    let bars = bars(80);
    for src in SCALAR_SCRIPTS {
        let vm_out = vm(src, &bars);
        let jit = compiled(src, &bars)
            .unwrap_or_else(|e| panic!("compiled must accept scalar legacy {src:?}: {e}"));
        assert_eq!(
            values(&jit),
            values(&vm_out),
            "compiled vs vm diverged for {src:?}"
        );
        // Interpreter is the historical reference for the legacy tags.
        let script = parse(src).unwrap();
        let interp = eval_bars_full(&script, &bars)
            .unwrap_or_else(|e| panic!("interpreter failed for {src:?}: {e}"));
        assert_eq!(
            values(&interp),
            values(&vm_out),
            "interpreter vs vm diverged for {src:?}"
        );
    }
}

#[test]
fn scalar_legacy_auto_matches_vm() {
    let bars = bars(80);
    for src in SCALAR_SCRIPTS {
        let vm_out = vm(src, &bars);
        let auto_out = auto(src, &bars);
        assert_eq!(
            values(&auto_out),
            values(&vm_out),
            "auto vs vm diverged for {src:?}"
        );
    }
}

#[test]
fn scalar_legacy_actually_produces_values() {
    // Guard against "parity of nothing": at least one handler must warm up
    // and emit finite values on this workload.
    let bars = bars(80);
    let out = compiled("ao()\n", &bars).expect("compiled ao()");
    let finite = out
        .values
        .iter()
        .filter(|v| matches!(v, Value::Float(f) if f.is_finite()))
        .count();
    assert!(finite > 0, "ao() never warmed up: {:?}", out.values);
}

#[test]
fn array_and_string_legacy_stay_ineligible() {
    let bars = bars(80);
    // `aroon` returns an array; `tickerid` returns a string; `market_condition`
    // returns a string. None can be represented by the float/na tier-1 lane.
    for src in [
        "aroon(14)\n",
        "donchian(20)\n",
        "tickerid(\"NASDAQ\", \"AAPL\")\n",
        "market_condition(close, 1.0, 20, 20)\n",
    ] {
        let err =
            compiled(src, &bars).expect_err("compiled must reject non-scalar legacy handlers");
        assert!(
            err.contains("compiled backend"),
            "unexpected error for {src:?}: {err}"
        );
        let vm_out = vm(src, &bars);
        let auto_out = auto(src, &bars);
        assert_eq!(
            values(&auto_out),
            values(&vm_out),
            "auto fallback diverged for {src:?}"
        );
    }
}

fn ledger(o: &EvalOutput) -> String {
    format!("{:?}", o.strategy)
}

fn assert_strategy_parity(src: &str, bars: &[Bar]) -> EvalOutput {
    let vm_out = vm(src, bars);
    let jit = compiled(src, bars)
        .unwrap_or_else(|e| panic!("compiled must accept advanced strategy {src:?}: {e}"));
    assert_eq!(values(&jit), values(&vm_out), "values diverged for {src:?}");
    assert_eq!(
        ledger(&jit),
        ledger(&vm_out),
        "strategy ledger diverged for {src:?}"
    );
    let auto_out = auto(src, bars);
    assert_eq!(
        values(&auto_out),
        values(&vm_out),
        "auto values diverged for {src:?}"
    );
    assert_eq!(
        ledger(&auto_out),
        ledger(&vm_out),
        "auto ledger diverged for {src:?}"
    );
    vm_out
}

#[test]
fn advanced_entry_limit_stop_parity() {
    let src = "strategy(\"entry-levels\", initial_capital=10000)\nif bar_index == 0\n        strategy.entry(\"L\", strategy.long, limit=99.0, stop=101.0)\nclose\n";
    assert_strategy_parity(src, &bars(80));
}

#[test]
fn advanced_exit_limit_stop_parity() {
    let src = "strategy(\"exit-levels\", initial_capital=10000)\nif bar_index == 0\n        strategy.entry(\"L\", strategy.long)\nif bar_index == 2\n        strategy.exit(\"L\", stop=95.0, limit=105.0)\nclose\n";
    let vm_out = assert_strategy_parity(src, &bars(80));
    let strategy = vm_out.strategy.as_ref().expect("strategy output");
    assert!(
        strategy.closed_trades > 0,
        "workload must actually trade: {strategy:?}"
    );
}

#[test]
fn advanced_exit_trailing_parity() {
    let src = "strategy(\"exit-trail\", initial_capital=10000)\nif bar_index == 0\n        strategy.entry(\"L\", strategy.long)\nif bar_index == 2\n        strategy.exit(\"L\", trail_points=2.0, trail_offset=1.0)\nclose\n";
    assert_strategy_parity(src, &bars(80));
}

#[test]
fn advanced_close_all_and_cancel_parity() {
    // The other per-bar strategy commands the compiled family now accepts.
    let src = "strategy(\"housekeeping\", initial_capital=10000)\nif bar_index == 0\n        strategy.entry(\"L\", strategy.long)\nif bar_index == 5\n        strategy.cancel(\"L\")\nif bar_index == 10\n        strategy.close_all()\nclose\n";
    assert_strategy_parity(src, &bars(80));
}
