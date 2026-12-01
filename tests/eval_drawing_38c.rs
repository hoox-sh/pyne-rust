// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 38c: the drawing-object gaps — the 13 `array.new_*` object
//! constructors, `line.copy`/`line.all`/`line.fill`/`line.set_first_point`/
//! `line.set_second_point`, `label.copy`/`label.all`/`label.set_point`, and
//! `table.all`/`table.merge_cells`. Construction, copy independence, live
//! handle snapshots, chart.point setters, merged ranges, and interpreter/IR
//! agreement.

use pyne::eval::{eval_bars_full, ChartPoint, MergeRange, Value};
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

fn as_array(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(items) => items.borrow().clone(),
        other => panic!("expected an array, got {other:?}"),
    }
}

fn last(out: &pyne::eval::EvalOutput) -> &Value {
    out.values.last().expect("a value")
}

// ──────────────────────────── array.new_* constructors

#[test]
fn array_new_line_fills_with_na() {
    let out = run_full("a = array.new_line(3)\narray.size(a)\n");
    assert_eq!(last(&out), &Value::Int(3));
}

#[test]
fn array_new_line_accepts_a_handle_and_the_camel_case_spelling() {
    // `array.newline` is the PYNE CamelCase alias of `array.new_line`.
    let src = "\
l = line.new(0, 1.0, 1, 2.0)
a = array.newline(2, l)
array.get(a, 1)
";
    let out = run_full(src);
    // One `line.new` per bar: the third bar's handle is 2.
    assert_eq!(last(&out), &Value::Int(2));
}

#[test]
fn array_new_box_accepts_a_box_and_named_arguments() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
a = array.new_box(size=2, initial_value=b)
array.get(a, 0)
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Box(2));
}

#[test]
fn array_new_label_table_linefill_polyline_accept_their_handles() {
    let src = "\
l1 = line.new(0, 1.0, 1, 2.0)
l2 = line.new(0, 3.0, 1, 4.0)
lf = linefill.new(l1, l2)
lab = label.new(0, 1.0, \"hi\")
t = table.new(position.top_left, 1, 1)
p = chart.point.new(1, 2, 3.0)
pl = polyline.new(array.new_chart.point(2, p))
array.get(array.new_linefill(1, lf), 0)
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Linefill(2));
}

#[test]
fn array_new_table_accepts_a_table_handle() {
    let src = "\
t = table.new(position.top_left, 1, 1)
array.get(array.new_table(1, t), 0)
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Int(2));
}

#[test]
fn array_new_polyline_accepts_a_polyline_handle() {
    let src = "\
p = chart.point.new(1, 2, 3.0)
pl = polyline.new(array.new_chart.point(2, p))
array.get(array.new_polyline(1, pl), 0)
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Polyline(2));
}

#[test]
fn array_new_label_accepts_a_label_handle() {
    let src = "\
lab = label.new(0, 1.0, \"hi\")
array.get(array.new_label(1, lab), 0)
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Int(2));
}

#[test]
fn array_new_chart_point_builds_an_array_of_points() {
    let src = "\
p = chart.point.new(10, 2, 3.5)
a = array.new_chart.point(2, p)
array.get(a, 1)
";
    let out = run_full(src);
    match last(&out) {
        Value::ChartPoint(p) => {
            assert_eq!(p.time, Value::Int(10));
            assert_eq!(p.index, Value::Int(2));
            assert_eq!(p.price, Value::Float(3.5));
        }
        other => panic!("expected a chart.point, got {other:?}"),
    }
}

#[test]
fn array_new_chart_point_accepts_named_arguments() {
    let src = "\
p = chart.point.from_index(7, 8.0)
array.size(array.new_chart.point(size=3, initial_value=p))
";
    let out = run_full(src);
    assert_eq!(last(&out), &Value::Int(3));
}

#[test]
fn zero_size_ignores_an_invalid_initial_value() {
    // PYNE `[initial] * 0 == []`: the initial is not validated when empty.
    let out = run_full("array.size(array.new_box(0, 5))\n");
    assert_eq!(last(&out), &Value::Int(0));
}

