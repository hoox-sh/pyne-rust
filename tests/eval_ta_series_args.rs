// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 10b: TA numeric gates accept a tracked series' current-bar value.
//!
//! Pine bindings such as `len = input.int(14)` / `f = input.float(3.0)` are
//! tracked scalar bindings and arrive at the TA builtins as `Value::Series`.
//! Slice 10b widens the numeric gates (supertrend factor/atrPeriod, and the
//! analogous gates on stoch/dmi/kc/vwma/alma/bb) to read the current bar of
//! such a series, mirroring PYNE's `_expect_int` / `_expect_number` /
//! `_is_period_like` unwrapping of `.current`.
//!
//! Every widened gate gets:
//!
//!   - a tracked-series case (must behave exactly like the scalar literal), and
//!   - a bad-type case (error, or PYNE soft-na where applicable).
//!
//! Scalar behavior is unchanged (oracle values live in eval_ta_tail.rs).
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5, volume = 100..800 (same fixture as the sibling suites).

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                100.0 * (i as f64 + 1.0),
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

/// Deep, Na-aware value equality (floats within 1e-9, arrays elementwise).
fn vals_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y || (x - y).abs() < 1e-9,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            let (x, y) = (x.borrow(), y.borrow());
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(x, y)| vals_eq(x, y))
        }
        _ => false,
    }
}

/// Assert the tracked-binding source produces the same series as the scalar
/// source, bar for bar.
fn assert_parity(tracked_src: &str, scalar_src: &str) {
    let a = run(tracked_src);
    let b = run(scalar_src);
    assert_eq!(a.len(), b.len(), "length mismatch for {tracked_src:?}");
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        assert!(
            vals_eq(x, y),
            "bar {i}: tracked {tracked_src:?} diverged from scalar {scalar_src:?}: {x:?} vs {y:?}"
        );
    }
}

// ──────────────────── supertrend (the 032 blocker) ────────────────────

#[test]
fn supertrend_tracked_factor_and_atr_period_match_scalar() {
    assert_parity(
        "f = input.float(1.5, 'Factor')\np = input.int(3, 'ATR')\nta.supertrend(f, p)\n",
        "ta.supertrend(1.5, 3)\n",
    );
}

#[test]
fn supertrend_tracked_float_atr_period_match_scalar() {
    // input.float with a whole value is an integral series — accepted.
    assert_parity(
        "p = input.float(3.0, 'ATR')\nta.supertrend(1.5, p)\n",
        "ta.supertrend(1.5, 3)\n",
    );
}

#[test]
fn supertrend_tracked_legacy_multiplier_matches_scalar() {
    assert_parity(
        "f = input.float(1.5, 'Factor')\nta.supertrend(high, low, 3, f)\n",
        "ta.supertrend(high, low, 3, 1.5)\n",
    );
}

#[test]
fn supertrend_tracked_atr_period_non_integral_is_error() {
    let e = run_err("p = input.float(2.5, 'ATR')\nta.supertrend(1.5, p)\n");
    assert!(e.message.contains("atrPeriod"), "got: {}", e.message);
}

#[test]
fn supertrend_scalar_na_atr_period_is_error() {
    let e = run_err("ta.supertrend(1.5, na)\n");
    assert!(e.message.contains("atrPeriod"), "got: {}", e.message);
}

#[test]
fn supertrend_bool_factor_is_error() {
    let e = run_err("ta.supertrend(true, 3)\n");
    assert!(e.message.contains("factor"), "got: {}", e.message);
}

/// Reduced from /tmp/pyne-smoke/032_str_double_supertrend.pine (the smoke
/// corpus entry blocked on series factor/atrPeriod): two tracked
/// supertrends, destructured, plotted.
const SMOKE_032_STYLE: &str = r#"//@version=5
indicator('Double Supertrend', overlay=true)
atrPeriod = input.int(10, "ST1 ATR", minval=1)
factor = input.float(3.0, "Factor", step=0.1)
factor2 = input.float(5.0, "Factor2", step=0.1)
[supertrend, direction] = ta.supertrend(factor, atrPeriod)
[supertrend2, direction2] = ta.supertrend(factor2, atrPeriod)
plot(direction < 0 ? supertrend : na, "Up Trend")
plot(direction > 0 ? supertrend : na, "Down Trend")
plot(direction2 < 0 ? supertrend2 : na, "Up Trend 2")
plot(direction2 > 0 ? supertrend2 : na, "Down Trend 2")
"#;

#[test]
fn supertrend_032_style_script_runs() {
    let script = parse(SMOKE_032_STYLE).expect("032-style script parses");
    let out = eval_bars_full(&script, &bars()).expect("032-style script evaluates");
    assert_eq!(out.values.len(), bars().len());
    // 4 plot calls per bar.
    assert_eq!(out.plots.len(), 4 * bars().len());
}

// ──────────────────────── stoch ────────────────────────

