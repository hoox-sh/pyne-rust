// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 35c: `box.*` drawing objects — first batch (`new`/`delete`/`copy`,
//! the four `get_*` accessors and the geometry/style setters), per-run
//! records (`EvalOutput::boxes`), and the `xloc`/`extend` constants. No
//! rendering; hosts consume the records.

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

/// `na` never equals itself (PYNE rule), so compare expected/actual with an
/// explicit both-na escape.
fn same(a: &Value, b: &Value) -> bool {
    (a.is_na() && b.is_na()) || a == b
}

fn assert_same(a: &Value, b: &Value, ctx: &str) {
    assert!(same(a, b), "{ctx}: {a:?} != {b:?}");
}

// ──────────────────────────── box.new + records

#[test]
fn box_new_returns_handle_and_records_one_box_per_call() {
    let out = run_full("b = box.new(0, 10.0, 5, 20.0)\n");
    // Runs on every bar: one record per bar.
    assert_eq!(out.boxes.len(), 3);
    for (i, rec) in out.boxes.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert!(!rec.deleted);
    }
    // The values vector carries the last bar's handle, typed as a box.
    assert_eq!(out.values.last(), Some(&Value::Box(2)));
}

#[test]
fn box_new_records_defaults() {
    let out = run_full("box.new(1, 2.5, 3, 4.5)\n");
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(1));
    assert_eq!(rec.top, Value::Float(2.5));
    assert_eq!(rec.right, Value::Int(3));
    assert_eq!(rec.bottom, Value::Float(4.5));
    assert_eq!(rec.xloc, "bar_index");
    assert!(rec.closed);
    assert_eq!(rec.bgcolor, color("rgba(0,0,0,0)"));
    assert_eq!(rec.border_color, color("#000000"));
    assert_eq!(rec.border_width, 1);
    assert_eq!(rec.border_style, "solid");
    assert_eq!(rec.extend, "none");
    assert_eq!(rec.text, "");
    assert_eq!(rec.text_color, color("#000000"));
    assert_eq!(rec.text_halign, "center");
    assert_eq!(rec.text_valign, "center");
    assert_eq!(rec.text_size, Value::Str(std::rc::Rc::from("auto")));
    assert_eq!(rec.text_font_family, "default");
    assert_eq!(rec.text_formatting, "");
    assert_eq!(rec.text_wrap, "none");
    assert!(!rec.force_overlay);
}

#[test]
fn box_new_v6_named_args() {
    let src = "\
b = box.new(left=0, top=high, right=bar_index + 1, bottom=low,
            border_color=color.red, border_width=2, border_style=\"dashed\",
            extend=extend.both, xloc=xloc.bar_time, bgcolor=color.blue,
            text=\"zone\", text_size=12, text_color=color.white,
            text_halign=text.align_left, text_valign=text.align_bottom,
            text_font_family=\"monospace\", text_formatting=\"bold\",
            text_wrap=\"auto\", force_overlay=true, closed=false)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.border_color, color("#f23645"));
    assert_eq!(rec.border_width, 2);
    assert_eq!(rec.border_style, "dashed");
    assert_eq!(rec.extend, "both");
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.bgcolor, color("#2962ff"));
    assert_eq!(rec.text, "zone");
    assert_eq!(rec.text_size, Value::Int(12));
    assert_eq!(rec.text_color, color("#ffffff"));
    assert_eq!(rec.text_halign, "align_left");
    assert_eq!(rec.text_valign, "align_bottom");
    assert_eq!(rec.text_font_family, "monospace");
    assert_eq!(rec.text_formatting, "bold");
    assert_eq!(rec.text_wrap, "auto");
    assert!(rec.force_overlay);
    assert!(!rec.closed);
}

#[test]
fn box_new_positional_v6_order() {
    // v6: left, top, right, bottom, border_color, border_width,
    // border_style, extend, xloc, bgcolor.
    let src = "box.new(1, 2.5, 3, 4.5, color.red, 2, \"dotted\", extend.left, xloc.bar_time, color.blue)\n";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(1));
    assert_eq!(rec.top, Value::Float(2.5));
    assert_eq!(rec.right, Value::Int(3));
    assert_eq!(rec.bottom, Value::Float(4.5));
    assert_eq!(rec.border_color, color("#f23645"));
    assert_eq!(rec.border_width, 2);
    assert_eq!(rec.border_style, "dotted");
    assert_eq!(rec.extend, "left");
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.bgcolor, color("#2962ff"));
}

