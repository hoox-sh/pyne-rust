// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36c: `polyline.*` drawing objects — `new`/`delete`/`copy`/`all`,
//! `get_points`/`set_points`, the style setters, per-run records
//! (`EvalOutput::polylines`), and the `xloc`/style validation. No rendering;
//! hosts consume the records. Runs every case through both engines where the
//! script is expressible in the IR.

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

/// Run a script through both engines and return both outcomes.
fn both(src: &str) -> (pyne::eval::EvalOutput, pyne::eval::EvalOutput) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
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
    assert_eq!(a.polylines, b.polylines, "polyline records differ");
    let (x, y) = (a.values.last(), b.values.last());
    let same = match (x, y) {
        (Some(x), Some(y)) => (x.is_na() && y.is_na()) || x == y,
        (None, None) => true,
        _ => false,
    };
    assert!(same, "final values differ: {x:?} vs {y:?}");
}

// ──────────────────────────── polyline.new + records

#[test]
fn polyline_new_returns_handle_and_records_one_per_call_both() {
    let (a, b) = both("p = polyline.new(array.from(1, 2, 3))\n");
    assert_engines_agree(&a, &b);
    // Runs on every bar: one record per bar.
    assert_eq!(a.polylines.len(), 3);
    for (i, rec) in a.polylines.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert!(!rec.deleted);
    }
    // The values vector carries the last bar's handle, typed as a polyline.
    assert_eq!(a.values.last(), Some(&Value::Polyline(2)));
}

#[test]
fn polyline_new_records_defaults_both() {
    let (a, b) = both("polyline.new(array.from(1, 2))\n");
    assert_engines_agree(&a, &b);
    let rec = &a.polylines[0];
    assert_eq!(rec.points, vec![Value::Int(1), Value::Int(2)]);
    assert!(!rec.closed);
    assert_eq!(rec.xloc, "bar_index");
    assert_eq!(rec.color, color("#000000"));
    assert_eq!(rec.width, 1);
    assert_eq!(rec.style, "solid");
    assert!(!rec.force_overlay);
    assert!(!rec.curved);
    assert_eq!(rec.fill_color, None);
}

#[test]
fn polyline_new_named_v6_args_both() {
    let src = "\
p = polyline.new(points=array.from(1, 2), closed=true, xloc=xloc.bar_time,
                 line_color=color.red, line_width=2, line_style=line.style_dashed,
                 fill_color=color.blue, curved=true, force_overlay=true)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    let rec = &a.polylines[0];
    assert_eq!(rec.points, vec![Value::Int(1), Value::Int(2)]);
    assert!(rec.closed);
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.color, color("#f23645"));
    assert_eq!(rec.width, 2);
    assert_eq!(rec.style, "dashed");
    assert_eq!(rec.fill_color, Some(color("#2962ff")));
    assert!(rec.curved);
    assert!(rec.force_overlay);
}

#[test]
fn polyline_new_pyne_positional_order_both() {
    // PYNE handler order: points, closed, xloc, color, width, style.
    let src =
        "polyline.new(array.from(7), false, xloc.bar_time, color.orange, 3, line.style_dotted)\n";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    let rec = &a.polylines[0];
    assert_eq!(rec.points, vec![Value::Int(7)]);
    assert!(!rec.closed);
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.color, color("#ff6d00"));
    assert_eq!(rec.width, 3);
    assert_eq!(rec.style, "dotted");
}

#[test]
fn polyline_new_points_are_copied_not_aliased_both() {
    // PYNE `list(points)` copies the list; mutating the source afterwards
    // must not change the recorded polyline.
    let src = "\
pts = array.from(1, 2)
p = polyline.new(pts)
array.push(pts, 99)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert_eq!(rec.points, vec![Value::Int(1), Value::Int(2)]);
    }
}

#[test]
fn polyline_new_na_points_is_empty_both() {
    let (a, b) = both("polyline.new(na)\n");
    assert_engines_agree(&a, &b);
    assert!(a.polylines[0].points.is_empty());
}

#[test]
fn polyline_new_non_array_points_errors_both() {
    let (i, r) = err_both("polyline.new(5)\n");
    assert!(i.contains("must be an array"), "interp: {i}");
    assert!(r.contains("must be an array"), "ir: {r}");
}

// ──────────────────────────── get_points / set_points

#[test]
fn get_points_returns_a_copy_both() {
    // PYNE returns `list(pl.points)`: mutating the result must not touch the
    // record.
    let src = "\
p = polyline.new(array.from(1, 2))
g = polyline.get_points(p)
array.push(g, 3)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert_eq!(rec.points, vec![Value::Int(1), Value::Int(2)]);
    }
}

#[test]
fn get_points_returns_an_array_value_both() {
    let (a, b) = both("p = polyline.new(array.from(1, 2))\narray.size(polyline.get_points(p))\n");
    assert_engines_agree(&a, &b);
    assert_eq!(a.values.last(), Some(&Value::Int(2)));
}

#[test]
fn set_points_replaces_the_record_both() {
    let src = "\
p = polyline.new(array.from(1))
polyline.set_points(p, array.from(4, 5, 6))
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert_eq!(
            rec.points,
            vec![Value::Int(4), Value::Int(5), Value::Int(6)]
        );
    }
}

// ──────────────────────────── setters

