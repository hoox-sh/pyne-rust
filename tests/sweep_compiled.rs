// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 7b probe: compiled sweeps via per-cell AST specialization
//! (`input.*` → literal constants), a.k.a. approach A.
//!
//! Parity contract per cell:
//!   interp(specialized) == vm(original + overrides) == compiled(specialized)
//! values bit-exact, strategy aggregates equal.
//!
//! Run the timing probe with:
//!   cargo test --release --features jit --test sweep_compiled -- --ignored --nocapture

#![cfg(feature = "jit")]

use pyne::eval::{eval_bars_full, Bar, EvalOptions};
use pyne::ir::{lower_script_bars, verify, Op};
use pyne::parser::parse;
use pyne::specialize::{specialize_inputs, specialize_inputs_dynamic};
use pyne::sweep::{
    sweep_ir, sweep_ir_compiled, sweep_ir_compiled_params, InputScalar, SweepSpec, SweepSummary,
};

const SCRIPT: &str = "strategy(\"t\", initial_capital=10000)\nfast_len = input.int(5, \"Fast\")\nslow_len = input.int(20, \"Slow\")\nfast = ta.sma(close, fast_len)\nslow = ta.sma(close, slow_len)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";

fn bars_n(n: usize) -> Vec<Bar> {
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

fn spec_2x2() -> SweepSpec {
    SweepSpec {
        grid: vec![
            (
                "Fast".to_string(),
                vec![InputScalar::Int(5), InputScalar::Int(10)],
            ),
            (
                "Slow".to_string(),
                vec![InputScalar::Int(20), InputScalar::Int(30)],
            ),
        ],
    }
}

fn assert_sweep_summaries_eq(a: &SweepSummary, b: &SweepSummary, ctx: &str) {
    assert_eq!(a.values.len(), b.values.len(), "{ctx}: values length");
    for (i, (x, y)) in a.values.iter().zip(&b.values).enumerate() {
        assert_eq!(x, y, "{ctx}: values[{i}]");
    }
    assert_eq!(
        a.strategy.is_some(),
        b.strategy.is_some(),
        "{ctx}: strategy presence"
    );
    if let (Some(x), Some(y)) = (&a.strategy, &b.strategy) {
        assert_eq!(x.closed_trades, y.closed_trades, "{ctx}: closed_trades");
        assert_eq!(x.open_trades, y.open_trades, "{ctx}: open_trades");
        assert_eq!(
            x.final_equity.to_bits(),
            y.final_equity.to_bits(),
            "{ctx}: final_equity"
        );
        assert_eq!(
            x.net_profit.to_bits(),
            y.net_profit.to_bits(),
            "{ctx}: net_profit"
        );
        assert_eq!(
            x.equity_curve.len(),
            y.equity_curve.len(),
            "{ctx}: equity len"
        );
        for (i, (p, q)) in x.equity_curve.iter().zip(&y.equity_curve).enumerate() {
            assert_eq!(p.to_bits(), q.to_bits(), "{ctx}: equity[{i}]");
        }
    }
}

#[test]
fn specialize_inlines_constants_into_ta_calls() {
    let script = parse(SCRIPT).unwrap();
    let spec = specialize_inputs(
        &script,
        &[
            ("Fast".to_string(), InputScalar::Int(10)),
            ("Slow".to_string(), InputScalar::Int(30)),
        ],
    );
    let text = pyne::unparse::unparse(&spec).unwrap();
    eprintln!("--- specialized ---\n{text}");
    assert!(
        text.contains("ta.sma(close, 10)"),
        "fast window inlined: {text}"
    );
    assert!(
        text.contains("ta.sma(close, 30)"),
        "slow window inlined: {text}"
    );
    assert!(
        !text.contains("input.int"),
        "no input.* calls may remain for fully-specialized axes: {text}"
    );
}

#[test]
fn specialized_module_uses_fused_ta_sma() {
    let script = parse(SCRIPT).unwrap();
    let spec = specialize_inputs(
        &script,
        &[
            ("Fast".to_string(), InputScalar::Int(10)),
            ("Slow".to_string(), InputScalar::Int(30)),
        ],
    );
    let module = lower_script_bars(&spec).expect("lower");
    verify(&module).unwrap();
    let count = module
        .code
        .iter()
        .filter(|i| matches!(i.op, Op::TaSma))
        .count();
    assert_eq!(
        count, 2,
        "expected two fused TaSma ops, got module: {:?}",
        module.code
    );
}

#[test]
fn compiled_sweep_matches_vm_and_interp_per_cell() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(400);
    let spec = spec_2x2();
    let opts = EvalOptions::default();

    let rows_vm = sweep_ir(&script, &bars, &spec, "D", &opts);
    let rows_jit = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    assert_eq!(rows_vm.len(), rows_jit.len());
    for (vm_row, jit_row) in rows_vm.iter().zip(&rows_jit) {
        assert_eq!(vm_row.params, jit_row.params, "grid order");
        let vm_out = vm_row.outcome.as_ref().expect("vm cell");
        let jit_out = jit_row.outcome.as_ref().expect("compiled cell");
        // interpreter on the specialized script, as a third leg
        let specialized = specialize_inputs(
            &script,
            &vm_row
                .params
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Vec<_>>(),
        );
        let interp = eval_bars_full(&specialized, &bars).expect("interp cell");
        let interp_sum = SweepSummary::from(&interp);
        assert_sweep_summaries_eq(&interp_sum, vm_out, "interp vs vm");
        assert_sweep_summaries_eq(vm_out, jit_out, "vm vs compiled");
    }
}

