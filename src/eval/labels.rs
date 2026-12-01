// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11b: `label.*` drawing objects — `label.new`, `label.delete`, and
//! the `set_*`/`get_*` family — recorded per run, with no rendering.
//!
//! Like the line family (`lines.rs`), calls are validated here, recorded
//! into the run's [`BarSession`], and surfaced as [`EvalOutput::labels`]
//! ([`crate::eval::EvalOutput::labels`]) in execution order. Handles are
//! per-run integer ids (the index into the run's label table), exactly like
//! line/plot handles: they work as values (assignment, arrays) and are
//! meaningless across runs.
//!
//! Semantics mirror PYNE's `drawing.py` `label.*` handlers (`Label`
//! dataclass, `_handle_label_*`), with these deliberate divergences:
//!
//! - **Argument order**: the Pine v6 signature
//!   `label.new(x, y, text, xloc?, yloc?, color?, style?, textcolor?, size?,
//!   textalign?, tooltip?, …)` — the 11b card's contract and the v6
//!   reference. PYNE's Python handler reads the positional tail as
//!   `xloc, yloc, color, textcolor, text_font_family, text_halign,
//!   text_valign, text_size, text_formatting, tooltip, style` instead;
//!   named arguments bind by name in both, so only bare positional use past
//!   `yloc` differs.
//! - **Errors, not silence**: PYNE silently no-ops `set_*`/`delete` on a
//!   non-label or unknown object and returns `None` from `get_*`. This
//!   engine errors with a span on an unknown *or already-deleted* handle in
//!   every `label.*` entry point (`label.delete` included), matching the
//!   engine's line/plot-handle discipline.
//! - **`set_*` returns `na`** (Pine's void); PYNE returns the `Label` object.
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE marks the oldest labels deleted past
//!   `max_labels_count`; there is no declaration-driven cap here — every
//!   `label.new` is recorded. `label.copy`, `label.all` and `label.set_point`
//!   (needs `chart.point.*`, which this engine does not have) are not
//!   implemented; calling them yields the unknown-member error listing the
//!   supported surface.
//! - **Deleted labels keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//! - **Validated constants**: `xloc` (`"bar_index"`/`"bar_time"`), `yloc`
//!   (`"price"`/`"abovebar"`/`"belowbar"`), `style` (the `label.style_*`
//!   values), `textalign`/`textvalign` (`text.align_*` values) and
//!   `border_style` (`solid`/`dashed`/`dotted`). Anything else is an error
//!   naming the supported values (PYNE stores the raw string).
//! - **`size`** must be an integer point count or a string (`size.auto` is
//!   the string `"auto"`; `size.tiny`…`size.huge` are ints, matching the
//!   engine's `size.*` constants). Integral floats are accepted (normalized
//!   to `Int`); `na` and other types are an error. PYNE stores the raw value.
//! - **Default `textalign`** is `"align_center"` (PYNE's `"center"`), mapped
//!   onto the engine's `text.align_*` constant values so a fresh label
//!   compares equal to `text.align_center`.
//! - **Colors are stored verbatim** (any value, including `na`), like line.
//! - **`text`/`tooltip` are coerced with `str` semantics** (`na` → `""`,
//!   strings pass through, other values stringified) — PYNE does
//!   `str(text or "")`; this engine stringifies instead of erroring.
//! - **`textalign`/`set_text_halign` are the same field** (horizontal
//!   alignment, PYNE `text_halign`; `label.set_textalign` is PYNE's alias of
//!   `set_text_halign`). `text_valign` is the separate vertical field
//!   (`set_text_valign`).
//! - `force_overlay` is accepted as a `label.new` kwarg and stored verbatim
//!   (PYNE's `Label.force_overlay`); there is no `set_force_overlay`.
//!
//! Records are one per `label.new`; `set_*`/`delete` mutate the record in
//! place (`updated_bar` records the bar of the last mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::chart_points::ChartPoint;
use super::plots::handle_int;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;
use std::rc::Rc;

