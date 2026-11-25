// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4j: plot-family recording stubs, `request.security` stub, and
//! `library`/`export` registration. Nothing is rendered anywhere; calls are
//! validated, recorded into the run's [`BarSession`], and return handles so a
//! host can consume the records.
//!
//! Pine semantics we keep on purpose:
//! - plot-family calls may happen on every bar; each call records one
//!   [`PlotRecord`] with `bar` set to the current bar index.
//! - `plot*`/`hline`/`fill` return an `int` handle (index into the run's
//!   plot vector). `fill` validates that its two arguments are such handles.
//! - `bgcolor`/`barcolor` return `na` (Pine returns void); `library` returns
//!   `na`; `request.security` returns a series that is `na` on every bar.

use super::{BarSession, Env, EvalError, Value};
use crate::lexer::Span;

/// What produced the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotKind {
    Plot,
    PlotShape,
    PlotChar,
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

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryInfo {
    pub name: String,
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

/// Map a bare callee name to a plot-family tag, or `None`.
pub fn plot_tag(name: &str) -> Option<&'static str> {
    match name {
        "plot" | "plotshape" | "plotchar" | "plotcandle" | "plotbar" | "hline" | "fill"
        | "bgcolor" | "barcolor" | "library" => Some(match name {
            "plot" => "plot.plot",
            "plotshape" => "plot.plotshape",
            "plotchar" => "plot.plotchar",
            "plotcandle" => "plot.plotcandle",
            "plotbar" => "plot.plotbar",
            "hline" => "plot.hline",
            "fill" => "plot.fill",
            "bgcolor" => "plot.bgcolor",
            "barcolor" => "plot.barcolor",
            "library" => "library",
            _ => unreachable!(),
        }),
        _ => None,
    }
}

pub fn tag_is_plot(tag: &str) -> bool {
    tag.starts_with("plot.") || tag == "library"
}

// ---------------------------------------------------------------- helpers

fn ensure_session(env: &mut Env) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
    let rc = env
        .session
        .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(BarSession::default())));
    std::rc::Rc::clone(rc)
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
        | Value::BoundBuiltin(_, _)
        | Value::BoundMethod(_, _) => "function",
        _ => "value",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum OptKind {
    Any,
    Str,
    Int,
    Bool,
    IntOrStr,
    SeriesNum,
}

fn opt_matches(kind: OptKind, v: &Value) -> bool {
    match (kind, v) {
        (OptKind::Any, _) => true,
        (OptKind::Str, Value::Str(_)) => true,
        (OptKind::Int, Value::Int(_)) => true,
        (OptKind::Int, Value::Float(f)) => f.fract() == 0.0,
        (OptKind::IntOrStr, Value::Int(_)) | (OptKind::IntOrStr, Value::Str(_)) => true,
        (OptKind::IntOrStr, Value::Float(f)) => f.fract() == 0.0,
        (OptKind::Bool, Value::Bool(_)) => true,
        (OptKind::SeriesNum, Value::Int(_) | Value::Float(_) | Value::Series(_)) => true,
        (OptKind::SeriesNum, Value::Na) => true,
        _ => false,
    }
}

fn opt_kind_name(kind: OptKind) -> &'static str {
    match kind {
        OptKind::Any => "any value",
        OptKind::Str => "string",
        OptKind::Int => "int",
        OptKind::Bool => "bool",
        OptKind::IntOrStr => "int or string",
        OptKind::SeriesNum => "number or series",
    }
}

struct ParamSpec {
    name: &'static str,
    kind: OptKind,
    required: bool,
}

const fn p(name: &'static str, kind: OptKind, required: bool) -> ParamSpec {
    ParamSpec {
        name,
        kind,
        required,
    }
}

/// Validate `args`/`named` against a positional spec. Returns the positional
/// values verbatim and the named options (in written order), both recorded.
type ParsedArgs = (Vec<Value>, Vec<(String, Value)>);

