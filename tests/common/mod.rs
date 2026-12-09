// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Shared helpers for the integration tests in this directory.
//!
//! Every test binary that declares `mod common;` compiles this module
//! separately, so a helper that one binary does not use would otherwise trip
//! `dead_code` under `-D warnings`. Allow it here instead of per call site.
#![allow(dead_code)]

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

/// Main six-bar fixture. OHLCV:
///   i:  open high low close volume
///   0:   10   11   9    10    100
///   1:   11   13  10    12    200
///   2:   12   13  10    11    300
///   3:   11   14  10    13    400
///   4:   13   16  12    15    500
///   5:   15   16  13    14    600
pub fn bars_main() -> Vec<Bar> {
    let open = [10.0f64, 11.0, 12.0, 11.0, 13.0, 15.0];
    let high = [11.0f64, 13.0, 13.0, 14.0, 16.0, 16.0];
    let low = [9.0f64, 10.0, 10.0, 10.0, 12.0, 13.0];
    let close = [10.0f64, 12.0, 11.0, 13.0, 15.0, 14.0];
    let volume = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0];
    (0..6)
        .map(|i| {
            Bar::new(
                open[i],
                high[i],
                low[i],
                close[i],
                volume[i],
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

/// Same as [`bars_main`] but close is na on bar 2.
pub fn bars_na() -> Vec<Bar> {
    let mut rows = bars_main();
    rows[2] = Bar::new(f64::NAN, f64::NAN, f64::NAN, f64::NAN, 300.0, 3000);
    rows
}

pub fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

pub fn run_ir_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, bars)
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

/// Parse `src` and evaluate it against `bars`, returning the full
/// `EvalOutput` (plots, alerts, output values, ...).
///
/// Takes the fixture bars explicitly: each test file keeps its own `bars()`
/// and calls this as `common::eval_output(src, &bars())`.
/// Panics on parse or eval failure.
pub fn eval_output(src: &str, bars: &[Bar]) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}