#[test]
fn ineligible_cell_is_an_error_row_not_an_abort() {
    // `close + 1.0` is not tier-1 (Add is not lowered): the compiled sweep
    // must yield an Err row for that cell and still produce rows for the rest.
    let script =
        parse("fast_len = input.int(5, \"Fast\")\nfast = ta.sma(close + 1.0, fast_len)\nfast\n")
            .unwrap();
    let bars = bars_n(64);
    let spec = SweepSpec {
        grid: vec![(
            "Fast".to_string(),
            vec![InputScalar::Int(5), InputScalar::Int(10)],
        )],
    };
    let rows = sweep_ir_compiled(&script, &bars, &spec, "D", &EvalOptions::default());
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.outcome.is_err()));
    // VM handles it fine, so the row shape is still well-formed input for a
    // fallback decision by the caller.
    let vm_rows = sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
    assert!(vm_rows.iter().all(|r| r.outcome.is_ok()));
}

fn grid_10x10() -> SweepSpec {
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

#[test]
fn compiled_sweep_100_cells_three_way() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(2_000);
    let spec = grid_10x10();
    assert_eq!(spec.cells().len(), 100);
    let opts = EvalOptions::default();

    let rows_vm = sweep_ir(&script, &bars, &spec, "D", &opts);
    let rows_jit = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    assert_eq!(rows_vm.len(), 100);
    assert_eq!(rows_jit.len(), 100);
    for (vm_row, jit_row) in rows_vm.iter().zip(&rows_jit) {
        assert_eq!(vm_row.params, jit_row.params, "grid order");
        let vm_out = vm_row.outcome.as_ref().expect("vm cell");
        let jit_out = jit_row.outcome.as_ref().expect("compiled cell");
        let cell: Vec<(String, InputScalar)> = vm_row.params.clone();
        let specialized = specialize_inputs(&script, &cell);
        let interp = eval_bars_full(&specialized, &bars).expect("interp cell");
        let interp_sum = SweepSummary::from(&interp);
        assert_sweep_summaries_eq(&interp_sum, vm_out, "interp vs vm");
        assert_sweep_summaries_eq(vm_out, jit_out, "vm vs compiled");
    }
}

#[cfg(feature = "parallel")]
#[test]
fn compiled_sweep_parallel_matches_serial() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(2_000);
    let spec = grid_10x10();
    let opts = EvalOptions::default();
    let serial = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    let parallel = pyne::sweep::sweep_ir_compiled_parallel(&script, &bars, &spec, "D", &opts);
    assert_eq!(serial.len(), parallel.len());
    for (a, b) in serial.iter().zip(&parallel) {
        assert_eq!(a.params, b.params, "grid order");
        match (&a.outcome, &b.outcome) {
            (Ok(x), Ok(y)) => assert_eq!(x, y, "cell {:?}", a.params),
            (Err(_), Err(_)) => {}
            _ => panic!("outcome kind mismatch for {:?}", a.params),
        }
    }
}

fn grid_3x3() -> SweepSpec {
    SweepSpec {
        grid: vec![
            (
                "Fast".to_string(),
                vec![
                    InputScalar::Int(5),
                    InputScalar::Int(10),
                    InputScalar::Int(15),
                ],
            ),
            (
                "Slow".to_string(),
                vec![
                    InputScalar::Int(20),
                    InputScalar::Int(30),
                    InputScalar::Int(40),
                ],
            ),
        ],
    }
}

