// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36b: the `chart.point` value type and the five `chart.point.*`
//! builtins (`new`, `now`, `from_index`, `from_time`, `copy`).
//!
//! A chart point is an immutable `(time, index, price)` triple carried as
//! [`Value::ChartPoint`]. Unlike the drawing records (`line`/`label`/`box`)
//! it has no per-run table and no handle: points are plain values, so they
//! copy on assignment, live inside arrays/maps, persist through `var`, and
//! compare field-by-field. The fields are read with member access
//! (`p.time`, `p.index`, `p.price`); there is no setter — Pine points are
//! immutable, and `chart.point.copy` exists only to make an explicit clone.
//!
//! Semantics follow the Pine v6 reference signatures:
//!
//! - `chart.point.new(time, index, price)` — every argument optional and
//!   `na`-able. A point is *always* returned; `chart.point.new(na, na, na)`
//!   is the idiomatic all-`na` placeholder used to initialise `var
//!   chart.point` (it is a point with three `na` fields, never `na`).
//! - `chart.point.now(price)` — `time`/`index` come from the current bar's
//!   `time`/`bar_index`; the price defaults to `na`.
//! - `chart.point.from_index(index, price)` — `time` is `na`.
//! - `chart.point.from_time(time, price)` — `index` is `na`.
//! - `chart.point.copy(id)` — returns an equal, independent point.
//!
//! Deliberate divergences from PYNE's `drawing.py` handlers:
//!
//! - **Argument order**: PYNE's `chart.point.new` reads `(time, price)` and
//!   has no `index` parameter; the v6 reference is `(time, index, price)`.
//!   Named arguments bind by name in both.
//! - **Errors, not silence**: PYNE returns `None` (→ `na`) for a
//!   non-numeric price, a non-point `copy`, or a failed `int()` cast. This
//!   engine errors with a span naming the argument and the offending type,
//!   matching the drawing families' handle discipline.
//! - **Coordinates are validated**: `time`/`index`/`price` accept
//!   int/float/bool/`na` (the drawing-coordinate rule); anything else is an
//!   error. PYNE silently `float()`s or drops the value.
//! - **`copy` of a non-point** is an error (PYNE returns an empty point).
//! - **`time`/`index` are stored as given** (int, float or bool), not
//!   coerced to `int`; the point is a passive record, and the box point
//!   setters read whichever field the box's `xloc` selects.
//!
//! Records are values: there is no GC and no per-run table.

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::{Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;
use std::rc::Rc;

/// One `chart.point` value: a time/index/price triple, fields snapshotted at
/// construction (`Series` arguments store their current scalar).
#[derive(Clone, Debug, PartialEq)]
pub struct ChartPoint {
    /// `time` coordinate (Pine `series int`); `na` when the point is
    /// index-anchored or unset.
    pub time: Value,
    /// `index` coordinate (Pine `series int`); `na` when the point is
    /// time-anchored or unset.
    pub index: Value,
    /// `price` coordinate (Pine `series float`); `na` when unset.
    pub price: Value,
}

const NEW: &[ParamSpec] = &[
    p("time", OptKind::Any, false),
    p("index", OptKind::Any, false),
    p("price", OptKind::Any, false),
];
const NOW: &[ParamSpec] = &[p("price", OptKind::Any, false)];
const FROM_INDEX: &[ParamSpec] = &[
    p("index", OptKind::Any, false),
    p("price", OptKind::Any, false),
];
const FROM_TIME: &[ParamSpec] = &[
    p("time", OptKind::Any, false),
    p("price", OptKind::Any, false),
];
const COPY: &[ParamSpec] = &[p("id", OptKind::Any, true)];

/// PYNE `_snapshot_scalar`: a series argument stores its current scalar, a
/// plain value passes through.
fn snapshot(v: Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        other => other,
    }
}

/// One point coordinate: int/float/bool/`na` (the shared drawing-coordinate
/// rule). Missing/omitted coordinates default to `na`.
fn coord(v: Option<Value>, fname: &str, name: &str, span: Span) -> Result<Value, EvalError> {
    let v = match v {
        None => return Ok(Value::Na),
        Some(v) => snapshot(v),
    };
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

/// Resolve the `id` argument of `chart.point.copy` to a point.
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

/// The value bound to parameter `name` — positional if present, else named.
fn bound<'a>(
    args: &'a [Value],
    named: &'a [(String, Value)],
    pos: usize,
    name: &str,
) -> Option<&'a Value> {
    args.get(pos)
        .or_else(|| named.iter().find(|(n, _)| n == name).map(|(_, v)| v))
}

fn make(time: Value, index: Value, price: Value) -> Value {
    Value::ChartPoint(Rc::new(ChartPoint { time, index, price }))
}

fn chart_point_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("chart.point.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let time = coord(b("time", 0), "chart.point.new", "time", span)?;
    let index = coord(b("index", 1), "chart.point.new", "index", span)?;
    let price = coord(b("price", 2), "chart.point.new", "price", span)?;
    Ok(make(time, index, price))
}

fn chart_point_now(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("chart.point.now", NOW, args, named, span)?;
    let price = coord(
        bound(&args, &named, 0, "price").cloned(),
        "chart.point.now",
        "price",
        span,
    )?;
    // The bar loop defines `time`/`bar_index` as full-history series (a
    // scalar `Int(0)` pair headless); snapshot the current bar.
    let time = env.get("time").cloned().map(snapshot).unwrap_or(Value::Na);
    let index = env
        .get("bar_index")
        .cloned()
        .map(snapshot)
        .unwrap_or(Value::Na);
    Ok(make(time, index, price))
}

fn chart_point_from_index(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("chart.point.from_index", FROM_INDEX, args, named, span)?;
    let index = coord(
        bound(&args, &named, 0, "index").cloned(),
        "chart.point.from_index",
        "index",
        span,
    )?;
    let price = coord(
        bound(&args, &named, 1, "price").cloned(),
        "chart.point.from_index",
        "price",
        span,
    )?;
    Ok(make(Value::Na, index, price))
}

fn chart_point_from_time(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("chart.point.from_time", FROM_TIME, args, named, span)?;
    let time = coord(
        bound(&args, &named, 0, "time").cloned(),
        "chart.point.from_time",
        "time",
        span,
    )?;
    let price = coord(
        bound(&args, &named, 1, "price").cloned(),
        "chart.point.from_time",
        "price",
        span,
    )?;
    Ok(make(time, Value::Na, price))
}

fn chart_point_copy(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("chart.point.copy", COPY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let point = point_arg(id, "chart.point.copy", "id", span)?;
    Ok(Value::ChartPoint(point))
}

/// `p.time` / `p.index` / `p.price`. Shared by the interpreter and the IR so
/// the two engines agree on the member set.
pub(crate) fn field(point: &ChartPoint, attr: &str) -> Option<Value> {
    match attr {
        "time" => Some(point.time.clone()),
        "index" => Some(point.index.clone()),
        "price" => Some(point.price.clone()),
        _ => None,
    }
}

/// `chart.point.*` entry point. `tag` is the full dotted builtin.
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "chart.point.new" => chart_point_new(args, named, span),
        "chart.point.now" => chart_point_now(args, named, span, env),
        "chart.point.from_index" => chart_point_from_index(args, named, span),
        "chart.point.from_time" => chart_point_from_time(args, named, span),
        "chart.point.copy" => chart_point_copy(args, named, span),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown chart.point builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `chart.point.*` builtin tag owned by this module.
pub(crate) fn is_tag(tag: &str) -> bool {
    tag.starts_with("chart.point.")
}
