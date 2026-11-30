// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 28a: `math.sin` / `math.cos` and inverse trig `math.atan` /
//! `math.asin` / `math.acos` (SoT `pynescript/ast/evaluator/builtins/numeric.py`,
//! the `_math_unary` entries), both engines (interpreter + IR). `sin`/`cos`
//! ride along: the 001 dependency chain (MathComplexCore, MathComplexOperator)
//! calls them.
//!
//! Semantics pinned here (PYNE `numeric.py`):
//! - `math.asin` / `math.acos` outside `[-1, 1]` raise `ValueError` in
//!   Python → `na` here (every domain error in this engine maps to `na`;
//!   Rust's f64 `asin`/`acos` return NaN and `one_num` maps NaN → `na`).
//! - `math.atan` is total: `±∞ → ±π/2`.
//! - `na` propagates; series arguments read the current bar (na slots are
//!   NaN → `na` out); ints/bools/numeric strings coerce; anything else
//!   errors with a span (engine convention).
//! - Arity exactly 1; violations raise `EvalError` with a span.
//!
//! Golden rows for all nine cases live in tests/golden/eval/builtins.tsv
//! (PYNE-generated, `builtin_golden.py --write`); this file pins the
//! unit-level behavior, both engines, and the 001-style usage.

use pyne::eval::{eval_bars, eval_script, Bar, EvalError, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn both(src: &str) -> (Value, Value) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_script(&script).unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let ir = eval_script_ir(&script).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    (interp, ir)
}

fn both_err(src: &str) -> (EvalError, EvalError) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_script(&script).expect_err("interp should fail");
    let ir = eval_script_ir(&script).expect_err("ir should fail");
    (interp, ir)
}

/// Assert both engines produce the same float (within 1 ulp-ish epsilon)
/// or both produce `na`.
fn both_near(src: &str, expected: f64) {
    let (a, b) = both(src);
    for (engine, v) in [("interp", &a), ("ir", &b)] {
        match v {
            Value::Float(f) => assert!(
                (f - expected).abs() < 1e-12,
                "{engine} diverged for {src:?}: got {f}, want {expected}"
            ),
            other => panic!("{engine} expected Float({expected}) for {src:?}, got {other:?}"),
        }
    }
}

fn assert_na_both(src: &str) {
    let (a, b) = both(src);
    assert!(
        matches!(a, Value::Na),
        "interp expected na for {src:?}, got {a:?}"
    );
    assert!(
        matches!(b, Value::Na),
        "ir expected na for {src:?}, got {b:?}"
    );
}

// ───────────────────────────── atan ─────────────────────────────

#[test]
fn atan_known_values() {
    both_near("math.atan(0)", 0.0);
    both_near("math.atan(1)", std::f64::consts::FRAC_PI_4);
    both_near("math.atan(-1)", -std::f64::consts::FRAC_PI_4);
    both_near("math.atan(0.5)", 0.4636476090008061);
    both_near("math.atan(-0.5)", -0.4636476090008061);
    both_near("math.atan(1000)", 1000.0_f64.atan());
}

#[test]
fn atan_coerces_int_bool_and_numeric_string() {
    both_near("math.atan(1)", std::f64::consts::FRAC_PI_4);
    both_near("math.atan(true)", std::f64::consts::FRAC_PI_4);
    both_near("math.atan(false)", 0.0);
    both_near("math.atan('1')", std::f64::consts::FRAC_PI_4);
}

// ─────────────────────── sin / cos (28a) ───────────────────────

#[test]
fn sin_cos_known_values() {
    let pi = std::f64::consts::PI;
    both_near("math.sin(0)", 0.0);
    both_near("math.sin(1)", 1.0_f64.sin());
    both_near("math.sin(-1)", (-1.0_f64).sin());
    both_near("math.sin(3.141592653589793)", pi.sin());
    both_near("math.cos(0)", 1.0);
    both_near("math.cos(1)", 1.0_f64.cos());
    both_near("math.cos(-1)", (-1.0_f64).cos());
    both_near("math.cos(3.141592653589793)", pi.cos());
}

#[test]
fn sin_cos_coerce_int_bool_and_numeric_string() {
    both_near("math.sin(true)", 1.0_f64.sin());
    both_near("math.cos(false)", 1.0);
    both_near("math.sin('1')", 1.0_f64.sin());
    both_near("math.cos('1')", 1.0_f64.cos());
}

#[test]
fn sin_cos_na_propagates() {
    assert_na_both("math.sin(na)");
    assert_na_both("math.cos(na)");
    assert_na_both("math.sin(float('nan'))");
    assert_na_both("math.cos(float('nan'))");
}

