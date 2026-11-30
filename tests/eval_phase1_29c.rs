// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29c/29g — the Phase 1 residual: `input.session`, `input.symbol`,
//! `input.text_area`, `input.price`, `input.enum` (the 10th Phase 1 name),
//! `plot.linestyle_solid/dashed/dotted`, and the bare v6 `iff` / `string`
//! casts.
//!
//! PYNE references:
//! - `ast/evaluator/builtins/input.py` — `_handle_input_price`,
//!   `_handle_input_symbol`, `_handle_input_session`, `_handle_input_text_area`,
//!   `_handle_input_enum` and their `_KWARG_ORDER` tables.
//! - `ast/evaluator/builtins/plotting.py` — `PlotStyle.LINESTYLE_*` and the
//!   `_builtin_plot_linestyle_*` handlers.
//! - `ast/evaluator/builtins/numeric.py` — `_builtin_iff`, `_builtin_string`;
//!   `compiler/numba_builtins.py` — `pine_iff`, `pine_string`.
//!
//! Every check runs BOTH engines (interpreter and IR/VM) and asserts they
//! agree; error cases must carry a span.

use pyne::eval::{
    eval_bars, eval_bars_full, eval_script, eval_script_with_options, Bar, EvalOptions, Value,
};
use pyne::ir::{eval_bars_ir, eval_script_ir, eval_script_ir_with_options};
use pyne::parser::parse;
use pyne::sweep::InputScalar;

