// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36c: `polyline.*` drawing objects — `polyline.new`, `polyline.delete`,
//! `polyline.copy`, `polyline.all`, `get_points`/`set_points` and the
//! style setters — recorded per run, with no rendering.
//!
//! Like the line/box/label/table families (`lines.rs`, `boxes.rs`,
//! `labels.rs`, `tables.rs`), calls are validated here, recorded into the
//! run's [`BarSession`], and surfaced as [`EvalOutput::polylines`]
//! ([`crate::eval::EvalOutput::polylines`]) in execution order. Handles are
//! per-run ids (the index into the run's polyline table) carried as
//! [`Value::Polyline`] — a distinct value kind rather than a plain `Int`, so
//! `type_name`, display and errors identify a drawing and a polyline handle
//! cannot be confused with a line/plot/array handle. They work as values
//! (assignment, arrays, `var` persistence) and are meaningless across runs.
//!
//! Semantics mirror PYNE's `drawing.py` `polyline.*` handlers (`Polyline`
//! dataclass, `_handle_polyline_*`), with these deliberate divergences:
//!
//! - **Argument order**: positional order follows PYNE's handler —
//!   `polyline.new(points, closed, xloc, color, width, style,
//!   force_overlay)`. Pine v6's named spellings (`line_color`,
//!   `line_width`, `line_style`, `fill_color`, `curved`) bind by name too,
//!   so named calls written against the v6 reference work unchanged.
//! - **`chart.point` is out of scope**: this engine has no `chart.point.*`
//!   builtins, so `points` is any array (and `na` → empty, matching PYNE's
//!   `list(points) if isinstance(points, list) else []`). Point objects are
//!   stored verbatim; nothing here inspects their shape. A non-array,
//!   non-`na` value is an error.
//! - **Errors, not silence**: PYNE silently no-ops `set_*`/`delete` on a
//!   non-polyline or unknown object and returns `[]` from `get_points`. This
//!   engine errors with a span on an unknown *or already-deleted* handle in
//!   every `polyline.*` entry point (`polyline.delete` included), matching
//!   the engine's line/box-handle discipline.
//! - **`set_*`/`delete` return `na`** (Pine's void); PYNE returns the
//!   `Polyline` object (or `None`).
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE marks the oldest polylines deleted past
//!   `max_polylines_count`; there is no declaration-driven cap here — every
//!   `polyline.new`/`polyline.copy` is recorded.
//! - **Deleted polylines keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//!   `polyline.all` returns only live handles, like PYNE's `_active`.
//! - **Validated constants**: `xloc` (`"bar_index"`/`"bar_time"`) and
//!   `style` (`solid`/`dashed`/`dotted`; a literal `"line.style_*"` string is
//!   normalized, like PYNE). Anything else is an error naming the supported
//!   values (PYNE stores the raw string).
//! - **`width`** must be an integer (integral floats accepted; `na` is an
//!   error).
//! - **Colors are stored verbatim** (any value, including `na`).
//!   `fill_color` is `None` until set; `set_fill_color(na)` clears it again,
//!   matching PYNE's `None if color is None else str(color)`.
//! - **`set_closed`/`set_curved`/`set_force_overlay` require their value**;
//!   PYNE defaults the missing argument to `true`.
//!
//! Records are one per `polyline.new`/`polyline.copy`; `set_*`/`delete`
//! mutate the record in place (`updated_bar` records the bar of the last
//! mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;

/// One recorded polyline (`polyline.new`/`polyline.copy` + in-place
/// `set_*`/`delete`). `#[derive(PartialEq)]` works because [`Value`] is
/// `PartialEq`; records holding na never compare equal (same rule as
/// [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PolylineRecord {
    /// Per-run id returned by `polyline.new` (index into the run's table).
    pub handle: usize,
    /// Bar index the polyline was created on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_*`/`delete`); `== bar`
    /// until the polyline is touched.
    pub updated_bar: usize,
    /// Points, copied from the `points` array at call time (PYNE
    /// `list(points)`). `chart.point.*` is out of scope, so elements are
    /// stored verbatim.
    pub points: Vec<Value>,
    /// PYNE `Polyline.closed` (default `false`).
    pub closed: bool,
    /// `"bar_index"` or `"bar_time"`.
    pub xloc: String,
    /// Verbatim line color value (PYNE default `#000000`).
    pub color: Value,
    /// Line width in pixels (PYNE default `1`).
    pub width: i64,
    /// `solid` | `dashed` | `dotted` (PYNE default `solid`).
    pub style: String,
    /// PYNE `force_overlay` kwarg (Pine v6); no rendering.
    pub force_overlay: bool,
    /// PYNE `Polyline.curved` (Pine v6); default `false`.
    pub curved: bool,
    /// Verbatim fill color value; `None` until set (`na` clears it).
    pub fill_color: Option<Value>,
    /// True after `polyline.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const XLOCS: &[&str] = &["bar_index", "bar_time"];