#[test]
fn sin_cos_arity_errors_have_spans() {
    for (src, name) in [
        ("math.sin()\n", "math.sin"),
        ("math.sin(1, 2)\n", "math.sin"),
        ("math.cos()\n", "math.cos"),
        ("math.cos(1, 2)\n", "math.cos"),
    ] {
        let (interp, ir) = both_err(src);
        for (engine, err) in [("interp", interp), ("ir", ir)] {
            assert!(err.message.contains(name), "{engine} {src:?}: {err}");
            assert!(err.span.is_some(), "{engine} {src:?}: missing span");
        }
    }
}

#[test]
fn sin_cos_series_args_read_current_bar() {
    // close = [10, 20, 15]
    assert_bars_near(
        "math.sin(close / 10)\n",
        &[1.0_f64.sin(), 2.0_f64.sin(), 1.5_f64.sin()],
    );
    assert_bars_near(
        "math.cos(close / 10)\n",
        &[1.0_f64.cos(), 2.0_f64.cos(), 1.5_f64.cos()],
    );
}

// ───────────────────────────── asin ─────────────────────────────

#[test]
fn asin_known_values() {
    both_near("math.asin(0)", 0.0);
    both_near("math.asin(1)", std::f64::consts::FRAC_PI_2);
    both_near("math.asin(-1)", -std::f64::consts::FRAC_PI_2);
    both_near("math.asin(0.5)", std::f64::consts::FRAC_PI_6);
    both_near("math.asin(-0.5)", -std::f64::consts::FRAC_PI_6);
}

#[test]
fn asin_out_of_domain_is_na() {
    assert_na_both("math.asin(2)");
    assert_na_both("math.asin(-2)");
    assert_na_both("math.asin(1.0000001)");
    assert_na_both("math.asin(-1.0000001)");
    // boundary values are in domain
    both_near("math.asin(1)", std::f64::consts::FRAC_PI_2);
    both_near("math.asin(-1)", -std::f64::consts::FRAC_PI_2);
}

// ───────────────────────────── acos ─────────────────────────────

#[test]
fn acos_known_values() {
    both_near("math.acos(1)", 0.0);
    both_near("math.acos(0)", std::f64::consts::FRAC_PI_2);
    both_near("math.acos(-1)", std::f64::consts::PI);
    both_near("math.acos(0.5)", std::f64::consts::FRAC_PI_3);
    both_near("math.acos(-0.5)", 2.0 * std::f64::consts::FRAC_PI_3);
}

#[test]
fn acos_out_of_domain_is_na() {
    assert_na_both("math.acos(2)");
    assert_na_both("math.acos(-2)");
    assert_na_both("math.acos(1.0000001)");
    assert_na_both("math.acos(-1.0000001)");
    // boundary values are in domain
    both_near("math.acos(1)", 0.0);
    both_near("math.acos(-1)", std::f64::consts::PI);
}

// ───────────────────────────── na / errors ─────────────────────────────

#[test]
fn inverse_trig_na_propagates() {
    assert_na_both("math.atan(na)");
    assert_na_both("math.asin(na)");
    assert_na_both("math.acos(na)");
    // float NaN is na downstream too
    assert_na_both("math.atan(float('nan'))");
    assert_na_both("math.asin(float('nan'))");
    assert_na_both("math.acos(float('nan'))");
}

#[test]
fn inverse_trig_arity_errors_have_spans() {
    for (src, name) in [
        ("math.atan()\n", "math.atan"),
        ("math.atan(1, 2)\n", "math.atan"),
        ("math.asin()\n", "math.asin"),
        ("math.asin(1, 2)\n", "math.asin"),
        ("math.acos()\n", "math.acos"),
        ("math.acos(1, 2)\n", "math.acos"),
    ] {
        let (interp, ir) = both_err(src);
        for (engine, err) in [("interp", interp), ("ir", ir)] {
            assert!(err.message.contains(name), "{engine} {src:?}: {err}");
            assert!(err.message.contains("exactly 1"), "{engine} {src:?}: {err}");
            assert!(err.span.is_some(), "{engine} {src:?}: missing span");
        }
    }
}

#[test]
fn inverse_trig_type_errors_have_spans() {
    for src in [
        "math.atan('abc')\n",
        "math.asin([1])\n",
        "math.acos(color.red)\n",
    ] {
        let (interp, ir) = both_err(src);
        for (engine, err) in [("interp", interp), ("ir", ir)] {
            assert!(err.message.contains("number"), "{engine} {src:?}: {err}");
            assert!(err.span.is_some(), "{engine} {src:?}: missing span");
        }
    }
}

