// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11a: `line.*` drawing objects — `new`/`delete`/`set_*`/`get_*`,
//! per-run records (`EvalOutput::lines`), and the `xloc`/`extend`/`line.style_*`
//! constants. No rendering; hosts consume the records.

use pyne::eval::{eval_bars_full, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<pyne::eval::Bar> {
    vec![
        pyne::eval::Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 100_000),
        pyne::eval::Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 200_000),
        pyne::eval::Bar::new(14.0, 16.0, 13.0, 15.0, 3000.0, 300_000),
    ]
}

fn run_full(src: &str) -> pyne::eval::EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_bars_full(&script, &bars()).unwrap_err()
}

fn expect_err(src: &str, needle: &str) {
    let err = run_err(src);
    assert!(err.message.contains(needle), "expected {needle:?} in {err}");
    assert!(err.span.is_some(), "error must carry a span: {src:?}");
}

/// Run a script through both engines and return both outcomes.
fn both(src: &str) -> (pyne::eval::EvalOutput, pyne::eval::EvalOutput) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    let a = eval_bars_full(&script, &bars())
        .unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let b = eval_bars_ir(&script, &bars()).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    (a, b)
}

fn err_both(src: &str) -> (String, String) {
    let script = parse(src).unwrap();
    let a = eval_bars_full(&script, &bars()).unwrap_err().message;
    let b = eval_bars_ir(&script, &bars()).unwrap_err().message;
    (a, b)
}

// ──────────────────────────── line.new + records

#[test]
fn line_new_returns_handle_and_records_one_line_per_call() {
    let out = run_full("l = line.new(0, 10.0, 5, 20.0)\n");
    // Runs on every bar: one record per bar.
    assert_eq!(out.lines.len(), 3);
    for (i, rec) in out.lines.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert!(!rec.deleted);
    }
    // The values vector carries the last bar's handle.
    assert_eq!(out.values.last(), Some(&Value::Int(2)));
}

#[test]
fn line_new_records_defaults() {
    let out = run_full("line.new(1, 2.5, 3, 4.5)\n");
    let rec = &out.lines[0];
    assert_eq!(rec.x1, Value::Int(1));
    assert_eq!(rec.y1, Value::Float(2.5));
    assert_eq!(rec.x2, Value::Int(3));
    assert_eq!(rec.y2, Value::Float(4.5));
    assert_eq!(rec.xloc, "bar_index");
    assert_eq!(rec.extend, "none");
    assert_eq!(rec.style, "solid");
    assert_eq!(rec.width, 1);
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
}

#[test]
fn line_new_028_style_named_args() {
    // The shape 028_str_grid_bot_simulator.pine uses.
    let src = "\
indicator(\"grid\", overlay=true)
l = line.new(x1=time, y1=100.0, x2=time + 1000000, y2=100.0, xloc=xloc.bar_time, extend=extend.left, color=color.red, width=2, style=line.style_dashed)
";
    let out = run_full(src);
    let rec = &out.lines[0];
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.extend, "left");
    assert_eq!(rec.style, "dashed");
    assert_eq!(rec.width, 2);
    assert_eq!(rec.y1, Value::Float(100.0));
    assert_eq!(rec.y2, Value::Float(100.0));
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#f23645".to_string()))
    );
}

#[test]
fn line_new_xloc_bar_time_records_time_ints() {
    let out = run_full("l = line.new(time, 1.0, time + 500, 2.0, xloc=xloc.bar_time)\n");
    assert_eq!(out.lines[0].x1, Value::Int(100_000));
    assert_eq!(out.lines[0].x2, Value::Int(100_500));
    assert_eq!(out.lines[0].xloc, "bar_time");
}

#[test]
fn series_args_are_snapshotted_at_call_time() {
    // y1 = close: the record must hold this bar's close, not a live series.
    let out = run_full("l = line.new(0, close, 1, 0.0)\n");
    let closes = [11.0, 14.0, 15.0];
    for (rec, c) in out.lines.iter().zip(closes) {
        assert_eq!(rec.y1, Value::Float(c));
    }
}

#[test]
fn handles_are_values_arrays_and_calls() {
    let out = run_full(
        "f(id) => line.set_x1(id, 7)\n\
         h1 = line.new(0, 1.0, 2, 2.0)\n\
         h2 = line.new(0, 1.0, 2, 2.0)\n\
         f(h2)\n\
         a = array.from(h1, h2)\n\
         sz = array.size(a)\n",
    );
    assert_eq!(out.values.last(), Some(&Value::Int(2)));
    assert_eq!(out.lines.len(), 6);
    // h2 drives records 1, 3, 5 (one per bar); h1 untouched.
    assert_eq!(out.lines[1].x1, Value::Int(7));
    assert_eq!(out.lines[0].x1, Value::Int(0));
}

