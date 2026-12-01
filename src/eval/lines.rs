// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11a: `line.*` drawing objects — `line.new`, `line.delete`, and the
//! `set_*`/`get_*` family — recorded per run, with no rendering.
//!
//! Like the plot family (`plots.rs`), calls are validated here, recorded into
//! the run's [`BarSession`], and surfaced as [`EvalOutput::lines`]
//! ([`crate::eval::EvalOutput::lines`]) in execution order. Handles are
//! per-run integer ids (the index into the run's line table), exactly like
//! plot handles: they work as values (assignment, arrays) and are meaningless
//! across runs.
//!
//! Semantics mirror PYNE's `drawing.py` `line.*` handlers (`Line` dataclass,
//! `_handle_line_*`), with these deliberate divergences:
//!
//! - **Argument order**: the Pine v6 signature
//!   `line.new(x1, y1, x2, y2, xloc?, extend?, color?, style?, width?)` —
//!   the 11a card's contract and the v6 reference. PYNE's Python handler
//!   reads the positional tail as `color, width, style, extend` instead;
//!   named arguments bind by name in both, so only bare positional use past
//!   `xloc` differs.
//! - **Errors, not silence**: PYNE silently no-ops `set_*`/`delete` on a
//!   non-line or unknown object and returns `None` (→ na) from `get_*`. This
//!   engine errors with a span on an unknown *or already-deleted* handle in
//!   every `line.*` entry point (`line.delete` included), matching the
//!   engine's plot-handle discipline (`fill` rejects bad handles).
//! - **`set_*` returns `na`** (Pine's void); PYNE returns the `Line` object.
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE marks the oldest lines deleted past
//!   `max_lines_count`; there is no declaration-driven cap here — every
//!   `line.new` is recorded. `line.copy` (38c) appends an independent copy;
//!   `line.all` (38c) returns the live handles; `line.set_first_point`/
//!   `line.set_second_point` (38c) read `chart.point` values; `line.fill` is
//!   the PYNE alias of `linefill.new`. `force_overlay` is still not exposed.
//! - **Deleted lines keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//! - **Validated constants**: `xloc` (`"bar_index"`/`"bar_time"`), `extend`
//!   (`none`/`left`/`right`/`both`), `style` (`solid`/`dashed`/`dotted`/
//!   `arrow_left`/`arrow_right`). Anything else is an error naming the
//!   supported values (PYNE stores the raw string).
//! - `width` must be an integer (integral floats accepted; na is an error).
//! - The color argument is stored verbatim (any value, including `na`).
//!
//! Records are one per `line.new`; `set_*`/`delete` mutate the record in
//! place (`updated_bar` records the bar of the last mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::chart_points::ChartPoint;
use super::plots::handle_int;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;
use std::rc::Rc;

/// One recorded line (`line.new` + in-place `set_*`/`delete` updates).
/// `#[derive(PartialEq)]` works because [`Value`] is `PartialEq`; records
/// holding na never compare equal (same rule as [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LineRecord {
    /// Per-run id returned by `line.new` (index into the run's line table).
    pub handle: usize,
    /// Bar index the `line.new` call ran on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_*`/`delete`); `== bar`
    /// until the line is touched.
    pub updated_bar: usize,
    /// Endpoints, snapped at the time each was set. `Int`/`Float`/`Bool`/`Na`
    /// only (see module docs).
    pub x1: Value,
    pub y1: Value,
    pub x2: Value,
    pub y2: Value,
    /// `"bar_index"` or `"bar_time"`.
    pub xloc: String,
    /// `"none" | "left" | "right" | "both"`.
    pub extend: String,
    /// Verbatim color value (usually `Value::Color`/`Value::Str`).
    pub color: Value,
    /// `"solid" | "dashed" | "dotted" | "arrow_left" | "arrow_right"`.
    pub style: String,
    /// Line width in pixels.
    pub width: i64,
    /// True after `line.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const XLOCS: &[&str] = &["bar_index", "bar_time"];
const EXTENDS: &[&str] = &["none", "left", "right", "both"];
const STYLES: &[&str] = &["solid", "dashed", "dotted", "arrow_left", "arrow_right"];

const NEW: &[ParamSpec] = &[
    p("x1", OptKind::Any, true),
    p("y1", OptKind::Any, true),
    p("x2", OptKind::Any, true),
    p("y2", OptKind::Any, true),
    p("xloc", OptKind::Str, false),
    p("extend", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("style", OptKind::Str, false),
    p("width", OptKind::Int, false),
];
const ID_ONLY: &[ParamSpec] = &[p("id", OptKind::Any, true)];
const GET_PRICE: &[ParamSpec] = &[p("id", OptKind::Any, true), p("x", OptKind::Any, true)];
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

/// PYNE-style na-safe numeric coercion for `get_price` (PYNE `_export_num`).
fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Float(f) => Some(*f),
        _ => None, // na, strings, colors — not interpolable
    }
}