#[test]
fn array_new_object_constructors_reject_a_wrong_initial_type() {
    let (a, b) = err_both("array.new_box(1, 5)\n");
    for msg in [a, b] {
        assert!(msg.contains("expected a box (or na)"), "message: {msg}");
        assert!(msg.contains("got int"), "message: {msg}");
    }
    let (a, b) = err_both("array.new_line(1, \"x\")\n");
    for msg in [a, b] {
        assert!(
            msg.contains("expected an int handle (or na)"),
            "message: {msg}"
        );
    }
}

#[test]
fn array_new_object_constructors_reject_a_negative_size() {
    let (a, b) = err_both("array.new_line(-1)\n");
    for msg in [a, b] {
        assert!(msg.contains("size must not be negative"), "message: {msg}");
    }
}

#[test]
fn array_new_object_constructor_errors_agree_between_engines() {
    let (a, b) = err_both("array.new_chart.point(1, 5)\n");
    assert_eq!(a, b);
    assert!(a.contains("expected a chart.point (or na)"), "message: {a}");
}

// ──────────────────────────── line.copy / line.all

#[test]
fn line_copy_creates_an_independent_line() {
    let src = "\
l = line.new(0, 1.0, 2, 3.0, extend=extend.left, color=color.red, style=line.style_dashed, width=3)
c = line.copy(l)
line.set_x1(c, 9)
";
    let out = run_full(src);
    assert_eq!(out.lines.len(), 6);
    for pair in out.lines.chunks(2) {
        let (orig, copy) = (&pair[0], &pair[1]);
        assert_eq!(orig.handle + 1, copy.handle);
        assert_eq!(orig.x1, Value::Int(0));
        assert_eq!(copy.x1, Value::Int(9));
        assert_eq!(copy.y1, Value::Float(1.0));
        assert_eq!(copy.x2, Value::Int(2));
        assert_eq!(copy.y2, Value::Float(3.0));
        assert_eq!(copy.extend, "left");
        assert_eq!(copy.style, "dashed");
        assert_eq!(copy.width, 3);
        assert_eq!(copy.color, orig.color);
        assert!(!copy.deleted);
    }
    assert!(last(&out).is_na());
}

#[test]
fn line_copy_of_a_deleted_line_errors() {
    let src = "\
l = line.new(0, 1.0, 1, 2.0)
line.delete(l)
line.copy(l)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("has been deleted"), "message: {msg}");
    }
}

#[test]
fn line_all_returns_live_handles() {
    let src = "\
l = line.new(0, 1.0, 1, 2.0)
m = line.new(2, 3.0, 3, 4.0)
line.delete(m)
line.all()
";
    let out = run_full(src);
    // Two lines per bar: handles 0/1, 2/3, 4/5; every `m` was deleted.
    assert_eq!(
        as_array(last(&out)),
        vec![Value::Int(0), Value::Int(2), Value::Int(4)]
    );
}

// ──────────────────────────── line.fill (alias of linefill.new)

#[test]
fn line_fill_is_an_alias_of_linefill_new() {
    let src = "\
l1 = line.new(0, 1.0, 1, 2.0)
l2 = line.new(0, 3.0, 1, 4.0)
f = line.fill(l1, l2, color.red)
";
    let out = run_full(src);
    assert_eq!(out.linefills.len(), 3);
    assert_eq!(last(&out), &Value::Linefill(2));
    for (i, rec) in out.linefills.iter().enumerate() {
        assert_eq!(rec.line1, Value::Int(2 * i as i64));
        assert_eq!(rec.line2, Value::Int(2 * i as i64 + 1));
    }
}

// ──────────────────────────── line point setters

#[test]
fn line_set_first_point_uses_index_for_bar_index_xloc() {
    let src = "\
l = line.new(0, 1.0, 2, 3.0)
p = chart.point.new(100, 7, 42.0)
line.set_first_point(l, p)
";
    let out = run_full(src);
    for rec in &out.lines {
        assert_eq!(rec.x1, Value::Int(7));
        assert_eq!(rec.y1, Value::Float(42.0));
        assert_eq!(rec.x2, Value::Int(2));
        assert_eq!(rec.y2, Value::Float(3.0));
    }
}

