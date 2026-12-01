// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 6b tier-1 slice: `sma_cross_strategy` end-to-end, three-way
//! (interpreter ↔ VM ↔ compiled) bit-exact, including the strategy ledger
//! (trades fill bar/price/qty/id, equity curve, aggregates) and the
//! `strategy(...)` header semantics.
//!
//! Run with: cargo test --features jit --test jit_strategy_parity -- --nocapture

#![cfg(feature = "jit")]

use pyne::eval::{eval_bars_full, Bar, EvalOptions, EvalOutput, EvalOutput as Out, Value};
use pyne::ir::{eval_bars_ir_with_options, eval_bars_ir_with_timeframe_and_options};
use pyne::parser::parse;

// The two tests that exercise the `auto` backend share the process-global
// `jit_stats().vm_fallbacks` counter; serialize them so a concurrent fallback
// in one cannot be counted by the other's assertion.
static AUTO_FALLBACK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const SMA_CROSS: &str = "strategy(\"sma-cross\", initial_capital=10000)\nfast = ta.sma(close, 10)\nslow = ta.sma(close, 30)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";

fn bars10k() -> Vec<Bar> {
    (0..10_000)
        .map(|i| {
            let i = i as f64;
            let close = 100.0 + 20.0 * (i * 0.05).sin() + (i % 7.0) - 3.0;
            let open = close - 0.5 + (i % 3.0) * 0.25;
            let high = close.max(open) + 1.5;
            let low = close.min(open) - 1.5;
            Bar::new(
                open,
                high,
                low,
                close,
                100.0 + (i % 50.0),
                (i as i64 + 1) * 86_400_000,
            )
        })
        .collect()
}