/// Validate an optional enum-valued (`xloc`/`extend`/`style`) argument.
/// `None` falls back to `default` (used for `line.new`'s defaults); `None`
/// with `default == None` is an internal error (required specs reject it
/// first).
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

fn width_arg(v: Option<Value>, default: i64, fname: &str, span: Span) -> Result<i64, EvalError> {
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
                "`{fname}` argument `width` must be an integer, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Resolve the `id` argument to a live line index in the run's table.
/// Unknown, out-of-range or already-deleted handles are errors (see module
/// docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = handle_int(v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` expects a line handle (the int returned by `line.new`), got {}",
                type_name(v)
            ),
        )
    })?;
    if raw < 0 || raw as usize >= sess.lines.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: line handle {raw} was not created in this run"),
        ));
    }
    let idx = raw as usize;
    if sess.lines[idx].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: line {raw} has been deleted"),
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

fn line_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("line.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let x1 = coord(b("x1", 0).expect("required"), "line.new", "x1", span)?;
    let y1 = coord(b("y1", 1).expect("required"), "line.new", "y1", span)?;
    let x2 = coord(b("x2", 2).expect("required"), "line.new", "x2", span)?;
    let y2 = coord(b("y2", 3).expect("required"), "line.new", "y2", span)?;
    let xloc = enum_arg(
        b("xloc", 4),
        Some("bar_index"),
        XLOCS,
        "line.new",
        "xloc",
        span,
    )?;
    let extend = enum_arg(
        b("extend", 5),
        Some("none"),
        EXTENDS,
        "line.new",
        "extend",
        span,
    )?;
    let style = enum_arg(
        b("style", 7),
        Some("solid"),
        STYLES,
        "line.new",
        "style",
        span,
    )?;
    let width = width_arg(b("width", 8), 1, "line.new", span)?;
    let color = b("color", 6)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.lines.len();
    s.lines.push(LineRecord {
        handle,
        bar,
        updated_bar: bar,
        x1,
        y1,
        x2,
        y2,
        xloc,
        extend,
        color,
        style,
        width,
        deleted: false,
    });
    Ok(Value::Int(handle as i64))
}

fn line_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("line.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "line.delete", span)?;
    s.lines[idx].deleted = true;
    s.lines[idx].updated_bar = bar;
    Ok(Value::Na)
}

/// `line.copy(id)` (38c): append an independent copy of the line's geometry
/// and style fields (PYNE `_handle_line_copy`), returning the new handle.
fn line_copy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("line.copy", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "line.copy", span)?;
    let src = s.lines[idx].clone();
    let handle = s.lines.len();
    s.lines.push(LineRecord {
        handle,
        bar,
        updated_bar: bar,
        x1: src.x1,
        y1: src.y1,
        x2: src.x2,
        y2: src.y2,
        xloc: src.xloc,
        extend: src.extend,
        color: src.color,
        style: src.style,
        width: src.width,
        deleted: false,
    });
    Ok(Value::Int(handle as i64))
}