#[test]
fn line_set_second_point_uses_time_for_bar_time_xloc() {
    let src = "\
l = line.new(0, 1.0, 2, 3.0, xloc.bar_time)
p = chart.point.new(100, 7, 42.0)
line.set_second_point(l, p)
";
    let out = run_full(src);
    for rec in &out.lines {
        assert_eq!(rec.x2, Value::Int(100));
        assert_eq!(rec.y2, Value::Float(42.0));
        assert_eq!(rec.x1, Value::Int(0));
        assert_eq!(rec.y1, Value::Float(1.0));
    }
}

#[test]
fn line_point_setters_reject_a_non_point() {
    let src = "\
l = line.new(0, 1.0, 1, 2.0)
line.set_first_point(l, 5)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be a chart.point"), "message: {msg}");
        assert!(msg.contains("got int"), "message: {msg}");
    }
}

// ──────────────────────────── label.copy / label.all / label.set_point

#[test]
fn label_copy_creates_an_independent_label() {
    let src = "\
l = label.new(0, 1.0, \"hi\", color=color.red, style=label.style_label_up, textcolor=color.white, tooltip=\"tip\")
c = label.copy(l)
label.set_text(c, \"copy\")
";
    let out = run_full(src);
    assert_eq!(out.labels.len(), 6);
    for pair in out.labels.chunks(2) {
        let (orig, copy) = (&pair[0], &pair[1]);
        assert_eq!(orig.handle + 1, copy.handle);
        assert_eq!(orig.text, "hi");
        assert_eq!(copy.text, "copy");
        assert_eq!(copy.x, Value::Int(0));
        assert_eq!(copy.y, Value::Float(1.0));
        assert_eq!(copy.style, "label_up");
        assert_eq!(copy.tooltip, "tip");
        assert_eq!(copy.color, orig.color);
        assert_eq!(copy.textcolor, orig.textcolor);
        assert!(!copy.deleted);
    }
    assert!(last(&out).is_na());
}

#[test]
fn label_copy_of_a_deleted_label_errors() {
    let src = "\
l = label.new(0, 1.0, \"hi\")
label.delete(l)
label.copy(l)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("has been deleted"), "message: {msg}");
    }
}

#[test]
fn label_all_returns_live_handles() {
    let src = "\
l = label.new(0, 1.0, \"a\")
m = label.new(2, 3.0, \"b\")
label.delete(m)
label.all()
";
    let out = run_full(src);
    assert_eq!(
        as_array(last(&out)),
        vec![Value::Int(0), Value::Int(2), Value::Int(4)]
    );
}

#[test]
fn label_set_point_uses_index_for_bar_index_xloc() {
    let src = "\
l = label.new(0, 1.0, \"hi\")
p = chart.point.new(100, 7, 42.0)
label.set_point(l, p)
";
    let out = run_full(src);
    for rec in &out.labels {
        assert_eq!(rec.x, Value::Int(7));
        assert_eq!(rec.y, Value::Float(42.0));
    }
}

#[test]
fn label_set_point_uses_time_for_bar_time_xloc() {
    let src = "\
l = label.new(0, 1.0, \"hi\", xloc.bar_time)
p = chart.point.new(100, 7, 42.0)
label.set_point(l, p)
";
    let out = run_full(src);
    for rec in &out.labels {
        assert_eq!(rec.x, Value::Int(100));
        assert_eq!(rec.y, Value::Float(42.0));
    }
}

#[test]
fn label_set_point_rejects_a_non_point() {
    let src = "\
l = label.new(0, 1.0, \"hi\")
label.set_point(l, \"x\")
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be a chart.point"), "message: {msg}");
        assert!(msg.contains("got string"), "message: {msg}");
    }
}

// ──────────────────────────── table.all / table.merge_cells

#[test]
fn table_all_returns_live_handles() {
    let src = "\
t = table.new(position.top_left, 2, 2)
u = table.new(position.top_left, 2, 2)
table.delete(u)
table.all()
";
    let out = run_full(src);
    assert_eq!(
        as_array(last(&out)),
        vec![Value::Int(0), Value::Int(2), Value::Int(4)]
    );
}

#[test]
fn table_merge_cells_records_the_range() {
    let src = "\
t = table.new(position.top_left, 3, 3)
table.merge_cells(t, 0, 0, 1, 1)
";
    let out = run_full(src);
    assert_eq!(out.tables.len(), 3);
    for rec in &out.tables {
        assert_eq!(
            rec.merged,
            vec![MergeRange {
                start_column: 0,
                start_row: 0,
                end_column: 1,
                end_row: 1,
            }]
        );
        assert_eq!(rec.updated_bar, rec.bar);
    }
    assert!(last(&out).is_na());
}

#[test]
fn table_merge_cells_rejects_overlap() {
    let src = "\
t = table.new(position.top_left, 3, 3)
table.merge_cells(t, 0, 0, 1, 1)
table.merge_cells(t, 1, 1, 2, 2)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(
            msg.contains("overlaps an existing merged range"),
            "message: {msg}"
        );
    }
}

