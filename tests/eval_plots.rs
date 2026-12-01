// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4j: plot-family recording stubs, request.security stub, library/export.

use pyne::eval::{eval_bars, eval_bars_full, Bar, ExportKind, PlotKind, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn all_na(v: &[Value]) -> bool {
    v.iter().all(|x| matches!(x, Value::Na))
}

fn assert_all_na(v: &[Value]) {
    assert!(
        v.iter().all(|x| matches!(x, Value::Na)),
        "expected all na, got {v:?}"
    );
}

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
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

fn run_ir(src: &str) -> pyne::eval::EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_ir(&script, &bars()).unwrap_or_else(|e| panic!("IR eval failed for {src:?}: {e}"))
}

fn expect_err(src: &str, needle: &str) {
    let err = run_err(src);
    assert!(err.message.contains(needle), "expected {needle:?} in {err}");
    assert!(err.span.is_some(), "error must carry a span: {src:?}");
}

// ──────────────────────────── basic recording shape

#[test]
fn plot_records_one_record_per_bar() {
    let out = run_full("plot(close)\n");
    assert_eq!(out.plots.len(), 2);
    assert_eq!(out.plots[0].kind, PlotKind::Plot);
    assert_eq!(out.plots[0].bar, 0);
    assert_eq!(out.plots[1].bar, 1);
    assert_eq!(out.values.len(), 2);
}

#[test]
fn plot_returns_increasing_int_handles() {
    let out = run_full("plot(close)\n");
    assert_eq!(out.values, vec![Value::Int(0), Value::Int(1)]);
}

#[test]
fn plot_keeps_series_value() {
    let out = run_full("plot(close)\n");
    match &out.plots[0].values[0] {
        Value::Series(s) => assert_eq!(s.current(), 14.0), // view is the shared buffer; ends at last bar
        other => panic!("expected series, got {other:?}"),
    }
}

#[test]
fn plot_title_positional_and_named() {
    let out = run_full("plot(close, \"My Plot\")\n");
    assert_eq!(out.plots[0].title.as_deref(), Some("My Plot"));

    let out = run_full("plot(close, title=\"Named\")\n");
    assert_eq!(out.plots[0].title.as_deref(), Some("Named"));

    let out = run_full("plot(close, \"Pos\", color=#ff0000, linewidth=2)\n");
    let opts = &out.plots[0].options;
    assert!(opts.contains(&(
        "color".to_string(),
        Value::Color(std::rc::Rc::from("#ff0000".to_string()))
    )));
    assert!(opts.contains(&("linewidth".to_string(), Value::Int(2))));
    assert_eq!(out.plots[0].title.as_deref(), Some("Pos"));
}

#[test]
fn plot_named_style_and_bool_options() {
    let out = run_full("plot(close, join=true, display=4, trackprice=true)\n");
    let opts = &out.plots[0].options;
    assert!(opts.contains(&("join".to_string(), Value::Bool(true))));
    assert!(opts.contains(&("display".to_string(), Value::Int(4))));
    assert!(opts.contains(&("trackprice".to_string(), Value::Bool(true))));
}

#[test]
fn plot_bool_series_plots_fine() {
    let out = run_full("plot(close > 12)\n");
    assert_eq!(out.plots.len(), 2);
    assert!(matches!(out.plots[0].values[0], Value::Series(_)));
}

#[test]
fn plot_inside_function_records_per_call() {
    let out = run_full("f() => plot(close)\nf()\nf()\n");
    assert_eq!(out.plots.len(), 4); // 2 calls per bar × 2 bars
}

// ──────────────────────────── plotshape / plotchar

#[test]
fn plotshape_named_args_recorded() {
    let out =
        run_full("plotshape(close > 12, style=\"triangleup\", location=\"belowbar\", offset=-1)\n");
    let rec = &out.plots[0];
    assert_eq!(rec.kind, PlotKind::PlotShape);
    let opts = &rec.options;
    assert!(opts.contains(&(
        "style".to_string(),
        Value::Str(std::rc::Rc::from("triangleup".to_string()))
    )));
    assert!(opts.contains(&(
        "location".to_string(),
        Value::Str(std::rc::Rc::from("belowbar".to_string()))
    )));
    assert!(opts.contains(&("offset".to_string(), Value::Int(-1))));
}

