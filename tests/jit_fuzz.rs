// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 8a: seeded differential fuzz for the compiled backend.
//!
//! Generates random tier-1-shaped scripts (deterministic xorshift, fixed
//! seed), and for every script that is tier-1 eligible asserts the compiled
//! backend is bit-identical to the VM (values; bit patterns compared).
//! Ineligible modules are skipped and counted, not failed: eligibility is a
//! reject, not a bug. The test fails on any divergence — that IS the bug
//! class this exists for.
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

/// Generate a random tier-1-ish script. Shape is deliberately narrow:
/// `var = 0.0` prologue, ta.* series bindings, up to two if/else arms with
/// float-typed branches, final expression `x`.
fn gen_script(rng: &mut Rng) -> String {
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

impl Rng {
    fn chance_like(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }
}

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let i = i as f64;
            let close = 100.0 + 20.0 * (i * 0.05).sin() + (i % 7.0) - 3.0;
            let open = close - 0.5 + (i % 3.0) * 0.25;
            Bar::new(
                open,
                close.max(open) + 1.5,
                close.min(open) - 1.5,
                close,
                1000.0 + (i % 50.0),
                (i as i64 + 1) * 86_400_000,
            )
        })
        .collect()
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
    let bars = bars(256);
    let mut eligible = 0usize;
    let mut ineligible = 0usize;
    let mut checked = 0usize;
    for seed in 0..400u64 {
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
            &bars,
            &EvalOptions {
                backend: Backend::Vm,
                ..Default::default()
            },
        )
        .expect("vm run failed");
        let jit = compiled
            .run(&bars, "D", &EvalOptions::default())
            .expect("compiled run failed");
        assert_eq!(
            vm.values.len(),
            jit.values.len(),
            "seed {seed}: value count"
        );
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