#[test]
fn dynamic_param_module_fuses_ta_sma() {
    let script = parse(SCRIPT).unwrap();
    let spec = specialize_inputs_dynamic(&script, &["Fast".to_string(), "Slow".to_string()]);
    let text = pyne::unparse::unparse(&spec).unwrap();
    eprintln!("--- dynamic param script ---\n{text}");
    let module = lower_script_bars(&spec).expect("lower");
    verify(&module).unwrap();
    assert!(
        module.code.iter().any(|i| matches!(i.op, Op::TaSmaDyn)),
        "expected at least one TaSmaDyn op"
    );
    assert!(
        module.code.iter().any(|i| matches!(i.op, Op::LoadParam(_))),
        "expected LoadParam ops"
    );
    // No static fused TaSma left: both SMAs are parameter-driven here.
    assert!(
        !module.code.iter().any(|i| matches!(i.op, Op::TaSma)),
        "no static TaSma expected in the dynamic module"
    );
}

#[test]
fn param_sweep_three_way_parity_3x3() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(2_000);
    let spec = grid_3x3();
    let opts = EvalOptions::default();

    let rows_vm = sweep_ir(&script, &bars, &spec, "D", &opts);
    let rows_7b = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    let rows_7c = sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts);
    assert_eq!(rows_vm.len(), 9);
    assert_eq!(rows_7b.len(), rows_vm.len());
    assert_eq!(rows_7c.len(), rows_vm.len());
    for ((vm_row, a), b) in rows_vm.iter().zip(&rows_7b).zip(&rows_7c) {
        assert_eq!(vm_row.params, a.params);
        assert_eq!(vm_row.params, b.params);
        let vm_out = vm_row.outcome.as_ref().expect("vm cell");
        let a_out = a.outcome.as_ref().expect("7b cell");
        let b_out = b.outcome.as_ref().expect("7c cell");
        let cell: Vec<(String, InputScalar)> = vm_row.params.clone();
        let specialized = specialize_inputs(&script, &cell);
        let interp = eval_bars_full(&specialized, &bars).expect("interp cell");
        let interp_sum = SweepSummary::from(&interp);
        assert_sweep_summaries_eq(&interp_sum, vm_out, "interp vs vm");
        assert_sweep_summaries_eq(vm_out, a_out, "vm vs 7b-specialized");
        assert_sweep_summaries_eq(vm_out, b_out, "vm vs 7c-params");
    }
}

#[test]
fn param_sweep_100_cells_three_way() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(2_000);
    let spec = grid_10x10();
    assert_eq!(spec.cells().len(), 100);
    let opts = EvalOptions::default();

    let rows_vm = sweep_ir(&script, &bars, &spec, "D", &opts);
    let rows_7c = sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts);
    assert_eq!(rows_vm.len(), 100);
    assert_eq!(rows_7c.len(), 100);
    for (vm_row, c_row) in rows_vm.iter().zip(&rows_7c) {
        assert_eq!(vm_row.params, c_row.params, "grid order");
        let vm_out = vm_row.outcome.as_ref().expect("vm cell");
        let c_out = c_row.outcome.as_ref().expect("compiled cell");
        let cell: Vec<(String, InputScalar)> = vm_row.params.clone();
        let specialized = specialize_inputs(&script, &cell);
        let interp = eval_bars_full(&specialized, &bars).expect("interp cell");
        let interp_sum = SweepSummary::from(&interp);
        assert_sweep_summaries_eq(&interp_sum, vm_out, "interp vs vm");
        assert_sweep_summaries_eq(vm_out, c_out, "vm vs compiled-params");
    }
}

#[cfg(feature = "parallel")]
#[test]
fn param_sweep_parallel_matches_serial() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(2_000);
    let spec = grid_3x3();
    let opts = EvalOptions::default();
    let serial = sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts);
    let par = pyne::sweep::sweep_ir_compiled_params_parallel(&script, &bars, &spec, "D", &opts);
    for (a, b) in serial.iter().zip(&par) {
        assert_eq!(a.params, b.params);
        match (&a.outcome, &b.outcome) {
            (Ok(x), Ok(y)) => assert_eq!(x, y, "cell {:?}", a.params),
            (Err(_), Err(_)) => {}
            _ => panic!("outcome kind mismatch for {:?}", a.params),
        }
    }
}

