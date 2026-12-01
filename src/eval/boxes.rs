// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 35c: `box.*` drawing objects — the first batch: `box.new`,
//! `box.delete`, `box.copy`, the four `get_*` accessors and the geometry /
//! style setters — recorded per run, with no rendering.
//!
//! Like the line/label/table families (`lines.rs`, `labels.rs`, `tables.rs`),
//! calls are validated here, recorded into the run's [`BarSession`], and
//! surfaced as [`EvalOutput::boxes`] ([`crate::eval::EvalOutput::boxes`]) in
//! execution order. Handles are per-run ids (the index into the run's box
//! table) carried as [`Value::Box`] — a distinct value kind rather than a
//! plain `Int`, so `type_name`, display and errors identify a drawing and a
//! box handle cannot be confused with a line/plot/array handle. They work as
//! values (assignment, arrays, `var` persistence) and are meaningless across
//! runs.
//!
//! Semantics mirror PYNE's `drawing.py` `box.*` handlers (`Box` dataclass,
//! `_handle_box_*`), with these deliberate divergences:
//!
//! - **Argument order**: the Pine v6 signature
//!   `box.new(left, top, right, bottom, border_color?, border_width?,
//!   border_style?, extend?, xloc?, bgcolor?, text?, text_size?,
//!   text_color?, text_halign?, text_valign?, text_font_family?,
//!   text_formatting?, text_wrap?, force_overlay?)` — the v6 reference.
//!   PYNE's Python handler reads the positional tail as
//!   `xloc, closed, bgcolor, border_color, border_width, border_style,
//!   extend, force_overlay` instead; named arguments bind by name in both,
//!   so only bare positional use past `bottom` differs. `closed` is accepted
//!   as a named-only PYNE compatibility kwarg (Pine v6 has no such
//!   parameter).
//! - **Errors, not silence**: PYNE silently no-ops `set_*`/`delete` on a
//!   non-box or unknown object and returns `None`/`0` from `get_*`. This
//!   engine errors with a span on an unknown *or already-deleted* handle in
//!   every `box.*` entry point (`box.delete` included), matching the
//!   engine's line/label/table-handle discipline.
//! - **`set_*`/`delete` return `na`** (Pine's void); PYNE returns the `Box`
//!   object.
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE marks the oldest boxes deleted past
//!   `max_boxes_count`; there is no declaration-driven cap here — every
//!   `box.new`/`box.copy` is recorded.
//! - **Deleted boxes keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//! - **Validated constants**: `xloc` (`"bar_index"`/`"bar_time"`), `extend`
//!   (`none`/`left`/`right`/`both`) and `border_style`
//!   (`solid`/`dashed`/`dotted`). Anything else is an error naming the
//!   supported values (PYNE stores the raw string).
//! - **`border_width`** must be an integer (integral floats accepted; `na` is
//!   an error).
//! - **Colors are stored verbatim** (any value, including `na`), like
//!   line/label/table.
//! - **`text`/`text_font_family`/`text_formatting`/`text_wrap`** are
//!   stringified (`na` → `""` for `text`, PYNE defaults for the rest);
//!   `text_size` is the string `"auto"` or an integral point count, matching
//!   the label family. `box.new` records all `text_*` fields and the
//!   `box.set_text*` setters (36b) update them in place.
//! - **Point setters** (`box.set_top_left_point`/`box.set_bottom_right_point`,
//!   36b) read `chart.point` values. The x coordinate follows the box's
//!   `xloc`: `bar_index` (default) takes `point.index`, `bar_time` takes
//!   `point.time`; y takes `point.price`. PYNE ignores `xloc` and prefers
//!   `index` then `time` — a documented divergence, since a time-anchored box
//!   must not store a bar index.
//! - **`box.all`** (36b) returns an array of the run's live box handles
//!   (deleted boxes excluded), matching PYNE's `_active` filter.
//! - **`box.copy`** copies the geometry/style fields PYNE's handler copies
//!   (`left/top/right/bottom/xloc/closed/bgcolor/border_color/border_width/
//!   border_style/extend`) and leaves the text/`force_overlay` fields at
//!   their defaults, exactly like PYNE.
//!
//! Records are one per `box.new`/`box.copy`; `set_*`/`delete` mutate the
//! record in place (`updated_bar` records the bar of the last mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::chart_points::ChartPoint;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;
use std::rc::Rc;