#[test]
fn series_args_are_snapshotted_at_call_time() {
    let out = run_full("b = box.new(0, close, 1, close - 1)\n");
    let closes = [11.0, 14.0, 15.0];
    for (rec, c) in out.boxes.iter().zip(closes) {
        assert_eq!(rec.top, Value::Float(c));
        assert_eq!(rec.bottom, Value::Float(c - 1.0));
    }
}

#[test]
fn na_geometry_is_allowed() {
    let out = run_full("box.new(na, high, bar_index, low)\n");
    assert!(out.boxes[0].left.is_na());
    assert_eq!(out.boxes[0].top, Value::Float(12.0));
    assert_eq!(out.boxes[0].right, Value::Int(0));
    assert_eq!(out.boxes[0].bottom, Value::Float(9.0));
}

// ──────────────────────────── get_*

#[test]
fn get_accessors_return_stored_geometry() {
    let cases = [
        ("box.get_left(b)\n", Value::Int(1)),
        ("box.get_top(b)\n", Value::Float(2.5)),
        ("box.get_right(b)\n", Value::Int(3)),
        ("box.get_bottom(b)\n", Value::Float(4.5)),
    ];
    for (tail, expected) in cases {
        let src = format!("b = box.new(1, 2.5, 3, 4.5)\n{tail}");
        let out = run_full(&src);
        assert_eq!(out.values.last(), Some(&expected), "script: {src}");
    }
}

// ──────────────────────────── set_*

#[test]
fn set_geometry_mutates_the_record_in_place() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_left(b, 5)
box.set_top(b, 6.5)
box.set_right(b, 7)
box.set_bottom(b, 8.5)
";
    let out = run_full(src);
    assert_eq!(out.boxes.len(), 3);
    for rec in &out.boxes {
        assert_eq!(rec.left, Value::Int(5));
        assert_eq!(rec.top, Value::Float(6.5));
        assert_eq!(rec.right, Value::Int(7));
        assert_eq!(rec.bottom, Value::Float(8.5));
        assert_eq!(rec.updated_bar, rec.bar);
    }
    // `set_*` returns na (Pine void).
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn set_geometry_named_args() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_left(id=b, left=9)
box.set_top(id=b, top=9.5)
box.set_right(id=b, right=10)
box.set_bottom(id=b, bottom=10.5)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(9));
    assert_eq!(rec.top, Value::Float(9.5));
    assert_eq!(rec.right, Value::Int(10));
    assert_eq!(rec.bottom, Value::Float(10.5));
}

#[test]
fn set_colors_and_border_width() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_bgcolor(b, color.red)
box.set_border_color(b, color.blue)
box.set_border_width(b, 3)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.bgcolor, color("#f23645"));
    assert_eq!(rec.border_color, color("#2962ff"));
    assert_eq!(rec.border_width, 3);
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn set_extend_accepts_constants_and_named_args() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_extend(b, extend.right)
box.set_extend(id=b, extend=extend.both)
";
    let out = run_full(src);
    assert_eq!(out.boxes[0].extend, "both");
}

#[test]
fn set_extend_rejects_unknown_value() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_extend(b, \"diagonal\")
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be one of"), "message: {msg}");
        assert!(msg.contains("diagonal"), "message: {msg}");
    }
}

#[test]
fn set_left_requires_a_number() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_left(b, \"x\")
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be a number"), "message: {msg}");
    }
}

// ──────────────────────────── delete

#[test]
fn delete_marks_the_record_and_returns_na() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
";
    let out = run_full(src);
    assert_eq!(out.boxes.len(), 3);
    for rec in &out.boxes {
        assert!(rec.deleted);
    }
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn deleted_box_rejects_further_use() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
box.get_left(b)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("has been deleted"), "message: {msg}");
    }
}

#[test]
fn delete_rejects_unknown_handle() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
box.delete(b)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("has been deleted"), "message: {msg}");
    }
}

// ──────────────────────────── copy

#[test]
fn copy_creates_an_independent_box() {
    let src = "\
b = box.new(1, 2.0, 3, 4.0, bgcolor=color.red, extend=extend.left)
c = box.copy(b)
box.set_left(c, 99)
";
    let out = run_full(src);
    // Two records per bar: original then copy.
    assert_eq!(out.boxes.len(), 6);
    for pair in out.boxes.chunks(2) {
        let (orig, copy) = (&pair[0], &pair[1]);
        assert_eq!(orig.handle + 1, copy.handle);
        assert_eq!(orig.left, Value::Int(1));
        assert_eq!(copy.left, Value::Int(99));
        assert_eq!(copy.top, Value::Float(2.0));
        assert_eq!(copy.right, Value::Int(3));
        assert_eq!(copy.bottom, Value::Float(4.0));
        assert_eq!(copy.bgcolor, color("#f23645"));
        assert_eq!(copy.extend, "left");
        // PYNE's copy leaves text fields at their defaults.
        assert_eq!(copy.text, "");
        assert!(!copy.deleted);
    }
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn copy_of_deleted_box_errors() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
box.copy(b)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("has been deleted"), "message: {msg}");
    }
}