#[test]
fn param_module_contract() {
    let script = parse(SCRIPT).unwrap();
    let spec = specialize_inputs_dynamic(&script, &["Fast".to_string(), "Slow".to_string()]);
    let module = lower_script_bars(&spec).expect("lower");
    verify(&module).unwrap();
    let compiled = pyne::jit::CompiledModule::compile(&module).expect("compile");
    assert_eq!(compiled.param_count(), 2);
    let bars = bars_n(64);
    let opts = EvalOptions::default();
    // wrong arity rejected
    assert!(compiled.run_with_params(&bars, "D", &opts, &[5.0]).is_err());
    assert!(compiled
        .run_with_params(&bars, "D", &opts, &[5.0, 20.0, 30.0])
        .is_err());
    // plain run() on a param module is rejected (use run_with_params)
    assert!(compiled.run(&bars, "D", &opts).is_err());
    // valid run works
    assert!(compiled
        .run_with_params(&bars, "D", &opts, &[5.0, 20.0])
        .is_ok());
}

#[test]
fn param_sweep_out_of_range_length_is_clamped_not_fatal() {
    // Fast = 0 must clamp to 1 (len 1 SMA == identity); no panic, finite out.
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(256);
    let spec = SweepSpec {
        grid: vec![
            ("Fast".to_string(), vec![InputScalar::Int(0)]),
            ("Slow".to_string(), vec![InputScalar::Int(20)]),
        ],
    };
    let rows = sweep_ir_compiled_params(&script, &bars, &spec, "D", &EvalOptions::default());
    assert_eq!(rows.len(), 1);
    let out = rows[0].outcome.as_ref().expect("cell must succeed");
    for v in &out.values {
        match v {
            pyne::sweep::SweepScalar::Num(f) => assert!(f.is_finite(), "non-finite value"),
            pyne::sweep::SweepScalar::Na => {}
            other => panic!("unexpected sweep scalar: {other:?}"),
        }
    }
}

#[test]
fn param_sweep_ineligible_script_yields_err_rows() {
    // `close + 1.0` is tier-1-ineligible (Add): every cell must be an Err
    // row and the sweep must not panic.
    let script =
        parse("fast_len = input.int(5, \"Fast\")\nfast = ta.sma(close, fast_len) + 1.0\nfast\n")
            .unwrap();
    let bars = bars_n(64);
    let spec = SweepSpec {
        grid: vec![(
            "Fast".to_string(),
            vec![InputScalar::Int(5), InputScalar::Int(10)],
        )],
    };
    let rows = sweep_ir_compiled_params(&script, &bars, &spec, "D", &EvalOptions::default());
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.outcome.is_err()));
}

fn fast_slow_report(
    label: &str,
    spec: &SweepSpec,
    script: &pyne::ast::Script,
    bars: &[Bar],
) -> (f64, f64, f64, f64) {
    let opts = EvalOptions::default();
    let t = std::time::Instant::now();
    let _ = sweep_ir_compiled_params(script, bars, spec, "D", &opts);
    let params_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = std::time::Instant::now();
    let _ = sweep_ir_compiled(script, bars, spec, "D", &opts);
    let percell_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = std::time::Instant::now();
    let _ = sweep_ir(script, bars, spec, "D", &opts);
    let vm_ms = t.elapsed().as_secs_f64() * 1e3;
    // one-off compile cost of the param module
    let spec_script = specialize_inputs_dynamic(script, &["Fast".to_string(), "Slow".to_string()]);
    let module = lower_script_bars(&spec_script).unwrap();
    verify(&module).unwrap();
    let t = std::time::Instant::now();
    let _ = pyne::jit::CompiledModule::compile(&module).unwrap();
    let compile_ms = t.elapsed().as_secs_f64() * 1e3;
    println!("[{label}] vm {vm_ms:.1} ms | 7b per-cell {percell_ms:.1} ms | 7c params {params_ms:.1} ms (incl. {compile_ms:.3} ms compile)");
    (vm_ms, percell_ms, params_ms, compile_ms)
}

#[test]
#[ignore = "timing probe; run with --release --features jit -- --nocapture"]
fn phase7c_probe_3x3_10k_bars() {
    println!("== phase 7c probe: 3x3 grid, 10k bars, 2 vCPU ==");
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(10_000);
    let spec = grid_3x3();
    let opts = EvalOptions::default();

    // sanity: parity of the compiled-params sweep on this grid
    let rows_vm = sweep_ir(&script, &bars, &spec, "D", &opts);
    let rows_7c = sweep_ir_compiled_params(&script, &bars, &spec, "D", &opts);
    for (a, b) in rows_vm.iter().zip(&rows_7c) {
        assert_eq!(a.params, b.params);
        assert_eq!(
            a.outcome.as_ref().unwrap().values.len(),
            b.outcome.as_ref().unwrap().values.len()
        );
    }

    // warm both paths once, then report the best of 5 iterations
    let mut best = (f64::MAX, f64::MAX, f64::MAX, f64::MAX);
    for _ in 0..5 {
        let (v, pc, p, c) = fast_slow_report("iter", &spec, &script, &bars);
        best.0 = best.0.min(v);
        best.1 = best.1.min(pc);
        best.2 = best.2.min(p);
        best.3 = best.3.min(c);
    }
    println!(
        "best-of-5: vm {:.1} ms | 7b per-cell {:.1} ms | 7c params {:.1} ms | compile {:.3} ms",
        best.0, best.1, best.2, best.3
    );
    println!(
        "7c vs vm: {:.2}x | 7c vs 7b: {:.2}x",
        best.0 / best.2,
        best.1 / best.2
    );
}

