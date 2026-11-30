// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11c: `table.*` drawing objects — `new`/`cell`/`clear`/`delete`,
//! table-level setters, `position.*` constants, and per-run records
//! (`EvalOutput::tables`). No rendering; hosts consume the records.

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

// ──────────────────────────── table.new + records

#[test]
fn table_new_returns_handle_and_records_one_table_per_call() {
    let out = run_full("t = table.new(position.top_left, 2, 3)\n");
    // Runs on every bar: one record per bar.
    assert_eq!(out.tables.len(), 3);
    for (i, rec) in out.tables.iter().enumerate() {
        assert_eq!(rec.handle, i);
        assert_eq!(rec.bar, i);
        assert_eq!(rec.updated_bar, i);
        assert!(!rec.deleted);
        assert!(rec.cells.is_empty());
    }
    assert_eq!(out.values.last(), Some(&Value::Int(2)));
}

#[test]
fn table_new_records_defaults() {
    let out = run_full("table.new(position.top_left, 2, 3)\n");
    let rec = &out.tables[0];
    assert_eq!(rec.position, "top_left");
    assert_eq!(rec.columns, 2);
    assert_eq!(rec.rows, 3);
    assert_eq!(
        rec.bgcolor,
        Value::Color(std::rc::Rc::from("rgba(255,255,255,255)".to_string()))
    );
    assert_eq!(
        rec.frame_color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(rec.frame_width, 1);
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(rec.border_width, 1);
    assert!(!rec.force_overlay);
}

#[test]
fn table_new_positional_args() {
    let out = run_full(
        "t = table.new(position.bottom_right, 4, 5, #112233, #445566, 2, #778899, 3, true)\n",
    );
    let rec = &out.tables[0];
    assert_eq!(rec.position, "bottom_right");
    assert_eq!(rec.columns, 4);
    assert_eq!(rec.rows, 5);
    assert_eq!(
        rec.bgcolor,
        Value::Color(std::rc::Rc::from("#112233".to_string()))
    );
    assert_eq!(
        rec.frame_color,
        Value::Color(std::rc::Rc::from("#445566".to_string()))
    );
    assert_eq!(rec.frame_width, 2);
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("#778899".to_string()))
    );
    assert_eq!(rec.border_width, 3);
    assert!(rec.force_overlay);
}

#[test]
fn table_new_013_shape() {
    // The exact named-arg shape used by 013_lib_debugconsole.pine.
    let src = "\
indicator(\"t\")
var table t = table.new(
    position=position.bottom_left,
    columns=1,
    rows=1,
    bgcolor=color.new(color.black, 20),
    frame_color=color.gray,
    frame_width=3,
    border_color=color.gray,
    border_width=2)
";
    let out = run_full(src);
    assert_eq!(out.tables.len(), 1); // var → created once, on bar 0
    let rec = &out.tables[0];
    assert_eq!(rec.position, "bottom_left");
    assert_eq!(rec.columns, 1);
    assert_eq!(rec.rows, 1);
    assert_eq!(rec.frame_width, 3);
    assert_eq!(rec.border_width, 2);
    assert_eq!(
        rec.frame_color,
        Value::Color(std::rc::Rc::from("#787b86".to_string()))
    );
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("#787b86".to_string()))
    );
}

#[test]
fn position_constants_all_nine() {
    for (name, value) in [
        ("top_left", "top_left"),
        ("top_center", "top_center"),
        ("top_right", "top_right"),
        ("middle_left", "middle_left"),
        ("middle_center", "middle_center"),
        ("middle_right", "middle_right"),
        ("bottom_left", "bottom_left"),
        ("bottom_center", "bottom_center"),
        ("bottom_right", "bottom_right"),
    ] {
        let src = format!("table.new(position.{name}, 1, 1)\n");
        let out = run_full(&src);
        assert_eq!(out.tables[0].position, value, "position.{name}");
    }
}

#[test]
fn position_unknown_member_errors() {
    expect_err(
        "table.new(position.sideways, 1, 1)\n",
        "unknown member `position.sideways`",
    );
}

