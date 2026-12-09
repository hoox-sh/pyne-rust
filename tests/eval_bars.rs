// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4g: the bar loop — OHLCV series, history, var/varip persistence.

use pyne::eval::{eval_bars, Bar, Value};
use pyne::parser::parse;

/// Na-safe string rendering for multi-bar assertions.
fn s(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Int(i) => format!("int:{i}"),
        Value::Float(f) => {
            let s = format!("{f}");
            if s.chars().any(|c| c == '.' || c == 'e' || c == 'E') {
                format!("float:{s}")
            } else {
                format!("float:{s}.0")
            }
        }
        Value::Bool(b) => format!("bool:{b}"),
        Value::Str(s) => format!("str:{s}"),
        Value::Series(sr) => format!("series({})", sr.current()),
        other => format!("{other:?}"),
    }
}

fn check(src: &str, expected: &[&str]) {
    let got: Vec<String> = run(src).iter().map(s).collect();
    let want: Vec<String> = expected.iter().map(|e| e.to_string()).collect();
    assert_eq!(got, want, "for {src:?}");
}

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

#[test]
fn ohlcv_are_series_with_current_values() {
    assert_eq!(
        run("close\n"),
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(13.0)]
    );
    assert_eq!(
        run("open\n"),
        vec![Value::Float(10.0), Value::Float(12.0), Value::Float(14.0)]
    );
    assert_eq!(
        run("high - low\n"),
        vec![Value::Float(3.0), Value::Float(4.0), Value::Float(3.0)]
    );
    assert_eq!(
        run("volume\n"),
        vec![
            Value::Float(1000.0),
            Value::Float(2000.0),
            Value::Float(3000.0)
        ]
    );
}

#[test]
fn time_and_bar_index_are_ints() {
    assert_eq!(
        run("time\n"),
        vec![Value::Int(1000), Value::Int(2000), Value::Int(3000)]
    );
    assert_eq!(
        run("bar_index\n"),
        vec![Value::Int(0), Value::Int(1), Value::Int(2)]
    );
}

#[test]
fn barstate_isfirst_islast() {
    assert_eq!(
        run("barstate.isfirst\n"),
        vec![Value::Bool(true), Value::Bool(false), Value::Bool(false)]
    );
    assert_eq!(
        run("barstate.islast\n"),
        vec![Value::Bool(false), Value::Bool(false), Value::Bool(true)]
    );
}

#[test]
fn barstate_all_flags_three_bars() {
    let expect = |v: &[bool]| v.iter().map(|b| Value::Bool(*b)).collect::<Vec<_>>();
    // Historical replay (PYNE host): isnew/ishistory/isconfirmed true on
    // every bar, isrealtime false, islastconfirmedhistory == islast.
    assert_eq!(run("barstate.isnew\n"), expect(&[true, true, true]));
    assert_eq!(run("barstate.ishistory\n"), expect(&[true, true, true]));
    assert_eq!(run("barstate.isconfirmed\n"), expect(&[true, true, true]));
    assert_eq!(run("barstate.isrealtime\n"), expect(&[false, false, false]));
    assert_eq!(
        run("barstate.islastconfirmedhistory\n"),
        expect(&[false, false, true])
    );
}

#[test]
fn barstate_single_bar_all_flags() {
    let script = parse(
        "[barstate.isfirst, barstate.islast, barstate.isnew, barstate.ishistory, barstate.isconfirmed, barstate.isrealtime, barstate.islastconfirmedhistory]\n",
    )
    .unwrap();
    let out = eval_bars(&script, &[Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1)]).unwrap();
    assert_eq!(
        out,
        vec![Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
            vec![
                Value::Bool(true),
                Value::Bool(true),
                Value::Bool(true),
                Value::Bool(true),
                Value::Bool(true),
                Value::Bool(false),
                Value::Bool(true),
            ]
        )))]
    );
}

#[test]
fn history_offsets_read_prior_bars() {
    check("close[1]\n", &["na", "float:11.0", "float:14.0"]);
    check("close[2]\n", &["na", "na", "float:11.0"]);
}

#[test]
fn history_offset_zero_is_current() {
    assert_eq!(run("close[0]\n"), run("close\n"));
}

#[test]
fn history_out_of_bounds_is_na() {
    check("close[10]\n", &["na", "na", "na"]);
}

#[test]
fn negative_history_is_na() {
    check("close[-1]\n", &["na", "na", "na"]);
}

