// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36c: `linefill.*` drawing objects — `linefill.new`, `linefill.delete`,
//! `linefill.set_color`, `linefill.get_line1`/`get_line2` and `linefill.all` —
//! recorded per run, with no rendering.
//!
//! A linefill references two `line.*` drawings (`lines.rs`) and fills the
//! region between them. Calls are validated here, recorded into the run's
//! [`BarSession`], and surfaced as [`EvalOutput::linefills`]
//! ([`crate::eval::EvalOutput::linefills`]) in execution order. Handles are
//! per-run ids (the index into the run's linefill table) carried as
//! [`Value::Linefill`] — a distinct value kind rather than a plain `Int`, so
//! `type_name`, display and errors identify a drawing and a linefill handle
//! cannot be confused with a line/polyline/plot handle. They work as values
//! (assignment, arrays, `var` persistence) and are meaningless across runs.
//!
//! Semantics mirror PYNE's `drawing.py` `linefill.*` handlers (`LineFill`
//! dataclass, `_handle_linefill_*`), with these deliberate divergences:
//!
//! - **Errors, not silence**: PYNE silently stores `None` for a non-line
//!   argument, no-ops `set_color`/`delete` on a non-linefill, and returns
//!   `None` from the getters. This engine requires two live line handles from
//!   this run and errors with a span on an unknown *or already-deleted* line
//!   or linefill handle, matching the engine's line/box-handle discipline.
//! - **`set_color`/`delete` return `na`** (Pine's void); PYNE returns the
//!   `LineFill` object (or `None`).
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE has no `max_linefills_count` cap; every
//!   `linefill.new` is recorded.
//! - **Deleted linefills keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//!   `linefill.all` returns only live handles, like PYNE's `_active`.
//! - **Colors are stored verbatim** (any value, including `na`); the default
//!   is PYNE's transparent `rgba(0,0,0,0)`.
//! - **Getters return the stored line handle** as an `Int` (the same value
//!   `line.new` returned). Deleting the referenced line later does not
//!   invalidate the fill — PYNE keeps the reference too.
//!
//! Records are one per `linefill.new`; `set_color`/`delete` mutate the record
//! in place (`updated_bar` records the bar of the last mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::plots::handle_int;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;

/// One recorded linefill (`linefill.new` + in-place `set_color`/`delete`).
/// `#[derive(PartialEq)]` works because [`Value`] is `PartialEq`; records
/// holding na never compare equal (same rule as [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LinefillRecord {
    /// Per-run id returned by `linefill.new` (index into the run's table).
    pub handle: usize,
    /// Bar index the linefill was created on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_color`/`delete`); `== bar`
    /// until the linefill is touched.
    pub updated_bar: usize,
    /// The first referenced line handle (an `Int` from `line.new`).
    pub line1: Value,
    /// The second referenced line handle (an `Int` from `line.new`).
    pub line2: Value,
    /// Verbatim fill color value (PYNE default `rgba(0,0,0,0)`).
    pub color: Value,
    /// True after `linefill.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const NEW: &[ParamSpec] = &[
    p("line1", OptKind::Any, true),
    p("line2", OptKind::Any, true),
    p("color", OptKind::Any, false),
];
const ID_ONLY: &[ParamSpec] = &[p("id", OptKind::Any, true)];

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

/// Validate a `line1`/`line2` argument against the run's line table: it must
/// be a handle `line.new` returned in this run and not already deleted.
fn line_arg(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<Value, EvalError> {
    let v = snapshot(v.clone());
    let raw = handle_int(&v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be a line handle (the int returned by `line.new`), got {}",
                type_name(&v)
            ),
        )
    })?;
    if raw < 0 || raw as usize >= sess.lines.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}` argument `{name}`: line handle {raw} was not created in this run"),
        ));
    }
    if sess.lines[raw as usize].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}` argument `{name}`: line {raw} has been deleted"),
        ));
    }
    Ok(Value::Int(raw))
}

/// Resolve the `id` argument to a live linefill index in the run's table.
/// Unknown, out-of-range or already-deleted handles are errors (see module
/// docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = match v {
        Value::Linefill(h) => *h,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "`{fname}` expects a linefill handle (the linefill returned by `linefill.new`), got {}",
                    type_name(other)
                ),
            ))
        }
    };
    if raw >= sess.linefills.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: linefill handle {raw} was not created in this run"),
        ));
    }
    if sess.linefills[raw].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: linefill {raw} has been deleted"),
        ));
    }
    Ok(raw)
}

fn linefill_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("linefill.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let color = b("color", 2)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("rgba(0,0,0,0)")));

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let line1 = line_arg(
        &s,
        &b("line1", 0).expect("required"),
        "linefill.new",
        "line1",
        span,
    )?;
    let line2 = line_arg(
        &s,
        &b("line2", 1).expect("required"),
        "linefill.new",
        "line2",
        span,
    )?;
    let handle = s.linefills.len();
    s.linefills.push(LinefillRecord {
        handle,
        bar,
        updated_bar: bar,
        line1,
        line2,
        color,
        deleted: false,
    });
    Ok(Value::Linefill(handle))
}

fn linefill_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("linefill.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "id").expect("required").clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "linefill.delete", span)?;
    s.linefills[idx].deleted = true;
    s.linefills[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn linefill_set_color(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [p("id", OptKind::Any, true), p("color", OptKind::Any, true)];
    let (args, named) = parse_args("linefill.set_color", &spec, args, named, span)?;
    let color = snapshot(bound(&args, &named, 1, "color").expect("required").clone());
    let sess = ensure_session(env);
    let bar = env.bar_index();
    let mut s = sess.borrow_mut();
    let idx = resolve(
        &s,
        bound(&args, &named, 0, "id").expect("required"),
        "linefill.set_color",
        span,
    )?;
    s.linefills[idx].color = color;
    s.linefills[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn get_line(
    which: u8,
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
    let rec = &s.linefills[idx];
    Ok(if which == 1 {
        rec.line1.clone()
    } else {
        rec.line2.clone()
    })
}

fn linefill_all(
    _args: Vec<Value>,
    _named: Vec<(String, Value)>,
    _span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let sess = ensure_session(env);
    let s = sess.borrow();
    let items: Vec<Value> = s
        .linefills
        .iter()
        .filter(|rec| !rec.deleted)
        .map(|rec| Value::Linefill(rec.handle))
        .collect();
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        items,
    ))))
}

/// `linefill.*` entry point. `tag` is the full dotted builtin
/// (`linefill.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "linefill.new" => linefill_new(args, named, span, env),
        "linefill.delete" => linefill_delete(args, named, span, env),
        "linefill.set_color" => linefill_set_color(args, named, span, env),
        "linefill.get_line1" => get_line(1, args, named, span, env, "linefill.get_line1"),
        "linefill.get_line2" => get_line(2, args, named, span, env, "linefill.get_line2"),
        "linefill.all" => linefill_all(args, named, span, env),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown linefill builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `linefill.*` builtin tag owned by this module.
pub(crate) fn is_linefill_tag(tag: &str) -> bool {
    tag.starts_with("linefill.")
}