/// One recorded label (`label.new` + in-place `set_*`/`delete` updates).
/// `#[derive(PartialEq)]` works because [`Value`] is `PartialEq`; records
/// holding na never compare equal (same rule as [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LabelRecord {
    /// Per-run id returned by `label.new` (index into the run's label table).
    pub handle: usize,
    /// Bar index the `label.new` call ran on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_*`/`delete`); `== bar`
    /// until the label is touched.
    pub updated_bar: usize,
    /// Anchor point, snapped at the time each was set. `Int`/`Float`/`Bool`/`Na`
    /// only (see module docs).
    pub x: Value,
    pub y: Value,
    /// Coerced (`na` → `""`); PYNE `str(text or "")`.
    pub text: String,
    /// `"bar_index"` or `"bar_time"`.
    pub xloc: String,
    /// `"price"`, `"abovebar"` or `"belowbar"`.
    pub yloc: String,
    /// Verbatim color value (usually `Value::Color`/`Value::Str`).
    pub color: Value,
    /// `label.style_*` value, e.g. `"label_center"`.
    pub style: String,
    /// Verbatim text color value.
    pub textcolor: Value,
    /// Size: the string `"auto"` or an integral number of points (stored as
    /// `Int`; integral floats are normalized).
    pub size: Value,
    /// Horizontal text alignment (`text.align_*` value).
    pub textalign: String,
    /// Vertical text alignment (`text.align_top|align_center|align_bottom`).
    pub textvalign: String,
    /// `text_font_family` kwarg (PYNE default `"default"`).
    pub text_font_family: String,
    /// `text_formatting` kwarg (PYNE default `""`).
    pub text_formatting: String,
    /// Verbatim border color (PYNE default `rgba(0,0,0,0)`).
    pub border_color: Value,
    /// Border width in pixels (PYNE default `0`).
    pub border_width: i64,
    /// `solid` | `dashed` | `dotted` (PYNE default `solid`).
    pub border_style: String,
    /// Coerced (`na` → `""`).
    pub tooltip: String,
    /// PYNE `force_overlay` kwarg, stored verbatim; no setter.
    pub force_overlay: bool,
    /// True after `label.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const XLOCS: &[&str] = &["bar_index", "bar_time"];
const YLOCS: &[&str] = &["price", "abovebar", "belowbar"];
const STYLES: &[&str] = &[
    "label_up",
    "label_down",
    "label_left",
    "label_right",
    "label_center",
    "none",
    "xcross",
    "cross",
    "circle",
    "square",
    "diamond",
    "flag",
    "arrowup",
    "arrowdown",
];
const ALIGNS: &[&str] = &[
    "align_left",
    "align_center",
    "align_right",
    "align_top",
    "align_bottom",
];
const BORDER_STYLES: &[&str] = &["solid", "dashed", "dotted"];

const NEW: &[ParamSpec] = &[
    p("x", OptKind::Any, true),
    p("y", OptKind::Any, true),
    p("text", OptKind::Any, false),
    p("xloc", OptKind::Str, false),
    p("yloc", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("style", OptKind::Str, false),
    p("textcolor", OptKind::Any, false),
    p("size", OptKind::Any, false),
    p("textalign", OptKind::Str, false),
    p("tooltip", OptKind::Any, false),
    // Named-only extras accepted by PYNE's `label.new` (never positional).
    p("text_size", OptKind::Any, false),
    p("text_halign", OptKind::Str, false),
    p("text_valign", OptKind::Str, false),
    p("text_font_family", OptKind::Str, false),
    p("text_formatting", OptKind::Str, false),
    p("border_color", OptKind::Any, false),
    p("border_width", OptKind::Int, false),
    p("border_style", OptKind::Str, false),
    p("force_overlay", OptKind::Bool, false),
];
const ID_ONLY: &[ParamSpec] = &[p("id", OptKind::Any, true)];
const SET_POINT: &[ParamSpec] = &[p("id", OptKind::Any, true), p("point", OptKind::Any, true)];
const SET_XY: &[ParamSpec] = &[
    p("id", OptKind::Any, true),
    p("x", OptKind::Any, true),
    p("y", OptKind::Any, true),
];

fn id_value_spec(pname: &'static str) -> [ParamSpec; 2] {
    [p("id", OptKind::Any, true), p(pname, OptKind::Any, true)]
}

fn ensure_session(env: &mut Env) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
    let rc = env
        .session
        .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(BarSession::default())));
    std::rc::Rc::clone(rc)
}