#[test]
fn series_alias_retains_history() {
    check("c = close\nc[1]\n", &["na", "float:11.0", "float:14.0"]);
}

#[test]
fn series_arithmetic_yields_current_values() {
    assert_eq!(
        run("close + 1\n"),
        vec![Value::Float(12.0), Value::Float(15.0), Value::Float(14.0)]
    );
    assert_eq!(
        run("close * 2\n"),
        vec![Value::Float(22.0), Value::Float(28.0), Value::Float(26.0)]
    );
}

#[test]
fn series_in_math_builtins() {
    assert_eq!(
        run("math.abs(open - close)\n"),
        vec![Value::Float(1.0), Value::Float(2.0), Value::Float(1.0)]
    );
    assert_eq!(
        run("math.max(open, close)\n"),
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(14.0)]
    );
}

#[test]
fn series_in_condition() {
    assert_eq!(
        run("if close > 12\n    1\nelse\n    0\n"),
        vec![Value::Int(0), Value::Int(1), Value::Int(1)]
    );
}

#[test]
fn series_in_nested_loop_and_function() {
    // function reads history; call it per bar
    check(
        "f() => close[1]\nf()\n",
        &["na", "float:11.0", "float:14.0"],
    );
    // series value inside a nested loop
    check(
        "total = 0\nfor i = 1 to 2\n    total := total + close[i]\ntotal\n",
        &["na", "na", "float:25.0"], // bar 1: close[2] is na, so total propagates na
    );
}

#[test]
fn var_counter_across_bars() {
    assert_eq!(
        run("var x = 0\nx := x + 1\nx\n"),
        vec![Value::Int(1), Value::Int(2), Value::Int(3)]
    );
}

#[test]
fn var_initializes_once_even_with_bar_reference() {
    // `bar_index` on the init line must run only on bar 0
    assert_eq!(
        run("var x = bar_index\nx\n"),
        vec![Value::Int(0), Value::Int(0), Value::Int(0)]
    );
}

#[test]
fn var_initialized_with_series_expression() {
    assert_eq!(
        run("var x = close * 10\nx\n"),
        vec![
            Value::Float(110.0),
            Value::Float(110.0),
            Value::Float(110.0)
        ]
    );
}

#[test]
fn varip_persists_like_var_single_bar() {
    assert_eq!(
        run("varip y = 0\ny := y + 1\ny\n"),
        vec![Value::Int(1), Value::Int(2), Value::Int(3)]
    );
}

#[test]
fn var_inside_if_persists() {
    // init runs only when branch executes; persists afterwards
    assert_eq!(
        run("var x = 100\nif bar_index == 0\n    x := 1\nx\n"),
        vec![Value::Int(1), Value::Int(1), Value::Int(1)]
    );
}

#[test]
fn var_cumulative_sum() {
    assert_eq!(
        run("var total = 0\ntotal := total + close\ntotal\n"),
        vec![Value::Float(11.0), Value::Float(25.0), Value::Float(38.0)]
    );
}