const STYLES: &[&str] = &["solid", "dashed", "dotted"];

/// Positional order is PYNE's handler order; the v6 named spellings
/// (`line_color`/`line_width`/`line_style`) are extra slots that bind by
/// name.
const NEW: &[ParamSpec] = &[
    p("points", OptKind::Any, true),
    p("closed", OptKind::Bool, false),
    p("xloc", OptKind::Str, false),
    p("color", OptKind::Any, false),
    p("width", OptKind::Int, false),
    p("style", OptKind::Str, false),
    p("force_overlay", OptKind::Bool, false),
    p("fill_color", OptKind::Any, false),
    p("curved", OptKind::Bool, false),
    p("line_color", OptKind::Any, false),
    p("line_width", OptKind::Int, false),
    p("line_style", OptKind::Str, false),
];
const ID_ONLY: &[ParamSpec] = &[p("id", OptKind::Any, true)];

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

/// `points`: an array is copied element-wise (PYNE `list(points)`); `na` is
/// an empty list; anything else is an error (see module docs).
fn points_arg(v: Value, fname: &str, span: Span) -> Result<Vec<Value>, EvalError> {
    match snapshot(v) {
        Value::Array(items) => Ok(items.borrow().clone()),
        Value::Na => Ok(Vec::new()),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `points` must be an array of chart.point, got {}",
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

/// `style`: like [`enum_arg`], but normalizes PYNE's `line.style_*` spelling
/// before validating (`"line.style_dashed"` → `"dashed"`).
fn style_arg(
    v: Option<Value>,
    default: Option<&'static str>,
    fname: &str,
    span: Span,
) -> Result<String, EvalError> {
    let v = match (v, default) {
        (None, Some(d)) => return Ok(d.to_string()),
        (None, None) => {
            return Err(EvalError::at(
                span,
                format!("`{fname}` is missing argument `style`"),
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
                    "`{fname}` argument `style` must be a string, got {}",
                    type_name(&other)
                ),
            ))
        }
    };
    let s = s.strip_prefix("line.style_").unwrap_or(&s);
    if STYLES.contains(&s) {
        Ok(s.to_string())
    } else {
        Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `style` must be one of {}, got `{s}`",
                STYLES.join(", ")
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

/// Resolve the `id` argument to a live polyline index in the run's table.
/// Unknown, out-of-range or already-deleted handles are errors (see module
/// docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = match v {
        Value::Polyline(h) => *h,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` expects a polyline handle (the polyline returned by `polyline.new`), got {}",
                    type_name(other)
                ),
            ))
        }
    };
    if raw >= sess.polylines.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: polyline handle {raw} was not created in this run"),
        ));
    }
    if sess.polylines[raw].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: polyline {raw} has been deleted"),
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

fn polyline_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("polyline.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let points = points_arg(b("points", 0).expect("required"), "polyline.new", span)?;
    let closed = bool_arg(b("closed", 1), false, "polyline.new", "closed", span)?;
    let xloc = enum_arg(
        b("xloc", 2),
        Some("bar_index"),
        XLOCS,
        "polyline.new",
        "xloc",
        span,
    )?;
    // v6 `line_color` wins over PYNE's `color` when both are given.
    let color = b("line_color", 9)
        .or_else(|| b("color", 3))
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let width = width_arg(
        b("line_width", 10).or_else(|| b("width", 4)),
        1,
        "polyline.new",
        "width",
        span,
    )?;
    let style = style_arg(
        b("line_style", 11).or_else(|| b("style", 5)),
        Some("solid"),
        "polyline.new",
        span,
    )?;
    let force_overlay = bool_arg(
        b("force_overlay", 6),
        false,
        "polyline.new",
        "force_overlay",
        span,
    )?;
    let fill_color = b("fill_color", 7).map(snapshot).filter(|v| !v.is_na());
    let curved = bool_arg(b("curved", 8), false, "polyline.new", "curved", span)?;

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.polylines.len();
    s.polylines.push(PolylineRecord {
        handle,
        bar,
        updated_bar: bar,
        points,
        closed,
        xloc,
        color,
        width,
        style,
        force_overlay,
        curved,
        fill_color,
        deleted: false,
    });
    Ok(Value::Polyline(handle))
}

fn polyline_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("polyline.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "polyline.delete", span)?;
    s.polylines[idx].deleted = true;
    s.polylines[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn polyline_copy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("polyline.copy", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "polyline.copy", span)?;
    let src = s.polylines[idx].clone();
    let handle = s.polylines.len();
    s.polylines.push(PolylineRecord {
        handle,
        bar,
        updated_bar: bar,
        points: src.points,
        closed: src.closed,
        xloc: src.xloc,
        color: src.color,
        width: src.width,
        style: src.style,
        force_overlay: src.force_overlay,
        curved: src.curved,
        fill_color: src.fill_color,
        deleted: false,
    });
    Ok(Value::Polyline(handle))
}

fn polyline_all(
    _args: Vec<Value>,
    _named: Vec<(String, Value)>,
    _span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let sess = ensure_session(env);
    let s = sess.borrow();
    let items: Vec<Value> = s
        .polylines
        .iter()
        .filter(|rec| !rec.deleted)
        .map(|rec| Value::Polyline(rec.handle))
        .collect();
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        items,
    ))))
}

fn get_points(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("polyline.get_points", ID_ONLY, args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "polyline.get_points",
        span,
    )?;
    let items = s.polylines[idx].points.clone();
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        items,
    ))))
}

fn set_points(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("points", OptKind::Any, true)];
    let (args, named) = parse_args("polyline.set_points", &spec, args, named, span)?;
    let points = points_arg(
        bound(&args, &named, 1, "points").expect("required").clone(),
        "polyline.set_points",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "polyline.set_points",
        span,
    )?;
    s.polylines[idx].points = points;
    s.polylines[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_bool(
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
    let value = bool_arg(
        Some(bound(&args, &named, 1, pname).expect("required").clone()),
        true,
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
    let rec = &mut s.polylines[idx];
    match which {
        0 => rec.closed = value,
        1 => rec.curved = value,
        _ => rec.force_overlay = value,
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
    pname: &'static str,
    fill: bool,
) -> Result<Value, EvalError> {
    let spec = id_value_spec(pname);
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let color = snapshot(bound(&args, &named, 1, pname).expect("required").clone());
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        fname,
        span,
    )?;
    let rec = &mut s.polylines[idx];
    if fill {
        // `na` clears the fill (PYNE `None if color is None else …`).
        rec.fill_color = (!color.is_na()).then_some(color);
    } else {
        rec.color = color;
    }
    rec.updated_bar = bar;
    Ok(Value::Na)
}

fn set_width(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("width", OptKind::Int, true)];
    let (args, named) = parse_args("polyline.set_line_width", &spec, args, named, span)?;
    let width = width_arg(
        Some(bound(&args, &named, 1, "width").expect("required").clone()),
        1,
        "polyline.set_line_width",
        "width",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "polyline.set_line_width",
        span,
    )?;
    s.polylines[idx].width = width;
    s.polylines[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_style(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("style", OptKind::Str, true)];
    let (args, named) = parse_args("polyline.set_line_style", &spec, args, named, span)?;
    let style = style_arg(
        bound(&args, &named, 1, "style").cloned(),
        None,
        "polyline.set_line_style",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "polyline.set_line_style",
        span,
    )?;
    s.polylines[idx].style = style;
    s.polylines[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn set_xloc(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("xloc", OptKind::Str, true)];
    let (args, named) = parse_args("polyline.set_xloc", &spec, args, named, span)?;
    let xloc = enum_arg(
        bound(&args, &named, 1, "xloc").cloned(),
        None,
        XLOCS,
        "polyline.set_xloc",
        "xloc",
        span,
    )?;
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "polyline.set_xloc",
        span,
    )?;
    s.polylines[idx].xloc = xloc;
    s.polylines[idx].updated_bar = bar;
    Ok(Value::Na)
}

/// `polyline.*` entry point. `tag` is the full dotted builtin (`polyline.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "polyline.new" => polyline_new(args, named, span, env),
        "polyline.delete" => polyline_delete(args, named, span, env),
        "polyline.copy" => polyline_copy(args, named, span, env),
        "polyline.all" => polyline_all(args, named, span, env),
        "polyline.get_points" => get_points(args, named, span, env),
        "polyline.set_points" => set_points(args, named, span, env),
        "polyline.set_closed" => {
            set_bool(args, named, span, env, "polyline.set_closed", "closed", 0)
        }
        "polyline.set_curved" => {
            set_bool(args, named, span, env, "polyline.set_curved", "curved", 1)
        }
        "polyline.set_force_overlay" => set_bool(
            args,
            named,
            span,
            env,
            "polyline.set_force_overlay",
            "force_overlay",
            2,
        ),
        "polyline.set_line_color" => set_color(
            args,
            named,
            span,
            env,
            "polyline.set_line_color",
            "color",
            false,
        ),
        "polyline.set_fill_color" => set_color(
            args,
            named,
            span,
            env,
            "polyline.set_fill_color",
            "color",
            true,
        ),
        "polyline.set_line_width" => set_width(args, named, span, env),
        "polyline.set_line_style" => set_style(args, named, span, env),
        "polyline.set_xloc" => set_xloc(args, named, span, env),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown polyline builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `polyline.*` builtin tag owned by this module.
pub(crate) fn is_polyline_tag(tag: &str) -> bool {
    tag.starts_with("polyline.")
}