#[test]
fn stoch_tracked_length_matches_scalar() {
    // 1-arg form
    assert_parity("len = input.int(3)\nta.stoch(len)\n", "ta.stoch(3)\n");
    // 2-arg form (kLength, dPeriod); both period-like
    assert_parity("len = input.int(3)\nta.stoch(len, 3)\n", "ta.stoch(3, 3)\n");
    // 4-arg reference form
    assert_parity(
        "len = input.int(3)\nta.stoch(close, high, low, len)\n",
        "ta.stoch(close, high, low, 3)\n",
    );
}

#[test]
fn stoch_bad_length_types() {
    assert!(run_err("ta.stoch(close, high, low, 2.5)\n")
        .message
        .contains("length"));
    let e = run_err("len = input.float(2.5)\nta.stoch(close, high, low, len)\n");
    assert!(e.message.contains("length"), "got: {}", e.message);
    assert!(run_err("ta.stoch(close, high, low, \"x\")\n")
        .message
        .contains("length"));
}

// ──────────────────────── dmi ────────────────────────

#[test]
fn dmi_tracked_lengths_match_scalar() {
    assert_parity(
        "d = input.int(2)\na = input.int(2)\nta.dmi(d, a)\n",
        "ta.dmi(2, 2)\n",
    );
    // legacy 4-arg form (adx smoothing defaults to di length)
    assert_parity(
        "d = input.int(2)\nta.dmi(high, low, close, d)\n",
        "ta.dmi(high, low, close, 2)\n",
    );
}

#[test]
fn dmi_bad_lengths_are_soft_na() {
    // PYNE: non-integral / < 1 periods soft-na to [na, na, na], no error.
    let out = run("ta.dmi(2.5, 2)\n");
    for v in &out {
        match v {
            Value::Array(a) => assert!(a.borrow().iter().all(|x| matches!(x, Value::Na))),
            other => panic!("expected na triple, got {other:?}"),
        }
    }
    // tracked non-integral di length
    let out = run("d = input.float(2.5)\nta.dmi(d, 2)\n");
    for v in &out {
        match v {
            Value::Array(a) => assert!(a.borrow().iter().all(|x| matches!(x, Value::Na))),
            other => panic!("expected na triple, got {other:?}"),
        }
    }
    // 4-arg legacy non-integral length
    let out = run("ta.dmi(high, low, close, 2.5)\n");
    for v in &out {
        match v {
            Value::Array(a) => assert!(a.borrow().iter().all(|x| matches!(x, Value::Na))),
            other => panic!("expected na triple, got {other:?}"),
        }
    }
}

// ──────────────────────── kc / kcw ────────────────────────

#[test]
fn kc_tracked_length_and_mult_match_scalar() {
    // length from a tracked binding (reference 3-arg form)
    assert_parity(
        "len = input.int(3)\nta.kc(close, len, 1.5)\n",
        "ta.kc(close, 3, 1.5)\n",
    );
    // mult from a tracked binding (already series-capable; locked here)
    assert_parity(
        "m = input.float(1.5)\nta.kc(close, 3, m)\n",
        "ta.kc(close, 3, 1.5)\n",
    );
    // both tracked
    assert_parity(
        "len = input.int(3)\nm = input.float(1.5)\nta.kc(close, len, m)\n",
        "ta.kc(close, 3, 1.5)\n",
    );
    // kcw honors the same path
    assert_parity(
        "len = input.int(3)\nta.kcw(close, len, 1.5)\n",
        "ta.kcw(close, 3, 1.5)\n",
    );
}

#[test]
fn kc_bad_lengths() {
    assert!(run_err("ta.kc(close, 2.5, 1.5)\n")
        .message
        .contains("ta.kc"));
    let e = run_err("len = input.float(2.5)\nta.kc(close, len, 1.5)\n");
    assert!(e.message.contains("ta.kc"), "got: {}", e.message);
    // legacy 4/5-arg form, non-integral tracked length
    let e = run_err("len = input.float(2.5)\nta.kc(high, low, close, len, 1.5)\n");
    assert!(e.message.contains("ta.kc"), "got: {}", e.message);
}

// ──────────────────────── vwma ────────────────────────

#[test]
fn vwma_tracked_length_matches_scalar() {
    assert_parity(
        "len = input.int(3)\nta.vwma(close, len)\n",
        "ta.vwma(close, 3)\n",
    );
    assert_parity(
        "len = input.int(3)\nta.vwma(close, volume, len)\n",
        "ta.vwma(close, volume, 3)\n",
    );
}

#[test]
fn vwma_bad_lengths() {
    assert!(run_err("ta.vwma(close, 2.5)\n").message.contains("integer"));
    let e = run_err("len = input.float(2.5)\nta.vwma(close, len)\n");
    assert!(e.message.contains("integer"), "got: {}", e.message);
}

// ──────────────────────── alma ────────────────────────

