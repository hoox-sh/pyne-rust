// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 8a: seeded differential fuzz for the compiled backend.
//!
//! Generates random tier-1-shaped scripts (deterministic xorshift, fixed
//! seed), and for every script that is tier-1 eligible asserts the compiled
//! backend is bit-identical to the VM (values; bit patterns compared, plus
//! the strategy ledger on strategy templates). Scenarios: plain indicator
//! templates, NaN-gap market data, and a `strategy.*` template. Ineligible
//! modules are skipped and counted, not failed: eligibility is a reject,
//! not a bug. The test fails on any divergence — that IS the bug class this
//! exists for.
//!
//! Run: cargo test --features jit --test jit_fuzz -- --nocapture

#![cfg(feature = "jit")]

use pyne::eval::{Backend, Bar, EvalOptions, Value};
use pyne::ir::eval_bars_ir_with_options;
use pyne::ir::{lower_script_bars, verify};
use pyne::jit::CompiledModule;
use pyne::parser::parse;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

/// Pick one of three tier-1 script shapes: indicator if/else (predominant),
/// a strategy with entry/close, or a nested `ta.*` chain.
fn gen_script(rng: &mut Rng) -> String {
    let roll = rng.below(100);
    if roll < 20 {
        return gen_strategy_script(rng);
    }
    if roll < 30 {
        return gen_chain_script(rng);
    }
    gen_indicator_script(rng)
}

/// Classic indicator if/else shape.
fn gen_indicator_script(rng: &mut Rng) -> String {
    let f = 2 + rng.below(8);
    let s = f + 1 + rng.below(20);
    let g = 2 + rng.below(30);
    let cond_a = rng.pick(&[
        "ta.crossover(fast, slow)",
        "ta.crossunder(fast, slow)",
        "fast > slow",
        "close > open",
        "osc > 50.0",
    ]);
    let cond_b = rng.pick(&[
        "ta.crossunder(fast, slow)",
        "ta.crossover(fast, slow)",
        "fast < slow",
        "close < open",
        "osc < 30.0",
    ]);
    let v1 = format!("{}.5", 1 + rng.below(9));
    let v2 = format!("{}.25", 1 + rng.below(9));
    let v3 = format!("{}.75", 1 + rng.below(9));
    let use_ema = rng.below(2) == 0;
    let fast_decl = if use_ema {
        format!("fast = ta.ema(close, {f})")
    } else {
        format!("fast = ta.sma(close, {f})")
    };
    let second_if = rng.chance_like(3, 4); // 3/4 of scripts get a second arm
    let nested = if rng.below(4) == 0 {
        format!("    if {cond_b}\n        x := {v3}\n    else\n        x := {v2}\n")
    } else {
        format!("    x := {v2}\n")
    };
    let mut src = String::new();
    src.push_str(&format!(
        "osc = ta.rsi(close, {g})\n{fast_decl}\nslow = ta.sma(close, {s})\nx = 0.0\n"
    ));
    src.push_str(&format!("if {cond_a}\n    x := {v1}\nelse\n{nested}x\n"));
    if second_if {
        src.push_str(&format!(
            "if {cond_b}\n    x := {v2}\nelse\n    x := {v1}\n"
        ));
    }
    src.push_str("x\n");
    src
}

/// `strategy(...)` with entry/close — the tier-1 strategy path, including
/// the cross-entry/close ledger (trades fill at next bar's open).
fn gen_strategy_script(rng: &mut Rng) -> String {
    let f = 2 + rng.below(8);
    let s = f + 2 + rng.below(20);
    let init = 10_000 * (1 + rng.below(5));
    format!(
        r#"strategy("fz{f}-{s}", initial_capital={init})
fast = ta.sma(close, {f})
slow = ta.sma(close, {s})
if ta.crossover(fast, slow)
    strategy.entry("L", strategy.long)
if ta.crossunder(fast, slow)
    strategy.close("L")
fast
"#
    )
}

/// Nested ta.* chains — nested fused ops in one expression.
fn gen_chain_script(rng: &mut Rng) -> String {
    let f = 2 + rng.below(8);
    let s = 2 + rng.below(8);
    let g = 2 + rng.below(30);
    let slow = s + 3;
    format!(
        r#"osc = ta.rsi(close, {g})
fast = ta.ema(ta.sma(close, {f}), {s})
if ta.crossover(fast, ta.sma(close, {slow}))
    osc
else
    ta.sma(fast, 2)
"#
    )
}

