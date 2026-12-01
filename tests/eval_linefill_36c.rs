// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36c: `linefill.*` drawing objects — `new`/`delete`/`set_color`/
//! `get_line1`/`get_line2`/`all`, per-run records (`EvalOutput::linefills`),
//! and line-handle validation. No rendering; hosts consume the records. Runs
//! every case through both engines where the script is expressible in the IR.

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

fn color(hex: &str) -> Value {
    Value::Color(std::rc::Rc::from(hex.to_string()))
}

fn assert_engines_agree(a: &pyne::eval::EvalOutput, b: &pyne::eval::EvalOutput) {
    assert_eq!(a.linefills, b.linefills, "linefill records differ");
    let (x, y) = (a.values.last(), b.values.last());
    let same = match (x, y) {
        (Some(x), Some(y)) => (x.is_na() && y.is_na()) || x == y,
        (None, None) => true,
        _ => false,
    };
    assert!(same, "final values differ: {x:?} vs {y:?}");
}

/// Two lines per bar: handles `2*bar` and `2*bar + 1`.
const TWO_LINES: &str = "\
l1 = line.new(0, low, 1, high)
l2 = line.new(0, high, 1, low)
";

// ──────────────────────────── linefill.new + records

#[test]
fn linefill_new_returns_handle_and_records_one_per_call_both() {
    let src = format!("{TWO_LINES}f = linefill.new(l1, l2)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.linefills.len(), 3);
    for (i, rec) in a.linefills.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert_eq!(rec.line1, Value::Int((2 * i) as i64));
        assert_eq!(rec.line2, Value::Int((2 * i + 1) as i64));
        assert!(!rec.deleted);
    }
    // The values vector carries the last bar's handle, typed as a linefill.
    assert_eq!(a.values.last(), Some(&Value::Linefill(2)));
}

#[test]
fn linefill_new_defaults_to_transparent_both() {
    let src = format!("{TWO_LINES}linefill.new(l1, l2)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.linefills[0].color, color("rgba(0,0,0,0)"));
}

#[test]
fn linefill_new_color_named_and_positional_both() {
    let src = format!("{TWO_LINES}linefill.new(l1, l2, color=color.red)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.linefills[0].color, color("#f23645"));

    let src = format!("{TWO_LINES}linefill.new(l1, l2, color.blue)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.linefills[0].color, color("#2962ff"));
}

#[test]
fn series_color_is_snapshotted_both() {
    let src = format!("{TWO_LINES}linefill.new(l1, l2, close)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    let colors: Vec<Value> = a.linefills.iter().map(|r| r.color.clone()).collect();
    assert_eq!(
        colors,
        vec![Value::Float(11.0), Value::Float(14.0), Value::Float(15.0)]
    );
}

// ──────────────────────────── getters

#[test]
fn get_line1_returns_the_stored_handle_both() {
    let src = format!("{TWO_LINES}f = linefill.new(l1, l2)\nlinefill.get_line1(f)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    // Last bar: lines 4 and 5, so line1 is 4.
    assert_eq!(a.values.last(), Some(&Value::Int(4)));
}

#[test]
fn get_line2_returns_the_stored_handle_both() {
    let src = format!("{TWO_LINES}f = linefill.new(l1, l2)\nlinefill.get_line2(f)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.values.last(), Some(&Value::Int(5)));
}

// ──────────────────────────── set_color

#[test]
fn set_color_mutates_the_record_both() {
    let src = format!("{TWO_LINES}f = linefill.new(l1, l2)\nlinefill.set_color(f, color.yellow)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    for rec in &a.linefills {
        assert_eq!(rec.color, color("#fdd835"));
        assert_eq!(rec.updated_bar, rec.bar);
    }
    assert!(a.values.last().unwrap().is_na());
}

// ──────────────────────────── delete / all

#[test]
fn delete_marks_the_record_both() {
    let src = format!("{TWO_LINES}f = linefill.new(l1, l2)\nlinefill.delete(f)\n");
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    assert_eq!(a.linefills.len(), 3);
    for rec in &a.linefills {
        assert!(rec.deleted);
        assert_eq!(rec.updated_bar, rec.bar);
    }
    assert!(a.values.last().unwrap().is_na());
}

#[test]
fn operations_on_deleted_linefill_error_both() {
    let src = format!(
        "{TWO_LINES}f = linefill.new(l1, l2)\nlinefill.delete(f)\nlinefill.set_color(f, color.red)\n"
    );
    let (i, r) = err_both(&src);
    assert!(i.contains("has been deleted"), "interp: {i}");
    assert!(r.contains("has been deleted"), "ir: {r}");
}

#[test]
fn operations_on_unknown_linefill_error_both() {
    // A bare int is not a linefill handle (handles are a distinct value kind).
    let (i, r) = err_both("linefill.delete(9)\n");
    assert!(i.contains("expects a linefill handle"), "interp: {i}");
    assert!(r.contains("expects a linefill handle"), "ir: {r}");
}

#[test]
fn all_returns_only_live_handles_both() {
    let src = format!(
        "{TWO_LINES}f1 = linefill.new(l1, l2)\nf2 = linefill.new(l2, l1)\nlinefill.delete(f1)\narray.size(linefill.all())\n"
    );
    let (a, b) = both(&src);
    assert_engines_agree(&a, &b);
    // One live fill per bar accumulates across the run (PYNE's registry too).
    assert_eq!(a.values.last(), Some(&Value::Int(3)));
    assert_eq!(a.linefills.len(), 6);
    for i in (0..6).step_by(2) {
        assert!(a.linefills[i].deleted);
        assert!(!a.linefills[i + 1].deleted);
    }
}

// ──────────────────────────── line-handle validation

#[test]
fn unknown_line_handle_errors_both() {
    let (i, r) = err_both("linefill.new(999, 998)\n");
    assert!(i.contains("was not created in this run"), "interp: {i}");
    assert!(r.contains("was not created in this run"), "ir: {r}");
}

#[test]
fn deleted_line_handle_errors_both() {
    let src = "l = line.new(0, low, 1, high)\nline.delete(l)\nlinefill.new(l, l)\n";
    let (i, r) = err_both(src);
    assert!(i.contains("has been deleted"), "interp: {i}");
    assert!(r.contains("has been deleted"), "ir: {r}");
}

#[test]
fn non_handle_errors_both() {
    let (i, r) = err_both("linefill.new(\"x\", 0)\n");
    assert!(i.contains("must be a line handle"), "interp: {i}");
    assert!(r.contains("must be a line handle"), "ir: {r}");
}

#[test]
fn linefill_handle_is_its_own_value_kind() {
    assert_eq!(format!("{}", Value::Linefill(3)), "<linefill 3>");
    assert_ne!(Value::Linefill(1), Value::Int(1));
    assert_eq!(Value::Linefill(1), Value::Linefill(1));
    assert!(!Value::Linefill(0).is_na());
}

#[test]
fn single_engine_smoke_runs_without_ir() {
    // `run_full` keeps a pure-interpreter path covered too.
    let src = format!("{TWO_LINES}linefill.new(l1, l2)\n");
    let out = run_full(&src);
    assert_eq!(out.linefills.len(), 3);
}