// ──────────────────────────── errors / surface

#[test]
fn get_rejects_a_non_box_handle() {
    let (a, b) = err_both("box.get_left(0)\n");
    for msg in [a, b] {
        assert!(msg.contains("expects a box handle"), "message: {msg}");
        assert!(msg.contains("got int"), "message: {msg}");
    }
}

#[test]
fn unimplemented_member_lists_supported_surface() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_frame_color(b, color.red)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(
            msg.contains("unknown member `box.set_frame_color`"),
            "message: {msg}"
        );
        assert!(msg.contains("box.set_text"), "message: {msg}");
    }
}

#[test]
fn box_value_has_its_own_type_and_display() {
    assert_eq!(Value::Box(3).to_string(), "<box 3>");
    assert_eq!(Value::Box(3), Value::Box(3));
    assert_ne!(Value::Box(3), Value::Box(4));
}

// ──────────────────────────── both engines

#[test]
fn interpreter_and_ir_agree_on_records() {
    let src = "\
b = box.new(0, close, bar_index + 1, close - 1, border_width=2)
box.set_extend(b, extend.right)
box.set_bgcolor(b, color.red)
c = box.copy(b)
box.set_left(c, 7)
";
    let (a, b) = both(src);
    assert_eq!(a.boxes.len(), b.boxes.len());
    for (ra, rb) in a.boxes.iter().zip(b.boxes.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.values.len(), b.values.len());
    for (i, (va, vb)) in a.values.iter().zip(b.values.iter()).enumerate() {
        assert_same(va, vb, &format!("values[{i}]"));
    }
}

#[test]
fn var_box_persists_its_handle_across_bars() {
    let src = "\
var box b = box.new(0, 0.0, 1, 1.0)
box.set_left(b, bar_index)
";
    let out = run_full(src);
    // The initializer runs once; the same record is mutated on later bars.
    assert_eq!(out.boxes.len(), 1);
    assert_eq!(out.boxes[0].bar, 0);
    assert_eq!(out.boxes[0].updated_bar, 2);
    assert_eq!(out.boxes[0].left, Value::Int(2));
}

#[test]
fn both_engines_reject_deleted_handle_identically() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
box.set_top(b, 1.0)
";
    let (a, b) = err_both(src);
    assert_eq!(a, b);
}

// ──────────────────────────── slice 36b: remainder

#[test]
fn box_all_returns_live_handles() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
c = box.new(1, 1.0, 2, 2.0)
box.delete(c)
box.all()
";
    let out = run_full(src);
    // `box.all` spans the whole run: one live `b` per bar (handles 0, 2, 4);
    // every `c` was deleted.
    match out.values.last().expect("value") {
        Value::Array(items) => assert_eq!(
            items.borrow().as_slice(),
            &[Value::Box(0), Value::Box(2), Value::Box(4)]
        ),
        other => panic!("expected an array from box.all, got {other:?}"),
    }
}

#[test]
fn box_all_is_empty_after_every_box_is_deleted() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.delete(b)
box.all()
";
    let out = run_full(src);
    match out.values.last().expect("value") {
        Value::Array(items) => assert!(items.borrow().is_empty()),
        other => panic!("expected an array from box.all, got {other:?}"),
    }
}

#[test]
fn set_border_style_and_closed() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_border_style(b, line.style_dashed)
box.set_closed(b, false)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.border_style, "dashed");
    assert!(!rec.closed);
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn set_border_style_rejects_unknown_value() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_border_style(b, \"zigzag\")
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be one of"), "message: {msg}");
        assert!(msg.contains("zigzag"), "message: {msg}");
    }
}

#[test]
fn set_lefttop_and_rightbottom() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_lefttop(b, 2, 3.5)
box.set_rightbottom(b, 4, 5.5)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(2));
    assert_eq!(rec.top, Value::Float(3.5));
    assert_eq!(rec.right, Value::Int(4));
    assert_eq!(rec.bottom, Value::Float(5.5));
}