#[test]
fn plotchar_positional_title_and_char() {
    let out = run_full("plotchar(close, \"mark\", \"A\")\n");
    assert_eq!(out.plots[0].kind, PlotKind::PlotChar);
    assert_eq!(out.plots[0].title.as_deref(), Some("mark"));
    assert!(out.plots[0]
        .values
        .contains(&Value::Str(std::rc::Rc::from("A".to_string()))));
}

#[test]
fn plotchar_rejects_multi_char_string() {
    expect_err(
        "plotchar(close, \"t\", char=\"ab\")\n",
        "exactly one character",
    );
    expect_err("plotchar(close, \"t\", \"ab\")\n", "exactly one character");
}

// ──────────────────────────── plotarrow

#[test]
fn plotarrow_records_v6_kwargs() {
    let src = "plotarrow(close - 12, \"Arrows\", color=#00ff00, offset=1, minheight=2, maxheight=5, editable=false, show_last=3, display=4, format=\"price\", precision=2, force_overlay=true)\n";
    let out = run_full(src);
    assert_eq!(out.plots.len(), 2);
    let rec = &out.plots[0];
    assert_eq!(rec.kind, PlotKind::PlotArrow);
    assert_eq!(rec.bar, 0);
    assert_eq!(rec.title.as_deref(), Some("Arrows"));
    let opts = &rec.options;
    assert!(opts.contains(&(
        "color".to_string(),
        Value::Color(std::rc::Rc::from("#00ff00".to_string()))
    )));
    assert!(opts.contains(&("offset".to_string(), Value::Int(1))));
    assert!(opts.contains(&("minheight".to_string(), Value::Int(2))));
    assert!(opts.contains(&("maxheight".to_string(), Value::Int(5))));
    assert!(opts.contains(&("editable".to_string(), Value::Bool(false))));
    assert!(opts.contains(&("show_last".to_string(), Value::Int(3))));
    assert!(opts.contains(&("display".to_string(), Value::Int(4))));
    assert!(opts.contains(&(
        "format".to_string(),
        Value::Str(std::rc::Rc::from("price".to_string()))
    )));
    assert!(opts.contains(&("precision".to_string(), Value::Int(2))));
    assert!(opts.contains(&("force_overlay".to_string(), Value::Bool(true))));
}

#[test]
fn plotarrow_positional_title_and_handle() {
    let out = run_full("plotarrow(close, \"A\")\n");
    assert_eq!(out.plots[0].kind, PlotKind::PlotArrow);
    assert_eq!(out.plots[0].title.as_deref(), Some("A"));
    assert_eq!(out.values, vec![Value::Int(0), Value::Int(1)]);
    assert!(matches!(&out.plots[0].values[0], Value::Series(_)));
}

#[test]
fn plotarrow_requires_series() {
    expect_err("plotarrow()\n", "plotarrow");
    expect_err("plotarrow(title=\"A\")\n", "series");
}

#[test]
fn plotarrow_interpreter_and_ir_agree() {
    let src = "plotarrow(close - 12, \"Arrows\", offset=1, minheight=2, maxheight=5, display=4)\n";
    let interp = run_full(src);
    let ir = run_ir(src);
    assert_eq!(interp.plots, ir.plots);
    assert_eq!(interp.values, ir.values);
}

// ──────────────────────────── candle / bar

#[test]
fn plotcandle_records_ohlc() {
    let out = run_full("plotcandle(open, high, low, close, \"candles\")\n");
    let rec = &out.plots[0];
    assert_eq!(rec.kind, PlotKind::PlotCandle);
    assert_eq!(rec.values.len(), 5);
    assert_eq!(rec.title.as_deref(), Some("candles"));
    assert!(matches!(&rec.values[0], Value::Series(_)));
}

#[test]
fn plotcandle_missing_argument_errors() {
    expect_err("plotcandle(open, high, low)\n", "missing required argument");
}

#[test]
fn plotbar_records_ohlc() {
    let out = run_full("plotbar(open, high, low, close)\n");
    assert_eq!(out.plots[0].kind, PlotKind::PlotBar);
    assert_eq!(out.plots[0].values.len(), 4);
}

// ──────────────────────────── hline / fill