impl Rng {
    fn chance_like(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }
}

fn bars(n: usize, nan_gaps: bool) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let fi = i as f64;
            let base = 100.0 + 20.0 * (fi * 0.05).sin() + (fi % 7.0) - 3.0;
            let (open, close) = if nan_gaps && i % 7 == 3 {
                (f64::NAN, f64::NAN)
            } else {
                (base - 0.5 + (fi % 3.0) * 0.25, base)
            };
            let high = if close.is_nan() {
                f64::NAN
            } else {
                close.max(open) + 1.5
            };
            let low = if close.is_nan() {
                f64::NAN
            } else {
                close.min(open) - 1.5
            };
            Bar::new(
                open,
                high,
                low,
                close,
                1000.0 + (i % 50) as f64,
                (i as i64 + 1) * 86_400_000,
            )
        })
        .collect()
}

fn strategy_ledger_bits(o: &pyne::eval::EvalOutput) -> Option<(usize, u64, u64, Vec<u64>)> {
    o.strategy.as_ref().map(|s| {
        (
            s.closed_trades,
            s.final_equity.to_bits(),
            s.net_profit.to_bits(),
            s.equity_curve.iter().map(|x| x.to_bits()).collect(),
        )
    })
}

fn bits(v: &Value) -> u64 {
    match v {
        Value::Na => 0x7ff8_0000_0000_0000,
        Value::Float(f) => f.to_bits(),
        Value::Int(i) => *i as u64,
        Value::Bool(b) => *b as u64,
        other => panic!("unexpected value kind in scalar tail: {other:?}"),
    }
}

#[test]
fn compiled_matches_vm_on_fuzzed_tier1_scripts() {
    let bars_clean = bars(256, false);
    let bars_nan = bars(256, true);
    let mut eligible = 0usize;
    let mut ineligible = 0usize;
    let mut checked = 0usize;
    for seed in 0..600u64 {
        let nan_gaps = seed % 2 == 1;
        let bars = if nan_gaps { &bars_nan } else { &bars_clean };
        let src = gen_script(&mut Rng(seed ^ 0x5EED_5EED_5EED_5EED));
        let script = match parse(&src) {
            Ok(s) => s,
            Err(_) => {
                ineligible += 1;
                continue;
            }
        };
        let module = match lower_script_bars(&script) {
            Ok(m) => m,
            Err(_) => {
                ineligible += 1;
                continue;
            }
        };
        if verify(&module).is_err() {
            ineligible += 1;
            continue;
        }
        let compiled = match CompiledModule::compile(&module) {
            Ok(c) => c,
            Err(_) => {
                ineligible += 1;
                continue;
            }
        };
        eligible += 1;
        let vm = eval_bars_ir_with_options(
            &script,
            bars,
            &EvalOptions {
                backend: Backend::Vm,
                ..Default::default()
            },
        )
        .expect("vm run failed");
        let jit = compiled
            .run(bars, "D", &EvalOptions::default())
            .expect("compiled run failed");
        assert_eq!(
            vm.values.len(),
            jit.values.len(),
            "seed {seed}: value count"
        );
        // Strategy ledger, when both engines produced one, must match too.
        let (a_ledger, b_ledger) = (strategy_ledger_bits(&vm), strategy_ledger_bits(&jit));
        assert_eq!(
            a_ledger.is_some(),
            b_ledger.is_some(),
            "seed {seed}: strategy presence mismatch\nscript:\n{src}"
        );
        if let (Some(a), Some(b)) = (a_ledger, b_ledger) {
            assert_eq!(
                a, b,
                "seed {seed}: strategy ledger diverges (trades, final equity, net profit, equity curve)\nscript:\n{src}"
            );
        }
        for (i, (a, b)) in vm.values.iter().zip(&jit.values).enumerate() {
            assert_eq!(
                bits(a),
                bits(b),
                "seed {seed}: bar {i} diverges\nscript:\n{src}"
            );
        }
        checked += 1;
    }
    eprintln!("jit fuzz: {eligible} eligible modules, {checked} compared, {ineligible} skipped (ineligible/unparseable)");
    assert!(
        checked >= 25,
        "too few eligible modules generated ({checked}); the generator drifted"
    );
}
