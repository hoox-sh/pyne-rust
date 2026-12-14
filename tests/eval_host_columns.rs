// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Host columns `aggressor_side` / `bid` / `ask` (pynescript 0.7.7).
//!
//! Port of the behavior pinned by pynescript `tests/test_aggressor_detection.py`
//! and the `_host_extra_columns` rules in `runtime/host.py`:
//!
//! - `aggressor_side` — bare `int` series. `aggressor.buy` = 1, `aggressor.sell`
//!   = 2. Only the exact `1T` timeframe exposes per-bar values (anything else
//!   stays `na`, even when the host supplies them); the only values exposed
//!   are 1 and 2 — everything else is `na`, with no carry-forward.
//! - `bid` / `ask` — bare `float` series. A bar whose key is present sets the
//!   running value (non-bool int/float only); a present-but-non-numeric value
//!   resets to `na`; a missing key keeps the last value; `na` before the
//!   first key. No timeframe gate.
//! - Bools are rejected on all three columns (uniform rule, stricter than
//!   the SoT) — recorded in PARITY.md.
//!
//! Both the interpreter and the IR VM are exercised; they must agree.

use pyne::eval::{
    eval_bars_with_timeframe as interp_run, Bar, HostColumnValue, HostColumns, Value,
};
use pyne::ir::eval_bars_ir_with_timeframe as ir_run;
use pyne::parser::parse;
use pyne::unparse::unparse;

const T0: i64 = 1_700_000_000;
const MIN: i64 = 60;

fn bar(i: i64, host: HostColumns) -> Bar {
    let c = 100.0 + i as f64;
    Bar::new(c, c + 1.0, c - 1.0, c + 0.5, 10.0 + i as f64, T0 + i * MIN).with_host(host)
}

fn bare() -> HostColumns {
    HostColumns::default()
}

fn n(v: f64) -> Option<HostColumnValue> {
    Some(HostColumnValue::Number(v))
}

fn bad() -> Option<HostColumnValue> {
    Some(HostColumnValue::NonNumeric)
}

fn both(src: &str, bars: &[Bar], tf: &str) -> Vec<f64> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = interp_run(&script, bars, tf)
        .unwrap_or_else(|e| panic!("interpreter failed for {src:?}: {e}"));
    let ir = ir_run(&script, bars, tf)
        .unwrap_or_else(|e| panic!("IR failed for {src:?}: {e}"))
        .values;
    assert_eq!(interp.len(), bars.len());
    assert_eq!(ir.len(), bars.len());
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        let (a, b) = (num(a), num(b));
        assert!(
            a == b || (a.is_nan() && b.is_nan()),
            "interpreter/IR diverge on bar {i} for {src:?}: {a} vs {b}"
        );
    }
    interp.iter().map(num).collect()
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Na => f64::NAN,
        other => panic!("expected number-ish value, got {other:?}"),
    }
}

// ── Constants ─────────────────────────────────────────────────────────────

#[test]
fn aggressor_constants_are_one_and_two() {
    let bars = vec![bar(0, bare())];
    assert_eq_nan_free(&both("aggressor.buy\n", &bars, "1T"), &[1.0]);
    assert_eq_nan_free(&both("aggressor.sell\n", &bars, "1T"), &[2.0]);
}

fn assert_eq_nan_free(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual, expected);
}

// ── aggressor_side gating ─────────────────────────────────────────────────

#[test]
fn aggressor_side_is_na_by_default() {
    let bars: Vec<Bar> = (0..4).map(|i| bar(i, bare())).collect();
    assert_eq_nan(&both("aggressor_side\n", &bars, "1T"), &[f64::NAN; 4]);
}

#[test]
fn aggressor_side_exposed_on_1t_only() {
    let bars: Vec<Bar> = (0..4)
        .map(|i| {
            bar(
                i,
                HostColumns {
                    aggressor_side: Some(HostColumnValue::Number(if i % 2 == 0 {
                        1.0
                    } else {
                        2.0
                    })),
                    ..bare()
                },
            )
        })
        .collect();
    assert_eq_nan(
        &both("aggressor_side\n", &bars, "1T"),
        &[1.0, 2.0, 1.0, 2.0],
    );
    // Lowercase spelling still gates on the 1T timeframe (SoT upper-cases).
    assert_eq_nan(
        &both("aggressor_side\n", &bars, "1t"),
        &[1.0, 2.0, 1.0, 2.0],
    );
    // Any other timeframe ignores the supplied values.
    assert_eq_nan(&both("aggressor_side\n", &bars, "5"), &[f64::NAN; 4]);
    assert_eq_nan(&both("aggressor_side\n", &bars, "D"), &[f64::NAN; 4]);
}