/// PYNE `_snapshot_scalar`: a series argument stores its current scalar, a
/// plain value passes through.
fn snapshot(v: Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        other => other,
    }
}

/// Endpoint values: int/float/bool/na only (bool stays bool, like PYNE).
fn coord(v: Value, fname: &str, name: &str, span: Span) -> Result<Value, EvalError> {
    let v = snapshot(v);
    match v {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Na => Ok(v),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be a number, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// `str(v or "")`-ish coercion for `text`/`tooltip`: `na` → `""`, strings
/// pass through, everything else is stringified (PYNE uses `str()`).
fn str_arg(v: &Value) -> String {
    match v {
        Value::Str(s) | Value::Color(s) => s.to_string(),
        Value::Na => String::new(),
        Value::Int(i) => i.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        other => format!("{other}"),
    }
}

/// `size`: `"auto"` (string) or an integral number of points (stored as
/// `Int`). Integral floats are accepted and normalized; anything else errors.
fn size_arg(v: Option<Value>, default: Value, fname: &str, span: Span) -> Result<Value, EvalError> {
    let v = match v {
        None => return Ok(default),
        Some(v) => snapshot(v),
    };
    match v {
        Value::Str(s) => Ok(Value::Str(s)),
        Value::Int(i) => Ok(Value::Int(i)),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Ok(Value::Int(f as i64)),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `size` must be an int (points) or a string (e.g. size.auto), got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Validate an optional enum-valued argument. `None` falls back to
/// `default`; `None` with `default == None` is an internal error (required
/// specs reject it first).
fn enum_arg(
    v: Option<Value>,
    default: Option<&'static str>,
    allowed: &[&'static str],
    fname: &str,
    name: &str,
    span: Span,
) -> Result<String, EvalError> {
    let v = match (v, default) {
        (None, Some(d)) => return Ok(d.to_string()),
        (None, None) => {
            return Err(EvalError::at(
                span,
                format!("`{fname}` is missing argument `{name}`"),
            ))
        }
        (Some(v), _) => snapshot(v),
    };
    let s = match v {
        Value::Str(s) => s,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` argument `{name}` must be a string, got {}",
                    type_name(&other)
                ),
            ))
        }
    };
    if allowed.contains(&&*s) {
        Ok(s.to_string())
    } else {
        Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be one of {}, got `{s}`",
                allowed.join(", ")
            ),
        ))
    }
}

fn width_arg(
    v: Option<Value>,
    default: i64,
    fname: &str,
    param: &str,
    span: Span,
) -> Result<i64, EvalError> {
    let v = match v {
        None => return Ok(default),
        Some(v) => snapshot(v),
    };
    match v {
        Value::Int(i) => Ok(i),
        Value::Bool(b) => Ok(b as i64),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Ok(f as i64),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{param}` must be an integer, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Resolve the `id` argument to a live label index in the run's table.
/// Unknown, out-of-range or already-deleted handles are errors (see module
/// docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = handle_int(v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` expects a label handle (the int returned by `label.new`), got {}",
                type_name(v)
            ),
        )
    })?;
    if raw < 0 || raw as usize >= sess.labels.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: label handle {raw} was not created in this run"),
        ));
    }
    let idx = raw as usize;
    if sess.labels[idx].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: label {raw} has been deleted"),
        ));
    }
    Ok(idx)
}

/// The value bound to parameter `name` — positional if present, else named.
/// Required-ness was already enforced by [`parse_args`].
fn bound<'a>(
    args: &'a [Value],
    named: &'a [(String, Value)],
    pos: usize,
    name: &str,
) -> Option<&'a Value> {
    args.get(pos)
        .or_else(|| named.iter().find(|(n, _)| n == name).map(|(_, v)| v))
}

