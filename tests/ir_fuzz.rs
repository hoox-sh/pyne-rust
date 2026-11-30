// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5h-a: bounded differential fuzz — generated scripts run through both
//! backends; any value/plot/error/span divergence fails the test.
//!
//! Deterministic: seeded xorshift; prints the seed and the failing script on
//! mismatch. No external crates, no randomness across runs.

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::parser::parse;

const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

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
    fn pick<'a>(&mut self, v: &'a [&'a str]) -> &'a str {
        v[self.below(v.len() as u64) as usize]
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

#[derive(Default)]
struct Gen {
    out: Vec<String>,
    vars: Vec<String>,
    n_fns: usize,
    uid: usize,
    has_point: bool,
}

impl Gen {
    fn new() -> Self {
        Self::default()
    }

    fn fresh(&mut self, tag: &str) -> String {
        let n = self.uid;
        self.uid += 1;
        format!("{tag}{n}")
    }

    fn expr(&mut self, rng: &mut Rng, depth: u32) -> String {
        if depth == 0 || rng.chance(25) {
            return self.leaf(rng);
        }
        match rng.below(10) {
            0..=3 => {
                let op = ["+", "-", "*", "/"][rng.below(4) as usize];
                format!(
                    "({} {} {})",
                    self.expr(rng, depth - 1),
                    op,
                    self.expr(rng, depth - 1)
                )
            }
            4 => format!("-{}", self.expr(rng, depth - 1)),
            5 => {
                let cmp = [">", "<", ">=", "<=", "==", "!="][rng.below(6) as usize];
                format!(
                    "({} {} {})",
                    self.expr(rng, depth - 1),
                    cmp,
                    self.expr(rng, depth - 1)
                )
            }
            6 => format!(
                "({} and {})",
                self.expr(rng, depth - 1),
                self.expr(rng, depth - 1)
            ),
            7 => format!(
                "({} or {})",
                self.expr(rng, depth - 1),
                self.expr(rng, depth - 1)
            ),
            8 => {
                let f = ["math.abs", "nz"][rng.below(2) as usize];
                format!("{}({})", f, self.expr(rng, depth - 1))
            }
            _ => self.leaf(rng),
        }
    }

    fn leaf(&mut self, rng: &mut Rng) -> String {
        let price = ["close", "open", "high", "low", "volume"];
        let choice = rng.below(20);
        if choice < 6 {
            return price[rng.below(price.len() as u64) as usize].to_string();
        }
        if choice < 9 {
            return rng
                .pick(&["close[1]", "close[2]", "open[1]", "high[1]", "low[2]"])
                .to_string();
        }
        if choice < 12 {
            return rng
                .pick(&["1", "2", "3", "10", "100", "2.5", "0.5"])
                .to_string();
        }
        if choice < 14 {
            return rng.pick(&["true", "false", "na"]).to_string();
        }
        if choice < 17 {
            return rng
                .pick(&[
                    "ta.sma(close, 2)",
                    "ta.ema(close, 3)",
                    "ta.highest(close, 2)",
                ])
                .to_string();
        }
        if !self.vars.is_empty() {
            return self.vars[rng.below(self.vars.len() as u64) as usize].clone();
        }
        "close".to_string()
    }

    fn var_stmt(&mut self, rng: &mut Rng, pad: &str) {
        let name = self.fresh("v");
        let e = self.expr(rng, 2);
        self.vars.push(name.clone());
        self.out.push(format!("{pad}{name} = {e}"));
    }

    fn stmt(&mut self, rng: &mut Rng, indent: usize) {
        let pad = "    ".repeat(indent);
        match rng.below(20) {
            0..=6 => self.var_stmt(rng, &pad),
            7..=8 => {
                let e = self.expr(rng, 2);
                self.out.push(format!("{pad}var w = {e}"));
                self.out.push(format!("{pad}w := w + 1"));
            }
            9 => {
                if !self.vars.is_empty() {
                    let name = self.vars[rng.below(self.vars.len() as u64) as usize].clone();
                    self.out.push(format!("{pad}{name} := {name} + 1"));
                } else {
                    self.var_stmt(rng, &pad);
                }
            }
            10 => {
                let cond = self.expr(rng, 2);
                let a = self.fresh("t");
                let b = self.fresh("e");
                let ea = self.expr(rng, 1);
                let eb = self.expr(rng, 1);
                self.out.push(format!("{pad}if {cond}"));
                self.out.push(format!("{pad}    {a} = {ea}"));
                self.out.push(format!("{pad}else"));
                self.out.push(format!("{pad}    {b} = {eb}"));
                self.vars.push(a);
                self.vars.push(b);
            }
            11 => {
                let n = rng.below(3) + 1;
                self.out.push(format!("{pad}acc = 0"));
                self.out.push(format!("{pad}for i = 1 to {n}"));
                self.out.push(format!("{pad}    acc := acc + close"));
                self.vars.push("acc".to_string());
            }
            12 => {
                if !self.has_point {
                    self.var_stmt(rng, &pad);
                } else {
                    let a = self.expr(rng, 1);
                    let b = self.expr(rng, 1);
                    let q = self.fresh("q");
                    self.out.push(format!("{pad}{q} = Point.new({a}, {b})"));
                    let v = self.fresh("u");
                    self.out.push(format!("{pad}{v} = {q}.x + {q}.y"));
                    self.vars.push(q);
                    self.vars.push(v);
                }
            }
            13 => {
                let f = format!("f{}", self.n_fns);
                self.n_fns += 1;
                let k = rng.below(9) + 2;
                self.out.push(format!("{pad}{f}(x) => x * {k} + 1"));
            }
            14 => {
                if self.n_fns > 0 {
                    let f = format!("f{}", rng.below(self.n_fns as u64));
                    let e = self.expr(rng, 2);
                    let v = self.fresh("r");
                    self.out.push(format!("{pad}{v} = {f}({e})"));
                    self.vars.push(v);
                } else {
                    self.var_stmt(rng, &pad);
                }
            }
            15 => {
                self.out
                    .push(format!("{pad}arr = array.from(close, open, high, low)"));
                let i = rng.below(4);
                let v = self.fresh("g");
                self.out.push(format!("{pad}{v} = array.get(arr, {i})"));
                self.vars.push(v);
            }
            16 => {
                self.out.push(format!("{pad}plot(close)"));
            }
            17 => {
                let name = self.fresh("c");
                self.out
                    .push(format!("{pad}{name} = bar_index > 0 and close > open"));
                self.vars.push(name);
            }
            _ => {
                if self.n_fns > 0 {
                    let f = format!("f{}", rng.below(self.n_fns as u64));
                    self.out.push(format!("{pad}{f}(close)"));
                } else {
                    self.var_stmt(rng, &pad);
                }
            }
        }
    }
}

fn gen_script(seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut g = Gen::new();
    g.has_point = rng.chance(40);
    if g.has_point {
        g.out
            .push("type Point\n    float x\n    float y".to_string());
    }
    let n_stmts = 5 + rng.below(4);
    for _ in 0..n_stmts {
        g.stmt(&mut rng, 0);
    }
    if let Some(last) = g.vars.last().cloned() {
        g.out.push(last);
    } else {
        g.out.push("close".to_string());
    }
    g.out.push(String::new());
    g.out.join("\n")
}

fn bars3() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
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

#[test]
fn fuzz_differential_parity() {
    let bars = bars3();
    let mut total = 0usize;
    let mut both_err = 0usize;
    let mut mismatches = 0usize;
    for i in 0..120u64 {
        let src = gen_script(SEED.wrapping_add(i));
        let script = match parse(&src) {
            Ok(s) => s,
            Err(_) => continue, // unparseable: not counted, not a failure
        };
        total += 1;
        let interp = eval_bars_full(&script, &bars);
        let ir = pyne::ir::eval_bars_ir(&script, &bars);
        match (&interp, &ir) {
            (Ok(a), Ok(b)) => {
                if norm_out(a) != norm_out(b) {
                    mismatches += 1;
                    eprintln!(
                        "MISMATCH (values) seed {i}:\n{src}\ninterp: {}\nir: {}",
                        norm_out(a),
                        norm_out(b)
                    );
                }
            }
            (Err(a), Err(b)) => {
                both_err += 1;
                if a.message != b.message || a.span != b.span {
                    mismatches += 1;
                    eprintln!("MISMATCH (err) seed {i}:\n{src}\ninterp: {a}\nir: {b}");
                }
            }
            _ => {
                mismatches += 1;
                eprintln!(
                    "MISMATCH (shape) seed {i}:\n{src}\ninterp ok: {}\nir ok: {}",
                    interp.is_ok(),
                    ir.is_ok()
                );
            }
        }
    }
    eprintln!("fuzz: {total} parseable, {both_err} both-error, {mismatches} mismatches");
    assert_eq!(mismatches, 0, "differential fuzz found mismatches");
    assert!(total >= 50, "need at least 50 valid scripts, got {total}");
}