#[test]
fn na_endpoints_are_recorded_and_get_returns_na() {
    let out = run_full("l = line.new(0, na, 5, na)\n");
    assert!(matches!(out.lines[0].y1, Value::Na));
    assert!(matches!(out.lines[0].y2, Value::Na));
    let got = run_full("l = line.new(0, na, 5, 2.0)\ny = line.get_y1(l)\n");
    assert!(matches!(got.values.last(), Some(Value::Na)));
}

// ──────────────────────────── set_* family

#[test]
fn set_xy_updates_record_and_updated_bar() {
    // Bar 0 creates the line; bar 1 mutates it.
    // The script body re-runs every bar and `l` is re-bound to that bar's
    // line; the mutation lands on bar 1's record.
    let src = "\
l = line.new(0, 1.0, 10, 2.0)
if bar_index == 1
    line.set_xy1(l, 3, 30.0)
    line.set_xy2(l, 40, 40.0)
";
    let out = run_full(src);
    assert_eq!(out.lines[0].x1, Value::Int(0));
    assert_eq!(out.lines[0].updated_bar, 0);
    let rec = &out.lines[1];
    assert_eq!(rec.x1, Value::Int(3));
    assert_eq!(rec.y1, Value::Float(30.0));
    assert_eq!(rec.x2, Value::Int(40));
    assert_eq!(rec.y2, Value::Float(40.0));
    assert_eq!(rec.bar, 1);
    assert_eq!(rec.updated_bar, 1);
}

#[test]
fn handle_persists_across_bars_and_records_updated_bar() {
    // `var` pins the handle; the mutation on bar 1 must touch bar 0's record.
    let src = "\
var l = na
if bar_index == 0
    l := line.new(0, 1.0, 10, 2.0)
if bar_index == 1
    line.set_x2(l, 77)
if bar_index == 2
    line.delete(l)
";
    let out = run_full(src);
    assert_eq!(out.lines.len(), 1);
    let rec = &out.lines[0];
    assert_eq!(rec.x2, Value::Int(77));
    assert!(rec.deleted);
    assert_eq!(rec.bar, 0);
    assert_eq!(rec.updated_bar, 2);
}

#[test]
fn set_singles_update_record() {
    let src = "\
l = line.new(0, 1.0, 10, 2.0)
if bar_index == 0
    line.set_x1(l, 11)
    line.set_y1(l, 12.5)
    line.set_x2(l, 13)
    line.set_y2(l, 14.5)
";
    let out = run_full(src);
    let rec = &out.lines[0];
    assert_eq!(rec.x1, Value::Int(11));
    assert_eq!(rec.y1, Value::Float(12.5));
    assert_eq!(rec.x2, Value::Int(13));
    assert_eq!(rec.y2, Value::Float(14.5));
}

#[test]
fn set_style_color_width_extend_xloc() {
    let src = "\
l = line.new(0, 1.0, 10, 2.0)
line.set_color(l, #ff0000)
line.set_style(l, line.style_dotted)
line.set_width(l, 4)
line.set_extend(l, extend.both)
line.set_xloc(l, xloc.bar_time)
";
    let out = run_full(src);
    let rec = &out.lines[0];
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#ff0000".to_string()))
    );
    assert_eq!(rec.style, "dotted");
    assert_eq!(rec.width, 4);
    assert_eq!(rec.extend, "both");
    assert_eq!(rec.xloc, "bar_time");
}

#[test]
fn set_width_accepts_integral_float() {
    let out = run_full("l = line.new(0, 1.0, 1, 2.0, width=2.0)\n");
    assert_eq!(out.lines[0].width, 2);
    let out2 = run_full("l = line.new(0, 1.0, 1, 2.0)\nline.set_width(l, 3.0)\n");
    assert_eq!(out2.lines[0].width, 3);
}

#[test]
fn set_returns_na() {
    let out = run_full("l = line.new(0, 1.0, 1, 2.0)\nr = line.set_x1(l, 9)\n");
    assert!(matches!(out.values.last(), Some(Value::Na)));
}

// ──────────────────────────── get_* family

#[test]
fn get_xy_roundtrip() {
    // `values` keeps one value per bar (the last statement), so probe each
    // accessor in its own run.
    let mk = |probe: &str| run_full(&format!("l = line.new(3, 4.5, 7, 8.5)\n{probe}\n"));
    assert_eq!(mk("a = line.get_x1(l)").values.last(), Some(&Value::Int(3)));
    assert_eq!(
        mk("b = line.get_y1(l)").values.last(),
        Some(&Value::Float(4.5))
    );
    assert_eq!(mk("c = line.get_x2(l)").values.last(), Some(&Value::Int(7)));
    assert_eq!(
        mk("d = line.get_y2(l)").values.last(),
        Some(&Value::Float(8.5))
    );
}