fn bars3() -> Vec<Bar> {
    // bar0 open 10 close 11 (close > open)
    // bar1 open 12 close 14 (close > open)
    // bar2 open 15 close 13 (close < open)
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(15.0, 16.0, 12.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

/// Both engines must agree on the value. `na != na` under `Value::eq`, so
/// compare kind-wise for na / NaN.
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

fn check_err(src: &str, needle: &str) {
    for (engine, script) in [("interp", src), ("ir", src)] {
        let script = parse(script).unwrap();
        let err = match engine {
            "interp" => eval_script(&script).unwrap_err(),
            _ => eval_script_ir(&script).unwrap_err(),
        };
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

fn run_bars(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars3()).unwrap()
}

fn run_bars_ir(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap();
    eval_bars_ir(&script, &bars3()).unwrap().values
}

fn check_bars(src: &str) -> Vec<Value> {
    let a = run_bars(src);
    let b = run_bars_ir(src);
    assert_eq!(a, b, "engine divergence for {src:?}");
    a
}

fn run_full(src: &str) -> pyne::eval::EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars3()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn s(text: &str) -> Value {
    Value::Str(std::rc::Rc::from(text))
}

// ─────────────────────────────────── input.session / symbol / text_area

#[test]
fn input_string_like_defaults_are_empty_strings() {
    assert_eq!(check("input.session()\n"), s(""));
    assert_eq!(check("input.symbol()\n"), s(""));
    assert_eq!(check("input.text_area()\n"), s(""));
    // A metadata-only call still yields the built-in default.
    assert_eq!(check("input.session(title='T')\n"), s(""));
    assert_eq!(check("input.symbol(title='T', tooltip='tip')\n"), s(""));
}

#[test]
fn input_string_like_positional_and_named_defval() {
    assert_eq!(check("input.session('0930-1600')\n"), s("0930-1600"));
    assert_eq!(
        check("input.session(defval='0900-1700', title='Trading Hours')\n"),
        s("0900-1700")
    );
    assert_eq!(check("input.symbol('AAPL')\n"), s("AAPL"));
    assert_eq!(
        check("input.symbol(defval='BTC/USD', title='Sym')\n"),
        s("BTC/USD")
    );
    assert_eq!(
        check("input.text_area('line1\\nline2')\n"),
        s("line1\nline2")
    );
    assert_eq!(
        check("input.text_area(defval='notes', title='Notes', group='G')\n"),
        s("notes")
    );
    // Positional wins over the same kwarg (PYNE `_merge_via_kwarg_order`).
    assert_eq!(check("input.session('a', defval='b')\n"), s("a"));
    // Unknown kwargs are dropped silently.
    assert_eq!(check("input.session(defval='x', bogus=1)\n"), s("x"));
}

#[test]
fn input_string_like_na_is_python_none_string() {
    assert_eq!(check("input.session(na)\n"), s("None"));
    assert_eq!(check("input.symbol(na)\n"), s("None"));
    assert_eq!(check("input.text_area(na)\n"), s("None"));
}

#[test]
fn input_string_like_coerces_non_strings_with_python_str() {
    assert_eq!(check("input.session(123)\n"), s("123"));
    assert_eq!(check("input.symbol(1.5)\n"), s("1.5"));
    assert_eq!(check("input.text_area(true)\n"), s("True"));
}

#[test]
fn input_string_like_honours_title_override() {
    let script = parse("input.session(defval='0900-1600', title='Sess')\n").unwrap();
    let mut opts = EvalOptions::default();
    opts.input_overrides.insert(
        "Sess".to_string(),
        InputScalar::Str("1000-1100".to_string()),
    );
    assert_eq!(
        eval_script_with_options(&script, &opts).unwrap(),
        s("1000-1100")
    );
    assert_eq!(
        eval_script_ir_with_options(&script, &opts).unwrap(),
        s("1000-1100")
    );
}

// ─────────────────────────────────────────────── input.price

#[test]
fn input_price_default_is_float_zero() {
    assert_eq!(check("input.price()\n"), Value::Float(0.0));
    assert_eq!(check("input.price(title='Entry')\n"), Value::Float(0.0));
}

#[test]
fn input_price_coerces_like_input_float() {
    // PYNE `_handle_input_price`: `float(defval)`, default 0.0.
    assert_eq!(check("input.price(100)\n"), Value::Float(100.0));
    assert_eq!(check("input.price(100.5)\n"), Value::Float(100.5));
    assert_eq!(check("input.price('101.25')\n"), Value::Float(101.25));
    assert_eq!(check("input.price(true)\n"), Value::Float(1.0));
    assert_eq!(
        check("input.price(defval=42.5, title='Entry Price')\n"),
        Value::Float(42.5)
    );
}

#[test]
fn input_price_metadata_never_clamps() {
    // minval/maxval/step are UI metadata in PYNE, never runtime clamps.
    assert_eq!(
        check("input.price(5.0, minval=10.0, maxval=20.0, step=0.5)\n"),
        Value::Float(5.0)
    );
    assert_eq!(
        check("input.price(defval=99.0, title='P', inline='i', group='g', confirm=true, active=false)\n"),
        Value::Float(99.0)
    );
}

#[test]
fn input_price_bad_defval_errors_with_span() {
    check_err("input.price(na)\n", "input.price");
    check_err("input.price('not-a-price')\n", "input.price");
}

#[test]
fn input_price_honours_title_override() {
    let script = parse("input.price(defval=1.0, title='Entry')\n").unwrap();
    let mut opts = EvalOptions::default();
    opts.input_overrides
        .insert("Entry".to_string(), InputScalar::Float(123.5));
    assert_eq!(
        eval_script_with_options(&script, &opts).unwrap(),
        Value::Float(123.5)
    );
    assert_eq!(
        eval_script_ir_with_options(&script, &opts).unwrap(),
        Value::Float(123.5)
    );
}

// ─────────────────────────────────────────────── input.enum (10th name)

#[test]
fn input_enum_returns_defval_unchanged() {
    // PYNE `_handle_input_enum`: the value is the defval, no coercion;
    // `options` is UI metadata. Default is the empty string.
    assert_eq!(check("input.enum()\n"), s(""));
    assert_eq!(check("input.enum('a')\n"), s("a"));
    assert_eq!(
        check("input.enum(defval='b', title='Mode', options=['a', 'b'])\n"),
        s("b")
    );
    assert_eq!(check("input.enum(1)\n"), Value::Int(1));
    assert!(matches!(check("input.enum(na)\n"), Value::Na));
}

// ─────────────────────────────────────── plot.linestyle_* constants

#[test]
fn plot_linestyle_constants_values() {
    assert_eq!(check("plot.linestyle_solid\n"), s("linestyle_solid"));
    assert_eq!(check("plot.linestyle_dashed\n"), s("linestyle_dashed"));
    assert_eq!(check("plot.linestyle_dotted\n"), s("linestyle_dotted"));
}

#[test]
fn plot_linestyle_constants_are_recorded_on_plot_and_hline() {
    // PYNE's interpreter reads a keyword-only `linestyle` for `plot` and the
    // normal `linestyle` slot for `hline`; the record keeps the value verbatim.
    let out = run_full("plot(close, linestyle=plot.linestyle_dashed)\n");
    let opts = &out.plots[0].options;
    assert!(
        opts.contains(&("linestyle".to_string(), s("linestyle_dashed"))),
        "plot options: {opts:?}"
    );

    let out = run_full("hline(100.0, linestyle=plot.linestyle_dotted)\n");
    let opts = &out.plots[0].options;
    assert!(
        opts.contains(&("linestyle".to_string(), s("linestyle_dotted"))),
        "hline options: {opts:?}"
    );

    // The same constants also work for the plain dash-style hline namespace.
    let out = run_full("hline(100.0, linestyle=hline.style_solid)\n");
    assert!(out.plots[0]
        .options
        .contains(&("linestyle".to_string(), s("solid"))));
}

#[test]
fn plot_linestyle_unknown_member_errors_with_span() {
    check_err(
        "plot.linestyle_wavy\n",
        "unknown member `plot.linestyle_wavy`",
    );
    // The error lists the supported constants (interpreter arm; the IR arm is
    // covered by `check_err` above).
    let script = parse("plot.linestyle_wavy\n").unwrap();
    let err = eval_script(&script).unwrap_err();
    assert!(err.message.contains("linestyle_solid"), "{err}");
    assert!(err.message.contains("linestyle_dashed"), "{err}");
    assert!(err.message.contains("linestyle_dotted"), "{err}");
}

// ─────────────────────────────────────────────── iff

#[test]
fn iff_selects_branch() {
    assert_eq!(check("iff(true, 1, 2)\n"), Value::Int(1));
    assert_eq!(check("iff(false, 1, 2)\n"), Value::Int(2));
    // Python truthiness on the condition (PYNE `if cond`).
    assert_eq!(check("iff(1, 'a', 'b')\n"), s("a"));
    assert_eq!(check("iff(0, 'a', 'b')\n"), s("b"));
    assert_eq!(check("iff('', 1, 2)\n"), Value::Int(2));
    assert_eq!(check("iff('x', 1, 2)\n"), Value::Int(1));
    // Branch type is preserved exactly.
    assert_eq!(check("iff(true, 1, 2.5)\n"), Value::Int(1));
    assert_eq!(check("iff(false, 1, 2.5)\n"), Value::Float(2.5));
}

#[test]
fn iff_na_condition_yields_na() {
    // PYNE compiler `pine_iff`: NaN condition -> na; interpreter: None -> None.
    assert!(matches!(check("iff(na, 1, 2)\n"), Value::Na));
}

#[test]
fn iff_series_condition_is_per_bar() {
    let vals = check_bars("iff(close > open, close, open)\n");
    assert_eq!(vals, vec![Value::Int(11), Value::Int(14), Value::Int(15)]);
}

#[test]
fn iff_arity_errors_with_span() {
    check_err("iff(true, 1)\n", "iff takes exactly 3");
    check_err("iff(true, 1, 2, 3)\n", "iff takes exactly 3");
}

#[test]
fn user_function_named_iff_wins_over_builtin() {
    // Uniform bare-name callee rule: a user `Function` binding wins.
    assert_eq!(
        check("iff(x, y, z) => x + y + z\niff(1, 2, 3)\n"),
        Value::Int(6)
    );
}

// ─────────────────────────────────────────────── string

#[test]
fn string_cast_pine_spellings() {
    // PYNE `_builtin_string` / `pine_string`: na -> "na", bools lowercase.
    assert_eq!(check("string(na)\n"), s("na"));
    assert_eq!(check("string(true)\n"), s("true"));
    assert_eq!(check("string(false)\n"), s("false"));
    assert_eq!(check("string('x')\n"), s("x"));
    assert_eq!(check("string(1)\n"), s("1"));
    assert_eq!(check("string(1.5)\n"), s("1.5"));
    assert_eq!(check("string(1.0)\n"), s("1.0"));
    assert_eq!(check("string(#ff0000)\n"), s("#ff0000"));
}

#[test]
fn string_cast_differs_from_str_tostring() {
    // `str.tostring` keeps Python's `str()` spelling; `string` is Pine v6.
    assert_eq!(check("str.tostring(true)\n"), s("True"));
    assert_eq!(check("string(true)\n"), s("true"));
    assert_eq!(check("str.tostring(na)\n"), s("NaN"));
    assert_eq!(check("string(na)\n"), s("na"));
}

#[test]
fn string_cast_reads_a_series_current_value() {
    let vals = check_bars("string(close)\n");
    assert_eq!(vals, vec![s("11.0"), s("14.0"), s("13.0")]);
}

#[test]
fn string_arity_errors_with_span() {
    check_err("string()\n", "string takes exactly 1");
    check_err("string(1, 2)\n", "string takes exactly 1");
}
