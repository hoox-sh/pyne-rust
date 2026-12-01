// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4j: plot-family recording (`request.*` lives in `eval::request`).
//! `library`/`export` registration. Nothing is rendered anywhere; calls are
//! validated, recorded into the run's [`BarSession`], and return handles so a
//! host can consume the records.
//!
//! Slice 7i: `plotshape`/`plotchar` accept the text/tooltip kwargs the corpus
//! uses (`textcolor`, `textalign`, `tooltip`, plus `text_size` and
//! `force_overlay`, both named in the PYNE spec/interpreter). They are recorded
//! verbatim like any other option; no drawing semantics were added.
//!
//! Slice 7a: the script declaration builtins (`indicator`, `study` — the v4
//! alias of `indicator`, `strategy`, `library`) live here too, ported from
//! PYNE's `declarations.py`. They accept **any** kwargs (PYNE stores them
//! verbatim; unknown kwargs never error), resolve Pine's defaults
//! (`overlay` = explicit kwarg → `force_overlay` → `strategy`-only default
//! `true`), and record a [`LibraryInfo`] (see its docs) into the run's
//! session at most once per run. A second, *different* declaration errors;
//! an identical re-declaration on a later bar is a no-op (`na`), because
//! declarations re-execute every bar.
//!
//! Documented divergences from PYNE:
//! - PYNE lets a later, *different* declaration silently overwrite the one
//!   from bar 0; we error on it (`parse_args`-style message, `only be declared
//!   once`). Identical re-declarations (the normal case, every bar) are fine.
//! - PYNE binds a `ScriptDeclaration` object when the result is used (e.g.
//!   `x = indicator("t")`); we bind `na`. Scripts that ignore the return
//!   value — the overwhelming majority — are unaffected.
//! - PYNE stores the declaration under the evaluator and returns the cached
//!   declaration after bar 0; we store it in the run's session and expose it
//!   as `EvalOutput::library` (the field predates declarations and keeps its
//!   name for compatibility; it carries *any* script declaration, not just
//!   `library`). There is no `declaration` accessor; read `.library`.
//!
//! Pine semantics we keep on purpose:
//! - plot-family calls may happen on every bar; each call records one
//!   [`PlotRecord`] with `bar` set to the current bar index.
//! - `plot*`/`hline`/`fill` return an `int` handle (index into the run's
//!   plot vector). `fill` validates that its two arguments are such handles.
//! - `bgcolor`/`barcolor` return `na` (Pine returns void); `library` and the
//!   other declarations return `na`.

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::{BarSession, Env, EvalError, Value};
use crate::lexer::Span;

/// What produced the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotKind {
    Plot,
    PlotShape,
    PlotChar,
    PlotArrow,
    PlotCandle,
    PlotBar,
    HLine,
    Fill,
    BgColor,
    BarColor,
}

impl std::fmt::Display for PlotKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            PlotKind::Plot => "plot",
            PlotKind::PlotShape => "plotshape",
            PlotKind::PlotChar => "plotchar",
            PlotKind::PlotArrow => "plotarrow",
            PlotKind::PlotCandle => "plotcandle",
            PlotKind::PlotBar => "plotbar",
            PlotKind::HLine => "hline",
            PlotKind::Fill => "fill",
            PlotKind::BgColor => "bgcolor",
            PlotKind::BarColor => "barcolor",
        };
        f.write_str(s)
    }
}

/// One recorded plot call. `values` holds the call's positional payload
/// verbatim (series stay series; `fill` stores `[h1, h2]`), `options` the
/// validated named arguments in written order. `handle` is this record's
/// index in the run's plot vector (what `plot`/`hline`/`fill` return).
#[derive(Clone, Debug, PartialEq)]
pub struct PlotRecord {
    pub kind: PlotKind,
    pub bar: usize,
    pub handle: usize,
    pub title: Option<String>,
    pub values: Vec<Value>,
    pub options: Vec<(String, Value)>,
}

/// The run's script declaration (`indicator`/`study`/`strategy`/`library`),
/// recorded at most once per run (see the module docs). Despite the
/// historical name, this is the *generic* declaration record, not
/// `library()`-specific; `EvalOutput::library` carries it.
///
/// `options` holds the declaration's kwargs verbatim in written order, with
/// PYNE's positional-sugar folded in (`shorttitle` from positional 2,
/// `overlay` from positional 3, `precision` from positional 4). `overlay` is
/// the resolved default (explicit kwarg → `force_overlay` → strategy-only
/// default `true`), matching PYNE's `_overlay_default`.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryInfo {
    /// `"indicator"` | `"strategy"` | `"library"`. The `study` alias records
    /// as `"indicator"` (PYNE registers both names to the same handler).
    pub script_type: String,
    /// The declared title (positional arg 1); `""` when omitted (PYNE does
    /// not require a title).
    pub name: String,
    /// Resolved overlay flag (see the type docs above).
    pub overlay: bool,
    /// Declaration kwargs verbatim, in written order, with positional sugar
    /// folded in (`shorttitle`, `overlay`, `precision`).
    pub options: Vec<(String, Value)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Function,
    Type,
    Variable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportRecord {
    pub name: String,
    pub kind: ExportKind,
}

