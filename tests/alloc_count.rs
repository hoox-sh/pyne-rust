// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 1 allocation gate: count heap allocations across the IR bar loop.
//!
//! Method: run the pre-lowered, pre-verified module over N bars with a
//! counting `#[global_allocator]`, once with a small bar count and once with a
//! large one, and take the difference. Everything except the bar loop
//! (lowering, verification, input construction) is common to both runs and
//! cancels out, so the difference is exactly the marginal per-bar cost.
//!
//! Pass condition (post-Phase-1): the marginal allocations per bar are zero
//! for all three card workloads. Failing this test before the optimization
//! is expected and is the baseline measurement.
//!
//! Run with: cargo test --release --test alloc_count -- --nocapture

use pyne::eval::{Bar, EvalOptions};
use pyne::ir::{eval_bars_module, verify};
use pyne::parser::parse;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        // SAFETY: forwarded to the system allocator with the same layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded to the system allocator with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn count<F: FnOnce()>(f: F) -> (u64, u64) {
    ALLOCS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    f();
    COUNTING.store(false, Ordering::Relaxed);
    (
        ALLOCS.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed),
    )
}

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

const EMA: &str = "ta.ema(close, 14)\n";
const RSI: &str = "ta.rsi(close, 14)\n";
const SMA_CROSS: &str = "strategy(\"sma-cross\", initial_capital=10000)\nfast = ta.sma(close, 10)\nslow = ta.sma(close, 30)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";

const SMALL: usize = 512;
const BIG: usize = 10_000;

fn marginal_allocs(name: &str, src: &str) -> (u64, u64, u64, u64) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse {name}: {e}"));
    let module =
        pyne::ir::lower_script_bars(&script).unwrap_or_else(|e| panic!("lower {name}: {e}"));
    verify(&module).unwrap_or_else(|e| panic!("verify {name}: {e}"));
    let options = EvalOptions::default();
    let small = bars(SMALL);
    let big = bars(BIG);
    // Warm up (fill caches, first-touch pages) outside the counter.
    let warm = eval_bars_module(&module, &bars(64), "D", &options).expect("warmup run");
    drop(warm);
    let (a_small, _) = count(|| {
        let out = eval_bars_module(&module, &small, "D", &options).expect("small run");
        std::hint::black_box(&out);
        std::mem::forget(out);
    });
    // Note: the output is forgotten inside the region so its single
    // `values` Vec free-list behaviour is identical in both runs; the
    // difference is what carries the per-bar signal.
    let (a_big, b_big) = count(|| {
        let out = eval_bars_module(&module, &big, "D", &options).expect("big run");
        std::hint::black_box(&out);
        std::mem::forget(out);
    });
    let delta = a_big.saturating_sub(a_small);
    let bars_delta = (BIG - SMALL) as u64;
    println!(
        "{name}: allocs({SMALL} bars) = {a_small}, allocs({BIG} bars) = {a_big}, bytes({BIG}) = {b_big}, marginal = {delta} allocs over {bars_delta} bars ({:.4} allocs/bar)",
        delta as f64 / bars_delta as f64
    );
    (a_small, a_big, delta, bars_delta)
}

#[test]
fn allocs_per_bar() {
    let mut failures = Vec::new();
    for (name, src) in [
        ("ta.ema_close_14", EMA),
        ("ta.rsi_close_14", RSI),
        ("sma_cross_strategy", SMA_CROSS),
    ] {
        let (_, _, delta, _) = marginal_allocs(name, src);
        if delta != 0 {
            failures.push(format!(
                "{name}: {delta} marginal allocations across the bar loop"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "IR bar loop allocated outside steady state:\n{}",
        failures.join("\n")
    );
}