#[test]
fn invalid_position_value_errors() {
    expect_err("table.new(\"up\", 1, 1)\n", "must be one of top_left");
    expect_err("table.new(5, 1, 1)\n", "must be string");
}

#[test]
fn invalid_dimensions_error() {
    expect_err(
        "table.new(position.top_left, 0, 1)\n",
        "must be a positive integer",
    );
    expect_err(
        "table.new(position.top_left, -2, 1)\n",
        "must be a positive integer",
    );
    expect_err("table.new(position.top_left, 1.5, 1)\n", "must be int");
    expect_err("table.new(position.top_left, na, 1)\n", "must be int");
    expect_err(
        "table.new(position.top_left, 1, 0)\n",
        "must be a positive integer",
    );
}

#[test]
fn missing_required_args_error() {
    expect_err("table.new()\n", "missing required argument `position`");
    expect_err(
        "table.new(position.top_left)\n",
        "missing required argument `columns`",
    );
    expect_err(
        "table.new(position.top_left, 1)\n",
        "missing required argument `rows`",
    );
}

#[test]
fn integral_float_dimensions_accepted() {
    let out = run_full("table.new(position.top_left, 2.0, 3.0)\n");
    assert_eq!(out.tables[0].columns, 2);
    assert_eq!(out.tables[0].rows, 3);
}

#[test]
fn force_overlay_must_be_bool() {
    expect_err(
        "table.new(position.top_left, 1, 1, force_overlay=1)\n",
        "force_overlay` must be bool",
    );
}

// ──────────────────────────── table.cell + cells