fn label_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let x = coord(b("x", 0).expect("required"), "label.new", "x", span)?;
    let y = coord(b("y", 1).expect("required"), "label.new", "y", span)?;
    let text = b("text", 2)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_default();
    let xloc = enum_arg(
        b("xloc", 3),
        Some("bar_index"),
        XLOCS,
        "label.new",
        "xloc",
        span,
    )?;
    let yloc = enum_arg(
        b("yloc", 4),
        Some("price"),
        YLOCS,
        "label.new",
        "yloc",
        span,
    )?;
    let style = enum_arg(
        b("style", 6),
        Some("label_center"),
        STYLES,
        "label.new",
        "style",
        span,
    )?;
    // `size` and `text_size` both write the record's size field;
    // `text_size` wins when both are given (PYNE's precedence).
    let size = size_arg(
        b("text_size", 11).or_else(|| b("size", 8)),
        Value::Str(super::builtins::intern_const("auto")),
        "label.new",
        span,
    )?;
    // `textalign` wins over `text_halign` (PYNE's precedence); both validate
    // against the same `text.align_*` values.
    let textalign = enum_arg(
        b("textalign", 9).or_else(|| b("text_halign", 12)),
        Some("align_center"),
        ALIGNS,
        "label.new",
        "textalign",
        span,
    )?;
    let textvalign = enum_arg(
        b("text_valign", 13),
        Some("align_center"),
        ALIGNS,
        "label.new",
        "text_valign",
        span,
    )?;
    let color = b("color", 5)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let textcolor = b("textcolor", 7)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let text_font_family = b("text_font_family", 14)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_else(|| "default".to_string());
    let text_formatting = b("text_formatting", 15)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_default();
    let border_color = b("border_color", 16)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("rgba(0,0,0,0)")));
    let border_width = width_arg(b("border_width", 17), 0, "label.new", "border_width", span)?;
    let border_style = enum_arg(
        b("border_style", 18),
        Some("solid"),
        BORDER_STYLES,
        "label.new",
        "border_style",
        span,
    )?;
    let tooltip = b("tooltip", 10)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_default();
    let force_overlay = match b("force_overlay", 19) {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(other) => {
            return Err(EvalError::at(
                span,
                format!(
                    "`label.new` argument `force_overlay` must be a bool, got {}",
                    type_name(&other)
                ),
            ))
        }
    };

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.labels.len();
    s.labels.push(LabelRecord {
        handle,
        bar,
        updated_bar: bar,
        x,
        y,
        text,
        xloc,
        yloc,
        color,
        style,
        textcolor,
        size,
        textalign,
        textvalign,
        text_font_family,
        text_formatting,
        border_color,
        border_width,
        border_style,
        tooltip,
        force_overlay,
        deleted: false,
    });
    Ok(Value::Int(handle as i64))
}

fn label_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "label.delete", span)?;
    s.labels[idx].deleted = true;
    s.labels[idx].updated_bar = bar;
    Ok(Value::Na)
}

/// `label.copy(id)` (38c): append an independent copy of every label field
/// (PYNE `_handle_label_copy`), returning the new handle.
fn label_copy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.copy", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "label.copy", span)?;
    let src = s.labels[idx].clone();
    let handle = s.labels.len();
    s.labels.push(LabelRecord {
        handle,
        bar,
        updated_bar: bar,
        x: src.x,
        y: src.y,
        text: src.text,
        xloc: src.xloc,
        yloc: src.yloc,
        color: src.color,
        style: src.style,
        textcolor: src.textcolor,
        size: src.size,
        textalign: src.textalign,
        textvalign: src.textvalign,
        text_font_family: src.text_font_family,
        text_formatting: src.text_formatting,
        border_color: src.border_color,
        border_width: src.border_width,
        border_style: src.border_style,
        tooltip: src.tooltip,
        force_overlay: src.force_overlay,
        deleted: false,
    });
    Ok(Value::Int(handle as i64))
}

