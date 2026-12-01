// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11b: `label.*` drawing objects — `new`/`delete`/`set_*`/`get_*`,
//! per-run records (`EvalOutput::labels`), and the `yloc`/`label.style_*`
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

// ──────────────────────────── label.new + records

#[test]
fn label_new_returns_handle_and_records_one_label_per_call() {
    let out = run_full("l = label.new(0, 10.0, \"hi\")\n");
    // Runs on every bar: one record per bar.
    assert_eq!(out.labels.len(), 3);
    for (i, rec) in out.labels.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert!(!rec.deleted);
    }
    // The values vector carries the last bar's handle.
    assert_eq!(out.values.last(), Some(&Value::Int(2)));
}

#[test]
fn label_new_records_defaults() {
    let out = run_full("label.new(1, 2.5, \"txt\")\n");
    let rec = &out.labels[0];
    assert_eq!(rec.x, Value::Int(1));
    assert_eq!(rec.y, Value::Float(2.5));
    assert_eq!(rec.text, "txt");
    assert_eq!(rec.xloc, "bar_index");
    assert_eq!(rec.yloc, "price");
    assert_eq!(rec.style, "label_center");
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(
        rec.textcolor,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(rec.size, Value::Str(std::rc::Rc::from("auto".to_string())));
    assert_eq!(rec.textalign, "align_center");
    assert_eq!(rec.textvalign, "align_center");
    assert_eq!(rec.text_font_family, "default");
    assert_eq!(rec.text_formatting, "");
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("rgba(0,0,0,0)".to_string()))
    );
    assert_eq!(rec.border_width, 0);
    assert_eq!(rec.border_style, "solid");
    assert_eq!(rec.tooltip, "");
    assert!(!rec.force_overlay);
}

#[test]
fn label_new_026_style_named_args() {
    // The shape 026_str_macd_plus_bb_plus_rsi.pine uses.
    let src = "\
indicator(\"lbl\", overlay=true)
if close > open
    label.new(bar_index, low, 'Buy', color=color.green, style=label.style_label_up, textcolor=color.white, size=size.small)
";
    let out = run_full(src);
    // All three bars rise in the fixture, so all three fire.
    assert_eq!(out.labels.len(), 3);
    let rec = &out.labels[0];
    assert_eq!(rec.text, "Buy");
    assert_eq!(rec.style, "label_up");
    assert_eq!(rec.size, Value::Int(10)); // size.small
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#22ab94".to_string()))
    );
    assert_eq!(
        rec.textcolor,
        Value::Color(std::rc::Rc::from("#ffffff".to_string()))
    );
}

