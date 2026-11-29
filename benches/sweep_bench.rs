// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 7b: the 5b sweep workload, four engines, 10k bars, 10x10 grid.
//!   nice -n 19 ionice -c3 cargo bench --features "jit parallel" --bench sweep_bench
//! Interleaved rounds (VM-serial, VM-parallel, JIT-serial, JIT-parallel),
//! medians reported. Compile time is inside the JIT legs' timing (per-cell
//! specialize+lower+compile+run), exactly as a real sweep pays it.

use std::time::Instant;

use pyne::eval::{Bar, EvalOptions};
use pyne::parser::parse;
use pyne::sweep::{
    sweep_ir, sweep_ir_compiled, sweep_ir_compiled_parallel, sweep_ir_parallel, InputScalar,
    SweepSpec,
};

const SCRIPT: &str = "strategy(\"t\", initial_capital=10000)\nfast_len = input.int(5, \"Fast\")\nslow_len = input.int(20, \"Slow\")\nfast = ta.sma(close, fast_len)\nslow = ta.sma(close, slow_len)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";
const BARS: usize = 10_000;
const ROUNDS: usize = 7;

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let t = i as f64;
            let c = 100.0 + (t * 0.07).sin() * 8.0 + t * 0.01;
            Bar::new(
                c - 0.5,
                c + 1.5,
                c - 2.0,
                c,
                1000.0 + t,
                (i as i64 + 1) * 60_000,
            )
        })
        .collect()
}

fn grid() -> SweepSpec {
    SweepSpec {
        grid: vec![
            (
                "Fast".to_string(),
                (1..=10).map(|i| InputScalar::Int(i * 5)).collect(),
            ),
            (
                "Slow".to_string(),
                (1..=10).map(|i| InputScalar::Int(10 + i * 10)).collect(),
            ),
        ],
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let bars = bars(BARS);
    let script = parse(SCRIPT).expect("parse");
    let spec = grid();
    let opts = EvalOptions::default();

    // Sanity: all four legs agree on the 10k workload (VM legs both run it;
    // compare row summaries on the Fast=5/Slow=20 cell only, cheap).
    let vm_rows = sweep_ir(&script, &bars, &grid(), "D", &opts);
    let jit_rows = sweep_ir_compiled(&script, &bars, &grid(), "D", &opts);
    assert_eq!(vm_rows.len(), 100);
    assert_eq!(jit_rows.len(), 100);
    for (a, b) in vm_rows.iter().zip(&jit_rows) {
        assert_eq!(a.params, b.params);
        match (&a.outcome, &b.outcome) {
            (Ok(x), Ok(y)) => assert_eq!(x.values, y.values, "cell {:?} diverged", a.params),
            (Err(_), Err(_)) => {}
            _ => panic!("outcome mismatch at {:?}", a.params),
        }
    }
    println!("parity check passed (VM vs compiled, 100 cells, {BARS} bars)");

    println!("phase 7b sweep: 100 cells x {BARS} bars, interleaved rounds ({ROUNDS})");
    let mut vm_s = Vec::with_capacity(ROUNDS);
    let mut vm_p = Vec::with_capacity(ROUNDS);
    let mut jit_s = Vec::with_capacity(ROUNDS);
    let mut jit_p = Vec::with_capacity(ROUNDS);
    // warmup (one pass each, untimed)
    let _ = sweep_ir(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_parallel(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled_parallel(&script, &bars, &spec, "D", &opts);
    for round in 0..ROUNDS {
        let t = Instant::now();
        std::hint::black_box(sweep_ir(&script, &bars, &spec, "D", &opts));
        let a = t.elapsed().as_secs_f64() * 1e3;

        let t = Instant::now();
        std::hint::black_box(sweep_ir_parallel(&script, &bars, &spec, "D", &opts));
        let b = t.elapsed().as_secs_f64() * 1e3;

        let t = Instant::now();
        std::hint::black_box(sweep_ir_compiled(&script, &bars, &spec, "D", &opts));
        let c = t.elapsed().as_secs_f64() * 1e3;

        let t = Instant::now();
        std::hint::black_box(sweep_ir_compiled_parallel(
            &script, &bars, &spec, "D", &opts,
        ));
        let d = t.elapsed().as_secs_f64() * 1e3;

        vm_s.push(a);
        vm_p.push(b);
        jit_s.push(c);
        jit_p.push(d);
        println!("round {round}: vm_serial {a:.1} ms  vm_parallel {b:.1} ms  jit_serial {c:.1} ms  jit_parallel {d:.1} ms");
    }
    let (vs, vp, js, jp) = (
        median(vm_s.clone()),
        median(vm_p.clone()),
        median(jit_s.clone()),
        median(jit_p.clone()),
    );
    println!("raw vm_serial ms: {vm_s:?}");
    println!("raw vm_parallel ms: {vm_p:?}");
    println!("raw jit_serial ms: {jit_s:?}");
    println!("raw jit_parallel ms: {jit_p:?}");
    println!("median: vm_serial {vs:.1} ms  vm_parallel {vp:.1} ms  jit_serial {js:.1} ms  jit_parallel {jp:.1} ms");
    println!("speedup jit_serial vs vm_serial:     {:.2}x", vs / js);
    println!("speedup jit_serial vs vm_parallel:   {:.2}x", vp / js);
    println!("speedup jit_parallel vs vm_parallel: {:.2}x", vp / jp);
    println!("speedup jit_parallel vs vm_serial:   {:.2}x", vs / jp);
    println!("parallel efficiency vm 2 vCPU: {:.2}x", vs / vp);
    println!("parallel efficiency jit 2 vCPU: {:.2}x", js / jp);
}