/// `label.all()` (38c): an array of the run's live label handles, in
/// creation order. Deleted labels are excluded (PYNE `_active`).
fn label_all(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    parse_args("label.all", &[], args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let handles: Vec<Value> = s
        .labels
        .iter()
        .filter(|rec| !rec.deleted)
        .map(|rec| Value::Int(rec.handle as i64))
        .collect();
    Ok(Value::Array(Rc::new(std::cell::RefCell::new(handles))))
}

/// Resolve a `chart.point` argument for `label.set_point` (38c).
fn point_arg(v: Value, fname: &str, name: &str, span: Span) -> Result<Rc<ChartPoint>, EvalError> {
    match snapshot(v) {
        Value::ChartPoint(p) => Ok(p),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be a chart.point, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// `label.set_point(id, point)` (38c): x from the point per the label's
/// `xloc` (`bar_index` → `index`, `bar_time` → `time`), y from
/// `point.price`. Same rule as the box point setters; PYNE ignores `xloc`
/// and falls back index → time.
fn label_set_point(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.set_point", SET_POINT, args, named, span)?;
    let point = point_arg(
        bound(&args, &named, 1, "point").expect("required").clone(),
        "label.set_point",
        "point",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "label.set_point",
        span,
    )?;
    let rec = &mut s.labels[idx];
    let x = if rec.xloc == "bar_time" {
        point.time.clone()
    } else {
        point.index.clone()
    };
    rec.x = x;
    rec.y = point.price.clone();
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_x`/`set_y`.
fn set_coord(
    which: usize,
    pname: &'static str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let spec = id_value_spec(pname);
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let value = coord(
        bound(&args, &named, 1, pname).expect("required").clone(),
        fname,
        pname,
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.labels[idx];
    match which {
        0 => rec.x = value,
        _ => rec.y = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_xy`.
fn set_xy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.set_xy", SET_XY, args, named, span)?;
    let x = coord(
        bound(&args, &named, 1, "x").expect("required").clone(),
        "label.set_xy",
        "x",
        span,
    )?;
    let y = coord(
        bound(&args, &named, 2, "y").expect("required").clone(),
        "label.set_xy",
        "y",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "label.set_xy",
        span,
    )?;
    s.labels[idx].x = x;
    s.labels[idx].y = y;
    s.labels[idx].updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_xloc`/`set_yloc`/`set_style`/`set_textalign`/
/// `set_text_valign`/`set_border_style` (single validated string field).
#[allow(clippy::too_many_arguments)]
fn set_enum(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    name: &'static str,
    allowed: &'static [&'static str],
    which: u8,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p(name, OptKind::Str, true)];
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let value = enum_arg(
        bound(&args, &named, 1, name).cloned(),
        None,
        allowed,
        fname,
        name,
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.labels[idx];
    match which {
        0 => rec.xloc = value,
        1 => rec.yloc = value,
        2 => rec.style = value,
        3 => rec.textalign = value,
        4 => rec.textvalign = value,
        _ => rec.border_style = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for verbatim-verbatim color setters (`textcolor`/`color`/`border_color`).
fn set_color(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    pname: &'static str,
    which: u8,
) -> Result<Value, EvalError> {
    let spec = id_value_spec(pname);
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let value = snapshot(bound(&args, &named, 1, pname).expect("required").clone());
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.labels[idx];
    match which {
        0 => rec.color = value,
        1 => rec.textcolor = value,
        _ => rec.border_color = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for coerced-string setters (`text`/`tooltip`/
/// `text_font_family`/`text_formatting`).
fn set_str(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    pname: &'static str,
    which: u8,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p(pname, OptKind::Any, true)];
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let value = str_arg(&snapshot(
        bound(&args, &named, 1, pname).expect("required").clone(),
    ));
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.labels[idx];
    match which {
        0 => rec.text = value,
        1 => rec.tooltip = value,
        2 => rec.text_font_family = value,
        _ => rec.text_formatting = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_size`/`set_text_size` (both write the one `size` field,
/// mirroring PYNE's size/text_size pair).
fn set_size(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("size", OptKind::Any, true)];
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let value = size_arg(
        Some(bound(&args, &named, 1, "size").expect("required").clone()),
        Value::Str(super::builtins::intern_const("auto")),
        fname,
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    s.labels[idx].size = value;
    s.labels[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_border_width(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [
        p("id", OptKind::Any, true),
        p("border_width", OptKind::Int, true),
    ];
    let (args, named) = parse_args("label.set_border_width", &spec, args, named, span)?;
    let width = width_arg(
        Some(
            bound(&args, &named, 1, "border_width")
                .expect("required")
                .clone(),
        ),
        0,
        "label.set_border_width",
        "border_width",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "label.set_border_width",
        span,
    )?;
    s.labels[idx].border_width = width;
    s.labels[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn get_coord(
    which: usize,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args(fname, ID_ONLY, args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &s.labels[idx];
    Ok(match which {
        0 => rec.x.clone(),
        _ => rec.y.clone(),
    })
}

fn get_text(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("label.get_text", ID_ONLY, args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "label.get_text",
        span,
    )?;
    Ok(Value::Str(std::rc::Rc::from(s.labels[idx].text.clone())))
}

/// `label.*` entry point. `tag` is the full dotted builtin (`label.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "label.new" => label_new(args, named, span, env),
        "label.delete" => label_delete(args, named, span, env),
        "label.copy" => label_copy(args, named, span, env),
        "label.all" => label_all(args, named, span, env),
        "label.set_point" => label_set_point(args, named, span, env),
        "label.set_xy" => set_xy(args, named, span, env),
        "label.set_x" => set_coord(0, "x", args, named, span, env, "label.set_x"),
        "label.set_y" => set_coord(1, "y", args, named, span, env, "label.set_y"),
        "label.set_text" => set_str(args, named, span, env, "label.set_text", "text", 0),
        "label.set_textcolor" => set_color(
            args,
            named,
            span,
            env,
            "label.set_textcolor",
            "textcolor",
            1,
        ),
        "label.set_color" => set_color(args, named, span, env, "label.set_color", "color", 0),
        "label.set_border_color" => set_color(
            args,
            named,
            span,
            env,
            "label.set_border_color",
            "border_color",
            2,
        ),
        "label.set_style" => set_enum(
            args,
            named,
            span,
            env,
            "label.set_style",
            "style",
            STYLES,
            2,
        ),
        "label.set_xloc" => set_enum(args, named, span, env, "label.set_xloc", "xloc", XLOCS, 0),
        "label.set_yloc" => set_enum(args, named, span, env, "label.set_yloc", "yloc", YLOCS, 1),
        "label.set_textalign" | "label.set_text_halign" => set_enum(
            args,
            named,
            span,
            env,
            if tag == "label.set_textalign" {
                "label.set_textalign"
            } else {
                "label.set_text_halign"
            },
            "textalign",
            ALIGNS,
            3,
        ),
        "label.set_text_valign" => set_enum(
            args,
            named,
            span,
            env,
            "label.set_text_valign",
            "textvalign",
            ALIGNS,
            4,
        ),
        "label.set_border_style" => set_enum(
            args,
            named,
            span,
            env,
            "label.set_border_style",
            "border_style",
            BORDER_STYLES,
            5,
        ),
        "label.set_size" => set_size(args, named, span, env, "label.set_size"),
        "label.set_text_size" => set_size(args, named, span, env, "label.set_text_size"),
        "label.set_text_font_family" => set_str(
            args,
            named,
            span,
            env,
            "label.set_text_font_family",
            "font_family",
            2,
        ),
        "label.set_text_formatting" => set_str(
            args,
            named,
            span,
            env,
            "label.set_text_formatting",
            "formatting",
            3,
        ),
        "label.set_tooltip" => set_str(args, named, span, env, "label.set_tooltip", "tooltip", 1),
        "label.set_border_width" => set_border_width(args, named, span, env),
        "label.get_x" => get_coord(0, args, named, span, env, "label.get_x"),
        "label.get_y" => get_coord(1, args, named, span, env, "label.get_y"),
        "label.get_text" => get_text(args, named, span, env),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown label builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `label.*` builtin tag owned by this module.
pub(crate) fn is_label_tag(tag: &str) -> bool {
    tag.starts_with("label.")
}