#[test]
fn set_lefttop_named_args() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_lefttop(id=b, top=9.5, left=9)
";
    let out = run_full(src);
    assert_eq!(out.boxes[0].left, Value::Int(9));
    assert_eq!(out.boxes[0].top, Value::Float(9.5));
}

#[test]
fn set_xloc_replaces_both_borders_and_kind() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_xloc(b, 1000, 2000, xloc.bar_time)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(1000));
    assert_eq!(rec.right, Value::Int(2000));
    assert_eq!(rec.xloc, "bar_time");
}

#[test]
fn set_xloc_rejects_unknown_kind() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_xloc(b, 0, 1, \"pixels\")
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be one of"), "message: {msg}");
        assert!(msg.contains("pixels"), "message: {msg}");
    }
}

#[test]
fn set_top_left_point_uses_index_for_bar_index_xloc() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
p = chart.point.new(1000, 7, 3.5)
box.set_top_left_point(b, p)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(7));
    assert_eq!(rec.top, Value::Float(3.5));
}

#[test]
fn set_bottom_right_point_uses_index_for_bar_index_xloc() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
p = chart.point.from_index(9, 4.5)
box.set_bottom_right_point(b, p)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.right, Value::Int(9));
    assert_eq!(rec.bottom, Value::Float(4.5));
}

#[test]
fn point_setters_use_time_when_xloc_is_bar_time() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0, xloc=xloc.bar_time)
p = chart.point.from_time(1700000000000, 3.5)
box.set_top_left_point(b, p)
q = chart.point.new(1700000001000, 99, 4.5)
box.set_bottom_right_point(b, q)
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.left, Value::Int(1_700_000_000_000));
    assert_eq!(rec.top, Value::Float(3.5));
    assert_eq!(rec.right, Value::Int(1_700_000_001_000));
    assert_eq!(rec.bottom, Value::Float(4.5));
}

#[test]
fn point_setters_reject_a_non_point() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_top_left_point(b, 3)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("must be a chart.point"), "message: {msg}");
        assert!(msg.contains("got int"), "message: {msg}");
    }
}

#[test]
fn set_text_fields() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_text(b, \"zone\")
box.set_text_color(b, color.red)
box.set_text_font_family(b, \"monospace\")
box.set_text_formatting(b, \"bold\")
box.set_text_halign(b, text.align_left)
box.set_text_valign(b, text.align_bottom)
box.set_text_size(b, 14)
box.set_text_wrap(b, \"auto\")
";
    let out = run_full(src);
    let rec = &out.boxes[0];
    assert_eq!(rec.text, "zone");
    assert_eq!(rec.text_color, color("#f23645"));
    assert_eq!(rec.text_font_family, "monospace");
    assert_eq!(rec.text_formatting, "bold");
    assert_eq!(rec.text_halign, "align_left");
    assert_eq!(rec.text_valign, "align_bottom");
    assert_eq!(rec.text_size, Value::Int(14));
    assert_eq!(rec.text_wrap, "auto");
    assert!(out.values.last().expect("value").is_na());
}

#[test]
fn set_text_named_and_size_constant() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_text(id=b, text=\"hi\")
box.set_text_size(b, size.large)
";
    let out = run_full(src);
    assert_eq!(out.boxes[0].text, "hi");
    assert_eq!(out.boxes[0].text_size, Value::Int(16));
}

#[test]
fn set_text_size_rejects_a_non_numeric_value() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_text_size(b, true)
";
    let (a, b) = err_both(src);
    for msg in [a, b] {
        assert!(msg.contains("text_size"), "message: {msg}");
        assert!(msg.contains("must be an int"), "message: {msg}");
    }
}

#[test]
fn both_engines_agree_on_the_new_setters() {
    let src = "\
b = box.new(0, 0.0, 1, 1.0)
box.set_border_style(b, line.style_dotted)
box.set_closed(b, false)
box.set_lefttop(b, 2, 3.5)
box.set_rightbottom(b, 4, 5.5)
box.set_text(b, \"zone\")
box.set_text_color(b, color.red)
box.set_text_size(b, 14)
box.set_text_wrap(b, \"auto\")
p = chart.point.from_index(9, 4.5)
box.set_bottom_right_point(b, p)
box.all()
";
    let (a, b) = both(src);
    assert_eq!(a.boxes.len(), b.boxes.len());
    for (ra, rb) in a.boxes.iter().zip(b.boxes.iter()) {
        assert_eq!(ra, rb);
    }
    assert_eq!(a.values.len(), b.values.len());
    for (i, (va, vb)) in a.values.iter().zip(b.values.iter()).enumerate() {
        assert_same(va, vb, &format!("values[{i}]"));
    }
}