/// `plot.linestyle_*` constant members (PYNE `PlotStyle`). The value is the
/// member name itself (`plot.linestyle_dashed` → `"linestyle_dashed"`), which
/// is what PYNE's `_builtin_plot_linestyle_*` return and what the plot record
/// stores verbatim. `hline.style_*` is a *different* set (plain
/// `solid`/`dashed`/`dotted`).
pub(crate) const LINESTYLE_CONSTANTS: &[&str] =
    &["linestyle_solid", "linestyle_dashed", "linestyle_dotted"];

/// Resolve a `plot.linestyle_*` member to its wire string, or `None`.
pub(crate) fn linestyle_constant(member: &str) -> Option<&'static str> {
    match member {
        "linestyle_solid" => Some("linestyle_solid"),
        "linestyle_dashed" => Some("linestyle_dashed"),
        "linestyle_dotted" => Some("linestyle_dotted"),
        _ => None,
    }
}

/// Map a bare callee name to a plot-family tag, or `None`.
pub fn plot_tag(name: &str) -> Option<&'static str> {
    match name {
        "plot" | "plotshape" | "plotchar" | "plotarrow" | "plotcandle" | "plotbar" | "hline"
        | "fill" | "bgcolor" | "barcolor" | "library" | "indicator" | "study" | "strategy" => {
            Some(match name {
                "plot" => "plot.plot",
                "plotshape" => "plot.plotshape",
                "plotchar" => "plot.plotchar",
                "plotarrow" => "plot.plotarrow",
                "plotcandle" => "plot.plotcandle",
                "plotbar" => "plot.plotbar",
                "hline" => "plot.hline",
                "fill" => "plot.fill",
                "bgcolor" => "plot.bgcolor",
                "barcolor" => "plot.barcolor",
                "library" => "library",
                "indicator" => "indicator",
                "study" => "study",
                "strategy" => "strategy",
                _ => unreachable!(),
            })
        }
        _ => None,
    }
}

pub fn tag_is_plot(tag: &str) -> bool {
    tag.starts_with("plot.") || matches!(tag, "library" | "indicator" | "study" | "strategy")
}

/// `str()` for the declaration title/description, mirroring PYNE's
/// `str(args[i])` over the value shapes the engine can hold. Na maps to
/// Python's `str(None)` (`"None"`); floats use PYNE-ish repr formatting.
fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) | Value::Color(s) => s.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Na => "None".to_string(),
        other => format!("{other:?}"),
    }
}