#[test]
fn hline_records_price() {
    let out = run_full("hline(42.5, \"mid\")\n");
    let rec = &out.plots[0];
    assert_eq!(rec.kind, PlotKind::HLine);
    assert_eq!(
        rec.values,
        vec![
            Value::Float(42.5),
            Value::Str(std::rc::Rc::from("mid".to_string()))
        ]
    );
    assert_eq!(rec.title.as_deref(), Some("mid"));
}

#[test]
fn hline_accepts_na() {
    let out = run_full("hline(na)\n");
    assert!(all_na(&out.plots[0].values));
}

#[test]
fn fill_records_both_handles() {
    let out = run_full("p1 = hline(10.0)\np2 = hline(20.0)\nfill(p1, p2, color=#00ff00)\n");
    let fill = out
        .plots
        .iter()
        .find(|r| r.kind == PlotKind::Fill)
        .expect("fill recorded");
    let h1 = out
        .plots
        .iter()
        .position(|r| r.kind == PlotKind::HLine)
        .unwrap() as i64;
    assert_eq!(fill.values, vec![Value::Int(h1), Value::Int(h1 + 1)]);
    assert_eq!(out.values, vec![Value::Int(2), Value::Int(5)]);
}

#[test]
fn fill_between_plots() {
    let out = run_full("p1 = plot(close)\np2 = plot(open)\nfill(p1, p2)\n");
    let fill = out
        .plots
        .iter()
        .find(|r| r.kind == PlotKind::Fill)
        .expect("fill recorded");
    assert_eq!(fill.values[0], Value::Int(0));
    assert_eq!(fill.values[1], Value::Int(1));
}

#[test]
fn fill_rejects_unknown_handle() {
    expect_err("fill(999, hline(10.0))\n", "999");
    expect_err("h = hline(10.0)\nfill(h, 42)\n", "42");
}

#[test]
fn fill_rejects_non_handle_argument() {
    expect_err("fill(\"a\", hline(10.0))\n", "handle");
}

// ──────────────────────────── bgcolor / barcolor

#[test]
fn bgcolor_records_and_returns_na() {
    let out = run_full("bgcolor(#123456)\n");
    assert_eq!(out.plots[0].kind, PlotKind::BgColor);
    assert_eq!(
        out.plots[0].values,
        vec![Value::Color(std::rc::Rc::from("#123456".to_string()))]
    );
    assert_all_na(&out.values);
}

#[test]
fn barcolor_records_conditional_color() {
    let out = run_full("barcolor(close > 12 ? #00ff00 : #ff0000)\n");
    assert_eq!(
        out.plots[0].values,
        vec![Value::Color(std::rc::Rc::from("#ff0000".to_string()))]
    );
    assert_eq!(
        out.plots[1].values,
        vec![Value::Color(std::rc::Rc::from("#00ff00".to_string()))]
    );
}

#[test]
fn bgcolor_accepts_na() {
    let out = run_full("bgcolor(na)\n");
    assert!(all_na(&out.plots[0].values));
}

#[test]
fn bgcolor_requires_color() {
    expect_err("bgcolor()\n", "missing required argument");
}

// ──────────────────────────── request.security stub

#[test]
fn request_security_returns_na_series() {
    let out = run_full("x = request.security(\"NASDAQ:AAPL\", \"60\", close)\nx\n");
    assert_all_na(&out.values);
}

#[test]
fn request_security_result_is_usable_as_series() {
    // The stub returns a real series of `na` — series ops work on it.
    let out = run_full("x = request.security(\"X\", \"60\", close)\nnz(x, 7.5)\n");
    assert_eq!(out.values, vec![Value::Float(7.5), Value::Float(7.5)]);
}

#[test]
fn request_security_accepts_named_options() {
    let out = run_full("x = request.security(\"X\", \"60\", close, gaps=1, lookahead=0)\nx\n");
    assert_all_na(&out.values);
}

#[test]
fn request_security_two_arg_call_defaults_expression() {
    // PYNE default: `expression` defaults to "close"; without a provider the
    // result is all-`na` (never an error).
    let out = run_full("x = request.security(\"X\", \"60\")\nx\n");
    assert_all_na(&out.values);
}

#[test]
fn request_security_rejects_non_string_symbol() {
    expect_err("request.security(close, \"60\", close)\n", "symbol");
}

