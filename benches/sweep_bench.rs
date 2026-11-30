// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 7b/7c: the 5b sweep workload, six engines, 10k bars, 10x10 grid.
//!   nice -n 19 ionice -c3 cargo bench --features "jit parallel" --bench sweep_bench
//! Interleaved rounds (VM-serial, VM-parallel, JIT-serial, JIT-parallel,
//! PARAM-serial, PARAM-parallel), medians reported. Compile time is inside
//! the timing of the per-cell-JIT legs; the params legs pay one compile per
//! run (serial) or one per rayon worker (parallel), which is what a real
//! sweep pays.

use std::time::Instant;

use pyne::eval::{Bar, EvalOptions};
use pyne::parser::parse;
use pyne::specialize::specialize_inputs_dynamic;
use pyne::sweep::{
    sweep_ir, sweep_ir_compiled, sweep_ir_compiled_parallel, sweep_ir_compiled_params,
    sweep_ir_compiled_params_parallel, sweep_ir_parallel, InputScalar, SweepSpec,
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

    // Sanity: all six legs agree on the 10k workload.
    let vm_rows = sweep_ir(&script, &bars, &grid(), "D", &opts);
    let jit_rows = sweep_ir_compiled(&script, &bars, &grid(), "D", &opts);
    let param_rows = sweep_ir_compiled_params(&script, &bars, &grid(), "D", &opts);
    assert_eq!(vm_rows.len(), 100);
    assert_eq!(jit_rows.len(), 100);
    assert_eq!(param_rows.len(), 100);
    for (a, b, c) in vm_rows
        .iter()
        .zip(&jit_rows)
        .zip(&param_rows)
        .map(|((a, b), c)| (a, b, c))
    {
        assert_eq!(a.params, b.params);
        assert_eq!(a.params, c.params);
        match (&a.outcome, &b.outcome, &c.outcome) {
            (Ok(x), Ok(y), Ok(z)) => {
                assert_eq!(x.values, y.values, "cell {:?} jit diverged", a.params);
                assert_eq!(x.values, z.values, "cell {:?} params diverged", a.params);
            }
            (Err(_), Err(_), Err(_)) => {}
            _ => panic!("outcome mismatch at {:?}", a.params),
        }
    }
    println!("parity check passed (VM vs compiled vs params, 100 cells, {BARS} bars)");

    // One-off cost of the params module (lower + verify + compile), paid once
    // per sweep (serial) or once per worker (parallel).
    let axes = ["Fast".to_string(), "Slow".to_string()];
    let specialized = specialize_inputs_dynamic(&script, &axes);
    let t = Instant::now();
    let module = pyne::ir::lower_script_bars(&specialized).expect("lower");
    pyne::ir::verify(&module).expect("verify");
    let compile_mod = t.elapsed().as_secs_f64() * 1e3;
    println!("params module: lower+verify {compile_mod:.3} ms");
    let t = Instant::now();
    let _compiled = pyne::jit::CompiledModule::compile(&module).expect("compile");
    let compile_mod = t.elapsed().as_secs_f64() * 1e3;
    println!("params module: comptime {compile_mod:.3} ms (lower+verify above, then cranelift)");

    println!("phase 7b/7c sweep: 100 cells x {BARS} bars, interleaved rounds ({ROUNDS})");
    let mut legs: [Vec<f64>; 6] = Default::default();
    // warmup (one pass each, untimed)
    let _ = sweep_ir(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_parallel(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled_parallel(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts);
    let _ = sweep_ir_compiled_params_parallel(&script, &bars, &spec, "D", &opts);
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

        let t = Instant::now();
        std::hint::black_box(sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts));
        let e = t.elapsed().as_secs_f64() * 1e3;

        let t = Instant::now();
        std::hint::black_box(sweep_ir_compiled_params_parallel(
            &script, &bars, &spec, "D", &opts,
        ));
        let f = t.elapsed().as_secs_f64() * 1e3;

        for (i, v) in [a, b, c, d, e, f].into_iter().enumerate() {
            legs[i].push(v);
        }
        println!(
            "round {round}: vm_s {a:7.1}  vm_p {b:7.1}  jit7b_s {c:7.1}  jit7b_p {d:7.1}  jit7c_s {e:7.1}  jit7c_p {f:7.1} (ms)"
        );
    }
    let med: Vec<f64> = legs.iter().map(|v| median(v.clone())).collect();
    let (vs, vp, js, jp, ps, pp) = (med[0], med[1], med[2], med[3], med[4], med[5]);
    println!("raw vm_serial ms: {:?}", legs[0]);
    println!("raw vm_parallel ms: {:?}", legs[1]);
    println!("raw jit7b_serial ms: {:?}", legs[2]);
    println!("raw jit7b_parallel ms: {:?}", legs[3]);
    println!("raw jit7c_serial ms: {:?}", legs[4]);
    println!("raw jit7c_parallel ms: {:?}", legs[5]);
    println!("median: vm_serial {vs:.1}  vm_parallel {vp:.1}  jit7b_serial {js:.1}  jit7b_parallel {jp:.1}  jit7c_serial {ps:.1}  jit7c_parallel {pp:.1} (ms)");
    println!("speedup 7c_serial vs vm_serial:     {:.2}x", vs / ps);
    println!("speedup 7c_parallel vs vm_parallel: {:.2}x", vp / pp);
    println!("speedup 7c_serial vs 7b_serial:     {:.2}x", js / ps);
    println!("speedup 7c_parallel vs 7b_parallel: {:.2}x", jp / pp);
    println!("speedup 7b_serial vs vm_serial:     {:.2}x", vs / js);
    println!("parallel efficiency vm 2 vCPU:      {:.2}x", vs / vp);
    println!("parallel efficiency 7b jit 2 vCPU:  {:.2}x", js / jp);
    println!("parallel efficiency 7c jit 2 vCPU:  {:.2}x", ps / pp);
}