#[test]
#[ignore = "timing probe; run with --release --features jit -- --nocapture"]
fn phase7b_probe_3x3_10k_bars() {
    let script = parse(SCRIPT).unwrap();
    let bars = bars_n(10_000);
    let spec = SweepSpec {
        grid: vec![
            (
                "Fast".to_string(),
                vec![
                    InputScalar::Int(5),
                    InputScalar::Int(10),
                    InputScalar::Int(15),
                ],
            ),
            (
                "Slow".to_string(),
                vec![
                    InputScalar::Int(20),
                    InputScalar::Int(30),
                    InputScalar::Int(40),
                ],
            ),
        ],
    };
    let opts = EvalOptions::default();
    let grid: Vec<Vec<(String, InputScalar)>> = [5i64, 10, 15]
        .into_iter()
        .flat_map(|f| {
            [20i64, 30, 40].into_iter().map(move |s| {
                vec![
                    ("Fast".to_string(), InputScalar::Int(f)),
                    ("Slow".to_string(), InputScalar::Int(s)),
                ]
            })
        })
        .collect();

    // --- per-cell costs (specialize + lower + compile; run) ---
    println!("== phase 7b probe: 3x3 grid, 10k bars, 2 vCPU ==");
    let mut compile_ms = Vec::new();
    let mut run_ms = Vec::new();
    for cell in grid {
        let specialized = specialize_inputs(&script, &cell);
        let t = std::time::Instant::now();
        let module = lower_script_bars(&specialized).unwrap();
        verify(&module).unwrap();
        let compiled = pyne::jit::CompiledModule::compile(&module).unwrap();
        let c_ms = t.elapsed().as_secs_f64() * 1e3;
        // warm + time 10 reps
        let mut best = f64::MAX;
        for _ in 0..10 {
            let mut cell_opts = opts.clone();
            cell_opts.input_overrides.clear();
            let t = std::time::Instant::now();
            std::hint::black_box(compiled.run(&bars, "D", &cell_opts).unwrap());
            let dt = t.elapsed().as_secs_f64() * 1e3;
            if dt < best {
                best = dt;
            }
        }
        println!(
            "cell {:?}: compile+lower {c_ms:.3} ms, run(min of 10) {best:.3} ms",
            cell
        );
        compile_ms.push(c_ms);
        run_ms.push(best);
    }
    let med_compile = {
        let mut v = compile_ms.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let sum_run: f64 = run_ms.iter().sum();
    let sum_compile: f64 = compile_ms.iter().sum();

    // --- VM sweep wall time (same grid, as `sweep_ir` runs it) ---
    let t = std::time::Instant::now();
    let vm_rows = sweep_ir(&script, &bars, &spec, "D", &opts);
    let vm_total = t.elapsed().as_secs_f64() * 1e3;
    assert!(vm_rows.iter().all(|r| r.outcome.is_ok()));

    // --- compiled sweep wall time (specialize + lower + compile + run) ---
    let t = std::time::Instant::now();
    let jit_rows = sweep_ir_compiled(&script, &bars, &spec, "D", &opts);
    let jit_total = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!(jit_rows.len(), 9);
    assert!(jit_rows.iter().all(|r| r.outcome.is_ok()));

    println!("cells: 9");
    println!("median compile+lower per cell: {med_compile:.3} ms");
    println!("sum compile+lower (9 cells):  {sum_compile:.1} ms");
    println!("sum run (9 cells, min-of-10): {sum_run:.1} ms");
    println!("VM sweep total (measured):    {vm_total:.1} ms");
    println!("compiled sweep total:         {jit_total:.1} ms");
    println!("ratio vm/compiled:            {:.2}x", vm_total / jit_total);
    println!(
        "projected 100-cell VM:        {:.0} ms",
        vm_total * 100.0 / 9.0
    );
    println!(
        "projected 100-cell compiled:  {:.0} ms",
        jit_total * 100.0 / 9.0
    );
}
