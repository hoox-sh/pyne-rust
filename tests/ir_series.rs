// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5g: IR bar loop + series + ta.* + plot/request — interpreter parity.
//!
//! Every battery case runs the same script through `eval_bars_full` (the
//! interpreter) and `eval_bars_ir` and compares full outputs: per-bar values,
//! plot records, library/export registrations, error messages, and spans.
//! Spans match exactly (both backends lower the same parse tree).

use pyne::eval::{eval_bars_full, Bar, EvalError, EvalOutput, Value};
use pyne::parser::parse;

fn bars3() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn bars8() -> Vec<Bar> {
    [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn run_both(
    src: &str,
    bars: &[Bar],
) -> (Result<EvalOutput, EvalError>, Result<EvalOutput, EvalError>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, bars);
    let ir = pyne::ir::eval_bars_ir(&script, bars);
    (interp, ir)
}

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

fn assert_parity(src: &str, bars: &[Bar]) {
    let (interp, ir) = run_both(src, bars);
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "{src:?}"),
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

fn assert_err(src: &str, bars: &[Bar], needle: &str) {
    let (interp, ir) = run_both(src, bars);
    match (&interp, &ir) {
        (Err(a), Err(b)) => {
            assert!(a.message.contains(needle), "interp message: {a}");
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("{src:?}: expected both to error, interp={interp:?} ir={ir:?}"),
    }
}

fn battery(cases: &[(&str, &[Bar])]) {
    for (n, (src, bars)) in cases.iter().enumerate() {
        assert_parity(src, bars);
        eprintln!("case {n} ok: {}", src.replace('\n', " | "));
    }
}

// ──────────────────────────── OHLCV / bar state

#[test]
fn ohlcv_values_match() {
    let t = bars3();
    battery(&[
        ("close\n", &t),
        ("open\n", &t),
        ("high\n", &t),
        ("low\n", &t),
        ("volume\n", &t),
        ("high - low\n", &t),
        ("open - close\n", &t),
        ("time\n", &t),
        ("bar_index\n", &t),
        ("barstate.isfirst\n", &t),
        ("barstate.islast\n", &t),
        ("barstate.isnew\n", &t),
        ("barstate.ishistory\n", &t),
        ("barstate.isconfirmed\n", &t),
        ("barstate.isrealtime\n", &t),
        ("barstate.islastconfirmedhistory\n", &t),
        ("barstate.isfirst + barstate.islast\n", &t),
        (
            "barstate.isnew + barstate.isconfirmed + barstate.islastconfirmedhistory\n",
            &t,
        ),
    ]);
}

#[test]
fn bar_state_single_bar() {
    let one = [Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1)];
    assert_parity(
        "[barstate.isfirst, barstate.islast, barstate.isnew, barstate.ishistory, barstate.isconfirmed, barstate.isrealtime, barstate.islastconfirmedhistory]\n",
        &one,
    );
}

#[test]
fn empty_bars_produce_no_values() {
    let (i, i2) = run_both("close\n", &[]);
    assert!(i.unwrap().values.is_empty());
    assert!(i2.unwrap().values.is_empty());
}

// ──────────────────────────── history / subscript

#[test]
fn history_reads() {
    let t = bars3();
    battery(&[
        ("close[1]\n", &t),
        ("close[0]\n", &t),
        ("close[2]\n", &t),
        ("close[10]\n", &t),
        ("close[-1]\n", &t),
        ("close - close[1]\n", &t),
        ("c = close\nc[1]\n", &t),
        ("c = close\nc[2]\n", &t),
        ("c = close\nc[1 + 1]\n", &t),
        ("c = close\nd = c\nd[1]\n", &t),
        ("y = close * 2\ny[1]\n", &t),
        ("ta.sma(close, 2)[1]\n", &t),
    ]);
}

// ──────────────────────────── var / varip

#[test]
fn var_persistence_matches() {
    let t = bars3();
    battery(&[
        ("var x = 0\nx := x + 1\nx\n", &t),
        ("var x = bar_index\nx\n", &t),
        ("var x = close * 10\nx\n", &t),
        ("var x = 100\nif bar_index == 0\n    x := 1\nx\n", &t),
        ("var total = 0\ntotal := total + close\ntotal\n", &t),
        ("varip y = 0\ny := y + 1\ny\n", &t),
        ("var varip_mix = 0\nvarip varip_mix2 = 0\nvarip_mix := varip_mix + 1\nvarip_mix2 := varip_mix2 + 10\nvarip_mix2\n", &t),
        ("var xs = array.new<float>()\narray.push(xs, close)\narray.size(xs)\n", &t),
    ]);
}

#[test]
fn var_inside_function_matches() {
    let t = bars3();
    battery(&[
        ("f() =>\n    var x = 0\n    x := x + 1\n    x\nf()\n", &t),
        (
            "f() =>\n    var x = 0\n    x := x + 1\n    x\nsum = f() + f() + f()\nsum\n",
            &t,
        ),
        (
            "fa() =>\n    var u = 0\n    u := u + 1\n    u\nfb() =>\n    var u = 100\n    u := u + 10\n    u\ntotal = fa() + fb()\ntotal\n",
            &t,
        ),
        ("f() =>\n    varip y = 0\n    y := y + 1\n    y\nf()\n", &t),
    ]);
}

// ──────────────────────────── series vs scalar context

#[test]
fn series_arithmetic_and_bools() {
    let t = bars3();
    battery(&[
        ("close + 1\n", &t),
        ("close * 2\n", &t),
        ("math.abs(open - close)\n", &t),
        ("close > 12\n", &t),
        ("close > 12 and close < 100\n", &t),
        ("close > 12 or close < 10\n", &t),
        ("close[1] > 12 and close > 10\n", &t),
        ("if close > 12\n    1\nelse\n    0\n", &t),
        ("if close > 12 and close < 100\n    1\nelse\n    0\n", &t),
        (
            "if (close > 12 and close < 100) or close > 100\n    100\nelse\n    200\n",
            &t,
        ),
        ("x = close * 2\ny = x[1]\ny\n", &t),
        ("1 + 2\n", &t),
        ("x = 1 + 2\nx[1]\n", &t),
    ]);
}

#[test]
fn var_snapshot_has_history() {
    // slice 13a: `var` float bindings carry bar history in both engines;
    // the interpreter is the oracle (see the 13a parity tests).
    assert_parity("var x = close * 2\nx[1]\n", &bars3());
}

// ──────────────────────────── ta.* parity (8-bar fixture)

#[test]
fn ta_core_parity() {
    let t = bars8();
    battery(&[
        ("ta.sma(close, 3)\n", &t),
        ("ta.sma(close, 2)\n", &t),
        ("ta.sma(7, 3)\n", &t),
        ("ta.ema(close, 3)\n", &t),
        ("ta.rma(close, 3)\n", &t),
        ("ta.stdev(close, 3)\n", &t),
        ("ta.stdev(close, 3, false)\n", &t),
        ("ta.stdev.p(close, 3)\n", &t),
        ("ta.highest(close, 3)\n", &t),
        ("ta.lowest(close, 3)\n", &t),
        ("ta.change(close)\n", &t),
        ("ta.mom(close, 3)\n", &t),
        ("ta.crossover(close, 25.0)\n", &t),
        ("ta.crossunder(close, 25.0)\n", &t),
        ("ta.cross(close, 25.0)\n", &t),
        ("ta.crossover(ta.sma(close, 2), ta.sma(close, 4))\n", &t),
        ("ta.barssince(close > 30.0)\n", &t),
        ("ta.barssince(close > 1000.0)\n", &t),
        ("ta.valuewhen(close > 30.0, close, 0)\n", &t),
        ("ta.valuewhen(close > 30.0, close, 1)\n", &t),
        ("ta.rising(close, 2)\n", &t),
        ("ta.falling(close, 2)\n", &t),
        ("ta.tr()\n", &t),
        ("ta.atr(3)\n", &t),
        ("ta.rsi(close, 3)\n", &t),
        ("ta.rsi(close, 14)\n", &t),
    ]);
}

#[test]
fn ta_extra_parity() {
    let t = bars8();
    battery(&[
        ("ta.bb(close, 5, 2)\n", &t),
        ("ta.bbw(close, 5, 2)\n", &t),
        ("ta.macd(close, 12, 26, 9)\n", &t),
        ("ta.highestbars(close, 3)\n", &t),
        ("ta.lowestbars(close, 3)\n", &t),
        ("ta.wma(close, 3)\n", &t),
        ("ta.highestbars(high, 2)\n", &t),
        ("ta.lowestbars(low, 2)\n", &t),
        ("ta.stoch(3)\n", &t),
        ("ta.stoch(2, 5)\n", &t),
        ("ta.stoch(close, high, low, 3)\n", &t),
        ("ta.dmi(2, 2)\n", &t),
        ("[p, m, a] = ta.dmi(2, 2)\np + m + a\n", &t),
        ("ta.supertrend(1.5, 3)\n", &t),
        ("[s, d] = ta.supertrend(1.5, 3)\ns + d\n", &t),
        ("ta.kc(close, 3, 1.5)\n", &t),
        ("[m, u, l] = ta.kc(close, 3, 1.5)\nu - l\n", &t),
        ("ta.kcw(close, 3, 1.5)\n", &t),
        ("ta.linreg(close, 3)\n", &t),
        ("ta.linreg(close, 3, 2)\n", &t),
        ("ta.vwma(close, 3)\n", &t),
        ("ta.vwma(3)\n", &t),
        ("ta.vwma(close, volume, 3)\n", &t),
        ("ta.alma(close, 4)\n", &t),
        ("ta.alma(close, 3, 0.5, 2.0)\n", &t),
        ("ta.swma(close)\n", &t),
        ("x = bar_index == 4 ? na : close\nta.linreg(x, 3)\n", &t),
        ("x = bar_index == 4 ? na : close\nta.vwma(x, 3)\n", &t),
        ("x = bar_index == 4 ? na : close\nta.kc(x, 3, 1.5)\n", &t),
    ]);
}

#[test]
fn ta_statefulness_parity() {
    let t = bars8();
    // two call sites of the same ta fn must not share state
    battery(&[
        (
            "a = ta.sma(close, 2)\nb = ta.sma(close, 2)\n(na(a) and na(b)) or a == b\n",
            &t,
        ),
        ("f() => ta.sma(close, 2)\na = f()\nb = f()\na + b\n", &t),
        (
            "f() => ta.sma(close, 2)\ng() => ta.sma(close, 2)\n[f(), g()]\n",
            &t,
        ),
    ]);
}

#[test]
fn ta_na_propagation_parity() {
    let t = bars8();
    battery(&[
        ("x = bar_index == 4 ? na : close\nta.sma(x, 3)\n", &t),
        (
            "x = na\nif bar_index == 2\n    x := close\nelse\n    x := na\nta.sma(x, 2)\n",
            &t,
        ),
        (
            "a = bar_index == 3 ? na : close\nta.crossover(a, 25.0)\n",
            &t,
        ),
    ]);
}

#[test]
fn input_source_parity() {
    let t = bars8();
    battery(&[
        ("s = input.source(close)\nta.sma(s, 2)\n", &t),
        ("s = input.source(7)\ns\n", &t),
        ("s = input.source()\nsnz = nz(s)\nsnz\n", &t),
    ]);
}

#[test]
fn input_builtins_named_args_match_interpreter() {
    let t = bars3();
    battery(&[
        ("input.int(10, title='T', minval=1)\n", &t),
        (
            "input.int(defval=20, title='Len', minval=1, maxval=100, step=5)\n",
            &t,
        ),
        ("input.int(title='Len', defval=20)\n", &t),
        ("input.int(minval=1)\n", &t),
        ("input.int(defval=20, bogus=1)\n", &t),
        ("input.int(7, defval=20)\n", &t),
        ("input.float(2.5, title='T', minval=0.0)\n", &t),
        (
            "input.float(defval=2.5, minval=0.0, maxval=10.0, step=0.5)\n",
            &t,
        ),
        ("input.bool(true, title='T')\n", &t),
        ("input.bool(defval=true)\n", &t),
        ("input.string('x', title='T', tooltip='tip')\n", &t),
        (
            "input.string(defval='x', title='T', tooltip='tip', bogus='y')\n",
            &t,
        ),
        ("input(defval=20)\n", &t),
        ("input(defval='txt', title='T')\n", &t),
        ("input(defval=true)\n", &t),
        ("input(close)\n", &t),
        ("input(defval=close, title='Source')\n", &t),
        ("input()\n", &t),
        ("s = input.source(defval=high, title='Src')\ns\n", &t),
        ("s = input.source(defval=close)\nta.sma(s, 2)\n", &t),
        (
            "length = input.int(defval=3, title='Length')\nta.highest(high, length)\n",
            &t,
        ),
    ]);
}

// ──────────────────────────── plots / library / exports / request

#[test]
fn plots_match_interpreter() {
    let t = bars3();
    battery(&[
        ("plot(close)\n", &t),
        ("plot(close, \"My Plot\")\n", &t),
        ("plot(close, title=\"Named\")\n", &t),
        ("plot(close, \"Pos\", color=#ff0000, linewidth=2)\n", &t),
        ("hline(100)\n", &t),
        ("plotshape(close > 12)\n", &t),
        ("bgcolor(color=#ff0000)\n", &t),
        ("barcolor(color=#00ff00)\n", &t),
        (
            "plot(close, title=\"A\")\nplot(open, title=\"B\")\nfill(0, 1)\n",
            &t,
        ),
        ("plot(na)\n", &t),
    ]);
}

#[test]
fn library_and_exports_match() {
    let t = bars3();
    battery(&[
        ("library(\"mylib\", overlay=true)\n", &t),
        ("export f(x) => x * 2\n", &t),
        ("export t = 42\n", &t),
        ("export method m(self) => 1\n", &t),
    ]);
}

#[test]
fn request_security_is_na_series() {
    let t = bars3();
    assert_parity("x = request.security('AAPL', '1D', close)\nx\n", &t);
    assert_parity("request.security('AAPL', '1D', close) > 0\n", &t);
    assert_parity(
        "s = request.security('AAPL', '1D', ta.sma(close, 2))\nstr.tostring(s)\n",
        &t,
    );
}

// ──────────────────────────── error parity (message + span + bar prefix)

#[test]
fn errors_match() {
    let t = bars8();
    assert_err("ta.sma(close)\n", &t, "length");
    assert_err("ta.sma(close, 'x')\n", &t, "length");
    assert_err("ta.sma(close, 0)\n", &t, "length");
    assert_err("ta.cross(close)\n", &t, "2");
    assert_err("ta.tr(close)\n", &t, "no arguments");
    assert_err("ta.nosuch(close)\n", &t, "nosuch");
    assert_err("ta.stdev(close, 3, \"x\")\n", &t, "biased");
    assert_err(
        "x = 1\nif bar_index == 1\n    nope_undefined\nx\n",
        &t,
        "bar 1:",
    );
    assert_err("nope_undefined\n", &t, "bar 0:");
    assert_err("if bar_index == 2\n    unknown_call()\n", &t, "bar 2:");
    assert_err("var x = \"str\"\nx[1]\n", &t, "subscripting string");
}

// ──────────────────────────── loose ends from review

#[test]
fn var_reentrant_function_calls_across_bars() {
    // Persist across multiple calls per bar and across bars
    let t = bars3();
    battery(&[
        (
            "f() =>\n    var n = 0\n    n := n + 1\n    n\na = f()\nb = f()\nc = f()\na + b * 10 + c * 100\n",
            &t,
        ),
        (
            "g() =>\n    var m = 1\n    m\nh() => g() + g()\nh()\n",
            &t,
        ),
    ]);
}

#[test]
fn barstate_with_zero_bars() {
    // no bars at all: both backends produce empty outputs, no panic
    let (i, j) = run_both("barstate.islast\n", &[]);
    assert_eq!(i.unwrap().values.len(), 0);
    assert_eq!(j.unwrap().values.len(), 0);
}

#[test]
fn nested_and_or_in_if_condition_with_series() {
    let t = bars3();
    battery(&[
        (
            "if (close > 10 and close < 100) or (close > 100 and high < 200)\n    1\nelse\n    0\n",
            &t,
        ),
        (
            "if not (close > 12 or close < 20 and false)\n    1\nelse\n    0\n",
            &t,
        ),
        ("x = close > 12 and na\nx\n", &t),
        ("x = na or close > 0\nx\n", &t),
        (
            "x = close > 12 and close < 100\nif x\n    10\nelse\n    20\n",
            &t,
        ),
    ]);
}

#[test]
fn empty_tuple_and_array_roundtrip_per_bar() {
    let t = bars3();
    assert_parity("x = array.from(close)\narray.size(x)\n", &t);
}

#[test]
fn derived_source_series_values() {
    let bars = bars3();
    let cases: &[(&str, [f64; 3])] = &[
        ("hl2\n", [10.5, 13.0, 14.5]),
        (
            "hlc3\n",
            [
                (12.0 + 9.0 + 11.0) / 3.0,
                (15.0 + 11.0 + 14.0) / 3.0,
                (16.0 + 13.0 + 13.0) / 3.0,
            ],
        ),
        (
            "ohlc4\n",
            [
                (10.0 + 12.0 + 9.0 + 11.0) / 4.0,
                (12.0 + 15.0 + 11.0 + 14.0) / 4.0,
                (14.0 + 16.0 + 13.0 + 13.0) / 4.0,
            ],
        ),
        (
            "hlcc4\n",
            [
                (12.0 + 9.0 + 11.0 + 11.0) / 4.0,
                (15.0 + 11.0 + 14.0 + 14.0) / 4.0,
                (16.0 + 13.0 + 13.0 + 13.0) / 4.0,
            ],
        ),
    ];
    for (src, expected) in cases {
        let script = parse(src).unwrap();
        let out = eval_bars_full(&script, &bars).unwrap();
        for (bar, (v, want)) in out.values.iter().zip(expected.iter()).enumerate() {
            assert_eq!(*v, Value::Float(*want), "bar {bar} of {src:?}");
        }
    }
}

#[test]
fn derived_source_series_history() {
    let bars = bars3();
    let script = parse("hl2[1]\n").unwrap();
    let out = eval_bars_full(&script, &bars).unwrap();
    assert!(matches!(out.values[0], Value::Na));
    assert_eq!(out.values[1], Value::Float(10.5));
    assert_eq!(out.values[2], Value::Float(13.0));

    let script = parse("ohlc4[1]\n").unwrap();
    let out = eval_bars_full(&script, &bars).unwrap();
    assert!(matches!(out.values[0], Value::Na));
    assert_eq!(out.values[1], Value::Float(10.5));
    assert_eq!(out.values[2], Value::Float(13.0));
}

#[test]
fn derived_source_series_ir_parity() {
    let t = bars3();
    battery(&[
        ("hl2\n", &t),
        ("hlc3\n", &t),
        ("ohlc4\n", &t),
        ("hlcc4\n", &t),
        ("hl2[1]\n", &t),
        ("hlc3[1] + hl2[1]\n", &t),
        ("ta.sma(hl2, 2)\n", &t),
        ("ohlc4 - ohlc4[1]\n", &t),
        ("hlcc4 > open\n", &t),
    ]);
}

// ──────────────────────────── typed array constructors (slice 7f)

#[test]
fn typed_array_constructors_ir_parity() {
    let t = bars3();
    battery(&[
        (
            "x = array.new_float(5, 0.0)\narray.set(x, 0, close)\narray.get(x, 0)\n",
            &t,
        ),
        (
            "x = array.new_float(5, 0.0)\narray.set(x, 1, close)\narray.get(x, 1)\n",
            &t,
        ),
        (
            "x = array.new_float(5, 0.0)\narray.push(x, close)\narray.size(x)\n",
            &t,
        ),
        ("x = array.new_int(3, 7)\narray.get(x, 2)\n", &t),
        ("x = array.new_string(2, \"s\")\narray.get(x, 0)\n", &t),
        ("x = array.new_bool(2, true)\narray.get(x, 1)\n", &t),
        ("x = array.new_color(2)\narray.get(x, 0)\n", &t),
        ("x = array.new_float()\narray.size(x)\n", &t),
    ]);
}