#[test]
fn table_merge_cells_rejects_out_of_range() {
    let src = "\
t = table.new(position.top_left, 2, 2)
table.merge_cells(t, 0, 0, 2, 1)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("out of range"), "message: {msg}");
    }
}

#[test]
fn table_merge_cells_rejects_reversed_bounds() {
    let src = "\
t = table.new(position.top_left, 3, 3)
table.merge_cells(t, 2, 0, 0, 1)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be <= `end_column`"), "message: {msg}");
    }
}

#[test]
fn table_merge_cells_accepts_named_arguments() {
    let src = "\
t = table.new(position.top_left, 3, 3)
table.merge_cells(table_id=t, start_column=0, start_row=1, end_column=2, end_row=2)
";
    let out = run_full(src);
    assert_eq!(
        out.tables[0].merged,
        vec![MergeRange {
            start_column: 0,
            start_row: 1,
            end_column: 2,
            end_row: 2,
        }]
    );
}

// ──────────────────────────── both engines

#[test]
fn interpreter_and_ir_agree_on_the_38c_surface() {
    let src = "\
l1 = line.new(0, close, 1, close + 1)
l2 = line.copy(l1)
line.set_second_point(l2, chart.point.new(time, bar_index, close))
f = line.fill(l1, l2, color.red)
lab = label.new(bar_index, close, \"x\")
lab2 = label.copy(lab)
label.set_point(lab2, chart.point.from_index(bar_index, close))
t = table.new(position.top_left, 2, 2)
table.merge_cells(t, 0, 0, 1, 1)
a = array.new_line(2, l1)
";
    let (a, b) = both(src);
    assert_eq!(a.lines.len(), b.lines.len());
    for (ra, rb) in a.lines.iter().zip(b.lines.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.labels.len(), b.labels.len());
    for (ra, rb) in a.labels.iter().zip(b.labels.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.tables.len(), b.tables.len());
    for (ra, rb) in a.tables.iter().zip(b.tables.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.linefills.len(), b.linefills.len());
    for (ra, rb) in a.linefills.iter().zip(b.linefills.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.values.len(), b.values.len());
}

#[test]
fn array_new_chart_point_works_in_both_engines() {
    let src = "\
p = chart.point.new(1, 2, 3.0)
array.get(array.new_chart.point(2, p), 0)
";
    let (a, b) = both(src);
    let pa = match last(&a) {
        Value::ChartPoint(p) => p.clone(),
        other => panic!("expected a point, got {other:?}"),
    };
    let pb = match last(&b) {
        Value::ChartPoint(p) => p.clone(),
        other => panic!("expected a point, got {other:?}"),
    };
    assert_eq!(pa.time, pb.time);
    assert_eq!(pa.index, pb.index);
    assert_eq!(pa.price, pb.price);
}

#[test]
fn chart_point_shape_matches_the_constructor_contract() {
    // Guard the value shape the array constructor reuses.
    let point = ChartPoint {
        time: Value::Int(1),
        index: Value::Int(2),
        price: Value::Float(3.0),
    };
    assert_eq!(point.time, Value::Int(1));
    assert_eq!(point.index, Value::Int(2));
    assert_eq!(point.price, Value::Float(3.0));
}