// ───────────────────── series args read current bar ─────────────────────

fn bars() -> Vec<Bar> {
    [10.0, 20.0, 15.0]
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            Bar::new(
                c,
                c + 1.0,
                c - 1.0,
                c,
                1000.0 + i as f64,
                1000 * (i as i64 + 1),
            )
        })
        .collect()
}

fn run_bars(src: &str) -> (Vec<Value>, Vec<Value>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("interp bars failed: {e}"));
    let ir = eval_bars_ir(&script, &bars())
        .unwrap_or_else(|e| panic!("ir bars failed: {e}"))
        .values;
    (interp, ir)
}

fn assert_bars_near(src: &str, expected: &[f64]) {
    let (interp, ir) = run_bars(src);
    assert_eq!(interp.len(), expected.len(), "interp bar count for {src:?}");
    assert_eq!(ir.len(), expected.len(), "ir bar count for {src:?}");
    for (i, (want, (a, b))) in expected
        .iter()
        .zip(interp.iter().zip(ir.iter()))
        .enumerate()
    {
        for (engine, v) in [("interp", a), ("ir", b)] {
            match v {
                Value::Float(f) => assert!(
                    (f - want).abs() < 1e-12,
                    "{engine} bar {i} for {src:?}: got {f}, want {want}"
                ),
                other => panic!("{engine} bar {i} for {src:?}: expected float, got {other:?}"),
            }
        }
    }
}

#[test]
fn inverse_trig_series_args_read_current_bar() {
    // close = [10, 20, 15]; close / 20 = [0.5, 1.0, 0.75]
    assert_bars_near(
        "math.atan(close / 20)\n",
        &[
            0.4636476090008061,
            std::f64::consts::FRAC_PI_4,
            0.6435011087932844,
        ],
    );
    assert_bars_near(
        "math.asin(close / 20)\n",
        &[
            std::f64::consts::FRAC_PI_6,
            std::f64::consts::FRAC_PI_2,
            0.848062078981481,
        ],
    );
    assert_bars_near(
        "math.acos(close / 20)\n",
        &[std::f64::consts::FRAC_PI_3, 0.0, 0.7227342478134157],
    );
}

#[test]
fn inverse_trig_series_out_of_domain_yields_na_bars() {
    // close / 10 = [1.0, 2.0, 1.5] — only bar 0 is in asin's domain.
    let (interp, ir) = run_bars("math.asin(close / 10)\n");
    for (engine, values) in [("interp", &interp), ("ir", &ir)] {
        assert!(
            matches!(values[0], Value::Float(f) if (f - std::f64::consts::FRAC_PI_2).abs() < 1e-12),
            "{engine} bar 0: {:?}",
            values[0]
        );
        assert!(
            matches!(values[1], Value::Na),
            "{engine} bar 1: {:?}",
            values[1]
        );
        assert!(
            matches!(values[2], Value::Na),
            "{engine} bar 2: {:?}",
            values[2]
        );
    }
}

#[test]
fn inverse_trig_tracked_scalar_series() {
    // Tracked scalar binding (x[1]-style history) feeds the current slot.
    let (interp, ir) = run_bars("x = close / 20\nmath.atan(x)\n");
    for (engine, values) in [("interp", &interp), ("ir", &ir)] {
        let want = [
            0.4636476090008061,
            std::f64::consts::FRAC_PI_4,
            0.6435011087932844,
        ];
        for (i, (v, want)) in values.iter().zip(want).enumerate() {
            match v {
                Value::Float(f) => assert!(
                    (f - want).abs() < 1e-12,
                    "{engine} bar {i}: got {f}, want {want}"
                ),
                other => panic!("{engine} bar {i}: expected float, got {other:?}"),
            }
        }
    }
}

// ───────────────────────── 001-style usage ─────────────────────────

#[test]
fn math_complex_extension_get_phase_shape() {
    // The exact MathComplexExtension `get_phase` shape from 001
    // (RicardoSantos/MathComplexExtension/2): phase of a complex number
    // from |im| / |re| via math.atan.
    let src = "get_phase(re, im) => math.atan(math.abs(im) / math.abs(re))\nget_phase(3.0, 4.0)\n";
    let (a, b) = both(src);
    let want = 4.0_f64.atan2(3.0);
    for (engine, v) in [("interp", &a), ("ir", &b)] {
        match v {
            Value::Float(f) => assert!((f - want).abs() < 1e-12, "{engine}: got {f}, want {want}"),
            other => panic!("{engine}: expected float, got {other:?}"),
        }
    }
}