#[test]
fn request_unknown_member_errors() {
    // Unknown members error and list the supported set.
    expect_err(
        "request.bogus(\"AAPL\")\n",
        "unknown member `request.bogus` (supported: security, security_lower_tf, dividends",
    );
}

// ──────────────────────────── library / export / import

#[test]
fn library_registers_once_across_bars() {
    let out = run_full("library(\"mylib\", overlay=true)\n");
    let lib = out.library.as_ref().expect("library recorded");
    assert_eq!(lib.name, "mylib");
    assert_eq!(
        lib.options,
        vec![("overlay".to_string(), Value::Bool(true))]
    );
}

#[test]
fn library_conflicting_second_declaration_errors() {
    expect_err("library(\"a\")\nlibrary(\"b\")\n", "only be declared once");
}

#[test]
fn library_pyne_parity_title_coercion() {
    // PYNE accepts any positional title (str() of it); a missing title is
    // legal and records an empty title. Declaration builtins never error on
    // argument shape — only on a conflicting second declaration per run.
    let out = run_full("library(42)\n");
    assert_eq!(out.library.as_ref().unwrap().name, "42");
    let out = run_full("library()\n");
    assert_eq!(out.library.as_ref().unwrap().name, "");
}

#[test]
fn export_function_and_variable_and_type_registered() {
    let out = run_full("export f(x) => x * 2\nexport t = 42\n");
    assert!(out
        .exports
        .iter()
        .any(|e| e.name == "f" && e.kind == ExportKind::Function));
    assert!(out
        .exports
        .iter()
        .any(|e| e.name == "t" && e.kind == ExportKind::Variable));

    let out = run_full("export type T\n    float x\n");
    assert_eq!(out.exports.len(), 1);
    assert_eq!(out.exports[0].kind, ExportKind::Type);
    assert_eq!(out.exports[0].name, "T");
}

#[test]
fn export_method_registers_as_function() {
    let out = run_full("export method m(self) => 1\n");
    assert!(out
        .exports
        .iter()
        .any(|e| e.name == "m" && e.kind == ExportKind::Function));
}

#[test]
fn import_without_search_paths_errors() {
    // Default options have no library search paths, so any `import` fails.
    let err = run_err("import foo/bar/1\n");
    assert!(
        err.message.contains("no library search paths configured"),
        "{err}"
    );
    assert!(err.message.contains("foo/bar/1"), "{err}");
    assert!(err.span.is_some());
}

// ──────────────────────────── argument validation with spans

#[test]
fn unknown_named_argument_errors_with_span() {
    expect_err("plot(close, notanarg=1)\n", "unknown named argument");
}

#[test]
fn linewidth_must_be_int() {
    expect_err("plot(close, linewidth=\"thick\")\n", "linewidth");
    expect_err("plot(close, linewidth=2.5)\n", "linewidth");
}

#[test]
fn linewidth_float_integral_accepted() {
    let out = run_full("plot(close, linewidth=2.0)\n");
    assert_eq!(out.plots.len(), 2);
}

#[test]
fn too_many_positional_args_error() {
    // bgcolor accepts at most 6 positional arguments
    expect_err("bgcolor(#ff0000, 1, true, 1, \"t\", 1, 1)\n", "at most 6");
}

#[test]
fn duplicate_named_and_positional_title_errors() {
    expect_err(
        "plot(close, \"pos\", title=\"named\")\n",
        "already supplied positionally",
    );
}

#[test]
fn barcolor_missing_color_errors() {
    expect_err("barcolor()\n", "missing required argument");
}

#[test]
fn request_security_rejects_bad_timeframe() {
    expect_err("request.security(\"X\", 1.5, close)\n", "timeframe");
}

// ──────────────────────────── output parity with 4i

#[test]
fn plain_scripts_unaffected() {
    let out = run_full("x = close * 2\nx\n");
    assert!(out.plots.is_empty());
    assert!(out.library.is_none());
    assert!(out.exports.is_empty());
    assert_eq!(out.values, vec![Value::Float(22.0), Value::Float(28.0)]);
}

#[test]
fn plots_are_independent_of_output_values() {
    let via_bars = eval_bars(&parse("plot(close)\n").unwrap(), &bars()).unwrap();
    let full = run_full("plot(close)\n");
    assert_eq!(via_bars, full.values);
}