#[test]
fn get_price_interpolates() {
    let out = run_full("l = line.new(0, 10.0, 10, 20.0)\np = line.get_price(l, 5)\n");
    assert_eq!(out.values.last(), Some(&Value::Float(15.0)));
}

#[test]
fn get_price_vertical_line_returns_y1() {
    let out = run_full("l = line.new(5, 10.0, 5, 20.0)\np = line.get_price(l, 5)\n");
    assert_eq!(out.values.last(), Some(&Value::Float(10.0)));
}

#[test]
fn get_price_extrapolates_beyond_x2() {
    let out = run_full("l = line.new(0, 0.0, 10, 10.0)\np = line.get_price(l, 20)\n");
    assert_eq!(out.values.last(), Some(&Value::Float(20.0)));
}

#[test]
fn get_price_na_x_yields_na() {
    let out = run_full("l = line.new(0, 0.0, 10, 10.0)\np = line.get_price(l, na)\n");
    assert!(matches!(out.values.last(), Some(Value::Na)));
}

// ──────────────────────────── delete

#[test]
fn delete_marks_record_and_blocks_reuse() {
    let src = "\
l = line.new(0, 1.0, 5, 2.0)
if bar_index == 0
    line.delete(l)
";
    let out = run_full(src);
    assert!(out.lines[0].deleted);
    assert_eq!(out.lines[0].updated_bar, 0);
    expect_err(
        "l = line.new(0, 1.0, 5, 2.0)\nline.delete(l)\nline.delete(l)\n",
        "has been deleted",
    );
}

#[test]
fn delete_unknown_handle_errors() {
    expect_err("line.delete(42)\n", "was not created in this run");
    expect_err("line.delete(-1)\n", "was not created in this run");
    expect_err("line.delete(na)\n", "expects a line handle");
    expect_err("line.delete(\"l\")\n", "expects a line handle");
}

#[test]
fn set_and_get_on_deleted_line_error() {
    expect_err(
        "l = line.new(0, 1.0, 5, 2.0)\nline.delete(l)\nline.set_x1(l, 9)\n",
        "has been deleted",
    );
    expect_err(
        "l = line.new(0, 1.0, 5, 2.0)\nline.delete(l)\nline.get_x1(l)\n",
        "has been deleted",
    );
    expect_err(
        "l = line.new(0, 1.0, 5, 2.0)\nline.delete(l)\nline.get_price(l, 0)\n",
        "has been deleted",
    );
}

#[test]
fn set_and_get_on_unknown_line_error() {
    expect_err("line.set_x1(99, 1)\n", "was not created in this run");
    expect_err("line.get_x1(99)\n", "was not created in this run");
    expect_err("line.set_xy2(99, 1, 2.0)\n", "was not created in this run");
    expect_err(
        "line.set_color(99, #ff0000)\n",
        "was not created in this run",
    );
    expect_err("line.set_width(99, 2)\n", "was not created in this run");
    expect_err(
        "line.set_extend(99, extend.left)\n",
        "was not created in this run",
    );
    expect_err(
        "line.set_style(99, line.style_solid)\n",
        "was not created in this run",
    );
    expect_err(
        "line.set_xloc(99, xloc.bar_time)\n",
        "was not created in this run",
    );
}

// ──────────────────────────── constants

#[test]
fn xloc_extend_line_style_constants() {
    let cases: &[(&str, &str)] = &[
        ("xloc.bar_index", "bar_index"),
        ("xloc.bar_time", "bar_time"),
        ("extend.none", "none"),
        ("extend.left", "left"),
        ("extend.right", "right"),
        ("extend.both", "both"),
        ("line.style_solid", "solid"),
        ("line.style_dashed", "dashed"),
        ("line.style_dotted", "dotted"),
        ("line.style_arrow_left", "arrow_left"),
        ("line.style_arrow_right", "arrow_right"),
    ];
    for (expr, want) in cases {
        let script = parse(&format!("x = {expr}\n")).unwrap();
        let one = pyne::eval::Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000);
        let out = pyne::eval::eval_bars_full(&script, &[one]).unwrap();
        assert_eq!(
            out.values,
            vec![Value::Str(std::rc::Rc::from((*want).to_string()))],
            "{expr}"
        );
    }
}

