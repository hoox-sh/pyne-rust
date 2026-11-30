// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7d: `syminfo.*` headless defaults, `input.time` / `input.timeframe`,
//! and the plot handle a script can hold onto (`p = plot(close)`).
//!
//! Values under test are PYNE's headless host defaults (see
//! `src/eval/builtins.rs` for the per-member provenance). Unknown `syminfo`
//! members are a hard error listing the supported set — never a silent `na`.
//! `input.time`/`input.timeframe` follow PYNE `_handle_input_time` /
//! `_handle_input_timeframe`: `input.time` returns the defval (default `0`,
//! integral floats tightened to `int`); `input.timeframe` returns
//! `str(defval)` (default `""`).
//!
//! The IR parity battery runs each case through `eval_script_ir` /
//! `eval_bars_ir` and compares normalized output with the interpreter.

use pyne::eval::{eval_bars_full, eval_script, Bar, EvalOutput, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_script(&script).unwrap_err()
}

fn run_bars(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

// ─────────────────────────────── syminfo.* ───────────────────────────────

#[test]
fn syminfo_namespace_members_resolve() {
    // PYNE headless host defaults (interpreter backend).
    let cases: &[(&str, Value)] = &[
        (
            "syminfo.ticker",
            Value::Str(std::rc::Rc::from("AAPL".to_string())),
        ),
        (
            "syminfo.tickerid",
            Value::Str(std::rc::Rc::from("AAPL".to_string())),
        ),
        (
            "syminfo.root",
            Value::Str(std::rc::Rc::from("AAPL".to_string())),
        ),
        (
            "syminfo.name",
            Value::Str(std::rc::Rc::from("AAPL".to_string())),
        ),
        (
            "syminfo.prefix",
            Value::Str(std::rc::Rc::from(String::new())),
        ),
        (
            "syminfo.timezone",
            Value::Str(std::rc::Rc::from("UTC".to_string())),
        ),
        ("syminfo.mintick", Value::Float(0.01)),
        ("syminfo.tick_size", Value::Float(0.01)),
        ("syminfo.pointvalue", Value::Float(1.0)),
        (
            "syminfo.currency",
            Value::Str(std::rc::Rc::from("USD".to_string())),
        ),
        (
            "syminfo.type",
            Value::Str(std::rc::Rc::from("stock".to_string())),
        ),
        (
            "syminfo.session",
            Value::Str(std::rc::Rc::from("regular".to_string())),
        ),
        (
            "syminfo.description",
            Value::Str(std::rc::Rc::from("Apple Inc.".to_string())),
        ),
        (
            "syminfo.strategy_type",
            Value::Str(std::rc::Rc::from("long".to_string())),
        ),
        ("syminfo.mincontract", Value::Int(1)),
        ("syminfo.isin", Value::Str(std::rc::Rc::from(String::new()))),
        ("syminfo.current_contract", Value::Na),
        (
            "syminfo.main_tickerid",
            Value::Str(std::rc::Rc::from("UNKNOWN".to_string())),
        ),
        // Compiler-stub members (no interpreter counterpart; the only PYNE
        // source for these values).
        (
            "syminfo.basecurrency",
            Value::Str(std::rc::Rc::from("USD".to_string())),
        ),
        (
            "syminfo.period",
            Value::Str(std::rc::Rc::from("1D".to_string())),
        ),
        (
            "syminfo.volumetype",
            Value::Str(std::rc::Rc::from("base".to_string())),
        ),
    ];
    for (src, want) in cases {
        let got = run(src);
        if matches!(want, Value::Na) {
            assert!(
                matches!(got, Value::Na),
                "for {src:?}: expected na, got {got:?}"
            );
        } else {
            assert_eq!(&got, want, "for {src:?}");
        }
    }
}

#[test]
fn syminfo_namespace_is_a_namespace() {
    assert_eq!(run("syminfo\n"), Value::Namespace("syminfo"));
}

#[test]
fn syminfo_unknown_member_errors_with_supported_list() {
    let err = run_err("syminfo.bogus\n");
    assert!(
        err.message.contains("unknown member `syminfo.bogus`"),
        "{err}"
    );
    assert!(err.message.contains("supported:"), "{err}");
    for member in ["ticker", "mintick", "mintick", "basecurrency", "volumetype"] {
        assert!(
            err.message.contains(member),
            "supported list missing {member}: {err}"
        );
    }
    // The listed members must all resolve.
    for line in err.message.split("supported: ").nth(1).unwrap().split(", ") {
        let member = line.trim().trim_end_matches(')');
        let v = run(&format!("syminfo.{member}\n"));
        assert!(
            !matches!(v, Value::Na) || member == "current_contract",
            "supported member {member} evaluated to na unexpectedly"
        );
    }
}

#[test]
fn syminfo_unknown_member_errors_in_ir_too() {
    let script = parse("syminfo.bogus\n").unwrap();
    let err = eval_script_ir(&script).unwrap_err();
    assert!(
        err.message.contains("unknown member `syminfo.bogus`"),
        "{err}"
    );
    assert!(err.message.contains("supported:"), "{err}");
}

// ─────────────────────────────── input.time ─────────────────────────────

#[test]
fn input_time_defaults_to_zero() {
    assert_eq!(run("input.time()\n"), Value::Int(0));
    assert_eq!(run("input.time(title='T')\n"), Value::Int(0));
}

#[test]
fn input_time_positional_and_named() {
    assert_eq!(run("input.time(1700000000)\n"), Value::Int(1_700_000_000));
    assert_eq!(
        run("input.time(defval=1700000000)\n"),
        Value::Int(1_700_000_000)
    );
    assert_eq!(
        run("input.time(1700000000, title='When', tooltip='tip', group='g', confirm=true, active=false, inline='x')\n"),
        Value::Int(1_700_000_000)
    );
    assert_eq!(
        run("input.time(defval=1700000000, title='When', tooltip='tip', group='g', confirm=true, active=false, inline='x')\n"),
        Value::Int(1_700_000_000)
    );
    // Positional wins over the same named arg (PYNE `_merge_via_kwarg_order`).
    assert_eq!(run("input.time(5, defval=7)\n"), Value::Int(5));
}

#[test]
fn input_time_integral_float_tightens_to_int() {
    assert_eq!(
        run("input.time(defval=1700000000000.0)\n"),
        Value::Int(1_700_000_000_000)
    );
    // Non-integral floats pass through unchanged (PYNE keeps them as floats).
    assert_eq!(run("input.time(defval=1.5)\n"), Value::Float(1.5));
    // Bools are not floats in PYNE's check, so they pass through untouched.
    assert_eq!(run("input.time(defval=true)\n"), Value::Bool(true));
}

#[test]
fn input_timeframe_defaults_to_empty_string() {
    assert_eq!(
        run("input.timeframe()\n"),
        Value::Str(std::rc::Rc::from(String::new()))
    );
    assert_eq!(
        run("input.timeframe(title='TF')\n"),
        Value::Str(std::rc::Rc::from(String::new()))
    );
}

#[test]
fn input_timeframe_stringifies_defval() {
    assert_eq!(
        run("input.timeframe('60')\n"),
        Value::Str(std::rc::Rc::from("60".to_string()))
    );
    assert_eq!(
        run("input.timeframe(defval='D')\n"),
        Value::Str(std::rc::Rc::from("D".to_string()))
    );
    // PYNE `str(defval)`: numbers and bools stringify Python-style.
    assert_eq!(
        run("input.timeframe(defval=60)\n"),
        Value::Str(std::rc::Rc::from("60".to_string()))
    );
    assert_eq!(
        run("input.timeframe(defval=1.5)\n"),
        Value::Str(std::rc::Rc::from("1.5".to_string()))
    );
    assert_eq!(
        run("input.timeframe(defval=true)\n"),
        Value::Str(std::rc::Rc::from("True".to_string()))
    );
    // Metadata args are accepted and ignored.
    assert_eq!(
        run("input.timeframe(defval='D', title='TF', tooltip='t', inline='x', group='g', confirm=true, active=false)\n"),
        Value::Str(std::rc::Rc::from("D".to_string()))
    );
    // Unknown named args are dropped silently (PYNE parity).
    assert_eq!(
        run("input.timeframe(defval='D', bogus=1)\n"),
        Value::Str(std::rc::Rc::from("D".to_string()))
    );
}

// ───────────────── plot handles: `p = plot(close)` and fill ──────────────

#[test]
fn plot_handle_can_be_bound_and_filled_across_two_plots() {
    let out = run_bars("p = plot(close, title=\"A\")\nq = plot(open, title=\"B\")\nfill(p, q)\n");
    // Two plots + one fill per bar, on 3 bars: 3 + 3 + 3 = 9 records.
    assert_eq!(out.plots.len(), 9);
    let fills: Vec<_> = out
        .plots
        .iter()
        .filter(|r| r.kind == pyne::eval::PlotKind::Fill)
        .collect();
    assert_eq!(fills.len(), 3);
    for (bar, fill) in fills.iter().enumerate() {
        let expect_base = bar * 3; // plot(A), plot(B), fill — per bar
        assert_eq!(fill.bar, bar);
        assert_eq!(
            fill.values,
            vec![
                Value::Int(expect_base as i64),
                Value::Int((expect_base + 1) as i64)
            ]
        );
    }
    // Record count and order are unchanged by holding the handles.
    assert_eq!(
        out.plots
            .iter()
            .filter(|r| r.kind == pyne::eval::PlotKind::Plot)
            .count(),
        6
    );
}

#[test]
fn plot_record_count_unchanged_by_handle_use() {
    // Plain `plot(close)` with the result discarded: same record count as
    // before the handle was bindable.
    let out = run_bars("plot(close)\n");
    assert_eq!(out.plots.len(), 3);
    assert_eq!(
        out.values,
        vec![Value::Int(0), Value::Int(1), Value::Int(2)]
    );
}

// ─────────── 026-style strategy smoke with syminfo in the body ───────────

const SMOKE: &str = r#"//@version=6
strategy("syminfo smoke", overlay=true, initial_capital=10000)
tickValue = syminfo.pointvalue * syminfo.mintick
unit = math.max(1, math.round(tickValue * 100))
tickQty = syminfo.pointvalue * syminfo.mintick
plot(close * unit)
"#;

#[test]
fn smoke_strategy_with_syminfo_runs_all_bars() {
    let out = run_bars(SMOKE);
    assert_eq!(out.values.len(), 3);
    assert_eq!(out.plots.len(), 3);
    assert!(out
        .plots
        .iter()
        .all(|r| r.kind == pyne::eval::PlotKind::Plot));
    assert!(
        out.library.is_some(),
        "strategy declaration should be recorded"
    );
    assert_eq!(out.library.as_ref().unwrap().script_type, "strategy");
    // tickValue = 1.0 * 0.01 = 0.01; unit = max(1, round(1)) = 1
    for v in &out.values {
        match v {
            Value::Float(_) | Value::Int(_) => {}
            other => panic!("expected numeric value, got {other:?}"),
        }
    }
}

// ──────────────────────────── IR parity battery ───────────────────────────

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

fn assert_bars_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "output diverges for {src:?}"),
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("backend divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

fn assert_scalar_parity(src: &str) {
    let a = run(src);
    let script = parse(src).unwrap();
    let b = eval_script_ir(&script).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    assert_eq!(
        format!("{a:?}"),
        format!("{b:?}"),
        "scalar parity diverges for {src:?}"
    );
}

#[test]
fn syminfo_members_match_in_ir() {
    for member in [
        "ticker",
        "tickerid",
        "root",
        "name",
        "prefix",
        "timezone",
        "mintick",
        "tick_size",
        "pointvalue",
        "currency",
        "type",
        "session",
        "description",
        "strategy_type",
        "mincontract",
        "isin",
        "current_contract",
        "main_tickerid",
        "basecurrency",
        "period",
        "volumetype",
    ] {
        assert_scalar_parity(&format!("syminfo.{member}\n"));
    }
}

#[test]
fn input_time_and_timeframe_match_in_ir() {
    assert_scalar_parity("input.time()\n");
    assert_scalar_parity("input.time(1700000000)\n");
    assert_scalar_parity("input.time(defval=1700000000000.0)\n");
    assert_scalar_parity("input.time(defval=1.5)\n");
    assert_scalar_parity("input.time(defval=1700000000, title='When')\n");
    assert_scalar_parity("input.timeframe()\n");
    assert_scalar_parity("input.timeframe('60')\n");
    assert_scalar_parity("input.timeframe(defval='D', title='TF')\n");
    assert_scalar_parity("input.timeframe(defval=60)\n");
}

#[test]
fn plot_handles_and_fill_match_in_ir() {
    assert_bars_parity("p = plot(close, title=\"A\")\nq = plot(open, title=\"B\")\nfill(p, q)\n");
    assert_bars_parity("plot(close)\n");
    assert_bars_parity("p = plot(close)\nfill(p, p)\n");
}

#[test]
fn syminfo_smoke_strategy_matches_in_ir() {
    assert_bars_parity(SMOKE);
}

#[test]
fn syminfo_error_span_matches_in_ir() {
    let script = parse("syminfo.bogus\n").unwrap();
    let a = eval_script(&script).unwrap_err();
    let b = eval_script_ir(&script).unwrap_err();
    assert_eq!(a.message, b.message);
    assert_eq!(a.span, b.span);
}
