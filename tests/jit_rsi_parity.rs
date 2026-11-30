// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 6b tier-1 slice parity: interpreter ↔ VM ↔ compiled (`backend=compiled`)
//! for `ta.rsi(close, n)` and for mixed ta.ema/ta.rsi modules.
//!
//! Bit-exact comparison including NaN (all-NaN ≡ NaN; non-NaN floats by bits).
//! Run with: cargo test --features jit --test jit_rsi_parity -- --nocapture

#![cfg(feature = "jit")]

use pyne::eval::{eval_bars_full, Bar, EvalOptions, EvalOutput, EvalOutput as Out, Value};
use pyne::ir::{eval_bars_ir_with_options, eval_bars_ir_with_timeframe_and_options};
use pyne::parser::parse;

fn bars8() -> Vec<Bar> {
    [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0]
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

fn bars_with_na_gap() -> Vec<Bar> {
    [10.0, 20.0, f64::NAN, 40.0, 35.0, f64::NAN, 25.0, 30.0]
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

fn bars_leading_nans() -> Vec<Bar> {
    [
        f64::NAN,
        f64::NAN,
        f64::NAN,
        100.0,
        101.0,
        102.0,
        103.0,
        104.0,
        105.0,
    ]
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

/// Monotonically rising series: RSI must reach exactly 100.0 once seeded.
fn bars_rising() -> Vec<Bar> {
    (0..32)
        .map(|i| {
            let c = 100.0 + i as f64;
            Bar::new(
                c,
                c + 1.0,
                c - 1.0,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

/// Alternating up/down by a fixed amplitude: deterministic ~50 RSI region.
fn bars_sine() -> Vec<Bar> {
    (0..64)
        .map(|i| {
            let c = 100.0 + 10.0 * ((i as f64 * 0.7).sin());
            Bar::new(
                c,
                c + 1.0,
                c - 1.0,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_10k() -> Vec<Bar> {
    (0..10_000)
        .map(|i| {
            let i = i as f64;
            let close = if i as usize % 997 == 500 {
                f64::NAN
            } else {
                100.0 + 20.0 * (i * 0.05).sin() + (i % 7.0) - 3.0
            };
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

fn tail_sig(o: &Out) -> String {
    format!(
        "plots={} lib={} exports={} alerts={} lines={} labels={} tables={} strategy={}",
        o.plots.len(),
        o.library.is_some(),
        o.exports.len(),
        o.alerts.len(),
        o.lines.len(),
        o.labels.len(),
        o.tables.len(),
        o.strategy.is_some()
    )
}

fn assert_three_way(src: &str, bars: &[Bar]) {
    let (interp, vm, jit) = run_three(src, bars);
    let (interp, vm, jit) = match (&interp, &vm, &jit) {
        (Ok(i), Ok(v), Ok(j)) => (i, v, j),
        _ => panic!(
            "backends failed for {src:?}:\ninterp: {:?}\nvm:    {:?}\njit:    {:?}",
            interp.map(|o| o.values.len()),
            vm.map(|o| o.values.len()),
            jit.map(|o| o.values.len())
        ),
    };
    assert_eq!(
        interp.values.len(),
        vm.values.len(),
        "interp/vm value count mismatch for {src:?}"
    );
    assert_eq!(
        vm.values.len(),
        jit.values.len(),
        "vm/jit value count mismatch for {src:?}"
    );
    for k in 0..vm.values.len() {
        let (i, v, j) = (&interp.values[k], &vm.values[k], &jit.values[k]);
        let (ni, nv, nj) = (norm(i), norm(v), norm(j));
        assert!(
            ni == nv && nv == nj,
            "value mismatch at bar {k} for {src:?}: interp={ni:?} vm={nv:?} compiled={nj:?}"
        );
    }
    assert_eq!(
        tail_sig(interp),
        tail_sig(vm),
        "interp/vm side output mismatch for {src:?}"
    );
    assert_eq!(
        tail_sig(vm),
        tail_sig(jit),
        "vm/jit side output mismatch for {src:?}"
    );
}

#[test]
fn rsi_bars8_lengths() {
    for len in ["1", "2", "14"] {
        assert_three_way(&format!("ta.rsi(close, {len})\n"), &bars8());
    }
}

#[test]
fn rsi_na_gaps() {
    for len in ["1", "2", "14"] {
        assert_three_way(&format!("ta.rsi(close, {len})\n"), &bars_with_na_gap());
    }
}

#[test]
fn rsi_leading_nans() {
    assert_three_way("ta.rsi(close, 2)\n", &bars_leading_nans());
    assert_three_way("ta.rsi(close, 14)\n", &bars_leading_nans());
}

#[test]
fn rsi_float_const_length() {
    assert_three_way("ta.rsi(close, 2.0)\n", &bars8());
    assert_three_way("ta.rsi(close, 2.0)\n", &bars_with_na_gap());
}

#[test]
fn rsi_scalar_const_source() {
    assert_three_way("ta.rsi(5.0, 2)\n", &bars8());
    assert_three_way("ta.rsi(100, 3)\n", &bars_with_na_gap());
}

#[test]
fn rsi_all_gains_hits_100() {
    // Monotonic rise: after seeding, avg_loss == 0 -> RSI must be exactly 100.0
    assert_three_way("ta.rsi(close, 3)\n", &bars_rising());
}

#[test]
fn rsi_oscillating_stays_finite() {
    assert_three_way("ta.rsi(close, 5)\n", &bars_sine());
}

#[test]
fn rsi_10k_bars_bit_exact() {
    eprintln!("isa: {}", pyne::jit::isa_report());
    let bars = bars_10k();
    assert_three_way("ta.rsi(close, 14)\n", &bars);
}

#[test]
fn rsi_10k_bars_leading_nan_run() {
    let bars: Vec<Bar> = bars_10k()
        .into_iter()
        .enumerate()
        .map(|(i, mut b)| {
            if i < 20 {
                b.close = f64::NAN;
            }
            b
        })
        .collect();
    assert_three_way("ta.rsi(close, 14)\n", &bars);
}

#[test]
fn mixed_rsi_and_ema_one_module() {
    // Exercises two-site modules with Pop-terminated statements: lane
    // assignment and site-kind indexing must stay in lockstep.
    assert_three_way("ta.rsi(close, 3)\nta.ema(close, 14)\n", &bars8());
    assert_three_way("ta.ema(close, 14)\nta.rsi(close, 3)\n", &bars8());
    assert_three_way(
        "ta.rsi(close, 3)\nta.ema(close, 2)\nta.rsi(close, 14)\n",
        &bars_with_na_gap(),
    );
    assert_three_way("ta.ema(close, 2)\nta.ema(close, 5)\n", &bars_with_na_gap());
    assert_three_way("ta.rsi(close, 2)\nta.rsi(close, 5)\n", &bars_with_na_gap());
}

#[test]
fn compiled_rejects_ineligible_sma() {
    let script = parse("ta.highest(close, 14)\n").unwrap();
    let err = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts())
        .expect_err("compiled backend must reject `ta.highest` (not in tier-1 slice)");
    assert!(
        err.to_string().contains("compiled backend"),
        "unexpected error: {err}"
    );
}

#[test]
fn auto_backend_counters_sequential() {
    // Counter assertions are process-global; keep them in one sequential test.
    pyne::eval::reset_jit_stats();

    // 1) Ineligible module under `auto`: falls back to the VM, output
    //    bit-identical to the VM, fallback counter increments.
    let ineligible = parse("ta.highest(close, 14)\n").unwrap();
    let out = eval_bars_ir_with_timeframe_and_options(&ineligible, &bars8(), "D", &auto_opts())
        .expect("auto must fall back to the VM, not error");
    let vm = eval_bars_ir_with_options(&ineligible, &bars8(), &vm_opts()).unwrap();
    assert_eq!(
        out.values.iter().map(norm).collect::<Vec<_>>(),
        vm.values.iter().map(norm).collect::<Vec<_>>(),
        "auto fallback output must equal VM output"
    );
    let stats = pyne::eval::jit_stats();
    assert_eq!(stats.vm_fallbacks, 1);
    assert_eq!(stats.compiled_runs, 0);

    // 2) Eligible module under `auto`: compiled, counter increments.
    let rsi = parse("ta.rsi(close, 14)\n").unwrap();
    let out = eval_bars_ir_with_timeframe_and_options(&rsi, &bars8(), "D", &auto_opts())
        .expect("auto must compile the eligible module");
    let vm = eval_bars_ir_with_options(&rsi, &bars8(), &vm_opts()).unwrap();
    assert_eq!(
        out.values.iter().map(norm).collect::<Vec<_>>(),
        vm.values.iter().map(norm).collect::<Vec<_>>()
    );
    let stats = pyne::eval::jit_stats();
    assert_eq!(stats.compiled_runs, 1);
    assert_eq!(stats.vm_fallbacks, 1, "no additional fallback expected");
}