#[test]
fn unknown_constant_members_error() {
    expect_err("a = xloc.hourly\n", "unknown member `xloc.hourly`");
    expect_err("a = extend.up\n", "unknown member `extend.up`");
    expect_err(
        "a = line.style_wiggly\n",
        "unknown member `line.style_wiggly`",
    );
    expect_err("a = line.frobnicate\n", "unknown member `line.frobnicate`");
}

// ──────────────────────────── argument validation

#[test]
fn wrong_types_error() {
    expect_err("line.new(\"a\", 1.0, 2, 2.0)\n", "must be a number");
    expect_err("line.new(0, \"a\", 2, 2.0)\n", "must be a number");
    expect_err(
        "line.new(0, 1.0, 2, 2.0, xloc=\"hourly\")\n",
        "must be one of bar_index, bar_time",
    );
    expect_err(
        "line.new(0, 1.0, 2, 2.0, extend=\"up\")\n",
        "must be one of none, left, right, both",
    );
    expect_err(
        "line.new(0, 1.0, 2, 2.0, style=\"wiggly\")\n",
        "must be one of solid, dashed, dotted, arrow_left, arrow_right",
    );
    expect_err("line.new(0, 1.0, 2, 2.0, width=\"wide\")\n", "must be int");
    expect_err("line.new(0, 1.0, 2, 2.0, width=2.5)\n", "must be int");
}

#[test]
fn arity_and_named_arg_errors() {
    expect_err("line.new(0, 1.0, 2)\n", "missing required argument `y2`");
    expect_err("line.new(0, 1.0, 2, 2.0, 9, 9, 9, 9, 9, 9)\n", "at most 9");
    expect_err(
        "line.new(0, 1.0, 2, 2.0, frobnicate=1)\n",
        "unknown named argument `frobnicate`",
    );
    expect_err(
        "line.set_xy1(line.new(0, 1.0, 2, 2.0))\n",
        "missing required argument",
    );
}

#[test]
fn delete_and_get_unknown_named_args_error() {
    expect_err(
        "line.delete(id=1, extra=2)\n",
        "unknown named argument `extra`",
    );
}

// ──────────────────────────── IR parity

#[test]
fn ir_parity_records_and_values() {
    let src = "\
indicator(\"line parity\")
l = line.new(0, hl2, bar_index + 4, close, xloc=xloc.bar_index, extend=extend.right, color=color.red, width=2, style=line.style_dashed)
if bar_index == 1
    line.set_y2(l, close)
    line.set_style(l, line.style_solid)
p = line.get_price(l, bar_index)
line.get_y2(l)
";
    let (a, b) = both(src);
    assert_eq!(a.lines.len(), b.lines.len());
    assert_eq!(a.lines, b.lines);
    assert_eq!(a.values, b.values);
}

#[test]
fn ir_parity_delete_and_error() {
    let src = "l = line.new(0, 1.0, 5, 2.0)\nline.delete(l)\nline.get_x1(l)\n";
    let (ea, eb) = err_both(src);
    assert!(ea.contains("has been deleted"), "interp: {ea}");
    assert!(eb.contains("has been deleted"), "ir: {eb}");
}

#[test]
fn ir_parity_defaults_and_handles() {
    let src = "l1 = line.new(0, 1.0, 2, 2.0)\nl2 = line.new(3, 3.0, 4, 4.0, extend=extend.both, xloc=xloc.bar_time)\nline.get_x2(l2)\n";
    let (a, b) = both(src);
    assert_eq!(a.lines, b.lines);
    assert_eq!(a.lines.len(), 6); // 2 lines × 3 bars
    assert_eq!(a.values, b.values);
}

// ──────────────────────────── 028-flavored integration

#[test]
fn grid_line_pattern_from_028() {
    // Reduced from 028_str_grid_bot_simulator.pine: line.new with xloc=bar_time,
    // extend, width, all-named args, inside a loop over grid levels.
    let src = "\
indicator(\"grid\", overlay=true)
UpperLimit = 100.0
LowerLimit = 50.0
for i = 0 to 3 by 1
    GridLine = line.new(x1=time, y1=LowerLimit + i * 10.0, x2=time + 100000, y2=LowerLimit + i * 10.0, xloc=xloc.bar_time, extend=extend.right, width=1, style=line.style_solid, color=color.gray)
line.get_x1(line.new(x1=time, y1=1.0, x2=time, y2=1.0, xloc=xloc.bar_time, extend=extend.right))
";
    let out = run_full(src);
    // 4 loop lines per bar × 3 bars + 1 trailing get_price-less probe line per bar
    assert_eq!(out.lines.len(), (4 + 1) * 3);
    assert!(out.lines.iter().all(|r| r.xloc == "bar_time"));
    assert!(out.lines.iter().all(|r| r.extend == "right"));
}