#[test]
fn cell_creates_and_updates_in_place() {
    let src = "\
t = table.new(position.top_left, 2, 2)
table.cell(t, 0, 0, \"a\")
table.cell(t, 0, 0, \"b\", bgcolor=#112233)
";
    let out = run_full(src);
    let rec = out.tables.last().unwrap();
    assert_eq!(rec.cells.len(), 1);
    assert_eq!(rec.cells[0].text, "b");
    assert_eq!(
        rec.cells[0].bgcolor,
        Value::Color(std::rc::Rc::from("#112233".to_string()))
    );
    assert_eq!(rec.cells[0].column, 0);
    assert_eq!(rec.cells[0].row, 0);
}

#[test]
fn cell_named_args_013_shape() {
    // The exact named-arg shape 013_lib_debugconsole.pine uses.
    let src = "\
var table t = table.new(position=position.bottom_left, columns=1, rows=1)
table.cell(
     table_id=t,
     column=0,
     row=0,
     text='',
     width=100,
     height=95,
     text_color=color.silver,
     text_halign=text.align_left,
     text_valign=text.align_bottom,
     text_size=size.normal,
     bgcolor=color.new(color.black, 0))
";
    let out = run_full(src);
    let rec = out.tables.last().unwrap();
    assert_eq!(rec.cells.len(), 1);
    let cell = &rec.cells[0];
    assert_eq!(cell.text, "");
    assert_eq!(cell.width, Some(Value::Int(100)));
    assert_eq!(cell.height, Some(Value::Int(95)));
    assert_eq!(
        cell.text_color,
        Value::Color(std::rc::Rc::from("#b2b5be".to_string()))
    );
    assert_eq!(cell.text_halign, "align_left");
    assert_eq!(cell.text_valign, "align_bottom");
    assert_eq!(cell.text_size, Value::Int(12)); // size.normal
}

#[test]
fn cell_records_cell_position_per_bar() {
    let out = run_full("t = table.new(position.top_left, 3, 3)\ntable.cell(t, 1, 2, \"x\")\n");
    // 3 bars → 3 tables, one cell each
    assert_eq!(out.tables.len(), 3);
    for (i, rec) in out.tables.iter().enumerate() {
        assert_eq!(rec.bar, i);
        assert_eq!(rec.cells.len(), 1);
        assert_eq!(rec.cells[0].column, 1);
        assert_eq!(rec.cells[0].row, 2);
    }
}

#[test]
fn cell_out_of_range_errors() {
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.cell(t, 2, 0, \"x\")\n",
        "out of range",
    );
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.cell(t, 0, 2, \"x\")\n",
        "out of range",
    );
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.cell(t, -1, 0, \"x\")\n",
        ">= 0",
    );
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.cell(t, 1.5, 0, \"x\")\n",
        "must be int",
    );
}

#[test]
fn cell_default_fields() {
    let out = run_full("t = table.new(position.top_left, 1, 1)\ntable.cell(t, 0, 0, \"hi\")\n");
    let cell = &out.tables[0].cells[0];
    assert_eq!(cell.text, "hi");
    assert_eq!(
        cell.text_color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(
        cell.bgcolor,
        Value::Color(std::rc::Rc::from("rgba(255,255,255,255)".to_string()))
    );
    assert_eq!(
        cell.border_color,
        Value::Color(std::rc::Rc::from("#000000".to_string()))
    );
    assert_eq!(cell.border_width, 1);
    assert_eq!(cell.width, None);
    assert_eq!(cell.height, None);
    assert_eq!(cell.text_halign, "align_left");
    assert_eq!(cell.text_valign, "align_top");
    assert_eq!(
        cell.text_size,
        Value::Str(std::rc::Rc::from("auto".to_string()))
    );
    assert_eq!(cell.text_font_family, "default");
    assert_eq!(cell.text_formatting, "");
    assert_eq!(cell.tooltip, "");
}

#[test]
fn cell_text_is_str_coerced() {
    let out = run_full("t = table.new(position.top_left, 1, 1)\ntable.cell(t, 0, 0, 42)\n");
    assert_eq!(out.tables[0].cells[0].text, "42");
}

#[test]
fn cell_bad_halign_errors() {
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.cell(t, 0, 0, \"x\", text_halign=\"sideways\")\n",
        "text_halign` must be one of",
    );
}

#[test]
fn cell_width_height_must_be_non_negative_int() {
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.cell(t, 0, 0, \"x\", width=-1)\n",
        "width` must be a non-negative integer",
    );
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.cell(t, 0, 0, \"x\", height=2.5)\n",
        "height` must be a non-negative integer",
    );
}

// ──────────────────────────── cell_set_* family

#[test]
fn cell_set_text_named_and_get() {
    let src = "\
t = table.new(position.top_left, 1, 1)
table.cell_set_text(table_id=t, column=0, row=0, text=\"hello\")
table.cell_get_text(t, 0, 0)
";
    let out = run_full(src);
    assert_eq!(out.tables[0].cells.len(), 1);
    assert_eq!(out.tables[0].cells[0].text, "hello");
    assert_eq!(
        out.values.last(),
        Some(&Value::Str(std::rc::Rc::from("hello".to_string())))
    );
}

#[test]
fn cell_set_width_positional_like_013() {
    // 013 calls table.cell_set_width(_t, 0, 0, 80) positionally.
    let src = "\
var table t = table.new(position=position.bottom_left, columns=1, rows=1)
table.cell(table_id=t, column=0, row=0, text='x')
table.cell_set_width(t, 0, 0, 80)
";
    let out = run_full(src);
    assert_eq!(out.tables[0].cells[0].width, Some(Value::Int(80)));
}

#[test]
fn cell_set_family_updates_record() {
    let src = "\
t = table.new(position.top_left, 1, 1)
table.cell_set_text_color(t, 0, 0, #ff0000)
table.cell_set_bgcolor(t, 0, 0, #00ff00)
table.cell_set_border_color(t, 0, 0, #0000ff)
table.cell_set_border_width(t, 0, 0, 4)
table.cell_set_width(t, 0, 0, 33)
table.cell_set_height(t, 0, 0, 21)
table.cell_set_text_halign(t, 0, 0, text.align_right)
table.cell_set_text_valign(t, 0, 0, text.align_bottom)
table.cell_set_text_size(t, 0, 0, size.large)
table.cell_set_text_font_family(t, 0, 0, \"mono\")
table.cell_set_text_formatting(t, 0, 0, \"bold\")
table.cell_set_tooltip(t, 0, 0, \"tip\")
";
    let out = run_full(src);
    let cell = &out.tables[0].cells[0];
    assert_eq!(
        cell.text_color,
        Value::Color(std::rc::Rc::from("#ff0000".to_string()))
    );
    assert_eq!(
        cell.bgcolor,
        Value::Color(std::rc::Rc::from("#00ff00".to_string()))
    );
    assert_eq!(
        cell.border_color,
        Value::Color(std::rc::Rc::from("#0000ff".to_string()))
    );
    assert_eq!(cell.border_width, 4);
    assert_eq!(cell.width, Some(Value::Int(33)));
    assert_eq!(cell.height, Some(Value::Int(21)));
    assert_eq!(cell.text_halign, "align_right");
    assert_eq!(cell.text_valign, "align_bottom");
    assert_eq!(cell.text_size, Value::Int(16)); // size.large
    assert_eq!(cell.text_font_family, "mono");
    assert_eq!(cell.text_formatting, "bold");
    assert_eq!(cell.tooltip, "tip");
}

#[test]
fn cell_set_size_accepts_string_and_int() {
    let src = "\
t = table.new(position.top_left, 1, 1)
table.cell_set_text_size(t, 0, 0, size.auto)
table.cell_set_text_size(t, 0, 0, 18)
";
    let out = run_full(src);
    assert_eq!(out.tables[0].cells[0].text_size, Value::Int(18));
}

#[test]
fn cell_get_text_missing_cell_returns_empty() {
    let src = "t = table.new(position.top_left, 1, 1)\ntable.cell_get_text(t, 0, 0)\n";
    let out = run_full(src);
    assert_eq!(
        out.values.last(),
        Some(&Value::Str(std::rc::Rc::from(String::new())))
    );
}

#[test]
fn cell_set_on_unknown_table_errors() {
    expect_err(
        "table.cell_set_text(99, 0, 0, \"x\")\n",
        "not created in this run",
    );
    expect_err("table.cell_get_text(99, 0, 0)\n", "not created in this run");
}

// ──────────────────────────── table.clear

#[test]
fn clear_all_removes_every_cell() {
    let src = "\
t = table.new(position.top_left, 2, 2)
table.cell(t, 0, 0, \"a\")
table.cell(t, 1, 0, \"b\")
table.cell(t, 0, 1, \"c\")
table.clear(t)
";
    let out = run_full(src);
    assert!(out.tables[0].cells.is_empty());
}

#[test]
fn clear_range_removes_only_matching_cells() {
    let src = "\
t = table.new(position.top_left, 3, 3)
table.cell(t, 0, 0, \"00\")
table.cell(t, 1, 0, \"10\")
table.cell(t, 2, 0, \"20\")
table.cell(t, 0, 1, \"01\")
table.cell(t, 1, 1, \"11\")
table.cell(t, 2, 1, \"21\")
table.clear(t, 0, 0, 1, 0)
";
    let out = run_full(src);
    let texts: Vec<&str> = out.tables[0]
        .cells
        .iter()
        .map(|c| c.text.as_str())
        .collect();
    assert_eq!(texts, vec!["20", "01", "11", "21"]); // (0,0) and (1,0) cleared
}

#[test]
fn clear_partial_range_errors() {
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.clear(t, 0)\n",
        "all of `start_column`, `start_row`, `end_column`, `end_row`",
    );
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.clear(t, 0, 0, 1)\n",
        "all of `start_column`, `start_row`, `end_column`, `end_row`",
    );
}

#[test]
fn clear_inverted_range_errors() {
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.clear(t, 1, 0, 0, 1)\n",
        "start_column` (1) must be <= `end_column`",
    );
    expect_err(
        "t = table.new(position.top_left, 2, 2)\ntable.clear(t, 0, 1, 1, 0)\n",
        "start_row` (1) must be <= `end_row`",
    );
}

#[test]
fn clear_unknown_table_errors() {
    expect_err("table.clear(99)\n", "not created in this run");
}

// ──────────────────────────── table.delete

#[test]
fn delete_marks_record_and_blocks_later_ops() {
    let src = "\
t = table.new(position.top_left, 1, 1)
table.delete(t)
";
    let out = run_full(src);
    assert!(out.tables[0].deleted);
    expect_err(
        &format!("{src}table.cell(t, 0, 0, \"x\")\n"),
        "has been deleted",
    );
    expect_err(
        &format!("{src}table.cell_set_text(t, 0, 0, \"x\")\n"),
        "has been deleted",
    );
    expect_err(&format!("{src}table.delete(t)\n"), "has been deleted");
    expect_err(
        &format!("{src}table.set_bgcolor(t, #ffffff)\n"),
        "has been deleted",
    );
    expect_err(&format!("{src}table.clear(t)\n"), "has been deleted");
    expect_err(
        &format!("{src}table.cell_get_text(t, 0, 0)\n"),
        "has been deleted",
    );
}

#[test]
fn unknown_handle_errors() {
    expect_err(
        "table.cell(99, 0, 0, \"x\")\n",
        "table handle 99 was not created in this run",
    );
    expect_err("table.delete(\"nope\")\n", "expects a table handle");
    expect_err(
        "table.set_frame_width(42, 2)\n",
        "table handle 42 was not created in this run",
    );
}

// ──────────────────────────── table-level setters

#[test]
fn table_setters_update_record() {
    let src = "\
t = table.new(position.top_left, 1, 1)
table.set_position(t, position.bottom_right)
table.set_bgcolor(t, #123456)
table.set_border_color(t, #654321)
table.set_border_width(t, 5)
table.set_frame_color(t, #abcdef)
table.set_frame_width(t, 6)
";
    let out = run_full(src);
    let rec = &out.tables[0];
    assert_eq!(rec.position, "bottom_right");
    assert_eq!(
        rec.bgcolor,
        Value::Color(std::rc::Rc::from("#123456".to_string()))
    );
    assert_eq!(
        rec.border_color,
        Value::Color(std::rc::Rc::from("#654321".to_string()))
    );
    assert_eq!(rec.border_width, 5);
    assert_eq!(
        rec.frame_color,
        Value::Color(std::rc::Rc::from("#abcdef".to_string()))
    );
    assert_eq!(rec.frame_width, 6);
}

#[test]
fn table_setters_validate() {
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.set_position(t, \"sideways\")\n",
        "must be one of",
    );
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.set_border_width(t, -1)\n",
        ">= 0",
    );
    expect_err(
        "t = table.new(position.top_left, 1, 1)\ntable.set_frame_width(t, 1.5)\n",
        "must be an integer",
    );
}

#[test]
fn table_updated_bar_tracks_mutations() {
    let src = "\
t = table.new(position.top_left, 1, 1)
if bar_index == 1
    table.set_bgcolor(t, #123456)
";
    let out = run_full(src);
    // One table per bar; the bar-1 record carries the mutation's bar.
    assert_eq!(out.tables[1].updated_bar, 1);
    assert_eq!(out.tables[0].updated_bar, 0);
}

#[test]
fn tables_persist_across_bars_with_var() {
    let src = "\
var table t = table.new(position.top_left, 1, 1)
table.cell(t, 0, 0, \"x\")
";
    let out = run_full(src);
    assert_eq!(out.tables.len(), 1);
    assert_eq!(out.tables[0].cells.len(), 1);
}

// ──────────────────────────── handles as values

#[test]
fn table_handle_is_a_value() {
    let src = "\
t = table.new(position.top_left, 1, 1)
make() =>
    t
table.cell(make(), 0, 0, \"via-fn\")
";
    let out = run_full(src);
    assert_eq!(out.tables[0].cells[0].text, "via-fn");
}

// ──────────────────────────── 013-style integration

#[test]
fn debugconsole_013_shape() {
    // Shaped after 013_lib_debugconsole.pine: var table, named args,
    // cell + cell_set_text + cell_set_width positional, barstate guard.
    let src = "\
indicator(\"DebugConsole\")
var table _table = table.new(
     position=position.bottom_left,
     columns=1,
     rows=1,
     bgcolor=color.new(color.black, 0),
     frame_color=color.gray,
     frame_width=3,
     border_color=color.gray,
     border_width=2)
table.cell(
     table_id=_table,
     column=0,
     row=0,
     text='',
     width=100,
     height=95,
     text_color=color.silver,
     text_halign=text.align_left,
     text_valign=text.align_bottom,
     text_size=size.normal,
     bgcolor=color.new(color.black, 0))
table.cell_set_width(_table, 0, 0, 80)
if barstate.islastconfirmedhistory
    table.cell_set_text(table_id=_table, column=0, row=0, text='done')
";
    let out = run_full(src);
    assert_eq!(out.tables.len(), 1);
    let cell = &out.tables[0].cells[0];
    assert_eq!(cell.width, Some(Value::Int(80)));
    // barstate.islastconfirmedhistory is true only on the last bar; the last
    // write wins and is recorded on the shared record.
    assert_eq!(cell.text, "done");
}

// ──────────────────────────── IR parity

#[test]
fn ir_parity_records_and_values() {
    let src = "\
indicator(\"table parity\")
t = table.new(position.top_left, 2, 2, frame_width=2, border_width=2)
table.cell(t, 0, 0, \"a\")
table.cell(t, 1, 1, \"b\", width=50, text_halign=text.align_right)
table.cell_set_text(t, 0, 0, \"a2\")
table.cell_set_bgcolor(t, 1, 1, #00ff00)
table.set_frame_width(t, 4)
bar_index
";
    let (a, b) = both(src);
    assert_eq!(a.tables, b.tables);
    assert_eq!(a.values, b.values);
}

#[test]
fn ir_parity_delete_and_error() {
    let src = "t = table.new(position.top_left, 1, 1)\ntable.delete(t)\ntable.cell_set_text(t, 0, 0, \"x\")\n";
    let (ea, eb) = err_both(src);
    assert!(ea.contains("has been deleted"), "interp: {ea}");
    assert!(eb.contains("has been deleted"), "ir: {eb}");
}

#[test]
fn ir_parity_out_of_range_cell() {
    let src = "t = table.new(position.top_left, 1, 1)\ntable.cell(t, 5, 0, \"x\")\n";
    let (ea, eb) = err_both(src);
    assert!(ea.contains("out of range"), "interp: {ea}");
    assert!(eb.contains("out of range"), "ir: {eb}");
}

#[test]
fn ir_parity_defaults_and_handle() {
    let src = "\
t1 = table.new(position.top_left, 1, 1)
t2 = table.new(position.bottom_center, 3, 2, bgcolor=#101010, frame_color=#202020, frame_width=2,
    border_color=#303030, border_width=3, force_overlay=true)
table.cell(t2, 2, 1, \"x\", text_size=size.large, bgcolor=#0000ff)
table.clear(t2, 0, 0, 2, 1)
bar_index
";
    let (a, b) = both(src);
    assert_eq!(a.tables, b.tables);
    assert_eq!(a.values, b.values);
}

#[test]
fn ir_parity_clear_and_cell_get_text() {
    let src = "\
t = table.new(position.top_left, 2, 2)
table.cell(t, 0, 0, \"a\")
table.cell(t, 1, 1, \"b\")
table.clear(t, 0, 0, 0, 0)
table.cell_get_text(t, 0, 0)
";
    let (a, b) = both(src);
    assert_eq!(a.tables, b.tables);
    assert_eq!(a.values, b.values);
}

#[test]
fn unknown_member_errors_both_engines() {
    for bad in [
        "table.bogus",
        "table.merge_cells",
        "table.all",
        "table.copy",
    ] {
        let err = run_err(&format!("{bad}\n"));
        assert!(err.message.contains("unknown member"), "{bad}: {err}");
        let src = parse(&format!("{bad}\n")).unwrap();
        let ir_err = eval_bars_ir(&src, &bars()).unwrap_err();
        assert!(
            ir_err.message.contains("unknown member"),
            "{bad} ir: {ir_err}"
        );
    }
}

#[test]
fn table_new_unknown_named_arg_errors() {
    expect_err(
        "table.new(position.top_left, 1, 1, boof=1)\n",
        "unknown named argument `boof`",
    );
}
