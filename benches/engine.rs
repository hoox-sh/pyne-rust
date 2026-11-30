// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 0/1 engine benchmarks: the three card workloads over 10k bars.
//!
//! Measures the IR bar loop with lowering + verification *outside* the timed
//! region (`eval_bars_module` on a pre-lowered, pre-verified module), plus one
//! end-to-end number through the public `eval_bars_ir_with_timeframe_and_options`
//! path (parse → lower → verify → run) for comparison.
//!
//! Run with: cargo bench --bench engine

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use pyne::eval::{Bar, EvalOptions};
use pyne::ir::{eval_bars_ir_with_timeframe_and_options, eval_bars_module, verify};
use pyne::parser::parse;
use std::hint::black_box;

/// Deterministic synthetic bars: the same sine-ish wave family as
/// `tests/perf_compare.rs`, stretched to 10k bars.
fn bars(n: usize) -> Vec<Bar> {
    (0..n)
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

const EMA: &str = "ta.ema(close, 14)\n";
const RSI: &str = "ta.rsi(close, 14)\n";
const SMA_CROSS: &str = "strategy(\"sma-cross\", initial_capital=10000)\nfast = ta.sma(close, 10)\nslow = ta.sma(close, 30)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";

const BARS: usize = 10_000;

fn workloads() -> Vec<(&'static str, &'static str)> {
    vec![
        ("ta.ema_close_14", EMA),
        ("ta.rsi_close_14", RSI),
        ("sma_cross_strategy", SMA_CROSS),
    ]
}

fn bench_run_phase(c: &mut Criterion) {
    let bars = bars(BARS);
    let options = EvalOptions::default();
    let mut group = c.benchmark_group("ir_run_10k_bars");
    for (name, src) in workloads() {
        let script = parse(src).unwrap_or_else(|e| panic!("parse {name}: {e}"));
        let module =
            pyne::ir::lower_script_bars(&script).unwrap_or_else(|e| panic!("lower {name}: {e}"));
        verify(&module).unwrap_or_else(|e| panic!("verify {name}: {e}"));
        group.bench_function(BenchmarkId::new("run_only", name), |b| {
            b.iter(|| {
                eval_bars_module(
                    black_box(&module),
                    black_box(&bars),
                    "D",
                    black_box(&options),
                )
                .expect("run failed")
            })
        });
    }
    group.finish();
}

fn bench_end_to_end(c: &mut Criterion) {
    let bars = bars(BARS);
    let options = EvalOptions::default();
    let mut group = c.benchmark_group("ir_end_to_end_10k_bars");
    for (name, src) in workloads() {
        let script = parse(src).unwrap_or_else(|e| panic!("parse {name}: {e}"));
        group.bench_function(BenchmarkId::new("end_to_end", name), |b| {
            b.iter(|| {
                eval_bars_ir_with_timeframe_and_options(
                    black_box(&script),
                    black_box(&bars),
                    "D",
                    black_box(&options),
                )
                .expect("run failed")
            })
        });
    }
    group.finish();
}

criterion_group!(benches, bench_run_phase, bench_end_to_end);
criterion_main!(benches);