/// One recorded box (`box.new`/`box.copy` + in-place `set_*`/`delete`).
/// `#[derive(PartialEq)]` works because [`Value`] is `PartialEq`; records
/// holding na never compare equal (same rule as [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxRecord {
    /// Per-run id returned by `box.new` (index into the run's box table).
    pub handle: usize,
    /// Bar index the box was created on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_*`/`delete`); `== bar`
    /// until the box is touched.
    pub updated_bar: usize,
    /// Geometry, snapped at the time each field was set. `Int`/`Float`/`Bool`/
    /// `Na` only (see module docs).
    pub left: Value,
    pub top: Value,
    pub right: Value,
    pub bottom: Value,
    /// `"bar_index"` or `"bar_time"`.
    pub xloc: String,
    /// PYNE `Box.closed` (Pine v6 has no `box.new` parameter; accepted as a
    /// named-only compatibility kwarg).
    pub closed: bool,
    /// Verbatim background color value (PYNE default `rgba(0,0,0,0)`).
    pub bgcolor: Value,
    /// Verbatim border color value (PYNE default `#000000`).
    pub border_color: Value,
    /// Border width in pixels (PYNE default `1`).
    pub border_width: i64,
    /// `solid` | `dashed` | `dotted` (PYNE default `solid`).
    pub border_style: String,
    /// `none` | `left` | `right` | `both` (PYNE default `none`).
    pub extend: String,
    /// Coerced (`na` → `""`); PYNE `str(text or "")`.
    pub text: String,
    /// Verbatim text color value (PYNE default `#000000`).
    pub text_color: Value,
    /// Horizontal text alignment, stored as given (PYNE default `"center"`).
    pub text_halign: String,
    /// Vertical text alignment, stored as given (PYNE default `"center"`).
    pub text_valign: String,
    /// `"auto"` or an integral point count (stored as `Int`).
    pub text_size: Value,
    /// PYNE default `"default"`.
    pub text_font_family: String,
    /// PYNE default `""`.
    pub text_formatting: String,
    /// PYNE default `"none"`.
    pub text_wrap: String,
    /// PYNE `force_overlay` kwarg, stored verbatim; no setter.
    pub force_overlay: bool,
    /// True after `box.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const XLOCS: &[&str] = &["bar_index", "bar_time"];
const EXTENDS: &[&str] = &["none", "left", "right", "both"];
const BORDER_STYLES: &[&str] = &["solid", "dashed", "dotted"];

const NEW: &[ParamSpec] = &[
    p("left", OptKind::Any, true),
    p("top", OptKind::Any, true),
    p("right", OptKind::Any, true),
    p("bottom", OptKind::Any, true),
    p("border_color", OptKind::Any, false),
    p("border_width", OptKind::Int, false),
    p("border_style", OptKind::Str, false),
    p("extend", OptKind::Str, false),
    p("xloc", OptKind::Str, false),
    p("bgcolor", OptKind::Any, false),
    p("text", OptKind::Any, false),
    p("text_size", OptKind::Any, false),
    p("text_color", OptKind::Any, false),
    p("text_halign", OptKind::Str, false),
    p("text_valign", OptKind::Str, false),
    p("text_font_family", OptKind::Str, false),
    p("text_formatting", OptKind::Str, false),
    p("text_wrap", OptKind::Str, false),
    p("force_overlay", OptKind::Bool, false),
    // Named-only PYNE compatibility kwarg (never positional in Pine v6).
    p("closed", OptKind::Bool, false),
];
const ID_ONLY: &[ParamSpec] = &[p("id", OptKind::Any, true)];
const SET_XLOC: &[ParamSpec] = &[
    p("id", OptKind::Any, true),
    p("left", OptKind::Any, true),
    p("right", OptKind::Any, true),
    p("xloc", OptKind::Str, true),
];
const SET_LEFTTOP: &[ParamSpec] = &[
    p("id", OptKind::Any, true),
    p("left", OptKind::Any, true),
    p("top", OptKind::Any, true),
];
const SET_RIGHTBOTTOM: &[ParamSpec] = &[
    p("id", OptKind::Any, true),
    p("right", OptKind::Any, true),
    p("bottom", OptKind::Any, true),
];
const SET_POINT: &[ParamSpec] = &[p("id", OptKind::Any, true), p("point", OptKind::Any, true)];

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