fn parse_args(
    fname: &str,
    specs: &[ParamSpec],
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<ParsedArgs, EvalError> {
    if args.len() > specs.len() {
        return Err(EvalError::at(
            span,
            format!(
                "`{fname}` takes at most {} positional argument(s), got {}",
                specs.len(),
                args.len()
            ),
        ));
    }
    for (i, spec) in specs.iter().enumerate() {
        if spec.required && i >= args.len() {
            return Err(EvalError::at(
                span,
                format!("`{fname}` is missing required argument `{}`", spec.name),
            ));
        }
    }
    for (i, v) in args.iter().enumerate() {
        let spec = &specs[i];
        if !opt_matches(spec.kind, v) {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` argument `{}` must be {}, got {}",
                    spec.name,
                    opt_kind_name(spec.kind),
                    type_name_of(v)
                ),
            ));
        }
    }
    let mut bound: Vec<&str> = args
        .iter()
        .enumerate()
        .map(|(i, _)| specs[i].name)
        .collect();
    let mut out_named: Vec<(String, Value)> = Vec::with_capacity(named.len());
    for (name, value) in named {
        let Some(spec) = specs.iter().find(|p| p.name == name) else {
            let allowed: Vec<&str> = specs.iter().map(|p| p.name).collect();
            return Err(EvalError::at(
                span,
                format!(
                    "unknown named argument `{name}` for `{fname}` (allowed: {})",
                    allowed.join(", ")
                ),
            ));
        };
        if bound.contains(&spec.name) {
            return Err(EvalError::at(
                span,
                format!("`{fname}` argument `{name}` was already supplied positionally"),
            ));
        }
        if !opt_matches(spec.kind, &value) {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` argument `{name}` must be {}, got {}",
                    opt_kind_name(spec.kind),
                    type_name_of(&value)
                ),
            ));
        }
        bound.push(spec.name);
        out_named.push((spec.name.to_string(), value));
    }
    Ok((args, out_named))
}

fn title_of(options: &[(String, Value)], positional_title: Option<&Value>) -> Option<String> {
    if let Some(Value::Str(s)) = positional_title {
        return Some(s.clone());
    }
    options
        .iter()
        .find(|(n, _)| n == "title")
        .and_then(|(_, v)| match v {
            Value::Str(s) => Some(s.clone()),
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
];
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
const LIBRARY: &[ParamSpec] = &[
    p("name", OptKind::Str, true),
    p("shorttitle", OptKind::Str, false),
    p("overlay", OptKind::Bool, false),
    p("format", OptKind::IntOrStr, false),
    p("scale", OptKind::IntOrStr, false),
    p("explicit_plot_zorder", OptKind::Bool, false),
];
const SECURITY: &[ParamSpec] = &[
    p("symbol", OptKind::Str, true),
    p("timeframe", OptKind::IntOrStr, true),
    p("expression", OptKind::Any, true),
    p("gaps", OptKind::IntOrStr, false),
    p("lookahead", OptKind::IntOrStr, false),
    p("currency", OptKind::IntOrStr, false),
    p("ignore_invalid_symbol", OptKind::Bool, false),
    p("calc_bars_count", OptKind::Int, false),
];

/// Dispatch for `tag` starting with `plot.` or the bare `library`/`request.*`.
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    if tag == "library" {
        let (args, options) = parse_args("library", LIBRARY, args, named, span)?;
        let name = match args.into_iter().next() {
            Some(Value::Str(s)) => s,
            _ => unreachable!("library spec requires a string name"),
        };
        let sess = ensure_session(env);
        let mut s = sess.borrow_mut();
        if let Some(existing) = &s.library {
            if existing.name == name && existing.options == options {
                return Ok(Value::Na); // same declaration re-executed on a later bar
            }
            return Err(EvalError::at(
                span,
                "`library` may only be declared once per script",
            ));
        }
        s.library = Some(LibraryInfo { name, options });
        return Ok(Value::Na);
    }

    let kind = match tag {
        "plot.plot" => PlotKind::Plot,
        "plot.plotshape" => PlotKind::PlotShape,
        "plot.plotchar" => PlotKind::PlotChar,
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
        PlotKind::Plot | PlotKind::PlotShape | PlotKind::PlotChar => {
            let (fname, specs) = match kind {
                PlotKind::Plot => ("plot", PLOT),
                PlotKind::PlotShape => ("plotshape", SHAPE),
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
            let (args, options) = parse_args("fill", FILL, args, named, span)?;
            {
                let sess = ensure_session(env);
                let s = sess.borrow();
                for (i, a) in args.iter().take(2).enumerate() {
                    let arg_name = ["hline1", "hline2"][i];
                    let h = match a {
                        Value::Int(h) => *h,
                        other => {
                            return Err(EvalError::at(
                                span,
                                format!("`fill` argument `{arg_name}` must be a plot/hline handle (int), got {}", type_name_of(other)),
                            ))
                        }
                    };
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

/// `request.security(symbol, timeframe, expression, ...)` — stub: validates
/// the arguments, then returns a series that is `na` on every bar.
pub fn request_security(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (_args, _opts) = parse_args("request.security", SECURITY, args, named, span)?;
    let _ = env;
    Ok(super::make_series(env, (span.start, span.end), f64::NAN))
}
