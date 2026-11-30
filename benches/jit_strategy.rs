// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! A/B benchmark: VM vs compiled backend for the `sma_cross_strategy`
//! workload over the 10k-bar synthetic workload. Interleaved rounds
//! (VM, JIT, VM, JIT, ...) under `nice -n 19 ionice -c3`; medians reported.
//! Same bars as `benches/engine.rs`.
//!
//!   nice -n 19 ionice -c3 cargo bench --features jit --bench jit_strategy
//!
//! The compiled backend is prepared once (lowering + compilation excluded
//! from the timing), exactly as `benches/engine.rs` times the VM with
//! lowering outside the loop.

use std::time::Instant;

use pyne::eval::{Backend, Bar, EvalOptions, EvalOutput, Value};
use pyne::ir::{eval_bars_module, lower_script_bars, verify};
use pyne::jit::{isa_report, CompiledModule};
use pyne::parser::parse;

const SMA_CROSS: &str = "strategy(\"sma-cross\", initial_capital=10000)\nfast = ta.sma(close, 10)\nslow = ta.sma(close, 30)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";
const BARS: usize = 10_000;
const ROUNDS: usize = 7; // odd, >= 5 interleaved A/B pairs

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

fn bits(o: &EvalOutput) -> Vec<u64> {
    o.values
        .iter()
        .map(|v| match v {
            Value::Na => 0x7ff8_0000_0000_0000,
            Value::Float(f) => f.to_bits(),
            Value::Int(i) => *i as u64,
            Value::Bool(b) => *b as u64,
            _ => u64::MAX,
        })
        .collect()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let bars = bars(BARS);
    let script = parse(SMA_CROSS).expect("parse");
    let module = lower_script_bars(&script).expect("lower");
    verify(&module).expect("verify");

    let t_compile = Instant::now();
    let compiled = CompiledModule::compile(&module).expect("compile tier-1 slice");
    let compile_ms = t_compile.elapsed().as_secs_f64() * 1e3;

    let vm_opts = EvalOptions {
        backend: Backend::Vm,
        ..Default::default()
    };

    println!("pyne jit A/B — sma_cross_strategy over {BARS} bars");
    println!("isa: {}", isa_report());
    println!("compile time (one-off, excluded from timing): {compile_ms:.3} ms");

    // One-shot correctness gate before timing anything.
    let vm_out = eval_bars_module(&module, &bars, "D", &vm_opts).expect("vm run");
    let jit_out = compiled
        .run(&bars, "D", &EvalOptions::default())
        .expect("compiled run");
    assert_eq!(
        bits(&vm_out),
        bits(&jit_out),
        "compiled output diverges from VM"
    );
    match (&vm_out.strategy, &jit_out.strategy) {
        (Some(v), Some(j)) => {
            assert_eq!(v.closed_trades, j.closed_trades, "trade count diverges");
            assert_eq!(v.equity_curve, j.equity_curve, "equity curve diverges");
            assert_eq!(v.final_equity.to_bits(), j.final_equity.to_bits());
            println!(
                "bit-exact check passed (values + {n} trades + equity curve, {BARS} bars)",
                n = v.closed_trades
            );
        }
        other => panic!(
            "strategy missing from one side: {:?} vs {:?}",
            other.0.is_some(),
            other.1.is_some()
        ),
    }

    // Warmup both paths.
    for _ in 0..2 {
        std::hint::black_box(eval_bars_module(&module, &bars, "D", &vm_opts).unwrap());
        std::hint::black_box(compiled.run(&bars, "D", &EvalOptions::default()).unwrap());
    }

    let mut vm_ns = Vec::with_capacity(ROUNDS);
    let mut jit_ns = Vec::with_capacity(ROUNDS);
    for round in 0..ROUNDS {
        let t = Instant::now();
        std::hint::black_box(eval_bars_module(&module, &bars, "D", &vm_opts).unwrap());
        let vm = t.elapsed().as_nanos() as f64;

        let t = Instant::now();
        std::hint::black_box(compiled.run(&bars, "D", &EvalOptions::default()).unwrap());
        let jit = t.elapsed().as_nanos() as f64;

        vm_ns.push(vm);
        jit_ns.push(jit);
        println!(
            "round {round}: vm {:.3} ms ({:.1} ns/bar)   compiled {:.3} ms ({:.1} ns/bar)   speedup {:.2}x",
            vm / 1e6,
            vm / BARS as f64,
            jit / 1e6,
            jit / BARS as f64,
            vm / jit
        );
    }

    let vm_med = median(vm_ns.clone());
    let jit_med = median(jit_ns.clone());
    println!("raw vm ns: {vm_ns:?}");
    println!("raw jit ns: {jit_ns:?}");
    println!(
        "median: VM {:.3} ms ({:.1} ns/bar)   compiled {:.3} ms ({:.1} ns/bar)   speedup {:.2}x",
        vm_med / 1e6,
        vm_med / BARS as f64,
        jit_med / 1e6,
        jit_med / BARS as f64,
        vm_med / jit_med
    );
}
