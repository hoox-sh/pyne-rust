// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 14a: `time` and `bar_index` are full-history series, like
//! `close` — `time[0]`/`bar_index[0]` is the current bar, `time[1]`/
//! `bar_index[1]` the prior bar, out-of-range and negative offsets are `na`,
//! and the slots stay `Int` (no float widening). Scalar reads (arithmetic,
//! conditions, output unboxing) are unchanged; the headless singles-bar
//! entry points keep scalar `Int(0)` seeds. This is the 028 blocker:
//! `line.new(..., x2=time[1], ...)` now evaluates instead of erroring
//! `subscripting int is out of scope`.
//!
//! Fixture bars (mirrors tests/eval_bars.rs):
//!   (10, 12, 9, 11, 1000, 1000)
//!   (12, 15, 11, 14, 2000, 2000)
//!   (14, 16, 13, 13, 3000, 3000)

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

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

// ──────────────────────── time / bar_index are series with history

#[test]
fn time_current_and_history() {
    assert_eq!(
        run("time\n"),
        vec![Value::Int(1000), Value::Int(2000), Value::Int(3000)]
    );
    check("time[0]\n", &["int:1000", "int:2000", "int:3000"]);
    check("time[1]\n", &["na", "int:1000", "int:2000"]);
    check("time[2]\n", &["na", "na", "int:1000"]);
}

#[test]
fn bar_index_current_and_history() {
    assert_eq!(
        run("bar_index\n"),
        vec![Value::Int(0), Value::Int(1), Value::Int(2)]
    );
    check("bar_index[0]\n", &["int:0", "int:1", "int:2"]);
    check("bar_index[1]\n", &["na", "int:0", "int:1"]);
    check("bar_index[2]\n", &["na", "na", "int:0"]);
}

#[test]
fn time_and_bar_index_out_of_range_and_negative_are_na() {
    check("time[100]\n", &["na", "na", "na"]);
    check("time[-1]\n", &["na", "na", "na"]);
    check("time[3]\n", &["na", "na", "na"]);
    check("bar_index[100]\n", &["na", "na", "na"]);
    check("bar_index[-1]\n", &["na", "na", "na"]);
    check("bar_index[3]\n", &["na", "na", "na"]);
}

#[test]
fn history_types_stay_int() {
    // Int slots end to end: arithmetic on the history stays int.
    check("time + 1\n", &["int:1001", "int:2001", "int:3001"]);
    check("time[1] + 1\n", &["na", "int:1001", "int:2001"]);
    check("bar_index * 2\n", &["int:0", "int:2", "int:4"]);
    check("bar_index[1] + 10\n", &["na", "int:10", "int:11"]);
}

#[test]
fn arithmetic_with_history() {
    check("time - time[1]\n", &["na", "int:1000", "int:1000"]);
    check("bar_index - bar_index[1]\n", &["na", "int:1", "int:1"]);
    check("time - 500\n", &["int:500", "int:1500", "int:2500"]);
}

#[test]
fn conditions_on_time_and_bar_index() {
    // series comparisons follow the engine's series-comparison rule: float 0.0/1.0
    check("time > 1500\n", &["float:0.0", "float:1.0", "float:1.0"]);
    check("bar_index == 1\n", &["float:0.0", "float:1.0", "float:0.0"]);
    check(
        "if bar_index > 0\n    1\nelse\n    0\n",
        &["int:0", "int:1", "int:1"],
    );
    // na() on a series arg is wrapped as a float series (builtin-call rule)
    check("na(time[1])\n", &["float:1.0", "float:0.0", "float:0.0"]);
    check(
        "na(bar_index[1])\n",
        &["float:1.0", "float:0.0", "float:0.0"],
    );
    check(
        "if time[1] > 1500\n    7\nelse\n    9\n",
        &["int:9", "int:9", "int:7"],
    );
}

#[test]
fn alias_keeps_history() {
    check("t = time\nt[1]\n", &["na", "int:1000", "int:2000"]);
    check("bi = bar_index\nbi[1]\n", &["na", "int:0", "int:1"]);
}

#[test]
fn series_offset_from_bar_index() {
    // `time[bar_index - 1]`: bar 0 → offset -1 (na), bar 1 → offset 0 (this
    // bar's time), bar 2 → offset 1 (previous time).
    check("time[bar_index - 1]\n", &["na", "int:2000", "int:2000"]);
}

// ──────────────────────── 028 shape: line.new(..., x2=time[1], ...)

#[test]
fn line_new_with_time_history_028() {
    // The exact construct that failed as `subscripting int is out of scope`
    // in 028_str_grid_bot_simulator.pine (line 107, x2=time[1]).
    let src = "\
indicator(\"grid\", overlay=true)
GridLine = line.new(x1=time, y1=1.0, x2=time[1], y2=1.0, xloc=xloc.bar_time, extend=extend.right, width=1, style=line.style_solid, color=color.gray)
";
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let out = eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed: {e}"));
    assert_eq!(out.lines.len(), 3);
    assert_eq!(out.lines[0].x1, Value::Int(1000));
    assert!(matches!(out.lines[0].x2, Value::Na)); // na on bar 0 (no prior bar)
    assert_eq!(out.lines[1].x1, Value::Int(2000));
    assert_eq!(out.lines[1].x2, Value::Int(1000));
    assert_eq!(out.lines[2].x1, Value::Int(3000));
    assert_eq!(out.lines[2].x2, Value::Int(2000));
    assert!(out.lines.iter().all(|r| r.xloc == "bar_time"));
}

// ──────────────────────── interpreter / IR parity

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

fn assert_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "{src:?}"),
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

#[test]
fn ir_parity_time_bar_index_history() {
    assert_parity("time\n");
    assert_parity("time[0]\n");
    assert_parity("time[1]\n");
    assert_parity("time[2]\n");
    assert_parity("time[100]\n");
    assert_parity("time[-1]\n");
    assert_parity("bar_index\n");
    assert_parity("bar_index[0]\n");
    assert_parity("bar_index[1]\n");
    assert_parity("bar_index[2]\n");
    assert_parity("bar_index[-1]\n");
    assert_parity("time + 1\n");
    assert_parity("time[1] + 1\n");
    assert_parity("time - time[1]\n");
    assert_parity("bar_index - bar_index[1]\n");
    assert_parity("time > 1500\n");
    assert_parity("na(time[1])\n");
    assert_parity("if bar_index > 0\n    1\nelse\n    0\n");
    assert_parity("t = time\nt[1]\n");
    assert_parity("time[bar_index - 1]\n");
}

#[test]
fn ir_parity_028_line_new_shape() {
    assert_parity(
        "indicator(\"grid\", overlay=true)\nGridLine = line.new(x1=time, y1=1.0, x2=time[1], y2=1.0, xloc=xloc.bar_time, extend=extend.right, width=1, style=line.style_solid, color=color.gray)\n",
    );
}