#[test]
fn var_inside_function_persists_across_bars_and_calls() {
    // (a) once-per-bar call: persists across bars
    assert_eq!(
        run("f() =>
    var x = 0
    x := x + 1
    x
f()
"),
        vec![Value::Int(1), Value::Int(2), Value::Int(3)]
    );
    // (b) per-call-site state (PYNE reference semantics): each call site of
    // `f` gets its own `var x`, so three call sites in one bar each advance
    // their own counter. Verified against pynescript 0.7.6:
    // `sum = f() + f() + f()` plots 3, 6, 9, 12, …
    assert_eq!(
        run("f() =>
    var x = 0
    x := x + 1
    x
sum = f() + f() + f()
sum
"),
        vec![Value::Int(3), Value::Int(6), Value::Int(9)]
    );
}

#[test]
fn varip_inside_function_persists() {
    assert_eq!(
        run("f() =>
    varip y = 0
    y := y + 1
    y
f()
"),
        vec![Value::Int(1), Value::Int(2), Value::Int(3)]
    );
}

#[test]
fn function_local_vars_do_not_collide() {
    let src = "fa() =>
    var u = 0
    u := u + 1
    u
fb() =>
    var u = 100
    u := u + 10
    u
total = fa() + fb()
total
";
    assert_eq!(
        run(src),
        vec![Value::Int(111), Value::Int(122), Value::Int(133)]
    );
}

#[test]
fn var_array_persists_and_shares_reference() {
    let src = "var xs = array.new<float>()\narray.push(xs, close)\narray.size(xs)\n";
    assert_eq!(run(src), vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
}

#[test]
fn function_defining_per_bar_entities_do_not_leak() {
    // a fresh function definition per bar still works; names do not collide across bars
    assert_eq!(
        run("f(x) => x + 1\nf(close)\n"),
        vec![Value::Float(12.0), Value::Float(15.0), Value::Float(14.0)]
    );
}

#[test]
fn arrays_built_per_bar() {
    assert_eq!(
        run("x = array.from(open, close)\narray.get(x, 1)\n"),
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(13.0)]
    );
}

#[test]
fn na_series_propagates_through_arithmetic() {
    check("close[1] + 1\n", &["na", "float:12.0", "float:15.0"]);
    // nz() of a series is a series (Pine): unboxed to floats at the boundary
    check(
        "nz(close[1], 0)\n",
        &["float:0.0", "float:11.0", "float:14.0"],
    );
}

#[test]
fn comparison_against_history() {
    assert_eq!(
        run("if close > close[1]\n    1\nelse\n    0\n"),
        vec![Value::Int(0), Value::Int(1), Value::Int(0)]
    );
}

#[test]
fn tostring_series() {
    check(
        "str.tostring(close)\n",
        &["str:11.0", "str:14.0", "str:13.0"],
    );
}

#[test]
fn errors_carry_bar_index() {
    let err = run_err("x = 1\nif bar_index == 1\n    nope_undefined\nx\n");
    assert!(err.message.contains("bar 1:"), "{err}");
    assert!(err.message.contains("nope_undefined"), "{err}");
    let err0 = run_err("nope_undefined\n");
    assert!(err0.message.contains("bar 0:"), "{err0}");
}

#[test]
fn error_on_last_bar_reports_that_bar() {
    let err = run_err("if bar_index == 2\n    unknown_call()\n");
    assert!(err.message.contains("bar 2:"), "{err}");
}

#[test]
fn empty_bar_list_returns_no_values() {
    let script = parse("close\n").unwrap();
    let out = eval_bars(&script, &[]).unwrap();
    assert!(out.is_empty());
}

#[test]
fn scalar_subscript_errors() {
    // plain strings (like other non-series scalars) do not support subscripts
    let err = run_err("var x = 's'\nx[1]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
    let err = run_err("x = 'str'\nx[0]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
}

#[test]
fn series_preserved_across_statements() {
    // `c` (and its alias `d`) stay series, so history works on them
    check(
        "c = close\nd = c\nd[1]\n",
        &["na", "float:11.0", "float:14.0"],
    );
}
#[test]
fn multi_statement_bar_runs_all() {
    assert_eq!(
        run("a = close\nb = a * 2\nvar total = 0\ntotal := total + b\ntotal\n"),
        vec![Value::Float(22.0), Value::Float(50.0), Value::Float(76.0)]
    );
}

#[test]
fn casting_series_value_to_string_concat() {
    check(
        "'close=' + str.tostring(close)\n",
        &["str:close=11.0", "str:close=14.0", "str:close=13.0"],
    );
}

#[test]
fn high_low_open_exact() {
    assert_eq!(
        run("high - low\n"),
        vec![Value::Float(3.0), Value::Float(4.0), Value::Float(3.0)]
    );
    assert_eq!(
        run("open - close\n"),
        vec![Value::Float(-1.0), Value::Float(-2.0), Value::Float(1.0)]
    );
}

#[test]
fn time_comparison() {
    assert_eq!(
        run("time > 1500\n"),
        vec![Value::Bool(false), Value::Bool(true), Value::Bool(true)]
    );
}

#[test]
fn subscripted_alias_two_bars_back() {
    check("c = close\nc[2]\n", &["na", "na", "float:11.0"]);
}

#[test]
fn subscript_with_expression_index() {
    check("c = close\nc[1 + 1]\n", &["na", "na", "float:11.0"]);
}

#[test]
fn barstate_unknown_member_errors() {
    let err = run_err("barstate.isbogus\n");
    assert!(err.message.contains("barstate.isbogus"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn var_only_in_first_bar_gate() {
    // init ran once; later-bar reads see the persisted value even if the gate never re-opens
    assert_eq!(
        run("var x = 0\nif bar_index == 0\n    x := 41\nx\n"),
        vec![Value::Int(41), Value::Int(41), Value::Int(41)]
    );
}

#[test]
fn history_of_zero_is_zero_when_absent() {
    check("close[0]\n", &["float:11.0", "float:14.0", "float:13.0"]);
}
