// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7g: plot/hline/shape/location constant namespaces.
//!
//! Values follow the PYNE SoT:
//! - `plot.style_*` → the `style_*` wire tag itself (e.g. `plot.style_circles`
//!   → `"style_circles"`, matching PYNE's `_plotting_builtin_map`).
//! - `hline.style_*` → the plain dash-style name (`hline.style_dashed` →
//!   `"dashed"`). PYNE defines only style_solid/style_dashed/style_dotted —
//!   there is no `hline.style_line`/`hline.style_stepline`.
//! - `shape.*` → the member name (e.g. `shape.triangleup` → `"triangleup"`).
//! - `location.*` → the member name (e.g. `location.abovebar` → `"abovebar"`).
//!
//! Unknown members are a hard error listing the supported set (same idiom as
//! the `format.*`/`syminfo.*` namespaces). The IR resolves these through the
//! same `namespace_member` arm (`Op::GetAttr`), so the parity battery below
//! doubles as the IR coverage.

use pyne::eval::{eval_bars_full, eval_script, Bar, EvalOutput, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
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

fn run_bars_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_bars_full(&script, &bars()).unwrap_err()
}

fn run_ir_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_script_ir(&script).unwrap_err()
}

fn run_bars(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

// ─────────────────────────────── member values ───────────────────────────

const PLOT_STYLE_CONSTANTS: &[(&str, &str)] = &[
    ("plot.style_line", "style_line"),
    ("plot.style_linebr", "style_linebr"),
    ("plot.style_stepline", "style_stepline"),
    ("plot.style_steplinebr", "style_steplinebr"),
    ("plot.style_stepline_diamond", "style_stepline_diamond"),
    ("plot.style_histogram", "style_histogram"),
    ("plot.style_columns", "style_columns"),
    ("plot.style_cross", "style_cross"),
    ("plot.style_area", "style_area"),
    ("plot.style_areabr", "style_areabr"),
    ("plot.style_circles", "style_circles"),
];

const HLINE_STYLE_CONSTANTS: &[(&str, &str)] = &[
    ("hline.style_solid", "solid"),
    ("hline.style_dashed", "dashed"),
    ("hline.style_dotted", "dotted"),
];

const SHAPE_CONSTANTS: &[(&str, &str)] = &[
    ("shape.arrowup", "arrowup"),
    ("shape.arrowdown", "arrowdown"),
    ("shape.circle", "circle"),
    ("shape.cross", "cross"),
    ("shape.diamond", "diamond"),
    ("shape.flag", "flag"),
    ("shape.labelup", "labelup"),
    ("shape.labeldown", "labeldown"),
    ("shape.square", "square"),
    ("shape.triangleup", "triangleup"),
    ("shape.triangledown", "triangledown"),
    ("shape.xcross", "xcross"),
];

const LOCATION_CONSTANTS: &[(&str, &str)] = &[
    ("location.abovebar", "abovebar"),
    ("location.belowbar", "belowbar"),
    ("location.top", "top"),
    ("location.bottom", "bottom"),
    ("location.absolute", "absolute"),
];

fn all_constants() -> Vec<(&'static str, &'static str)> {
    PLOT_STYLE_CONSTANTS
        .iter()
        .chain(HLINE_STYLE_CONSTANTS)
        .chain(SHAPE_CONSTANTS)
        .chain(LOCATION_CONSTANTS)
        .copied()
        .collect()
}

#[test]
fn plot_style_constants_resolve() {
    for (src, want) in PLOT_STYLE_CONSTANTS {
        assert_eq!(
            run(&format!("{src}\n")),
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn hline_style_constants_resolve() {
    for (src, want) in HLINE_STYLE_CONSTANTS {
        assert_eq!(
            run(&format!("{src}\n")),
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn shape_constants_resolve() {
    for (src, want) in SHAPE_CONSTANTS {
        assert_eq!(
            run(&format!("{src}\n")),
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn location_constants_resolve() {
    for (src, want) in LOCATION_CONSTANTS {
        assert_eq!(
            run(&format!("{src}\n")),
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn constants_resolve_in_ir() {
    for (src, want) in all_constants() {
        let script = parse(&format!("{src}\n")).unwrap();
        let got =
            eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"));
        assert_eq!(
            got,
            Value::Str(std::rc::Rc::from(want.to_string())),
            "{src}"
        );
    }
}

#[test]
fn namespaces_are_namespaces() {
    assert_eq!(run("plot\n"), Value::Namespace("plot"));
    assert_eq!(run("hline\n"), Value::Namespace("hline"));
    assert_eq!(run("shape\n"), Value::Namespace("shape"));
    assert_eq!(run("location\n"), Value::Namespace("location"));
}

// ─────────────────────── unknown members hard-error ──────────────────────

#[test]
fn unknown_members_error_with_supported_list() {
    let cases: &[(&str, &[&str])] = &[
        (
            "plot.style_bogus",
            &["style_line", "style_circles", "style_stepline_diamond"],
        ),
        ("plot.bogus", &["style_circles"]),
        ("plot.style_solid", &["style_line"]), // not a plot constant in PYNE
        (
            "hline.style_bogus",
            &["style_solid", "style_dashed", "style_dotted"],
        ),
        ("hline.style_line", &["style_solid"]), // not defined in PYNE
        ("hline.style_stepline", &["style_solid"]), // not defined in PYNE
        ("shape.bogus", &["triangleup", "xcross"]),
        ("shape.circlee", &["circle"]),
        ("location.bogus", &["abovebar", "absolute"]),
        ("location.above_bar", &["abovebar"]),
    ];
    for (src, members) in cases {
        let err = run_err(&format!("{src}\n"));
        assert!(
            err.message.contains(&format!("unknown member `{src}`")),
            "{src}: {err}"
        );
        assert!(err.message.contains("supported:"), "{src}: {err}");
        for member in *members {
            assert!(
                err.message.contains(member),
                "{src}: missing {member} in {err}"
            );
        }
    }
}

#[test]
fn unknown_members_error_in_ir_too() {
    for src in [
        "plot.style_bogus",
        "hline.style_line",
        "shape.bogus",
        "location.bogus",
    ] {
        let err = run_ir_err(&format!("{src}\n"));
        assert!(
            err.message.contains(&format!("unknown member `{src}`")),
            "{src}: {err}"
        );
        assert!(err.message.contains("supported:"), "{src}: {err}");
    }
}

// ───────── recording: the constant reaches the plot record verbatim ──────

fn opt<'a>(rec: &'a pyne::eval::PlotRecord, key: &str) -> Option<&'a Value> {
    rec.options.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

#[test]
fn plot_style_circles_records_resolved_constant() {
    let out = run_bars("plot(close, style=plot.style_circles)\n");
    assert_eq!(out.plots.len(), bars().len());
    for rec in &out.plots {
        assert_eq!(
            opt(rec, "style"),
            Some(&Value::Str(std::rc::Rc::from("style_circles".to_string())))
        );
    }
}

#[test]
fn hline_records_dashed_style() {
    let out = run_bars("hline(50, linestyle=hline.style_dashed)\n");
    assert_eq!(out.plots.len(), bars().len());
    assert!(out
        .plots
        .iter()
        .all(|r| r.kind == pyne::eval::PlotKind::HLine));
    for rec in &out.plots {
        assert_eq!(
            opt(rec, "linestyle"),
            Some(&Value::Str(std::rc::Rc::from("dashed".to_string())))
        );
    }
}

#[test]
fn plotshape_records_shape_and_location() {
    let out = run_bars("plotshape(close > 12, style=shape.circle, location=location.abovebar)\n");
    assert_eq!(out.plots.len(), bars().len());
    assert!(out
        .plots
        .iter()
        .all(|r| r.kind == pyne::eval::PlotKind::PlotShape));
    for rec in &out.plots {
        assert_eq!(
            opt(rec, "style"),
            Some(&Value::Str(std::rc::Rc::from("circle".to_string())))
        );
        assert_eq!(
            opt(rec, "location"),
            Some(&Value::Str(std::rc::Rc::from("abovebar".to_string())))
        );
    }
}

// ──────────────────────────── IR parity battery ──────────────────────────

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

#[test]
fn ir_parity_plot_constants() {
    for (src, _) in all_constants() {
        assert_bars_parity(&format!(
            "x = {src}\nplot(close, style=plot.style_circles)\n"
        ));
    }
    assert_bars_parity("plot(close, style=plot.style_circles)\n");
    assert_bars_parity("plot(close, style=plot.style_stepline_diamond)\n");
    assert_bars_parity("hline(50, linestyle=hline.style_dashed)\n");
    assert_bars_parity("hline(50, linestyle=hline.style_dotted, title=\"h\")\n");
    assert_bars_parity("plotshape(close > 12, style=shape.circle, location=location.abovebar)\n");
    assert_bars_parity(
        "plotshape(close > 12, style=shape.triangleup, location=location.belowbar)\n",
    );
    assert_bars_parity("plotchar(close > 12, location=location.top, char=\"x\")\n");
}

#[test]
fn ir_parity_unknown_member_errors() {
    assert_bars_parity("plot(close, style=plot.style_bogus)\n");
    assert_bars_parity("hline(50, linestyle=hline.style_line)\n");
    assert_bars_parity("plotshape(close > 12, style=shape.bogus)\n");
    assert_bars_parity("plotshape(close > 12, style=shape.circle, location=location.bogus)\n");
}

// ─────────────────────── size.* constants (slice 7h) ───────────────────
//
// PYNE `_MATH_CONSTANTS`: `size.auto` is the string "auto"; the rest are int
// point sizes (v6). plotshape/plotchar record the resolved value; the IR
// resolves these through the same `namespace_member` arm.

fn size_constants() -> Vec<(&'static str, Value)> {
    vec![
        (
            "size.auto",
            Value::Str(std::rc::Rc::from("auto".to_string())),
        ),
        ("size.tiny", Value::Int(8)),
        ("size.small", Value::Int(10)),
        ("size.normal", Value::Int(12)),
        ("size.large", Value::Int(16)),
        ("size.huge", Value::Int(20)),
    ]
}

#[test]
fn size_namespace_is_namespace() {
    assert_eq!(run("size\n"), Value::Namespace("size"));
}

#[test]
fn size_constants_resolve() {
    for (src, want) in size_constants() {
        assert_eq!(run(&format!("{src}\n")), want, "{src}");
    }
}

#[test]
fn size_constants_resolve_in_ir() {
    for (src, want) in size_constants() {
        let script = parse(&format!("{src}\n")).unwrap();
        let got =
            eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"));
        assert_eq!(got, want, "{src}");
    }
}

#[test]
fn size_unknown_members_error_with_supported_list() {
    for src in ["size.bogus", "size.MEDIUM", "size.style_small"] {
        let err = run_err(&format!("{src}\n"));
        assert!(
            err.message.contains(&format!("unknown member `{src}`")),
            "{src}: {err}"
        );
        assert!(err.message.contains("supported:"), "{src}: {err}");
        for member in ["auto", "tiny", "small", "normal", "large", "huge"] {
            assert!(
                err.message.contains(member),
                "{src}: missing {member} in {err}"
            );
        }
    }
}

#[test]
fn size_unknown_members_error_in_ir_too() {
    for src in ["size.bogus", "size.MEDIUM"] {
        let err = run_ir_err(&format!("{src}\n"));
        assert!(
            err.message.contains(&format!("unknown member `{src}`")),
            "{src}: {err}"
        );
        assert!(err.message.contains("supported:"), "{src}: {err}");
    }
}

#[test]
fn plotshape_records_size_small() {
    // PYNE `_MATH_CONSTANTS`: size.small is the int 10 (v6 point size).
    let out = run_bars("plotshape(close > 12, size=size.small)\n");
    assert_eq!(out.plots.len(), bars().len());
    assert!(out
        .plots
        .iter()
        .all(|r| r.kind == pyne::eval::PlotKind::PlotShape));
    for rec in &out.plots {
        assert_eq!(opt(rec, "size"), Some(&Value::Int(10)));
    }
}

#[test]
fn plotchar_records_size_auto() {
    let out = run_bars("plotchar(close > 12, char=\"x\", size=size.auto)\n");
    assert_eq!(out.plots.len(), bars().len());
    assert!(out
        .plots
        .iter()
        .all(|r| r.kind == pyne::eval::PlotKind::PlotChar));
    for rec in &out.plots {
        assert_eq!(
            opt(rec, "size"),
            Some(&Value::Str(std::rc::Rc::from("auto".to_string())))
        );
    }
}

#[test]
fn ir_parity_size_constants() {
    for (src, _) in size_constants() {
        assert_bars_parity(&format!("x = {src}\nplotshape(close > 12, size={src})\n"));
    }
    assert_bars_parity("plotshape(close > 12, size=size.small)\n");
    assert_bars_parity("plotchar(close > 12, char=\"x\", size=size.huge)\n");
    assert_bars_parity(
        "plotshape(close > 12, style=shape.circle, location=location.abovebar, size=size.tiny)\n",
    );
}

#[test]
fn ir_parity_size_unknown_member_errors() {
    assert_bars_parity("plotshape(close > 12, size=size.bogus)\n");
    assert_bars_parity("plotchar(close > 12, char=\"x\", size=size.MEDIUM)\n");
}

// ─────────────── slice 7i: text.* constants + plotshape/plotchar text kwargs ───────────────
//
// PYNE `_MATH_CONSTANTS`: `text.align_*` values are the member name (e.g.
// `text.align_center` → `"align_center"`). plotshape/plotchar record
// `textcolor`, `text`, `textalign`, `tooltip`, `text_size` and
// `force_overlay` verbatim (no drawing semantics); `transp` (v4) is still an
// unknown named argument.

const TEXT_ALIGN_CONSTANTS: &[(&str, &str)] = &[
    ("text.align_left", "align_left"),
    ("text.align_center", "align_center"),
    ("text.align_right", "align_right"),
    ("text.align_top", "align_top"),
    ("text.align_bottom", "align_bottom"),
];

#[test]
fn text_namespace_is_namespace() {
    assert_eq!(run("text\n"), Value::Namespace("text"));
}

#[test]
fn text_align_constants_resolve() {
    for (src, want) in TEXT_ALIGN_CONSTANTS {
        assert_eq!(
            run(&format!("{src}\n")),
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn text_align_constants_resolve_in_ir() {
    for (src, want) in TEXT_ALIGN_CONSTANTS {
        let script = parse(&format!("{src}\n")).unwrap();
        let got =
            eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"));
        assert_eq!(
            got,
            Value::Str(std::rc::Rc::from((*want).to_string())),
            "{src}"
        );
    }
}

#[test]
fn text_unknown_member_errors_with_supported_list() {
    for src in ["text.bogus", "text.align_middle", "text.formatting"] {
        let err = run_err(&format!("{src}\n"));
        assert!(
            err.message.contains(&format!("unknown member `{src}`")),
            "{src}: {err}"
        );
        assert!(err.message.contains("align_center"), "{src}: {err}");
        let ierr = run_ir_err(&format!("{src}\n"));
        assert!(
            ierr.message.contains(&format!("unknown member `{src}`")),
            "{src}: {ierr}"
        );
    }
}

#[test]
fn plotshape_records_textcolor_text_textalign_tooltip() {
    let out = run_bars(
        "plotshape(close > 12, title=\"Buy Label\", text=\"Buy\", textcolor=color.red, textalign=text.align_center, tooltip=\"entry hint\")\n",
    );
    assert_eq!(out.plots.len(), bars().len());
    for rec in &out.plots {
        assert_eq!(rec.kind, pyne::eval::PlotKind::PlotShape);
        assert_eq!(
            opt(rec, "text"),
            Some(&Value::Str(std::rc::Rc::from("Buy".to_string())))
        );
        assert_eq!(
            opt(rec, "textcolor"),
            Some(&Value::Color(std::rc::Rc::from("#f23645".to_string())))
        );
        assert_eq!(
            opt(rec, "textalign"),
            Some(&Value::Str(std::rc::Rc::from("align_center".to_string())))
        );
        assert_eq!(
            opt(rec, "tooltip"),
            Some(&Value::Str(std::rc::Rc::from("entry hint".to_string())))
        );
    }
}

#[test]
fn plotchar_records_textcolor_text_textalign_tooltip() {
    let out = run_bars(
        "plotchar(close > 12, char=\"x\", text=\"hi\", textcolor=color.red, textalign=text.align_left, tooltip=\"tt\")\n",
    );
    assert_eq!(out.plots.len(), bars().len());
    for rec in &out.plots {
        assert_eq!(rec.kind, pyne::eval::PlotKind::PlotChar);
        assert_eq!(
            opt(rec, "text"),
            Some(&Value::Str(std::rc::Rc::from("hi".to_string())))
        );
        assert_eq!(
            opt(rec, "textcolor"),
            Some(&Value::Color(std::rc::Rc::from("#f23645".to_string())))
        );
        assert_eq!(
            opt(rec, "textalign"),
            Some(&Value::Str(std::rc::Rc::from("align_left".to_string())))
        );
        assert_eq!(
            opt(rec, "tooltip"),
            Some(&Value::Str(std::rc::Rc::from("tt".to_string())))
        );
    }
}

#[test]
fn plotshape_records_text_size_and_force_overlay() {
    let out = run_bars("plotshape(close > 12, text_size=size.small, force_overlay=true)\n");
    for rec in &out.plots {
        assert_eq!(opt(rec, "text_size"), Some(&Value::Int(10)));
        assert_eq!(opt(rec, "force_overlay"), Some(&Value::Bool(true)));
    }
    // `size` stays the int-friendly alias PYNE's interpreter reads.
    let out = run_bars("plotshape(close > 12, text_size=\"auto\")\n");
    assert_eq!(
        opt(&out.plots[0], "text_size"),
        Some(&Value::Str(std::rc::Rc::from("auto".to_string())))
    );
}

#[test]
fn plotshape_text_size_and_size_are_independent_kwargs() {
    // `size` (legacy alias) and `text_size` (PYNE spec name) are both
    // accepted; both are recorded verbatim.
    let out = run_bars("plotshape(close > 12, size=size.tiny, text_size=size.large)\n");
    assert_eq!(opt(&out.plots[0], "size"), Some(&Value::Int(8)));
    assert_eq!(opt(&out.plots[0], "text_size"), Some(&Value::Int(16)));
}

#[test]
fn plotshape_textcolor_wrong_type_is_accepted() {
    // PYNE does not type-check `textcolor` (kwargs are untyped there); we
    // accept any value the same way `color` is accepted.
    let out = run_bars("plotshape(close > 12, textcolor=\"#ff0000\")\n");
    assert_eq!(
        opt(&out.plots[0], "textcolor"),
        Some(&Value::Str(std::rc::Rc::from("#ff0000".to_string())))
    );
}

#[test]
fn plotshape_textalign_and_tooltip_must_be_strings() {
    let err = run_bars_err("plotshape(close > 12, textalign=1)\n");
    assert!(err.message.contains("textalign"), "{err}");
    let err = run_bars_err("plotshape(close > 12, tooltip=42)\n");
    assert!(err.message.contains("tooltip"), "{err}");
    let err = run_bars_err("plotshape(close > 12, force_overlay=\"yes\")\n");
    assert!(err.message.contains("force_overlay"), "{err}");
}

#[test]
fn plotshape_unknown_kwarg_still_errors_with_span() {
    // `transp` is the v4 spelling; it is not in the v6/PYNE spec and must
    // still be rejected (with a span) — same rule as every unknown kwarg.
    let err = run_bars_err("plotshape(close > 12, transp=0)\n");
    assert!(
        err.message.contains("unknown named argument `transp`"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn plotshape_parabolic_sar_corpus_pattern() {
    // Mirror of the /tmp/pyne-smoke/111_ind_parabolic_sar.pine pattern that
    // blocked slice 7h: `textcolor` (with a typed `const color` binding)
    // failed with `unknown named argument `textcolor` for `plotshape``.
    let src = "const color textColor = color.white\nplotshape(close > 12, title = 'Buy Label', text = 'Buy', location = location.absolute, style = shape.labelup, size = size.tiny, color = color.green, textcolor = textColor)\n";
    let out = run_bars(src);
    assert_eq!(out.plots.len(), bars().len());
    for rec in &out.plots {
        assert_eq!(
            opt(rec, "textcolor"),
            Some(&Value::Color(std::rc::Rc::from("#ffffff".to_string())))
        );
        assert_eq!(
            opt(rec, "text"),
            Some(&Value::Str(std::rc::Rc::from("Buy".to_string())))
        );
        assert_eq!(opt(rec, "size"), Some(&Value::Int(8)));
    }
}

#[test]
fn ir_parity_text_kwargs() {
    assert_bars_parity("plotshape(close > 12, text=\"Buy\", textcolor=color.red, textalign=text.align_center, tooltip=\"hint\")\n");
    assert_bars_parity("plotchar(close > 12, char=\"x\", text=\"hi\", textcolor=color.red, textalign=text.align_left, tooltip=\"tt\")\n");
    assert_bars_parity("plotshape(close > 12, text_size=size.small, force_overlay=true)\n");
    assert_bars_parity("plotshape(close > 12, text_size=\"auto\")\n");
    assert_bars_parity("plotshape(close > 12, transp=0)\n");
    assert_bars_parity("plotshape(close > 12, textalign=1)\n");
    assert_bars_parity("plotchar(close > 12, char=\"x\", textcolor=\"#ff0000\")\n");
}
