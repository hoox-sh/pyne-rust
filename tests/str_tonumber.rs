// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 27a: `str.tonumber`, matching pynescript `builtins/strings.py`
//! (`_builtin_str_tonumber`):
//!
//! - `str.tonumber(source)` → float, or `na` when not parseable;
//! - `na` source → `na`;
//! - bool → `1.0`/`0.0`; int → float; float → itself except NaN → `na`;
//! - other non-strings stringify (Python `str()`; our `str_of_value`) and
//!   parse — `[1, 2]` (float fails) → `na`;
//! - the string is trimmed; empty → `na`;
//! - accepted formats: sign, fraction, exponent, `inf`/`infinity`/`nan`
//!   (case-insensitive), PEP 515 underscores between digits, Unicode Nd
//!   digits — everything `float()` accepts;
//! - invalid parse (`'abc'`, `'12a3'`, `'1,000'`, `'YYYY-MM'`) → `na`;
//! - wrong arity → spanned `EvalError`;
//! - named argument `source` binds through the shared mapper (both engines);
//! - divergence: Unicode Nd digits (e.g. Devanagari) parse in Python's
//!   `float()` but yield `na` here (std-only, no Unicode category tables);
//! - named call inside a function mirrors the 001 corpus shape
//!   (`str.tonumber(source=_token)`).
//!
//! Every `check`/`check_err` runs BOTH engines (interpreter and IR) and
//! asserts agreement; errors must carry a span.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

/// Both engines must agree on the value. `na != na` under `Value::eq`, so
/// compare kind-wise for the na case; NaN floats likewise need a bitwise
/// compare.
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    match (&a, &b) {
        (Value::Na, Value::Na) => {}
        (Value::Float(x), Value::Float(y)) if x.is_nan() && y.is_nan() => {}
        _ => assert_eq!(a, b, "engine divergence for {src:?}"),
    }
    a
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

fn run_err_ir(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_err()
}

/// Both engines must reject with an error whose message contains `needle`;
/// spans must be present.
fn check_err(src: &str, needle: &str) {
    for (engine, err) in [("interp", run_err(src)), ("ir", run_err_ir(src))] {
        assert!(
            err.message.contains(needle),
            "{engine}: expected {needle:?} in {err} for {src:?}"
        );
        assert!(
            err.span.is_some(),
            "{engine}: error must carry a span for {src:?}"
        );
    }
}

fn assert_float(v: Value, expected: f64) {
    match v {
        Value::Float(f) => assert_eq!(f, expected, "expected {expected}, got {f}"),
        other => panic!("expected Float({expected}), got {other:?}"),
    }
}

fn assert_na(v: Value) {
    assert!(matches!(v, Value::Na), "expected na, got {v:?}");
}

fn assert_nan(v: &Value) {
    match v {
        Value::Float(f) => assert!(f.is_nan(), "expected NaN, got {f}"),
        other => panic!("expected NaN float, got {other:?}"),
    }
}

// ───────────────────── integers, signs, whitespace

#[test]
fn tonumber_plain_integer() {
    assert_float(check("str.tonumber('42')\n"), 42.0);
}

#[test]
fn tonumber_negative_integer() {
    assert_float(check("str.tonumber('-17')\n"), -17.0);
}

#[test]
fn tonumber_plus_sign() {
    assert_float(check("str.tonumber('+42')\n"), 42.0);
}

#[test]
fn tonumber_whitespace_padded() {
    assert_float(check("str.tonumber('  42  ')\n"), 42.0);
}

#[test]
fn tonumber_tab_padded() {
    // A raw tab inside the Pine string literal.
    assert_float(check("str.tonumber('\t1.5')\n"), 1.5);
}

#[test]
fn tonumber_large_integer_fits_f64() {
    // In-range ints round-trip exactly.
    assert_float(
        check("str.tonumber('9007199254740991')\n"),
        9007199254740991.0,
    );
}

// ───────────────────── floats, fractions, exponent