/// Geometry values: int/float/bool/na only (bool stays bool, like PYNE).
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

/// `str(v or "")`-ish coercion for text-ish fields: `na` → `""`, strings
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

/// `text_size`: `"auto"` (string) or an integral number of points (stored as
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
                "`{fname}` argument `text_size` must be an int (points) or a string (e.g. size.auto), got {}",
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

fn bool_arg(
    v: Option<Value>,
    default: bool,
    fname: &str,
    param: &str,
    span: Span,
) -> Result<bool, EvalError> {
    let v = match v {
        None => return Ok(default),
        Some(v) => snapshot(v),
    };
    match v {
        Value::Bool(b) => Ok(b),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{param}` must be a bool, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Resolve the `id` argument to a live box index in the run's table.
/// Unknown, out-of-range or already-deleted handles are errors (see module
/// docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = match v {
        Value::Box(h) => *h,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` expects a box handle (the box returned by `box.new`), got {}",
                    type_name(other)
                ),
            ))
        }
    };
    if raw >= sess.boxes.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: box handle {raw} was not created in this run"),
        ));
    }
    if sess.boxes[raw].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: box {raw} has been deleted"),
        ));
    }
    Ok(raw)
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

fn box_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("box.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let left = coord(b("left", 0).expect("required"), "box.new", "left", span)?;
    let top = coord(b("top", 1).expect("required"), "box.new", "top", span)?;
    let right = coord(b("right", 2).expect("required"), "box.new", "right", span)?;
    let bottom = coord(b("bottom", 3).expect("required"), "box.new", "bottom", span)?;
    let border_color = b("border_color", 4)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let border_width = width_arg(b("border_width", 5), 1, "box.new", "border_width", span)?;
    let border_style = enum_arg(
        b("border_style", 6),
        Some("solid"),
        BORDER_STYLES,
        "box.new",
        "border_style",
        span,
    )?;
    let extend = enum_arg(
        b("extend", 7),
        Some("none"),
        EXTENDS,
        "box.new",
        "extend",
        span,
    )?;
    let xloc = enum_arg(
        b("xloc", 8),
        Some("bar_index"),
        XLOCS,
        "box.new",
        "xloc",
        span,
    )?;
    let bgcolor = b("bgcolor", 9)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("rgba(0,0,0,0)")));
    let text = b("text", 10)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_default();
    let text_size = size_arg(
        b("text_size", 11),
        Value::Str(super::builtins::intern_const("auto")),
        "box.new",
        span,
    )?;
    let text_color = b("text_color", 12)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let text_halign = b("text_halign", 13)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_else(|| "center".to_string());
    let text_valign = b("text_valign", 14)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_else(|| "center".to_string());
    let text_font_family = b("text_font_family", 15)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_else(|| "default".to_string());
    let text_formatting = b("text_formatting", 16)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_default();
    let text_wrap = b("text_wrap", 17)
        .map(|v| str_arg(&snapshot(v)))
        .unwrap_or_else(|| "none".to_string());
    let force_overlay = bool_arg(
        b("force_overlay", 18),
        false,
        "box.new",
        "force_overlay",
        span,
    )?;
    let closed = bool_arg(b("closed", 19), true, "box.new", "closed", span)?;

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.boxes.len();
    s.boxes.push(BoxRecord {
        handle,
        bar,
        updated_bar: bar,
        left,
        top,
        right,
        bottom,
        xloc,
        closed,
        bgcolor,
        border_color,
        border_width,
        border_style,
        extend,
        text,
        text_color,
        text_halign,
        text_valign,
        text_size,
        text_font_family,
        text_formatting,
        text_wrap,
        force_overlay,
        deleted: false,
    });
    Ok(Value::Box(handle))
}