#[test]
fn style_setters_mutate_the_record_both() {
    let src = "\
p = polyline.new(array.from(1))
polyline.set_closed(p, true)
polyline.set_curved(p, true)
polyline.set_force_overlay(p, true)
polyline.set_line_color(p, color.purple)
polyline.set_line_width(p, 4)
polyline.set_line_style(p, line.style_dashed)
polyline.set_xloc(p, xloc.bar_time)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert!(rec.closed);
        assert!(rec.curved);
        assert!(rec.force_overlay);
        assert_eq!(rec.color, color("#7b1fa2"));
        assert_eq!(rec.width, 4);
        assert_eq!(rec.style, "dashed");
        assert_eq!(rec.xloc, "bar_time");
        assert_eq!(rec.updated_bar, rec.bar);
    }
    // The setters return Pine's void (`na`).
    assert!(a.values.last().unwrap().is_na());
}

#[test]
fn set_fill_color_and_clear_both() {
    let src = "\
p = polyline.new(array.from(1))
polyline.set_fill_color(p, color.yellow)
polyline.set_fill_color(p, na)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert_eq!(rec.fill_color, None);
    }
}

#[test]
fn set_fill_color_stores_verbatim_both() {
    let src = "\
p = polyline.new(array.from(1))
polyline.set_fill_color(p, color.yellow)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for rec in &a.polylines {
        assert_eq!(rec.fill_color, Some(color("#fdd835")));
    }
}

#[test]
fn series_args_are_snapshotted_both() {
    let src =
        "polyline.new(array.from(1), false, xloc.bar_index, color.red, bar_index, \"solid\")\n";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    let widths: Vec<i64> = a.polylines.iter().map(|r| r.width).collect();
    assert_eq!(widths, vec![0, 1, 2]);
}

// ──────────────────────────── delete / copy / all

#[test]
fn delete_marks_the_record_both() {
    let (a, b) = both("p = polyline.new(array.from(1))\npolyline.delete(p)\n");
    assert_engines_agree(&a, &b);
    assert_eq!(a.polylines.len(), 3);
    for rec in &a.polylines {
        assert!(rec.deleted);
        assert_eq!(rec.updated_bar, rec.bar);
    }
    assert!(a.values.last().unwrap().is_na());
}

#[test]
fn operations_on_deleted_polyline_error_both() {
    let (i, r) =
        err_both("p = polyline.new(array.from(1))\npolyline.delete(p)\npolyline.get_points(p)\n");
    assert!(i.contains("has been deleted"), "interp: {i}");
    assert!(r.contains("has been deleted"), "ir: {r}");
}

#[test]
fn operations_on_unknown_handle_error_both() {
    // A bare int is not a polyline handle (handles are a distinct value kind).
    let (i, r) = err_both("polyline.delete(7)\n");
    assert!(i.contains("expects a polyline handle"), "interp: {i}");
    assert!(r.contains("expects a polyline handle"), "ir: {r}");
}

#[test]
fn copy_clones_fields_and_is_independent_both() {
    let src = "\
p = polyline.new(array.from(1, 2), true, xloc.bar_time, color.red, 3, line.style_dashed, false, color.blue, true)
q = polyline.copy(p)
polyline.set_line_width(q, 9)
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    for i in (0..a.polylines.len()).step_by(2) {
        let p = &a.polylines[i];
        let q = &a.polylines[i + 1];
        assert_eq!(p.width, 3);
        assert_eq!(q.width, 9);
        assert_eq!(p.points, q.points);
        assert_eq!(p.closed, q.closed);
        assert_eq!(p.xloc, q.xloc);
        assert_eq!(p.color, q.color);
        assert_eq!(p.style, q.style);
        assert_eq!(p.fill_color, q.fill_color);
        assert_eq!(p.curved, q.curved);
        assert_eq!(p.force_overlay, q.force_overlay);
        assert!(!q.deleted);
    }
}

#[test]
fn all_returns_only_live_handles_both() {
    let src = "\
p1 = polyline.new(array.from(1))
p2 = polyline.new(array.from(2))
polyline.delete(p1)
array.size(polyline.all())
";
    let (a, b) = both(src);
    assert_engines_agree(&a, &b);
    // One live polyline per bar accumulates across the run (PYNE's registry
    // too).
    assert_eq!(a.values.last(), Some(&Value::Int(3)));
    // Two records per bar; the first of each pair is deleted.
    assert_eq!(a.polylines.len(), 6);
    for i in (0..6).step_by(2) {
        assert!(a.polylines[i].deleted);
        assert!(!a.polylines[i + 1].deleted);
    }
}

// ──────────────────────────── validation / value identity

#[test]
fn invalid_xloc_and_style_error_both() {
    let (i, r) = err_both("polyline.new(array.from(1), false, \"nope\")\n");
    assert!(
        i.contains("must be one of bar_index, bar_time"),
        "interp: {i}"
    );
    assert!(r.contains("must be one of bar_index, bar_time"), "ir: {r}");

    let (i, r) =
        err_both("polyline.new(array.from(1), false, xloc.bar_index, color.red, 1, \"zigzag\")\n");
    assert!(
        i.contains("must be one of solid, dashed, dotted"),
        "interp: {i}"
    );
    assert!(
        r.contains("must be one of solid, dashed, dotted"),
        "ir: {r}"
    );
}

#[test]
fn polyline_handle_is_its_own_value_kind() {
    assert_eq!(format!("{}", Value::Polyline(7)), "<polyline 7>");
    assert_ne!(Value::Polyline(1), Value::Int(1));
    assert_eq!(Value::Polyline(1), Value::Polyline(1));
    assert!(!Value::Polyline(0).is_na());
}