#[test]
fn tonumber_decimal() {
    assert_float(check("str.tonumber('3.25')\n"), 3.25);
    assert_float(check("str.tonumber('-3.25')\n"), -3.25);
    assert_float(check("str.tonumber('+2.5')\n"), 2.5);
}

#[test]
fn tonumber_leading_dot() {
    assert_float(check("str.tonumber('.5')\n"), 0.5);
}

#[test]
fn tonumber_trailing_dot() {
    assert_float(check("str.tonumber('5.')\n"), 5.0);
}

#[test]
fn tonumber_scientific() {
    assert_float(check("str.tonumber('1e3')\n"), 1000.0);
    assert_float(check("str.tonumber('1E-3')\n"), 0.001);
    assert_float(check("str.tonumber('1.5e2')\n"), 150.0);
    assert_float(check("str.tonumber('+2e+2')\n"), 200.0);
    assert_float(check("str.tonumber('-1.5e-1')\n"), -0.15);
}

#[test]
fn tonumber_exponent_overflow_is_inf() {
    // Python float() overflow → inf (not an error).
    assert_float(check("str.tonumber('1e1000')\n"), f64::INFINITY);
}

#[test]
fn tonumber_underscores_between_digits() {
    // PEP 515: allowed in mantissa and exponent.
    assert_float(check("str.tonumber('1_000')\n"), 1000.0);
    assert_float(check("str.tonumber('1_000.5')\n"), 1000.5);
    assert_float(check("str.tonumber('1_0e1_0')\n"), 100_000_000_000.0);
    assert_float(check("str.tonumber('+1_000')\n"), 1000.0);
}

#[test]
fn tonumber_underscore_misplaced_is_na() {
    assert_na(check("str.tonumber('1__000')\n"));
    assert_na(check("str.tonumber('_100')\n"));
    assert_na(check("str.tonumber('100_')\n"));
    assert_na(check("str.tonumber('1_.5')\n"));
    assert_na(check("str.tonumber('._5')\n"));
    assert_na(check("str.tonumber('1e_5')\n"));
    assert_na(check("str.tonumber('1e+_5')\n"));
}

#[test]
fn tonumber_unicode_digits_are_na() {
    // Documented divergence: Python's float() accepts Unicode Nd digits
    // ('१२३' → 123.0); this engine parses ASCII digits only (std has no
    // Unicode category tables and the crate is std-only), so these yield
    // na. Everything else about the numeric grammar matches.
    assert_na(check("str.tonumber('१२३')\n"));
    assert_na(check("str.tonumber('１２３.５')\n"));
}

#[test]
fn tonumber_inf_and_nan() {
    assert_float(check("str.tonumber('inf')\n"), f64::INFINITY);
    assert_float(check("str.tonumber('-inf')\n"), f64::NEG_INFINITY);
    assert_float(check("str.tonumber('Infinity')\n"), f64::INFINITY);
    assert_float(check("str.tonumber('+INF')\n"), f64::INFINITY);
    // 'nan' parses (Python float('nan') → nan), matching the SoT; the
    // result is a NaN float, which this engine treats as na for
    // `na(...)`/`nz` purposes.
    assert_nan(&check("str.tonumber('nan')\n"));
    assert_nan(&check("str.tonumber('NaN')\n"));
}

// ───────────────────── invalid parses → na

#[test]
fn tonumber_empty_and_whitespace_only() {
    assert_na(check("str.tonumber('')\n"));
    assert_na(check("str.tonumber('   ')\n"));
    assert_na(check("str.tonumber('\\t\\n')\n"));
}

#[test]
fn tonumber_invalid_strings() {
    assert_na(check("str.tonumber('abc')\n"));
    assert_na(check("str.tonumber('12a3')\n"));
    assert_na(check("str.tonumber('1,000')\n"));
    assert_na(check("str.tonumber('YYYY-MM')\n"));
    assert_na(check("str.tonumber('1.2.3')\n"));
    assert_na(check("str.tonumber('++1')\n"));
    assert_na(check("str.tonumber('--1')\n"));
    assert_na(check("str.tonumber('+')\n"));
    assert_na(check("str.tonumber('-')\n"));
    assert_na(check("str.tonumber('.')\n"));
    assert_na(check("str.tonumber('e5')\n"));
    assert_na(check("str.tonumber('0x10')\n"));
    assert_na(check("str.tonumber('1 000')\n"));
}