/// `line.all()` (38c): an array of the run's live line handles, in creation
/// order. Deleted lines are excluded (PYNE `_active`); the array is a
/// snapshot.
fn line_all(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    parse_args("line.all", &[], args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let handles: Vec<Value> = s
        .lines
        .iter()
        .filter(|rec| !rec.deleted)
        .map(|rec| Value::Int(rec.handle as i64))
        .collect();
    Ok(Value::Array(Rc::new(std::cell::RefCell::new(handles))))
}

/// Resolve a `chart.point` argument for the point setters (38c).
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

/// `line.set_first_point(id, point)` / `line.set_second_point(id, point)`
/// (38c): x from the point per the line's `xloc` (`bar_index` → `index`,
/// `bar_time` → `time`), y from `point.price`. Same rule as the box point
/// setters; PYNE ignores `xloc` and falls back index → time.
fn set_point(
    first: bool,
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
    let rec = &mut s.lines[idx];
    let x = if rec.xloc == "bar_time" {
        point.time.clone()
    } else {
        point.index.clone()
    };
    if first {
        rec.x1 = x;
        rec.y1 = point.price.clone();
    } else {
        rec.x2 = x;
        rec.y2 = point.price.clone();
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for the `set_x1/y1/x2/y2` family. `pname` is the value
/// parameter's name so named args (`line.set_x1(l, x1=3)`) bind correctly.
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
    let rec = &mut s.lines[idx];
    match which {
        0 => rec.x1 = value,
        1 => rec.y1 = value,
        2 => rec.x2 = value,
        _ => rec.y2 = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_xy1`/`set_xy2`.
fn set_xy(
    first: bool,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args(fname, SET_XY, args, named, span)?;
    let x = coord(
        bound(&args, &named, 1, "x").expect("required").clone(),
        fname,
        "x",
        span,
    )?;
    let y = coord(
        bound(&args, &named, 2, "y").expect("required").clone(),
        fname,
        "y",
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
    let rec = &mut s.lines[idx];
    if first {
        rec.x1 = x;
        rec.y1 = y;
    } else {
        rec.x2 = x;
        rec.y2 = y;
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for `set_xloc`/`set_extend`/`set_style`.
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
    let rec = &mut s.lines[idx];
    match which {
        0 => rec.xloc = value,
        1 => rec.extend = value,
        _ => rec.style = value,
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

fn set_color(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("color", OptKind::Any, true)];
    let (args, named) = parse_args("line.set_color", &spec, args, named, span)?;
    let color = snapshot(bound(&args, &named, 1, "color").expect("required").clone());
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "line.set_color",
        span,
    )?;
    s.lines[idx].color = color;
    s.lines[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_width(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("width", OptKind::Int, true)];
    let (args, named) = parse_args("line.set_width", &spec, args, named, span)?;
    let width = width_arg(
        Some(bound(&args, &named, 1, "width").expect("required").clone()),
        1,
        "line.set_width",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "line.set_width",
        span,
    )?;
    s.lines[idx].width = width;
    s.lines[idx].updated_bar = bar;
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
    let rec = &s.lines[idx];
    Ok(match which {
        0 => rec.x1.clone(),
        1 => rec.y1.clone(),
        2 => rec.x2.clone(),
        _ => rec.y2.clone(),
    })
}

fn get_price(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("line.get_price", GET_PRICE, args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "line.get_price",
        span,
    )?;
    let rec = &s.lines[idx];
    let xv = as_f64(Some(&snapshot(
        bound(&args, &named, 1, "x").expect("required").clone(),
    )));
    let x1 = as_f64(Some(&rec.x1));
    let x2 = as_f64(Some(&rec.x2));
    let y1 = as_f64(Some(&rec.y1));
    let y2 = as_f64(Some(&rec.y2));
    let (Some(xv), Some(x1), Some(x2), Some(y1), Some(y2)) = (xv, x1, x2, y1, y2) else {
        return Ok(Value::Na);
    };
    if x1 == x2 {
        return Ok(Value::Float(y1));
    }
    let t = (xv - x1) / (x2 - x1);
    Ok(Value::Float(y1 + t * (y2 - y1)))
}

/// `line.*` entry point. `tag` is the full dotted builtin (`line.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "line.new" => line_new(args, named, span, env),
        "line.delete" => line_delete(args, named, span, env),
        "line.copy" => line_copy(args, named, span, env),
        "line.all" => line_all(args, named, span, env),
        // PYNE maps `line.fill` onto the `linefill.new` handler.
        "line.fill" => super::linefills::call("linefill.new", args, named, span, env),
        "line.set_first_point" => set_point(true, args, named, span, env, "line.set_first_point"),
        "line.set_second_point" => {
            set_point(false, args, named, span, env, "line.set_second_point")
        }
        "line.set_x1" => set_coord(0, "x1", args, named, span, env, "line.set_x1"),
        "line.set_y1" => set_coord(1, "y1", args, named, span, env, "line.set_y1"),
        "line.set_x2" => set_coord(2, "x2", args, named, span, env, "line.set_x2"),
        "line.set_y2" => set_coord(3, "y2", args, named, span, env, "line.set_y2"),
        "line.set_xy1" => set_xy(true, args, named, span, env, "line.set_xy1"),
        "line.set_xy2" => set_xy(false, args, named, span, env, "line.set_xy2"),
        "line.set_xloc" => set_enum(args, named, span, env, "line.set_xloc", "xloc", XLOCS, 0),
        "line.set_extend" => set_enum(
            args,
            named,
            span,
            env,
            "line.set_extend",
            "extend",
            EXTENDS,
            1,
        ),
        "line.set_style" => set_enum(args, named, span, env, "line.set_style", "style", STYLES, 2),
        "line.set_color" => set_color(args, named, span, env),
        "line.set_width" => set_width(args, named, span, env),
        "line.get_x1" => get_coord(0, args, named, span, env, "line.get_x1"),
        "line.get_y1" => get_coord(1, args, named, span, env, "line.get_y1"),
        "line.get_x2" => get_coord(2, args, named, span, env, "line.get_x2"),
        "line.get_y2" => get_coord(3, args, named, span, env, "line.get_y2"),
        "line.get_price" => get_price(args, named, span, env),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown line builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `line.*` builtin tag owned by this module.
pub(crate) fn is_line_tag(tag: &str) -> bool {
    tag.starts_with("line.")
}
