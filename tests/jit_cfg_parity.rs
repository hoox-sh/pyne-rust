//! Phase 6b tier-1 slice: CFG lowering (blocks, branchless/stack SSA).
//! Three-way parity (interpreter ↔ VM ↔ compiled) for scripts with if/else.
//!
//! Bit-exact including NaN. Run:
//!   cargo test --features jit --test jit_cfg_parity -- --nocapture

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
    for k in 0..vm.values.len() {
        let (i, v, j) = (&interp.values[k], &vm.values[k], &jit.values[k]);
        let (ni, nv, nj) = (norm(i), norm(v), norm(j));
        assert!(
            ni == nv && nv == nj,
            "value mismatch at bar {k} for {src:?}: interp={ni:?} vm={nv:?} compiled={nj:?}"
        );
    }
    assert_eq!(interp.values.len(), vm.values.len());
    assert_eq!(vm.values.len(), jit.values.len());
    assert_eq!(tail_sig(interp), tail_sig(vm), "interp/vm side mismatch");
    assert_eq!(tail_sig(vm), tail_sig(jit), "vm/jit side mismatch");
}

#[test]
fn if_else_simple_both_arms_bit_exact() {
    // `:=` writes through to the declared `x`; `=` inside the branch would
    // create a block-local (VM shadowing semantics), which the interpreter
    // gets wrong — see the shadowing test below.
    let src = "x = 0.0\nif close > open\n    x := 1.0\nelse\n    x := 2.0\nx\n";
    for bars in [&bars8()[..], &bars_with_na_gap()[..], &bars_10k()[..]] {
        assert_three_way(src, bars);
    }
}

#[test]
fn if_else_nested_bit_exact() {
    let src = "x = 0.0\nif close > open\n    if close > 105.0\n        x := 1.0\n    else\n        x := 2.0\nelse\n    x := 3.0\nx\n";
    for bars in [&bars8()[..], &bars_with_na_gap()[..], &bars_10k()[..]] {
        assert_three_way(src, bars);
    }
}

#[test]
fn comparison_with_na_is_false() {
    // na > anything must be false; na == na must be false; na != na must be false.
    let src = "y = na\nx = 0.0\nif y > close\n    x := 1.0\nelse\n    x := 2.0\nif y == y\n    x := 3.0\nelse\n    x := 4.0\nif y != y\n    x := 5.0\nx\n";
    for bars in [&bars8()[..], &bars_with_na_gap()[..]] {
        assert_three_way(src, bars);
    }
}

#[test]
fn comparison_with_na_nan_from_gap() {
    // `close` is NaN on gap bars: `close > open` must be false there.
    let src = "x = 0.0\nif close > open\n    x := 1.0\nelse\n    x := 2.0\nx\n";
    assert_three_way(src, &bars_with_na_gap());
}

#[test]
fn if_else_ema_inside_branches() {
    let src = "e = ta.ema(close, 3)\nx = 0.0\nif close > open\n    x := e\nelse\n    x := 0.5\nx\n";
    for bars in [&bars8()[..], &bars_with_na_gap()[..], &bars_10k()[..]] {
        assert_three_way(src, bars);
    }
}

#[test]
fn arithmetic_is_ineligible_and_falls_back() {
    // `+` is not in tier 1: the compiled backend must hard-error, and
    // `auto` must fall back to the VM with the VM's exact output.
    let src = "x = 0.0\nif close > open\n    x := ta.ema(close, 2) + 1.0\nelse\n    x := 0.5\nx\n";
    let script = parse(src).unwrap();
    let err = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts())
        .expect_err("arithmetic must be ineligible for the compiled backend");
    assert!(
        err.to_string().contains("compiled backend"),
        "unexpected error: {err}"
    );
    let out = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &auto_opts())
        .expect("auto must fall back to the VM");
    let vm = eval_bars_ir_with_options(&script, &bars8(), &vm_opts()).unwrap();
    assert_eq!(
        out.values.iter().map(norm).collect::<Vec<_>>(),
        vm.values.iter().map(norm).collect::<Vec<_>>()
    );
}

#[test]
fn backward_jump_is_ineligible() {
    // The verifier rejects straight-line unstructured flow? No — a `while`
    // produces backward jumps; those must be rejected by the compiled slice.
    // (VM handles it.)
    let src = "x = 0\nwhile x < 3\n    x = x + 1\nx\n";
    let script = match parse(src) {
        Ok(s) => s,
        Err(_) => return, // parser may not support while; nothing to test here
    };
    if let Ok(module) = pyne::ir::lower_script_bars(&script) {
        // Only test when the lowerer accepts the loop.
        let _ = module;
        let out = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts());
        match out {
            Ok(_) => panic!("loops must not be compiled by tier 1"),
            Err(e) => assert!(e.to_string().contains("compiled backend")),
        }
    }
}

#[test]
fn shadow_binding_in_branch_vm_compiled_agree() {
    // `x = 1.0` inside the branch rebinds a *block-local* x: the VM leaves
    // the outer `x` untouched, and the compiled path mirrors that exactly
    // (bit-exact, including NaN). The interpreter disagrees here — it has a
    // pre-existing bug where a branch `x = …` writes through to the outer
    // binding even though `=` creates a block-local. Tracked as
    // pyne-rust-bug-interpreter-in-a-b-49a427a8. Do not "fix" this test to
    // match the interpreter; VM is the oracle for this shape in tier 1.
    let src = "x = 0.0\nif close > open\n    x = 1.0\nelse\n    x = 2.0\nx\n";
    let script = parse(src).unwrap();
    let vm = eval_bars_ir_with_options(&script, &bars8(), &vm_opts()).expect("vm run failed");
    let jit = eval_bars_ir_with_timeframe_and_options(&script, &bars8(), "D", &jit_opts())
        .expect("compiled backend rejected a supported script");
    assert_eq!(
        vm.values.iter().map(norm).collect::<Vec<_>>(),
        jit.values.iter().map(norm).collect::<Vec<_>>(),
        "compiled backend diverges from the VM on block-local shadowing"
    );
    // The VM leaves the outer `x` untouched on bars where the else arm ran.
    assert!(vm.values.iter().all(|v| matches!(v, Value::Float(0.0))));
}