// ───────────────────── na source

#[test]
fn tonumber_na_source() {
    assert_na(check("str.tonumber(na)\n"));
}

// ───────────────────── non-string coercion (PYNE soft path)

#[test]
fn tonumber_bool_coerces() {
    assert_float(check("str.tonumber(true)\n"), 1.0);
    assert_float(check("str.tonumber(false)\n"), 0.0);
}

#[test]
fn tonumber_int_coerces() {
    assert_float(check("str.tonumber(7)\n"), 7.0);
    assert_float(check("str.tonumber(-7)\n"), -7.0);
    assert_float(check("str.tonumber(0)\n"), 0.0);
}

#[test]
fn tonumber_float_passthrough() {
    assert_float(check("str.tonumber(2.5)\n"), 2.5);
    assert_float(check("str.tonumber(-0.25)\n"), -0.25);
    assert_float(check("str.tonumber(1e1000)\n"), f64::INFINITY);
}

#[test]
fn tonumber_nan_float_is_na() {
    // PYNE: isinstance(value, float) and value != value → na.
    // `0.0 / 0.0` yields a NaN float in this engine (not `na`).
    assert_na(check("nan_f = 0.0 / 0.0\nstr.tonumber(nan_f)\n"));
}

#[test]
fn tonumber_color_is_na() {
    assert_na(check("str.tonumber(#ff0000)\n"));
}

#[test]
fn tonumber_array_is_na() {
    // Python str([1, 2]) never parses as a float.
    assert_na(check("str.tonumber([1, 2])\n"));
}

// ───────────────────── named arguments

#[test]
fn tonumber_named_source() {
    assert_float(check("str.tonumber(source='42')\n"), 42.0);
}

#[test]
fn tonumber_named_na() {
    assert_na(check("str.tonumber(source=na)\n"));
}

#[test]
fn tonumber_named_collides_with_positional() {
    check_err(
        "str.tonumber('1', source='2')\n",
        "already supplied positionally",
    );
}

#[test]
fn tonumber_named_unknown_name() {
    check_err(
        "str.tonumber(source='1', bogus='2')\n",
        "unknown named argument `bogus`",
    );
}

#[test]
fn tonumber_named_unknown_name_alone_reports_missing_required() {
    // The required-parameter check runs before the unknown-name check, so
    // a lone unknown name surfaces as the missing required argument.
    check_err(
        "str.tonumber(source_text='42')\n",
        "missing required argument `source`",
    );
}

#[test]
fn tonumber_named_missing_required() {
    check_err("str.tonumber()\n", "exactly 1");
}

// ───────────────────── 001-style usage

#[test]
fn tonumber_001_style_named_call_inside_function() {
    // The shape used by 001 (MathComplexEvaluate): a function parameter
    // passed by name to str.tonumber, na-checked afterwards.
    let src = "f(_token) => na(str.tonumber(source=_token)) ? -1.0 : str.tonumber(source=_token)\n\
         f('123.5')\n";
    assert_float(check(src), 123.5);
    assert_float(check(&src.replace("'123.5'", "'YYYY-MM'")), -1.0);
}

// ───────────────────── arity errors carry spans

#[test]
fn tonumber_wrong_arity_is_an_error_with_span() {
    check_err("str.tonumber()\n", "exactly 1");
    check_err("str.tonumber('1', '2')\n", "exactly 1");
}

#[test]
fn tonumber_arity_error_both_engines() {
    // Explicit both-engine coverage of the error path (check_err already
    // runs both; this pins the message shape).
    for engine_err in [run_err("str.tonumber()\n"), run_err_ir("str.tonumber()\n")] {
        assert!(engine_err.message.contains("str.tonumber"));
        assert!(engine_err.message.contains("exactly 1"));
    }
}