#[test]
fn alma_tracked_length_offset_sigma_match_scalar() {
    assert_parity(
        "len = input.int(9)\nta.alma(close, len)\n",
        "ta.alma(close, 9)\n",
    );
    // offset/sigma read the current bar of a tracked series
    assert_parity(
        "o = input.float(0.7)\nsig = input.float(3.0)\nta.alma(close, 9, o, sig)\n",
        "ta.alma(close, 9, 0.7, 3.0)\n",
    );
    // sigma alone
    assert_parity(
        "sig = input.float(3.0)\nta.alma(close, 9, 0.85, sig)\n",
        "ta.alma(close, 9, 0.85, 3.0)\n",
    );
}

#[test]
fn alma_bad_length() {
    assert!(run_err("ta.alma(close, \"x\")\n")
        .message
        .contains("length"));
    assert!(run_err("ta.alma(close, 2.5)\n").message.contains("length"));
    // non-integral tracked length
    let e = run_err("len = input.float(2.5)\nta.alma(close, len)\n");
    assert!(e.message.contains("length"), "got: {}", e.message);
}

#[test]
fn alma_non_numeric_offset_sigma_fall_back_to_defaults() {
    // Non-numeric (non-series) offset/sigma fall back to the PYNE defaults
    // (0.85 / 6.0); series offset/sigma are honored instead (slice 10b).
    assert_parity("ta.alma(close, 9, \"x\", \"y\")\n", "ta.alma(close, 9)\n");
}

// ──────────────────────── bb / bbw (already series-capable; locked in) ────────────────────────

#[test]
fn bb_tracked_length_and_mult_match_scalar() {
    assert_parity(
        "len = input.int(3)\nta.bb(close, len, 2.0)\n",
        "ta.bb(close, 3, 2.0)\n",
    );
    assert_parity(
        "m = input.float(2.0)\nta.bb(close, 3, m)\n",
        "ta.bb(close, 3, 2.0)\n",
    );
    assert_parity(
        "m = input.float(2.0)\nta.bbw(close, 3, m)\n",
        "ta.bbw(close, 3, 2.0)\n",
    );
}

#[test]
fn bb_bad_mult() {
    assert!(run_err("ta.bb(close, 3, \"x\")\n")
        .message
        .contains("number"));
}

// ──────────────────────── linreg (offset already series-capable; locked in) ────────────────────────

#[test]
fn linreg_tracked_length_and_offset_match_scalar() {
    assert_parity(
        "len = input.int(5)\nta.linreg(close, len)\n",
        "ta.linreg(close, 5)\n",
    );
    assert_parity(
        "off = input.int(2)\nta.linreg(close, 5, off)\n",
        "ta.linreg(close, 5, 2)\n",
    );
}

#[test]
fn linreg_bad_offset() {
    assert!(run_err("ta.linreg(close, 5, \"x\")\n")
        .message
        .contains("offset"));
}

// ──────────────────────── IR parity ────────────────────────

fn assert_ir_parity(src: &str, bars: &[Bar]) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, bars);
    let ir = pyne::ir::eval_bars_ir(&script, bars);
    match (interp, ir) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.values.len(), b.values.len(), "value count: {src:?}");
            for (i, (x, y)) in a.values.iter().zip(b.values.iter()).enumerate() {
                assert_eq!(format!("{x}"), format!("{y}"), "bar {i}: {src:?}");
            }
        }
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message: {src:?}");
        }
        (a, b) => panic!("divergence for {src:?}\ninterp: {a:?}\nir: {b:?}"),
    }
}

#[test]
fn series_args_ir_parity() {
    let t = bars();
    for src in [
        "ta.supertrend(1.5, 3)\n",
        "f = input.float(1.5)\np = input.int(3)\nta.supertrend(f, p)\n",
        "p = input.float(2.5)\nta.supertrend(1.5, p)\n",
        "f = input.float(1.5)\nta.supertrend(high, low, 3, f)\n",
        "len = input.int(3)\nta.stoch(close, high, low, len)\n",
        "len = input.int(3)\nta.stoch(len)\n",
        "d = input.int(2)\na = input.int(2)\nta.dmi(d, a)\n",
        "len = input.int(3)\nta.kc(close, len, 1.5)\n",
        "m = input.float(1.5)\nta.kc(close, 3, m)\n",
        "len = input.int(3)\nta.vwma(close, len)\n",
        "len = input.int(9)\nta.alma(close, len)\n",
        "o = input.float(0.7)\nsig = input.float(3.0)\nta.alma(close, 9, o, sig)\n",
        "len = input.int(3)\nta.bb(close, len, 2.0)\n",
        "off = input.int(2)\nta.linreg(close, 5, off)\n",
        // error parity
        "ta.supertrend(true, 3)\n",
        "ta.supertrend(1.5, na)\n",
        "ta.stoch(close, 3)\n",
        "ta.stoch(close, high, low, 2.5)\n",
        "ta.kc(close, 2.5, 1.5)\n",
        "ta.kc(close, 1.5)\n",
        "ta.vwma(close, 2.5)\n",
        "ta.alma(close, 2.5)\n",
    ] {
        assert_ir_parity(src, &t);
    }
}
