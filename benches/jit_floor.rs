// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Scaffolding floor benchmark (phase 6b, kill gate).
//!
//! Times the compiled no-op whole-bar loop (`src/jit/floor.rs`) through the
//! same synthetic 10k-bar workload shape as `benches/engine.rs` (identical
//! generator, kept in sync by hand — do not tune this file). The metric is
//! wall-clock per 10k-bar run; ns/bar = median / 10_000.
//!
//! Not criterion: this bench prints raw per-run times and the median so the
//! kill-gate protocol (1 warmup + >=5 timed runs, `nice -n 19`) is visible
//! in the output. Run with:
//!   nice -n 19 cargo bench --features jit --bench jit_floor

use std::time::Instant;

use pyne::jit::floor::{FloorColumns, FloorKernel};
use pyne::jit::isa_report;

const BARS: usize = 10_000;
const TIMED_RUNS: usize = 7; // spec: warmup once, then >= 5 timed runs

/// Same deterministic synthetic bars as `benches/engine.rs` (10k bars).
fn bars(n: usize) -> Vec<pyne::eval::Bar> {
    (0..n)
        .map(|i| {
            let i = i as f64;
            let close = 100.0 + 20.0 * (i * 0.05).sin() + (i % 7.0) - 3.0;
            let open = close - 0.5 + (i % 3.0) * 0.25;
            let high = close.max(open) + 1.5;
            let low = close.min(open) - 1.5;
            pyne::eval::Bar::new(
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

fn main() {
    let bars = bars(BARS);
    let open: Vec<f64> = bars.iter().map(|b| b.open).collect();
    let high: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let low: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let close: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volume: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let time: Vec<i64> = bars.iter().map(|b| b.time).collect();

    println!("pyne jit floor — kill-gate measurement");
    println!("isa: {}", isa_report());
    println!("bars per run: {BARS}");

    let t_compile = Instant::now();
    let kernel = FloorKernel::compile().expect("floor kernel must compile");
    let compile_ms = t_compile.elapsed().as_secs_f64() * 1e3;
    println!("compile time: {compile_ms:.3} ms");

    let cols = FloorColumns {
        open: &open,
        high: &high,
        low: &low,
        close: &close,
        volume: &volume,
        time: &time,
    };

    // Warmup (also sanity-check the kernel before timing).
    let warm = kernel.run(&cols, None);
    assert!(!warm.fuel_exhausted);
    assert_eq!(warm.bars, BARS as i64);
    println!(
        "warmup: checksum={:#x} ({} bars)",
        warm.checksum.to_bits(),
        warm.bars
    );

    let mut samples_ns = Vec::with_capacity(TIMED_RUNS);
    for run in 0..TIMED_RUNS {
        let t = Instant::now();
        let out = kernel.run(&cols, None);
        let dt = t.elapsed();
        assert!(!out.fuel_exhausted);
        assert_eq!(out.bars, BARS as i64);
        // Keep the checksum alive so the loop can never be elided.
        std::hint::black_box(out.checksum.to_bits());
        samples_ns.push(dt.as_nanos() as u64);
        println!(
            "run {run}: {:.0} ns total  ({:.3} ns/bar)",
            dt.as_nanos(),
            dt.as_nanos() as f64 / BARS as f64
        );
    }

    let mut sorted = samples_ns.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    println!("raw ns: {samples_ns:?}");
    println!(
        "median: {median} ns/run  ({:.3} ns/bar)",
        median as f64 / BARS as f64
    );
    println!(
        "min:    {min} ns/run  ({:.3} ns/bar)",
        min as f64 / BARS as f64
    );
    println!(
        "max:    {max} ns/run  ({:.3} ns/bar)",
        max as f64 / BARS as f64
    );
    println!(
        "kill gate: median {:.3} ns/bar vs 100 ns/bar threshold",
        median as f64 / BARS as f64
    );
}