#[test]
fn label_new_all_named_and_yloc() {
    let src = "\
indicator(\"t\")
l = label.new(x=3, y=9.5, text=\"hi\", xloc=xloc.bar_index, yloc=yloc.abovebar, color=color.red,
    style=label.style_label_down, textcolor=color.white, size=size.large,
    textalign=text.align_right, tooltip=\"tip\")
";
    let out = run_full(src);
    let rec = &out.labels[0];
    assert_eq!(rec.xloc, "bar_index");
    assert_eq!(rec.yloc, "abovebar");
    assert_eq!(rec.style, "label_down");
    assert_eq!(rec.size, Value::Int(16)); // size.large
    assert_eq!(rec.textalign, "align_right");
    assert_eq!(rec.tooltip, "tip");
}

#[test]
fn label_new_time_xloc_and_belowbar() {
    let out = run_full("l = label.new(time, 1.0, \"t\", xloc=xloc.bar_time, yloc=yloc.belowbar)\n");
    assert_eq!(out.labels[0].x, Value::Int(100_000));
    assert_eq!(out.labels[0].xloc, "bar_time");
    assert_eq!(out.labels[0].yloc, "belowbar");
}

#[test]
fn series_args_are_snapshotted_at_call_time() {
    // y = close: the record must hold this bar's close, not a live series.
    let out = run_full("l = label.new(bar_index, close, \"c\")\n");
    let closes = [11.0, 14.0, 15.0];
    for (rec, c) in out.labels.iter().zip(closes) {
        assert_eq!(rec.y, Value::Float(c));
    }
}

#[test]
fn text_is_coerced_and_na_becomes_empty() {
    let out = run_full("a = label.new(0, 1.0, 42)\nb = label.new(0, 1.0, na)\n");
    assert_eq!(out.labels[0].text, "42");
    assert_eq!(out.labels[1].text, "");
}

#[test]
fn handles_are_values_arrays_and_calls() {
    let out = run_full(
        "f(id) => label.set_x(id, 7)\n\
         h1 = label.new(0, 1.0, \"a\")\n\
         h2 = label.new(0, 1.0, \"b\")\n\
         f(h2)\n\
         arr = array.from(h1, h2)\n\
         sz = array.size(arr)\n",
    );
    assert_eq!(out.values.last(), Some(&Value::Int(2)));
    assert_eq!(out.labels.len(), 6);
    // h2 drives records 1, 3, 5 (one per bar); h1 untouched.
    assert_eq!(out.labels[1].x, Value::Int(7));
    assert_eq!(out.labels[0].x, Value::Int(0));
}

// ──────────────────────────── set_* family

#[test]
fn set_xy_updates_record_and_updated_bar() {
    let src = "\
l = label.new(0, 1.0, \"t\")
if bar_index == 1
    label.set_xy(l, 3, 30.0)
";
    let out = run_full(src);
    assert_eq!(out.labels[0].x, Value::Int(0));
    assert_eq!(out.labels[0].updated_bar, 0);
    let rec = &out.labels[1];
    assert_eq!(rec.x, Value::Int(3));
    assert_eq!(rec.y, Value::Float(30.0));
    assert_eq!(rec.bar, 1);
    assert_eq!(rec.updated_bar, 1);
}

#[test]
fn handle_persists_across_bars_and_records_updated_bar() {
    let src = "\
var l = na
if bar_index == 0
    l := label.new(0, 1.0, \"t\")
if bar_index == 1
    label.set_y(l, 77.0)
if bar_index == 2
    label.delete(l)
";
    let out = run_full(src);
    assert_eq!(out.labels.len(), 1);
    let rec = &out.labels[0];
    assert_eq!(rec.y, Value::Float(77.0));
    assert!(rec.deleted);
    assert_eq!(rec.bar, 0);
    assert_eq!(rec.updated_bar, 2);
}

#[test]
fn set_singles_update_record() {
    let src = "\
l = label.new(0, 1.0, \"t\")
if bar_index == 0
    label.set_x(l, 11)
    label.set_y(l, 12.5)
    label.set_text(l, \"u\")
    label.set_textcolor(l, #00ff00)
    label.set_color(l, #ff0000)
    label.set_style(l, label.style_label_down)
    label.set_size(l, size.huge)
    label.set_textalign(l, text.align_left)
    label.set_tooltip(l, \"ping\")
";
    let out = run_full(src);
    let rec = &out.labels[0];
    assert_eq!(rec.x, Value::Int(11));
    assert_eq!(rec.y, Value::Float(12.5));
    assert_eq!(rec.text, "u");
    assert_eq!(
        rec.textcolor,
        Value::Color(std::rc::Rc::from("#00ff00".to_string()))
    );
    assert_eq!(
        rec.color,
        Value::Color(std::rc::Rc::from("#ff0000".to_string()))
    );
    assert_eq!(rec.style, "label_down");
    assert_eq!(rec.size, Value::Int(20)); // size.huge
    assert_eq!(rec.textalign, "align_left");
    assert_eq!(rec.tooltip, "ping");
}

#[test]
fn set_xloc_yloc_and_aliases_update_record() {
    let src = "\
l = label.new(0, 1.0, \"t\")
label.set_xloc(l, xloc.bar_time)
label.set_yloc(l, yloc.belowbar)
label.set_text_halign(l, text.align_right)
label.set_text_size(l, 8)
label.set_text_valign(l, text.align_top)
label.set_text_font_family(l, \"monospace\")
label.set_text_formatting(l, \"bold\")
label.set_border_color(l, #123456)
label.set_border_width(l, 2)
label.set_border_style(l, \"dashed\")
";
    let out = run_full(src);
    let rec = &out.labels[0];
    assert_eq!(rec.xloc, "bar_time");
    assert_eq!(rec.yloc, "belowbar");
    assert_eq!(rec.textalign, "align_right");
    assert_eq!(rec.size, Value::Int(8));
    assert_eq!(rec.textvalign, "align_top");
    assert_eq!(rec.text_font_family, "monospace");
    assert_eq!(rec.text_formatting, "bold");
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("#123456".to_string()))
    );
    assert_eq!(rec.border_width, 2);
    assert_eq!(rec.border_style, "dashed");
}

#[test]
fn textalign_and_text_halign_kwargs_and_setter_agree() {
    // textalign kwarg and text_halign kwarg both land in `textalign`.
    let out = run_full("l = label.new(0, 1.0, \"t\", textalign=text.align_left)\n");
    assert_eq!(out.labels[0].textalign, "align_left");
    let out = run_full("l = label.new(0, 1.0, \"t\", text_halign=text.align_right)\n");
    assert_eq!(out.labels[0].textalign, "align_right");
    // set_textalign and set_text_halign are the same field.
    let out =
        run_full("l = label.new(0, 1.0, \"t\")\nlabel.set_text_halign(l, text.align_bottom)\n");
    assert_eq!(out.labels[0].textalign, "align_bottom");
}

#[test]
fn size_kwarg_and_text_size_kwarg_and_points() {
    let out = run_full("l = label.new(0, 1.0, \"t\", size=20)\n");
    assert_eq!(out.labels[0].size, Value::Int(20));
    // text_size wins over size (PYNE precedence).
    let out = run_full("l = label.new(0, 1.0, \"t\", size=10, text_size=14)\n");
    assert_eq!(out.labels[0].size, Value::Int(14));
    // Integral floats are normalized to int.
    let out = run_full("l = label.new(0, 1.0, \"t\", size=16.0)\n");
    assert_eq!(out.labels[0].size, Value::Int(16));
    // String sizes pass through verbatim.
    let out = run_full("l = label.new(0, 1.0, \"t\", size=size.auto)\n");
    assert_eq!(
        out.labels[0].size,
        Value::Str(std::rc::Rc::from("auto".to_string()))
    );
}

#[test]
fn force_overlay_kwarg_is_recorded() {
    let out = run_full("l = label.new(0, 1.0, \"t\", force_overlay=true)\n");
    assert!(out.labels[0].force_overlay);
    let out = run_full("l = label.new(0, 1.0, \"t\")\n");
    assert!(!out.labels[0].force_overlay);
}

#[test]
fn set_returns_na() {
    let out = run_full("l = label.new(0, 1.0, \"t\")\nr = label.set_x(l, 9)\n");
    assert!(matches!(out.values.last(), Some(Value::Na)));
}

// ──────────────────────────── get_* family

#[test]
fn get_xy_text_roundtrip() {
    let mk = |probe: &str| run_full(&format!("l = label.new(3, 4.5, \"hello\")\n{probe}\n"));
    assert_eq!(mk("a = label.get_x(l)").values.last(), Some(&Value::Int(3)));
    assert_eq!(
        mk("b = label.get_y(l)").values.last(),
        Some(&Value::Float(4.5))
    );
    assert_eq!(
        mk("c = label.get_text(l)").values.last(),
        Some(&Value::Str(std::rc::Rc::from("hello".to_string())))
    );
}

// ──────────────────────────── delete

#[test]
fn delete_marks_record_and_blocks_reuse() {
    let src = "\
l = label.new(0, 1.0, \"t\")
if bar_index == 0
    label.delete(l)
";
    let out = run_full(src);
    assert!(out.labels[0].deleted);
    assert_eq!(out.labels[0].updated_bar, 0);
    expect_err(
        "l = label.new(0, 1.0, \"t\")\nlabel.delete(l)\nlabel.delete(l)\n",
        "has been deleted",
    );
}

#[test]
fn delete_unknown_handle_errors() {
    expect_err("label.delete(42)\n", "was not created in this run");
    expect_err("label.delete(-1)\n", "was not created in this run");
    expect_err("label.delete(na)\n", "expects a label handle");
    expect_err("label.delete(\"l\")\n", "expects a label handle");
}

#[test]
fn set_and_get_on_deleted_label_error() {
    expect_err(
        "l = label.new(0, 1.0, \"t\")\nlabel.delete(l)\nlabel.set_x(l, 9)\n",
        "has been deleted",
    );
    expect_err(
        "l = label.new(0, 1.0, \"t\")\nlabel.delete(l)\nlabel.get_x(l)\n",
        "has been deleted",
    );
    expect_err(
        "l = label.new(0, 1.0, \"t\")\nlabel.delete(l)\nlabel.get_text(l)\n",
        "has been deleted",
    );
}

#[test]
fn set_and_get_on_unknown_label_error() {
    expect_err("label.set_x(99, 1)\n", "was not created in this run");
    expect_err("label.get_x(99)\n", "was not created in this run");
    expect_err("label.get_y(99)\n", "was not created in this run");
    expect_err("label.get_text(99)\n", "was not created in this run");
    expect_err("label.set_xy(99, 1, 2)\n", "was not created in this run");
    expect_err("label.set_text(99, \"t\")\n", "was not created in this run");
    expect_err(
        "label.set_textcolor(99, #ff0000)\n",
        "was not created in this run",
    );
    expect_err(
        "label.set_color(99, #ff0000)\n",
        "was not created in this run",
    );
    expect_err(
        "label.set_textalign(99, text.align_left)\n",
        "was not created in this run",
    );
    expect_err(
        "label.set_yloc(99, yloc.abovebar)\n",
        "was not created in this run",
    );
    expect_err(
        "label.set_style(99, label.style_label_up)\n",
        "was not created in this run",
    );
    expect_err("label.set_size(99, 10)\n", "was not created in this run");
    expect_err(
        "label.set_tooltip(99, \"t\")\n",
        "was not created in this run",
    );
    expect_err(
        "label.set_border_width(99, 2)\n",
        "was not created in this run",
    );
}

// ──────────────────────────── constants

#[test]
fn yloc_and_label_style_constants() {
    let cases: &[(&str, &str)] = &[
        ("yloc.price", "price"),
        ("yloc.abovebar", "abovebar"),
        ("yloc.belowbar", "belowbar"),
        ("label.style_label_up", "label_up"),
        ("label.style_label_down", "label_down"),
        ("label.style_label_left", "label_left"),
        ("label.style_label_right", "label_right"),
        ("label.style_label_center", "label_center"),
        ("label.style_none", "none"),
        ("label.style_xcross", "xcross"),
        ("label.style_cross", "cross"),
        ("label.style_circle", "circle"),
        ("label.style_square", "square"),
        ("label.style_diamond", "diamond"),
        ("label.style_flag", "flag"),
        ("label.style_arrowup", "arrowup"),
        ("label.style_arrowdown", "arrowdown"),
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
    expect_err("a = yloc.nowhere\n", "unknown member `yloc.nowhere`");
    expect_err(
        "a = label.style_wiggly\n",
        "unknown member `label.style_wiggly`",
    );
    expect_err(
        "a = label.frobnicate\n",
        "unknown member `label.frobnicate`",
    );
    expect_err(
        "a = label.bogus_member\n",
        "unknown member `label.bogus_member`",
    );
}

// ──────────────────────────── argument validation

#[test]
fn wrong_types_and_values_error() {
    expect_err("label.new(\"a\", 1.0, \"t\")\n", "must be a number");
    expect_err("label.new(0, \"a\", \"t\")\n", "must be a number");
    expect_err(
        "label.new(0, 1.0, \"t\", xloc=\"hourly\")\n",
        "must be one of bar_index, bar_time",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", yloc=\"middle\")\n",
        "must be one of price, abovebar, belowbar",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", style=\"wiggly\")\n",
        "must be one of label_up, label_down",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", textalign=\"left\")\n",
        "must be one of align_left",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", size=true)\n",
        "must be an int (points) or a string",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", size=2.5)\n",
        "must be an int (points) or a string",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", border_style=\"thick\")\n",
        "must be one of solid, dashed, dotted",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", border_width=2.5)\n",
        "must be int",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", force_overlay=\"yes\")\n",
        "must be bool",
    );
}

#[test]
fn arity_and_named_arg_errors() {
    expect_err("label.new()\n", "missing required argument `x`");
    expect_err("label.new(0)\n", "missing required argument `y`");
    // text is optional (PYNE defaults it to "")
    let out = run_full("l = label.new(0, 1.0)\n");
    assert_eq!(out.labels[0].text, "");
    // 11 positional params (x … tooltip) then the named-only extras.
    expect_err(
        "label.new(0, 1.0, \"t\", 0, 0, \"#fff\", \"label_up\", \"#000\", 10, \"align_center\", \"tt\", \"a\", \"b\", \"c\", \"d\", \"e\", \"f\", 1, \"solid\", true, \"g\")\n",
        "at most 20",
    );
    expect_err(
        "label.new(0, 1.0, \"t\", frobnicate=1)\n",
        "unknown named argument `frobnicate`",
    );
    expect_err(
        "label.set_x(label.new(0, 1.0, \"t\"))\n",
        "missing required argument",
    );
}

#[test]
fn set_wrong_value_types_error() {
    let mk = |body: &str| format!("l = label.new(0, 1.0, \"t\")\n{body}");
    expect_err(&mk("label.set_x(l, \"a\")"), "must be a number");
    // set_text coerces numbers to strings (PYNE `str(text)`)
    let out = run_full(&mk("label.set_text(l, 42)"));
    assert_eq!(out.labels[0].text, "42");
    expect_err(&mk("label.set_style(l, \"wiggly\")"), "must be one of");
    expect_err(&mk("label.set_yloc(l, \"up\")"), "must be one of");
    expect_err(&mk("label.set_size(l, true)"), "must be an int (points)");
    expect_err(
        &mk("label.set_border_style(l, \"thick\")"),
        "must be one of",
    );
    expect_err(&mk("label.set_textalign(l, \"left\")"), "must be one of");
}

#[test]
fn delete_and_set_unknown_named_args_error() {
    expect_err(
        "label.delete(id=1, extra=2)\n",
        "unknown named argument `extra`",
    );
    expect_err(
        "label.set_x(id=1, x=2, extra=3)\n",
        "unknown named argument `extra`",
    );
}

// ──────────────────────────── IR parity

#[test]
fn ir_parity_records_and_values() {
    let src = "\
indicator(\"label parity\")
l = label.new(bar_index, low, \"buy\", yloc=yloc.belowbar, xloc=xloc.bar_index, color=color.green, style=label.style_label_up, textcolor=color.white, size=size.small, textalign=text.align_center, tooltip=\"tip\")
if bar_index == 1
    label.set_y(l, high)
    label.set_style(l, label.style_label_down)
p = label.get_y(l)
label.get_text(l)
";
    let (a, b) = both(src);
    assert_eq!(a.labels.len(), b.labels.len());
    assert_eq!(a.labels, b.labels);
    assert_eq!(a.values, b.values);
}

#[test]
fn ir_parity_delete_and_error() {
    let src = "l = label.new(0, 1.0, \"t\")\nlabel.delete(l)\nlabel.get_x(l)\n";
    let (ea, eb) = err_both(src);
    assert!(ea.contains("has been deleted"), "interp: {ea}");
    assert!(eb.contains("has been deleted"), "ir: {eb}");
}

#[test]
fn ir_parity_defaults_and_handles() {
    let src = "l1 = label.new(0, 1.0, \"a\")\nl2 = label.new(3, 3.0, \"b\", yloc=yloc.abovebar, xloc=xloc.bar_time, size=20, force_overlay=true)\nlabel.get_text(l2)\n";
    let (a, b) = both(src);
    assert_eq!(a.labels, b.labels);
    assert_eq!(a.labels.len(), 6); // 2 labels × 3 bars
    assert_eq!(a.values, b.values);
}

#[test]
fn ir_parity_full_surface() {
    let src = "\
indicator(\"label surface\")
l = label.new(0, 1.0, \"t\")
label.set_xy(l, 5, 6.0)
label.set_text(l, \"u\")
label.set_textcolor(l, #ff0000)
label.set_color(l, #00ff00)
label.set_style(l, label.style_circle)
label.set_size(l, size.normal)
label.set_text_size(l, 14)
label.set_textalign(l, text.align_right)
label.set_text_valign(l, text.align_top)
label.set_text_font_family(l, \"mono\")
label.set_text_formatting(l, \"bold\")
label.set_tooltip(l, \"tip\")
label.set_xloc(l, xloc.bar_time)
label.set_yloc(l, yloc.belowbar)
label.set_border_color(l, #010203)
label.set_border_width(l, 3)
label.set_border_style(l, \"dotted\")
label.get_x(l)
";
    let (a, b) = both(src);
    assert_eq!(a.labels, b.labels);
    assert_eq!(a.values, b.values);
}

// ──────────────────────────── 026-flavored integration

#[test]
fn macd_bb_rsi_label_pattern_from_026() {
    // Reduced from 026_str_macd_plus_bb_plus_rsi.pine: label.new on entry
    // bars with style/size/textcolor named args, yloc default.
    let src = "\
indicator(\"lbl\", overlay=true)
if close > open
    label.new(bar_index, low, 'Buy', color=color.green, style=label.style_label_up, textcolor=color.white, size=size.small)
if close < open
    label.new(bar_index, high, 'Sell', color=color.red, style=label.style_label_down, textcolor=color.white, size=size.small)
";
    let out = run_full(src);
    assert_eq!(out.labels.len(), 3); // 3 bars, all same-direction
    for rec in &out.labels {
        assert_eq!(rec.xloc, "bar_index");
        assert_eq!(rec.yloc, "price");
        assert_eq!(rec.size, Value::Int(10));
        assert_eq!(
            rec.textcolor,
            Value::Color(std::rc::Rc::from("#ffffff".to_string()))
        );
        assert!(rec.style == "label_up" || rec.style == "label_down");
    }
}
