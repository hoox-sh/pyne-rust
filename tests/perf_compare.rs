// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5h-b: interpreter vs IR perf comparison. NO PERFORMANCE ASSERTIONS —
//! this prints a table; parity is asserted, speed is not gated.
//!
//! Run with: cargo test --release --test perf_compare -- --nocapture
//!
//! Every workload asserts value/plot equality between `eval_bars_full` and
//! `eval_bars_ir` before timing. Timing: 1 warmup + 3 timed runs, median
//! reported. Numbers vary by machine — read the ratios, not the absolutes.

use pyne::eval::{eval_bars_full, Bar, EvalOutput, Value};
use pyne::parser::parse;
use std::time::Instant;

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

fn check_parity(src: &str, bars: &[Bar]) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp =
        eval_bars_full(&script, bars).unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let ir = pyne::ir::eval_bars_ir(&script, bars)
        .unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    assert_eq!(
        norm_out(&interp),
        norm_out(&ir),
        "parity failure for {src:?}"
    );
}

/// Deterministic OHLCV fixture: a gentle sine-ish wave.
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
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

struct Workload {
    name: &'static str,
    src: &'static str,
    n: usize,
}

const WORKLOADS: &[Workload] = &[
    Workload {
        name: "scalar arithmetic (10k bars)",
        src: "a = close * 2 + 1\nb = a - open\nb * 0.5 + close\n",
        n: 10_000,
    },
    Workload {
        name: "control-flow loop (2k bars, nested for)",
        src: "total = 0\nfor i = 1 to 10\n    total := total + close * i\ntotal + total\n",
        n: 2_000,
    },
    Workload {
        name: "ta-heavy sma/ema/rsi (2k bars)",
        src: "a = ta.sma(close, 14)\nb = ta.ema(close, 14)\nc = ta.rsi(close, 14)\na + b + c\n",
        n: 2_000,
    },
    Workload {
        name: "arrays (2k bars)",
        src: "a = array.from(open, high, low, close)\ns = 0\nfor i = 0 to array.size(a) - 1\n    s := s + array.get(a, i)\ns\n",
        n: 2_000,
    },
    Workload {
        name: "UDTs (2k bars)",
        src: "type P\n    float x\n    float y\np = P.new(close, open)\np.x + p.y\n",
        n: 2_000,
    },
    Workload {
        name: "plot-heavy (1k bars)",
        src: "plot(close)\nplot(open)\nplot(high)\nhline(100.0)\nbgcolor(#ff0000)\n",
        n: 1_000,
    },
    Workload {
        name: "switch + series compare (5k bars)",
        src: "d = close - close[1]\nx = switch\n    d > 0 => 1\n    d < 0 => -1\n    => 0\nx\n",
        n: 5_000,
    },
];

/// A representative subset of the parity corpus (10 cases) run as one batch.
const CORPUS: &[&str] = &[
    "close\n",
    "ta.sma(close, 2)\n",
    "ta.ema(close, 3)\n",
    "var x = 0\nx := x + close\nx\n",
    "if close > 100\n    1\nelse\n    0\n",
    "close[1]\n",
    "a = array.from(open, close)\narray.get(a, 1)\n",
    "x = close * 2\nx[1]\n",
    "math.max(open, close)\n",
    "plot(close)\n",
];

fn bars3() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn time_it<F: Fn()>(f: F) -> f64 {
    f();
    let mut samples = [0.0f64; 3];
    for s in samples.iter_mut() {
        let t = Instant::now();
        f();
        *s = ms(t.elapsed());
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[1]
}

#[test]
fn perf_compare() {
    println!(
        "\n{:<46} {:>8} {:>12} {:>12} {:>7}",
        "workload", "bars", "interp ms", "IR ms", "speedup"
    );
    println!("{}", "-".repeat(88));

    for w in WORKLOADS {
        let bars = bars(w.n);
        let script = parse(w.src).unwrap();
        // parity first: values must match exactly
        let si = eval_bars_full(&script, &bars).expect("interp runs");
        let sir = pyne::ir::eval_bars_ir(&script, &bars).expect("ir runs");
        assert_eq!(
            norm_out(&si),
            norm_out(&sir),
            "parity failed for workload {:?}",
            w.name
        );

        let t_interp = time_it(|| {
            let _ = eval_bars_full(&script, &bars);
        });
        let t_ir = time_it(|| {
            let _ = pyne::ir::eval_bars_ir(&script, &bars);
        });
        println!(
            "{:<46} {:>8} {:>12.2} {:>12.2} {:>6.2}x",
            w.name,
            w.n,
            t_interp,
            t_ir,
            t_interp / t_ir.max(1e-9)
        );
    }

    // corpus batch: 200 bars each × 10 scripts, run through both backends
    let bars = bars(200);
    for src in CORPUS {
        let script = parse(src).unwrap();
        let a = eval_bars_full(&script, &bars).expect("interp corpus");
        let b = pyne::ir::eval_bars_ir(&script, &bars).expect("ir corpus");
        assert_eq!(
            norm_out(&a),
            norm_out(&b),
            "corpus parity failed for {src:?}"
        );
    }
    let t_interp = time_it(|| {
        for src in CORPUS {
            let script = parse(src).unwrap();
            let _ = eval_bars_full(&script, &bars);
        }
    });
    let t_ir = time_it(|| {
        for src in CORPUS {
            let script = parse(src).unwrap();
            let _ = pyne::ir::eval_bars_ir(&script, &bars);
        }
    });
    println!(
        "{:<46} {:>8} {:>12.2} {:>12.2} {:>6.2}x",
        "corpus (10 scripts x 200 bars)",
        bars.len(),
        t_interp,
        t_ir,
        t_interp / t_ir.max(1e-9)
    );

    // keep the parity gate cheap but real for series-history-heavy code
    check_parity("close + close[1] + close[2]\n", &bars3());

    println!("OK_perf_compare");
}