/// `int(v)` for the positional `precision` slot: only actual ints, floats and
/// bools qualify (mirrors PYNE's `isinstance(args[3], (int, float))` guard);
/// NaN/∞ cannot convert and yields `None` (PYNE raises `ValueError` there).
fn int_like(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

/// The Pine v6 script declaration builtins: `indicator`, `study` (the v4
/// alias of `indicator`), `strategy`, `library`. Port of PYNE
/// `declarations.py` (`_split_declaration_args` / `_overlay_default` /
/// `register_script_declaration_functions`):
///
/// - Positionals: title = `args[0]`; `shorttitle` ← `args[1]` (raw value,
///   only if not given as a kwarg); `overlay` ← `bool(args[2])` (only if not
///   given as a kwarg); `precision` ← `int(args[3])` (only if numeric and not
///   given as a kwarg). Further positionals are ignored.
/// - kwargs are accepted verbatim and *never* rejected — unknown kwargs are
///   stored, not an error (PYNE keeps `kwargs` as-is).
/// - `overlay` resolves as: explicit kwarg (`bool()` of it) → `true` when
///   `force_overlay` is truthy → `true` for `strategy`, else `false`.
/// - Missing title is legal; the title is `""`.
/// - Returns `na`; binding the result yields `na` (see module docs).
/// - At most one declaration per run; an identical re-declaration (every bar
///   re-executes the script) is a no-op, a *different* one is an error.
fn script_declaration(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let script_type = match tag {
        "indicator" | "study" => "indicator",
        "strategy" => "strategy",
        "library" => "library",
        other => {
            return Err(EvalError::at(
                span,
                format!("internal error: `{other}` is not a script declaration"),
            ))
        }
    };

    let title = args.first().map(py_str).unwrap_or_default();
    // PYNE also computes `description = str(args[1])`; it only feeds
    // ScriptDeclaration.description, which nothing reads here, so we skip the
    // string but keep the shorttitle sugar below (raw value, as PYNE stores it).
    let mut options: Vec<(String, Value)> = named;
    let set_default = |options: &mut Vec<(String, Value)>, key: &str, value: Value| {
        if !options.iter().any(|(k, _)| k == key) {
            options.push((key.to_string(), value));
        }
    };
    if let Some(a1) = args.get(1) {
        set_default(&mut options, "shorttitle", a1.clone());
    }
    if let Some(a2) = args.get(2) {
        if !options.iter().any(|(k, _)| k == "overlay") {
            options.push(("overlay".to_string(), Value::Bool(a2.truthy())));
        }
    }
    if let Some(a3) = args.get(3) {
        if !options.iter().any(|(k, _)| k == "precision") {
            if let Some(p) = int_like(a3) {
                options.push(("precision".to_string(), Value::Int(p)));
            }
        }
    }

    let opt = |key: &str| options.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    // PYNE `_overlay_default`: explicit kwarg (python-bool of it) →
    // `force_overlay` truthy → strategy-only default.
    let overlay = match opt("overlay") {
        Some(v) => v.truthy(),
        None => match opt("force_overlay") {
            Some(v) => v.truthy(),
            None => script_type == "strategy",
        },
    };

    let info = LibraryInfo {
        script_type: script_type.to_string(),
        name: title,
        overlay,
        options,
    };
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    // Feed strategy() kwargs into the run's strategy state (idempotent;
    // re-declared every bar like the declaration itself).
    if script_type == "strategy" {
        crate::eval::strategy::apply_declaration(&mut s.strategy, &info.options, span)?;
    }
    if let Some(existing) = &s.library {
        if *existing == info {
            // Same declaration re-executed on a later bar: keep the first.
            return Ok(Value::Na);
        }
        return Err(EvalError::at(
            span,
            format!("`{tag}` may only be declared once per script"),
        ));
    }
    s.library = Some(info);
    Ok(Value::Na)
}

// ---------------------------------------------------------------- helpers

fn ensure_session(env: &mut Env) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
    let rc = env
        .session
        .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(BarSession::default())));
    std::rc::Rc::clone(rc)
}

/// A plot/hline handle passed via a tracked int scalar binding
/// (`p = plot(close)`) reads as a series whose current slot is the handle.
/// Only an Int slot qualifies; float/na/bool series are rejected like any
/// other non-int value.
pub(crate) fn handle_int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(h) => Some(*h),
        Value::Series(sr) => match sr.current_slot() {
            crate::eval::Slot::Int(h) => Some(h),
            _ => None,
        },
        _ => None,
    }
}

fn type_name_of(v: &Value) -> &'static str {
    match v {
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Bool(_) => "bool",
        Value::Str(_) => "string",
        Value::Color(_) => "color",
        Value::Na => "na",
        Value::Series(_) => "series",
        Value::Array(_) => "array",
        Value::Function(_)
        | Value::Builtin(_)
        | Value::BoundBuiltin(_)
        | Value::BoundMethod(_, _) => "function",
        _ => "value",
    }
}

fn title_of(options: &[(String, Value)], positional_title: Option<&Value>) -> Option<String> {
    if let Some(Value::Str(s)) = positional_title {
        return Some(s.to_string());
    }
    options
        .iter()
        .find(|(n, _)| n == "title")
        .and_then(|(_, v)| match v {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        })
}

fn push_record(
    env: &mut Env,
    kind: PlotKind,
    span: Span,
    positional_title_idx: Option<usize>,
    args: Vec<Value>,
    options: Vec<(String, Value)>,
) -> Value {
    let _ = span;
    let title = title_of(&options, positional_title_idx.and_then(|i| args.get(i)));
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.plots.len();
    s.plots.push(PlotRecord {
        bar,
        handle,
        title,
        values: args,
        options,
        kind,
    });
    Value::Int(handle as i64)
}

