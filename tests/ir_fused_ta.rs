// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 2b: fused `TaSma`/`TaEma`/`TaRsi`/`TaCrossover`/`TaCrossunder`
//! opcodes — interpreter/IR parity. The IR lowers the exact fused pattern;
//! anything else falls back to the generic call path. Every case asserts
//! byte-identical outputs between backends.

use pyne::eval::{eval_bars_full, Bar, EvalError, EvalOutput, Value};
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

fn run_both(
    src: &str,
    bars: &[Bar],
) -> (Result<EvalOutput, EvalError>, Result<EvalOutput, EvalError>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, bars);
    let ir = pyne::ir::eval_bars_ir(&script, bars);
    (interp, ir)
}

fn norm_val(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(norm_val).collect();
            format!("[{}]", inner.join(","))
        }
        other => format!("{other}"),
    }
}

fn norm_out(o: &EvalOutput) -> String {
    let vals: Vec<String> = o.values.iter().map(norm_val).collect();
    format!(
        "values={:?} plots={:?} library={:?} exports={:?}",
        vals, o.plots, o.library, o.exports
    )
}

fn assert_parity(src: &str, bars: &[Bar]) {
    let (interp, ir) = run_both(src, bars);
    match (&interp, &ir) {
        (Ok(i), Ok(r)) => assert_eq!(
            norm_out(i),
            norm_out(r),
            "parity mismatch for {src:?}\ninterp: {:?}\nir:     {:?}",
            i.values,
            r.values
        ),
        (Err(i), Err(r)) => assert_eq!(i.to_string(), r.to_string(), "error mismatch for {src:?}"),
        (a, b) => panic!("one side failed for {src:?}:\ninterp={a:?}\nir={b:?}"),
    }
}

#[test]
fn sma_parity_warmup_na_gap() {
    assert_parity("ta.sma(close, 2)\n", &bars_with_na_gap());
    assert_parity("ta.sma(close, 3)\n", &bars_with_na_gap());
}

#[test]
fn ema_parity_warmup_na_gap() {
    assert_parity("ta.ema(close, 2)\n", &bars_with_na_gap());
    assert_parity("ta.ema(close, 5)\n", &bars_with_na_gap());
}

#[test]
fn rsi_parity_warmup_na_gap() {
    assert_parity("ta.rsi(close, 2)\n", &bars_with_na_gap());
    assert_parity("ta.rsi(close, 14)\n", &bars_with_na_gap());
}

#[test]
fn length_one() {
    for src in [
        "ta.ema(close, 1)\n",
        "ta.sma(close, 1)\n",
        "ta.rsi(close, 1)\n",
    ] {
        assert_parity(src, &bars8());
        assert_parity(src, &bars_with_na_gap());
    }
}

#[test]
fn float_const_length_fused() {
    assert_parity("ta.ema(close, 2.0)\n", &bars8());
    assert_parity("ta.ema(close, 2.0)\n", &bars_with_na_gap());
}

#[test]
fn non_const_length_falls_back_to_generic_path() {
    // Not a literal constant -> not fusable; exercises the CallDyn fallback.
    assert_parity("n = 2\nta.ema(close, n)\n", &bars8());
    assert_parity("ta.sma(close, bar_index + 2)\n", &bars8());
    assert_parity(
        "ta.rsi(close, input.int(title=\"x\", defval=3))\n",
        &bars8(),
    );
}

#[test]
fn fractional_length_falls_back_to_generic_path() {
    // Non-integer literal -> not fusable.
    assert_parity("ta.ema(close, 1.5)\n", &bars8());
    assert_parity("ta.sma(close, 2.5)\n", &bars8());
}

#[test]
fn scalar_constant_source() {
    // Scalar (non-series) source: both paths must produce the same series.
    assert_parity("ta.ema(5.0, 2)\n", &bars8());
    assert_parity("ta.sma(100, 3)\n", &bars8());
    assert_parity("ta.rsi(5, 2)\n", &bars8());
}

#[test]
fn crossover_and_crossunder_at_bar_zero() {
    assert_parity("a = close\nb = open\nta.crossover(a, b)\n", &bars8());
    assert_parity("a = close\nb = open\nta.crossunder(a, b)\n", &bars8());
    assert_parity("ta.crossover(close, open)\n", &bars_with_na_gap());
}

#[test]
fn repeated_calls_in_one_bar_memoized_identically() {
    assert_parity(
        "a = ta.ema(close, 2)\nb = ta.ema(close, 2)\n[a, b]\n",
        &bars8(),
    );
    assert_parity(
        "a = ta.rsi(close, 2)\nb = ta.rsi(close, 2)\n[a, b]\n",
        &bars8(),
    );
    assert_parity(
        "a = ta.crossover(close, open)\nb = ta.crossover(close, open)\n[a, b]\n",
        &bars8(),
    );
}

#[test]
fn fused_chains_and_tracked_bindings() {
    assert_parity(
        "e = ta.ema(close, 3)\ns = ta.sma(e, 2)\nr = ta.rsi(s, 2)\nr\n",
        &bars8(),
    );
    assert_parity(
        "e = ta.ema(close, 5)\nif e > e[1]\n    1\nelse\n    0\n",
        &bars8(),
    );
}

#[test]
fn strategy_workload_shape_parity() {
    let src = "strategy(\"t\", initial_capital=10000)\nfast = ta.sma(close, 3)\nslow = ta.sma(close, 5)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";
    assert_parity(src, &bars8());
}