fn box_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("box.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "box.delete", span)?;
    s.boxes[idx].deleted = true;
    s.boxes[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn box_copy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("box.copy", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "box.copy", span)?;
    let src = s.boxes[idx].clone();
    let handle = s.boxes.len();
    s.boxes.push(BoxRecord {
        handle,
        bar,
        updated_bar: bar,
        left: src.left.clone(),
        top: src.top.clone(),
        right: src.right.clone(),
        bottom: src.bottom.clone(),
        xloc: src.xloc.clone(),
        closed: src.closed,
        bgcolor: src.bgcolor.clone(),
        border_color: src.border_color.clone(),
        border_width: src.border_width,
        border_style: src.border_style.clone(),
        extend: src.extend.clone(),
        // PYNE's `_handle_box_copy` does not carry the text/overlay fields.
        text: String::new(),
        text_color: Value::Color(super::builtins::intern_const("#000000")),
        text_halign: "center".to_string(),
        text_valign: "center".to_string(),
        text_size: Value::Str(super::builtins::intern_const("auto")),
        text_font_family: "default".to_string(),
        text_formatting: String::new(),
        text_wrap: "none".to_string(),
        force_overlay: false,
        deleted: false,
    });
    Ok(Value::Box(handle))
}

/// Shared shape for the `set_left/top/right/bottom` family. `pname` is the
/// value parameter's name so named args (`box.set_left(b, left=3)`) bind
/// correctly.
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
    let rec = &mut s.boxes[idx];
    match which {
        0 => rec.left = value,
        1 => rec.top = value,
        2 => rec.right = value,
        _ => rec.bottom = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

fn set_color(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    which: u8,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("color", OptKind::Any, true)];
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let color = snapshot(bound(&args, &named, 1, "color").expect("required").clone());
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.boxes[idx];
    match which {
        0 => rec.bgcolor = color,
        _ => rec.border_color = color,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

fn set_border_width(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("width", OptKind::Int, true)];
    let (args, named) = parse_args("box.set_border_width", &spec, args, named, span)?;
    let width = width_arg(
        Some(bound(&args, &named, 1, "width").expect("required").clone()),
        1,
        "box.set_border_width",
        "width",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "box.set_border_width",
        span,
    )?;
    s.boxes[idx].border_width = width;
    s.boxes[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_extend(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("extend", OptKind::Str, true)];
    let (args, named) = parse_args("box.set_extend", &spec, args, named, span)?;
    let value = enum_arg(
        bound(&args, &named, 1, "extend").cloned(),
        None,
        EXTENDS,
        "box.set_extend",
        "extend",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "box.set_extend",
        span,
    )?;
    s.boxes[idx].extend = value;
    s.boxes[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_border_style(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("style", OptKind::Str, true)];
    let (args, named) = parse_args("box.set_border_style", &spec, args, named, span)?;
    let value = enum_arg(
        bound(&args, &named, 1, "style").cloned(),
        None,
        BORDER_STYLES,
        "box.set_border_style",
        "style",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "box.set_border_style",
        span,
    )?;
    s.boxes[idx].border_style = value;
    s.boxes[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_closed(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [
        p("id", OptKind::Any, true),
        p("closed", OptKind::Bool, true),
    ];
    let (args, named) = parse_args("box.set_closed", &spec, args, named, span)?;
    let closed = bool_arg(
        Some(bound(&args, &named, 1, "closed").expect("required").clone()),
        true,
        "box.set_closed",
        "closed",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "box.set_closed",
        span,
    )?;
    s.boxes[idx].closed = closed;
    s.boxes[idx].updated_bar = bar;
    Ok(Value::Na)
}

/// Resolve a `chart.point` argument (36b point setters). A non-point is an
/// error, like a bad box handle.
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

/// The x coordinate a point contributes to a box: the box's `xloc` picks
/// `index` (bar_index) or `time` (bar_time). See the module docs.
fn point_x(rec: &BoxRecord, point: &ChartPoint) -> Value {
    if rec.xloc == "bar_time" {
        point.time.clone()
    } else {
        point.index.clone()
    }
}

/// `box.set_top_left_point` / `box.set_bottom_right_point`: x from the point
/// per `xloc`, y from `point.price`.
fn set_point_corner(
    top_left: bool,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args(fname, SET_POINT, args, named, span)?;
    let point = point_arg(
        bound(&args, &named, 1, "point").expect("required").clone(),
        fname,
        "point",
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
    let rec = &mut s.boxes[idx];
    let x = point_x(rec, &point);
    if top_left {
        rec.left = x;
        rec.top = point.price.clone();
    } else {
        rec.right = x;
        rec.bottom = point.price.clone();
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// `box.set_lefttop` / `box.set_rightbottom`: two coordinates in one call.
#[allow(clippy::too_many_arguments)]
fn set_two_coords(
    spec: &[ParamSpec],
    n1: &'static str,
    n2: &'static str,
    top_left: bool,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args(fname, spec, args, named, span)?;
    let v1 = coord(
        bound(&args, &named, 1, n1).expect("required").clone(),
        fname,
        n1,
        span,
    )?;
    let v2 = coord(
        bound(&args, &named, 2, n2).expect("required").clone(),
        fname,
        n2,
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
    let rec = &mut s.boxes[idx];
    if top_left {
        rec.left = v1;
        rec.top = v2;
    } else {
        rec.right = v1;
        rec.bottom = v2;
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// `box.set_xloc(id, left, right, xloc)`: replaces both x borders and the
/// coordinate kind in one call.
fn set_xloc(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("box.set_xloc", SET_XLOC, args, named, span)?;
    let left = coord(
        bound(&args, &named, 1, "left").expect("required").clone(),
        "box.set_xloc",
        "left",
        span,
    )?;
    let right = coord(
        bound(&args, &named, 2, "right").expect("required").clone(),
        "box.set_xloc",
        "right",
        span,
    )?;
    let xloc = enum_arg(
        bound(&args, &named, 3, "xloc").cloned(),
        None,
        XLOCS,
        "box.set_xloc",
        "xloc",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "box.set_xloc",
        span,
    )?;
    let rec = &mut s.boxes[idx];
    rec.left = left;
    rec.right = right;
    rec.xloc = xloc;
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// The value a `box.set_text*` call writes, validated before the session is
/// borrowed so a bad argument leaves the record untouched.
enum TextUpdate {
    Text(String),
    Color(Value),
    Size(Value),
    Str(String),
}

/// Shared shape for `box.set_text` and the seven `box.set_text_*` setters.
/// `which`: 0 text, 1 color, 2 size, 3 font family, 4 formatting, 5 halign,
/// 6 valign, 7 wrap.
fn set_text_attr(
    pname: &'static str,
    which: u8,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let spec = id_value_spec(pname);
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let raw = bound(&args, &named, 1, pname).expect("required").clone();
    let update = match which {
        0 => TextUpdate::Text(str_arg(&snapshot(raw))),
        1 => TextUpdate::Color(snapshot(raw)),
        2 => TextUpdate::Size(size_arg(
            Some(raw),
            Value::Str(super::builtins::intern_const("auto")),
            fname,
            span,
        )?),
        3..=7 => TextUpdate::Str(str_arg(&snapshot(raw))),
        _ => unreachable!("text field index"),
    };
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.boxes[idx];
    match update {
        TextUpdate::Text(v) => rec.text = v,
        TextUpdate::Color(v) => rec.text_color = v,
        TextUpdate::Size(v) => rec.text_size = v,
        TextUpdate::Str(v) => match which {
            3 => rec.text_font_family = v,
            4 => rec.text_formatting = v,
            5 => rec.text_halign = v,
            6 => rec.text_valign = v,
            _ => rec.text_wrap = v,
        },
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// `box.all()`: an array of the run's live box handles, in creation order.
/// Deleted boxes are excluded (PYNE `_active`); the array is a snapshot.
fn box_all(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    parse_args("box.all", &[], args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let handles: Vec<Value> = s
        .boxes
        .iter()
        .filter(|b| !b.deleted)
        .map(|b| Value::Box(b.handle))
        .collect();
    Ok(Value::Array(Rc::new(std::cell::RefCell::new(handles))))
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
    let rec = &s.boxes[idx];
    Ok(match which {
        0 => rec.left.clone(),
        1 => rec.top.clone(),
        2 => rec.right.clone(),
        _ => rec.bottom.clone(),
    })
}

/// `box.*` entry point. `tag` is the full dotted builtin (`box.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "box.new" => box_new(args, named, span, env),
        "box.delete" => box_delete(args, named, span, env),
        "box.copy" => box_copy(args, named, span, env),
        "box.set_left" => set_coord(0, "left", args, named, span, env, "box.set_left"),
        "box.set_top" => set_coord(1, "top", args, named, span, env, "box.set_top"),
        "box.set_right" => set_coord(2, "right", args, named, span, env, "box.set_right"),
        "box.set_bottom" => set_coord(3, "bottom", args, named, span, env, "box.set_bottom"),
        "box.set_bgcolor" => set_color(args, named, span, env, "box.set_bgcolor", 0),
        "box.set_border_color" => set_color(args, named, span, env, "box.set_border_color", 1),
        "box.set_border_width" => set_border_width(args, named, span, env),
        "box.set_border_style" => set_border_style(args, named, span, env),
        "box.set_extend" => set_extend(args, named, span, env),
        "box.set_xloc" => set_xloc(args, named, span, env),
        "box.set_closed" => set_closed(args, named, span, env),
        "box.set_lefttop" => set_two_coords(
            SET_LEFTTOP,
            "left",
            "top",
            true,
            args,
            named,
            span,
            env,
            "box.set_lefttop",
        ),
        "box.set_rightbottom" => set_two_coords(
            SET_RIGHTBOTTOM,
            "right",
            "bottom",
            false,
            args,
            named,
            span,
            env,
            "box.set_rightbottom",
        ),
        "box.set_top_left_point" => {
            set_point_corner(true, args, named, span, env, "box.set_top_left_point")
        }
        "box.set_bottom_right_point" => {
            set_point_corner(false, args, named, span, env, "box.set_bottom_right_point")
        }
        "box.set_text" => set_text_attr("text", 0, args, named, span, env, "box.set_text"),
        "box.set_text_color" => {
            set_text_attr("color", 1, args, named, span, env, "box.set_text_color")
        }
        "box.set_text_size" => {
            set_text_attr("text_size", 2, args, named, span, env, "box.set_text_size")
        }
        "box.set_text_font_family" => set_text_attr(
            "text_font_family",
            3,
            args,
            named,
            span,
            env,
            "box.set_text_font_family",
        ),
        "box.set_text_formatting" => set_text_attr(
            "text_formatting",
            4,
            args,
            named,
            span,
            env,
            "box.set_text_formatting",
        ),
        "box.set_text_halign" => set_text_attr(
            "text_halign",
            5,
            args,
            named,
            span,
            env,
            "box.set_text_halign",
        ),
        "box.set_text_valign" => set_text_attr(
            "text_valign",
            6,
            args,
            named,
            span,
            env,
            "box.set_text_valign",
        ),
        "box.set_text_wrap" => {
            set_text_attr("text_wrap", 7, args, named, span, env, "box.set_text_wrap")
        }
        "box.all" => box_all(args, named, span, env),
        "box.get_left" => get_coord(0, args, named, span, env, "box.get_left"),
        "box.get_top" => get_coord(1, args, named, span, env, "box.get_top"),
        "box.get_right" => get_coord(2, args, named, span, env, "box.get_right"),
        "box.get_bottom" => get_coord(3, args, named, span, env, "box.get_bottom"),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown box builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `box.*` builtin tag owned by this module.
pub(crate) fn is_box_tag(tag: &str) -> bool {
    tag.starts_with("box.")
}