const PLOT: &[ParamSpec] = &[
    p("series", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("linewidth", OptKind::Int, false),
    p("style", OptKind::IntOrStr, false),
    p("trackprice", OptKind::Bool, false),
    p("display", OptKind::IntOrStr, false),
    p("editable", OptKind::Bool, false),
    p("offset", OptKind::Int, false),
    p("join", OptKind::Bool, false),
    p("step", OptKind::Int, false),
    // Keyword-only in PYNE (`_kw(..., "linestyle", None, ...)`); appended here
    // so `plot(close, linestyle=plot.linestyle_dashed)` is accepted and the
    // constant is recorded verbatim. Pine's own `plot()` has no `linestyle`
    // parameter — this mirrors the PYNE interpreter, not the Pine reference.
    p("linestyle", OptKind::IntOrStr, false),
];
// `text_size` is the canonical name for the size slot in PYNE's spec table
// (`PLOT_PARAM_SPECS`, positional 7); `size` is the alias the PYNE
// interpreter actually reads. Both are accepted. `textcolor` mirrors `color`
// (any color value). `textalign` is a string (`text.align_*`). `tooltip` is a
// string. `force_overlay` is read by the PYNE interpreters (`bool()` of it).
// All five are recorded verbatim; unknown kwargs still error.
const SHAPE: &[ParamSpec] = &[
    p("series", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("style", OptKind::IntOrStr, false),
    p("location", OptKind::IntOrStr, false),
    p("color", OptKind::Any, false),
    p("offset", OptKind::Int, false),
    p("text", OptKind::Str, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
    p("display", OptKind::IntOrStr, false),
    p("size", OptKind::IntOrStr, false),
    p("text_size", OptKind::IntOrStr, false),
    p("textcolor", OptKind::Any, false),
    p("textalign", OptKind::Str, false),
    p("tooltip", OptKind::Str, false),
    p("force_overlay", OptKind::Bool, false),
];
const CHAR: &[ParamSpec] = &[
    p("series", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("char", OptKind::Str, false),
    p("location", OptKind::IntOrStr, false),
    p("color", OptKind::Any, false),
    p("offset", OptKind::Int, false),
    p("text", OptKind::Str, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
    p("display", OptKind::IntOrStr, false),
    p("size", OptKind::IntOrStr, false),
    p("text_size", OptKind::IntOrStr, false),
    p("textcolor", OptKind::Any, false),
    p("textalign", OptKind::Str, false),
    p("tooltip", OptKind::Str, false),
    p("force_overlay", OptKind::Bool, false),
];
// `plotarrow` carries the Pine v6 parameter set. PYNE's interpreter only
// reads `series`, `title`, `color` and `force_overlay`; the rest are accepted
// and recorded verbatim (display-only, like every other plot option).
const ARROW: &[ParamSpec] = &[
    p("series", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("offset", OptKind::Int, false),
    p("minheight", OptKind::Int, false),
    p("maxheight", OptKind::Int, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
    p("display", OptKind::IntOrStr, false),
    p("format", OptKind::IntOrStr, false),
    p("precision", OptKind::Int, false),
    p("force_overlay", OptKind::Bool, false),
];
const OHLC: &[ParamSpec] = &[
    p("open", OptKind::Any, true),
    p("high", OptKind::Any, true),
    p("low", OptKind::Any, true),
    p("close", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("wickcolor", OptKind::Any, false),
    p("bordercolor", OptKind::Any, false),
    p("editable", OptKind::Bool, false),
    p("display", OptKind::IntOrStr, false),
];
const PLOTBAR: &[ParamSpec] = &[
    p("open", OptKind::Any, true),
    p("high", OptKind::Any, true),
    p("low", OptKind::Any, true),
    p("close", OptKind::Any, true),
    p("title", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("editable", OptKind::Bool, false),
    p("display", OptKind::IntOrStr, false),
];
const HLINE: &[ParamSpec] = &[
    p("price", OptKind::SeriesNum, true),
    p("title", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("linestyle", OptKind::IntOrStr, false),
    p("linewidth", OptKind::Int, false),
    p("editable", OptKind::Bool, false),
    p("display", OptKind::IntOrStr, false),
];
const FILL: &[ParamSpec] = &[
    p("hline1", OptKind::Any, true),
    p("hline2", OptKind::Any, true),
    p("color", OptKind::Any, false),
    p("title", OptKind::Str, false),
    p("fillgaps", OptKind::Bool, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
];
const BG: &[ParamSpec] = &[
    p("color", OptKind::Any, true),
    p("offset", OptKind::Int, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
    p("title", OptKind::Str, false),
    p("display", OptKind::IntOrStr, false),
];
const BARCOLOR: &[ParamSpec] = &[
    p("color", OptKind::Any, true),
    p("offset", OptKind::Int, false),
    p("editable", OptKind::Bool, false),
    p("show_last", OptKind::Int, false),
    p("title", OptKind::Str, false),
];
/// Dispatch for `tag` starting with `plot.` or the declaration tags.
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    if matches!(tag, "library" | "indicator" | "study" | "strategy") {
        return script_declaration(tag, args, named, span, env);
    }

    let kind = match tag {
        "plot.plot" => PlotKind::Plot,
        "plot.plotshape" => PlotKind::PlotShape,
        "plot.plotchar" => PlotKind::PlotChar,
        "plot.plotarrow" => PlotKind::PlotArrow,
        "plot.plotcandle" => PlotKind::PlotCandle,
        "plot.plotbar" => PlotKind::PlotBar,
        "plot.hline" => PlotKind::HLine,
        "plot.fill" => PlotKind::Fill,
        "plot.bgcolor" => PlotKind::BgColor,
        "plot.barcolor" => PlotKind::BarColor,
        _ => {
            return Err(EvalError::at(
                span,
                format!("unknown plot function `{tag}`"),
            ))
        }
    };

    match kind {
        PlotKind::Plot | PlotKind::PlotShape | PlotKind::PlotChar | PlotKind::PlotArrow => {
            let (fname, specs) = match kind {
                PlotKind::Plot => ("plot", PLOT),
                PlotKind::PlotShape => ("plotshape", SHAPE),
                PlotKind::PlotArrow => ("plotarrow", ARROW),
                _ => ("plotchar", CHAR),
            };
            let (args, options) = parse_args(fname, specs, args, named, span)?;
            if kind == PlotKind::PlotChar {
                if let Some((_, Value::Str(c))) = options.iter().find(|(n, _)| n == "char") {
                    if c.chars().count() != 1 {
                        return Err(EvalError::at(
                            span,
                            format!(
                                "`plotchar` argument `char` must be exactly one character, got {}",
                                c.chars().count()
                            ),
                        ));
                    }
                }
                // positional char at index 2
                if let Some(Value::Str(c)) = args.get(2) {
                    if c.chars().count() != 1 {
                        return Err(EvalError::at(
                            span,
                            format!(
                                "`plotchar` argument `char` must be exactly one character, got {}",
                                c.chars().count()
                            ),
                        ));
                    }
                }
            }
            // positional title sits at index 1 for these kinds
            Ok(push_record(env, kind, span, Some(1), args, options))
        }
        PlotKind::PlotCandle | PlotKind::PlotBar => {
            let fname = if kind == PlotKind::PlotCandle {
                "plotcandle"
            } else {
                "plotbar"
            };
            let specs: &[ParamSpec] = if kind == PlotKind::PlotCandle {
                OHLC
            } else {
                PLOTBAR
            };
            let (args, options) = parse_args(fname, specs, args, named, span)?;
            Ok(push_record(env, kind, span, Some(4), args, options))
        }
        PlotKind::HLine => {
            let (args, options) = parse_args("hline", HLINE, args, named, span)?;
            Ok(push_record(env, kind, span, Some(1), args, options))
        }
        PlotKind::Fill => {
            let (mut args, options) = parse_args("fill", FILL, args, named, span)?;
            {
                let sess = ensure_session(env);
                let s = sess.borrow();
                for i in 0..args.len().min(2) {
                    let arg_name = ["hline1", "hline2"][i];
                    let h = match handle_int(&args[i]) {
                        Some(h) => h,
                        None => {
                            return Err(EvalError::at(
                                span,
                                format!("`fill` argument `{arg_name}` must be a plot/hline handle (int), got {}", type_name_of(&args[i])),
                            ))
                        }
                    };
                    // Record the unboxed handle, not the tracked-binding view.
                    args[i] = Value::Int(h);
                    if h < 0 || h as usize >= s.plots.len() {
                        return Err(EvalError::at(
                            span,
                            format!("`fill` argument `{arg_name}` references handle {h}, which was never returned by a plot call"),
                        ));
                    }
                    let k = s.plots[h as usize].kind;
                    if !matches!(k, PlotKind::Plot | PlotKind::HLine) {
                        return Err(EvalError::at(
                            span,
                            format!("`fill` argument `{arg_name}` references a {k} record; only `plot`/`hline` handles can be filled"),
                        ));
                    }
                }
            }
            Ok(push_record(env, kind, span, None, args, options))
        }
        PlotKind::BgColor | PlotKind::BarColor => {
            let fname = if kind == PlotKind::BgColor {
                "bgcolor"
            } else {
                "barcolor"
            };
            let specs = if kind == PlotKind::BgColor {
                BG
            } else {
                BARCOLOR
            };
            let (args, options) = parse_args(fname, specs, args, named, span)?;
            let _ = push_record(env, kind, span, None, args, options);
            Ok(Value::Na) // void in Pine
        }
    }
}