#[test]
fn aggressor_side_only_one_and_two_survive() {
    let bars: Vec<Bar> = [
        Some(1.0),
        Some(2.0),
        Some(3.0),
        Some(0.0),
        Some(-1.0),
        Some(1.5),
        None,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, v)| {
        bar(
            i as i64,
            HostColumns {
                aggressor_side: v.map(HostColumnValue::Number),
                ..bare()
            },
        )
    })
    .collect();
    assert_eq_nan(
        &both("aggressor_side\n", &bars, "1T"),
        &[1.0, 2.0, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN],
    );
}

#[test]
fn aggressor_side_nonnumeric_and_boollike_inputs_are_na() {
    // Bool/null/string all classify as NonNumeric at ingest and stay na.
    let bars: Vec<Bar> = [bad(), bad(), bad()]
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            bar(
                i as i64,
                HostColumns {
                    aggressor_side: v,
                    ..bare()
                },
            )
        })
        .collect();
    assert_eq_nan(&both("aggressor_side\n", &bars, "1T"), &[f64::NAN; 3]);
}

// ── bid / ask carry-forward ──────────────────────────────────────────────

#[test]
fn bid_ask_default_na() {
    let bars: Vec<Bar> = (0..3).map(|i| bar(i, bare())).collect();
    assert_eq_nan(&both("bid\n", &bars, "1T"), &[f64::NAN; 3]);
    assert_eq_nan(&both("ask\n", &bars, "1T"), &[f64::NAN; 3]);
}

#[test]
fn bid_ask_carry_forward_and_reset() {
    // bar0: bid 10, ask 20 · bar1: no keys (carry) · bar2: bid 30 only
    // (ask carries) · bar3: bid present-but-non-numeric (bid resets), ask 40.
    let bars = vec![
        bar(
            0,
            HostColumns {
                bid: n(10.0),
                ask: n(20.0),
                ..bare()
            },
        ),
        bar(1, bare()),
        bar(
            2,
            HostColumns {
                bid: n(30.0),
                ..bare()
            },
        ),
        bar(
            3,
            HostColumns {
                bid: bad(),
                ask: n(40.0),
                ..bare()
            },
        ),
    ];
    assert_eq_nan(&both("bid\n", &bars, "1T"), &[10.0, 10.0, 30.0, f64::NAN]);
    assert_eq_nan(&both("ask\n", &bars, "1T"), &[20.0, 20.0, 20.0, 40.0]);
}

#[test]
fn bid_ask_carry_any_timeframe() {
    // No timeframe gate on bid/ask.
    let bars: Vec<Bar> = vec![
        bar(
            0,
            HostColumns {
                bid: n(11.0),
                ask: n(21.0),
                ..bare()
            },
        ),
        bar(1, bare()),
    ];
    assert_eq_nan(&both("bid\n", &bars, "D"), &[11.0, 11.0]);
    assert_eq_nan(&both("ask\n", &bars, "D"), &[21.0, 21.0]);
}

#[test]
fn bid_ask_bool_like_values_reset_to_na() {
    // Bool (classified NonNumeric at ingest) resets the running value.
    let bars = vec![
        bar(
            0,
            HostColumns {
                bid: n(10.0),
                ..bare()
            },
        ),
        bar(
            1,
            HostColumns {
                bid: bad(),
                ..bare()
            },
        ),
        bar(2, bare()),
    ];
    assert_eq_nan(&both("bid\n", &bars, "1T"), &[10.0, f64::NAN, f64::NAN]);
}

// ── parse → unparse → reparse round-trip ─────────────────────────────────

#[test]
fn aggressor_names_survive_roundtrip() {
    for src in ["aggressor.buy\n", "aggressor.sell\n", "aggressor_side\n"] {
        let once = parse(src).unwrap_or_else(|e| panic!("parse {src:?}: {e}"));
        let text = unparse(&once).unwrap_or_else(|e| panic!("unparse {src:?}: {e}"));
        let twice = parse(&text).unwrap_or_else(|e| panic!("reparse {text:?}: {e}"));
        let twice_text = unparse(&twice).unwrap_or_else(|e| panic!("unparse {text:?}: {e}"));
        assert_eq!(text, twice_text, "round-trip mismatch for {src:?}");
        assert!(
            text.replace(' ', "").contains(src.trim()),
            "expected {src:?} in unparsed {text:?}"
        );
    }
}

fn assert_eq_nan(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len(), "series length");
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        if e.is_nan() {
            assert!(a.is_nan(), "bar {i}: expected na, got {a}");
        } else {
            assert_eq!(a, e, "bar {i}");
        }
    }
}