fn bars8() -> Vec<Bar> {
    [10.0, 20.0, 30.0, 28.0, 26.0, 15.0, 25.0, 30.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn vm_opts() -> EvalOptions {
    EvalOptions {
        backend: pyne::eval::Backend::Vm,
        ..Default::default()
    }
}

fn jit_opts() -> EvalOptions {
    EvalOptions {
        backend: pyne::eval::Backend::Compiled,
        ..Default::default()
    }
}

fn auto_opts() -> EvalOptions {
    EvalOptions {
        backend: pyne::eval::Backend::Auto,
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

fn run_three(
    src: &str,
    bars: &[Bar],
) -> (
    Result<EvalOutput, pyne::eval::EvalError>,
    Result<EvalOutput, pyne::eval::EvalError>,
    Result<EvalOutput, pyne::eval::EvalError>,
) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, bars);
    let vm = eval_bars_ir_with_options(&script, bars, &vm_opts());
    let jit = eval_bars_ir_with_timeframe_and_options(&script, bars, "D", &jit_opts());
    (interp, vm, jit)
}

fn norm_eq_vals(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| norm(x) == norm(y))
}

fn assert_three_way(src: &str, bars: &[Bar]) {
    let (interp, vm, jit) = run_three(src, bars);
    let (interp, vm, jit) = match (&interp, &vm, &jit) {
        (Ok(i), Ok(v), Ok(j)) => (i, v, j),
        _ => panic!(
            "backends failed for {src:?}:\ninterp: {:?}\nvm:    {:?}\njit:    {:?}",
            interp.as_ref().map(|o| o.values.len()),
            vm.as_ref().map(|o| o.values.len()),
            jit.as_ref().map(|o| o.values.len())
        ),
    };
    assert!(
        norm_eq_vals(&interp.values, &vm.values),
        "interp vs vm values diverged for {src:?}"
    );
    assert!(
        norm_eq_vals(&vm.values, &jit.values),
        "vm vs compiled values diverged for {src:?} (first mismatch at {:?})",
        vm.values
            .iter()
            .zip(&jit.values)
            .position(|(a, b)| norm(a) != norm(b))
    );
    assert_eq!(
        tail_sig(interp),
        tail_sig(vm),
        "interp/vm side output mismatch"
    );
    assert_eq!(tail_sig(vm), tail_sig(jit), "vm/jit side output mismatch");
    // Strategy ledger must match bit-for-bit as well.
    assert_eq!(
        format!("{:?}", vm.strategy),
        format!("{:?}", jit.strategy),
        "strategy ledger mismatch (vm vs compiled)"
    );
    assert_eq!(
        format!("{:?}", interp.strategy),
        format!("{:?}", vm.strategy),
        "strategy ledger mismatch (interp vs vm)"
    );
}

fn tail_sig(o: &Out) -> String {
    format!(
        "plots={} lib={:?} exports={:?} alerts={} lines={} labels={} tables={}",
        o.plots.len(),
        o.library
            .as_ref()
            .map(|l| (l.script_type.clone(), l.name.clone(), l.overlay)),
        o.exports.iter().map(|e| e.name.clone()).collect::<Vec<_>>(),
        o.alerts.len(),
        o.lines.len(),
        o.labels.len(),
        o.tables.len()
    )
}

#[test]
fn sma_cross_strategy_8_bars_bit_exact() {
    assert_three_way(SMA_CROSS, &bars8());
}

#[test]
fn sma_cross_strategy_10k_bars_bit_exact() {
    eprintln!("isa: {}", pyne::jit::isa_report());
    assert_three_way(SMA_CROSS, &bars10k());
}

#[test]
fn sma_cross_strategy_trades_happened() {
    // Guard against the "parity of nothing" failure mode: both backends must
    // produce the same non-trivial trade history.
    let script = parse(SMA_CROSS).unwrap();
    let vm = eval_bars_ir_with_options(&script, &bars10k(), &vm_opts()).unwrap();
    let jit =
        eval_bars_ir_with_timeframe_and_options(&script, &bars10k(), "D", &jit_opts()).unwrap();
    let vm_s = vm.strategy.as_ref().expect("vm strategy output");
    let jit_s = jit.strategy.as_ref().expect("compiled strategy output");
    assert_eq!(vm_s.closed_trades, jit_s.closed_trades);
    assert!(vm_s.closed_trades > 0, "workload must actually trade");
    assert_eq!(vm_s.equity_curve.len(), 10_000);
    assert_eq!(vm_s.equity_curve, jit_s.equity_curve);
    assert_eq!(vm_s.final_equity.to_bits(), jit_s.final_equity.to_bits());
}

#[test]
fn strategy_ineligible_falls_back_under_auto_and_errors_under_compiled() {
    // `strategy.exit` with a *series* stop is not tier-1 eligible (arguments
    // must be compile-time constants). Constant-price exits are covered by
    // `tests/jit_legacy_41c.rs`.
    let src = "strategy(\"t\", initial_capital=10000)\nstrategy.entry(\"L\", strategy.long)\nstrategy.exit(\"L\", stop=close)\n";
    let script = parse(src).unwrap();
    let _stats_guard = AUTO_FALLBACK_LOCK.lock().unwrap();
    let err = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts())
        .expect_err("compiled backend must reject a non-const strategy argument");
    assert!(
        err.to_string().contains("compiled backend"),
        "unexpected error: {err}"
    );
    pyne::eval::reset_jit_stats();
    let out = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &auto_opts())
        .expect("auto must fall back to the VM");
    let vm = eval_bars_ir_with_options(&script, &bars8(), &vm_opts()).unwrap();
    assert_eq!(
        out.values.iter().map(norm).collect::<Vec<_>>(),
        vm.values.iter().map(norm).collect::<Vec<_>>()
    );
    let stats = pyne::eval::jit_stats();
    assert_eq!(stats.vm_fallbacks, 1);
    assert_eq!(stats.compiled_runs, 0);
}

#[test]
fn strategy_non_const_arg_falls_back_and_errors() {
    // initial_capital from a non-const -> not tier 1.
    let src = "ic = bar_index\nstrategy(\"sma-cross\", initial_capital=ic)\nfast = ta.sma(close, 10)\nfast\n";
    let script = parse(src).unwrap();
    let _stats_guard = AUTO_FALLBACK_LOCK.lock().unwrap();
    let out = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &auto_opts());
    // Either ineligible (fallback) or an error is acceptable at this tier;
    // what must NOT happen is a silently wrong run. Check fallback parity:
    match out {
        Ok(out) => {
            let vm = eval_bars_ir_with_options(&script, &bars8(), &vm_opts());
            let vm = vm.expect("vm run failed");
            assert_eq!(
                out.values.iter().map(norm).collect::<Vec<_>>(),
                vm.values.iter().map(norm).collect::<Vec<_>>()
            );
        }
        Err(e) => panic!("auto must fall back, got error: {e}"),
    }
    let jerr = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts());
    assert!(
        jerr.is_err(),
        "compiled must reject non-const strategy args"
    );
}
