// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Shared plumbing for the drawing-object families (`line`, `label`, `box`,
//! `table`, `polyline`, `linefill`) plus the helpers used by `plots` and
//! `chart_points`. Extracted verbatim from the family modules; behaviour is
//! unchanged.
//!
//! The `line`/`label`/`table` families carry integer handles (via
//! [`handle_int`]) while the `box`/`polyline`/`linefill` families carry
//! `Value::Box`/`Value::Polyline`/`Value::Linefill` handles. [`DrawingFamily`]
//! keeps each family's acceptance set and error text byte-identical to the
//! pre-extraction copies; [`resolve`] is the shared skeleton. The family
//! modules import their wrapper aliased to `resolve`, so call sites are
//! unchanged from the pre-extraction code.

use super::args::{p, OptKind, ParamSpec};
use super::plots::handle_int;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;

pub(crate) fn ensure_session(env: &mut Env) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
    let rc = env
        .session
        .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(BarSession::default())));
    std::rc::Rc::clone(rc)
}

/// The value bound to parameter `name` — positional if present, else named.
/// Required-ness was already enforced by `parse_args`.
pub(crate) fn bound<'a>(
    args: &'a [Value],
    named: &'a [(String, Value)],
    pos: usize,
    name: &str,
) -> Option<&'a Value> {
    args.get(pos)
        .or_else(|| named.iter().find(|(n, _)| n == name).map(|(_, v)| v))
}

pub(crate) fn id_value_spec(pname: &'static str) -> [ParamSpec; 2] {
    [p("id", OptKind::Any, true), p(pname, OptKind::Any, true)]
}

/// The family-specific bits of [`resolve`]: how a handle value becomes a
/// record-table index, which record table to read, and the nouns used in
/// error messages. One zero-sized marker per drawing-object family — the
/// marker is never a value, it only selects behaviour at compile time.
pub(crate) trait DrawingFamily {
    /// Singular noun used in error messages ("line", "box", …).
    const NOUN: &'static str;
    /// Constructor named in the wrong-type error ("line.new", …).
    const CTOR: &'static str;
    /// Extract the record-table index from a handle value, or return the
    /// family's wrong-type (or negative-handle) error.
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError>;
    /// Length of the family's record table in `sess`.
    fn table_len(sess: &BarSession) -> usize;
    /// Whether record `idx` is marked deleted.
    fn is_deleted(sess: &BarSession, idx: usize) -> bool;
}

/// Resolve the `id` argument to a live record-table index in the family's
/// table. Unknown, out-of-range or already-deleted handles are errors (see
/// the family module docs — PYNE silently no-ops; this engine errors).
///
/// The family-specific parts (handle extraction, the record table, the
/// error nouns) live in [`DrawingFamily`]; this is the shared skeleton.
pub(crate) fn resolve<F: DrawingFamily>(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    let idx = F::extract(v, fname, span)?;
    if idx >= F::table_len(sess) {
        return Err(EvalError::at(
            span,
            format!(
                "`{fname}`: {} handle {idx} was not created in this run",
                F::NOUN
            ),
        ));
    }
    if F::is_deleted(sess, idx) {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: {} {idx} has been deleted", F::NOUN),
        ));
    }
    Ok(idx)
}

/// Integer-handle extraction shared by the `line`/`label`/`table` families:
/// a non-int (or negative) handle errors exactly as the per-family copies
/// did.
fn int_extract(
    v: &Value,
    fname: &str,
    span: Span,
    noun: &str,
    ctor: &str,
) -> Result<usize, EvalError> {
    let raw = handle_int(v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` expects a {noun} handle (the int returned by `{ctor}`), got {}",
                type_name(v)
            ),
        )
    })?;
    if raw < 0 {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: {noun} handle {raw} was not created in this run"),
        ));
    }
    Ok(raw as usize)
}

/// `Value::*`-handle extraction shared by the `box`/`polyline`/`linefill`
/// families; `pick` selects the family's handle variant.
fn value_extract(
    v: &Value,
    fname: &str,
    span: Span,
    noun: &str,
    ctor: &str,
    pick: impl FnOnce(&Value) -> Option<usize>,
) -> Result<usize, EvalError> {
    pick(v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` expects a {noun} handle (the {noun} returned by `{ctor}`), got {}",
                type_name(v)
            ),
        )
    })
}

pub(crate) struct LineFamily;
impl DrawingFamily for LineFamily {
    const NOUN: &'static str = "line";
    const CTOR: &'static str = "line.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        int_extract(v, fname, span, Self::NOUN, Self::CTOR)
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.lines.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.lines[idx].deleted
    }
}

pub(crate) struct LabelFamily;
impl DrawingFamily for LabelFamily {
    const NOUN: &'static str = "label";
    const CTOR: &'static str = "label.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        int_extract(v, fname, span, Self::NOUN, Self::CTOR)
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.labels.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.labels[idx].deleted
    }
}

pub(crate) struct TableFamily;
impl DrawingFamily for TableFamily {
    const NOUN: &'static str = "table";
    const CTOR: &'static str = "table.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        int_extract(v, fname, span, Self::NOUN, Self::CTOR)
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.tables.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.tables[idx].deleted
    }
}

pub(crate) struct BoxFamily;
impl DrawingFamily for BoxFamily {
    const NOUN: &'static str = "box";
    const CTOR: &'static str = "box.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        value_extract(v, fname, span, Self::NOUN, Self::CTOR, |v| match v {
            Value::Box(h) => Some(*h),
            _ => None,
        })
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.boxes.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.boxes[idx].deleted
    }
}

pub(crate) struct PolylineFamily;
impl DrawingFamily for PolylineFamily {
    const NOUN: &'static str = "polyline";
    const CTOR: &'static str = "polyline.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        value_extract(v, fname, span, Self::NOUN, Self::CTOR, |v| match v {
            Value::Polyline(h) => Some(*h),
            _ => None,
        })
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.polylines.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.polylines[idx].deleted
    }
}

pub(crate) struct LinefillFamily;
impl DrawingFamily for LinefillFamily {
    const NOUN: &'static str = "linefill";
    const CTOR: &'static str = "linefill.new";
    fn extract(v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
        value_extract(v, fname, span, Self::NOUN, Self::CTOR, |v| match v {
            Value::Linefill(h) => Some(*h),
            _ => None,
        })
    }
    fn table_len(sess: &BarSession) -> usize {
        sess.linefills.len()
    }
    fn is_deleted(sess: &BarSession, idx: usize) -> bool {
        sess.linefills[idx].deleted
    }
}

// Per-family wrappers over `resolve`; the family modules import their wrapper
// aliased to `resolve` so their call sites read exactly as before.

pub(crate) fn line_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<LineFamily>(sess, v, fname, span)
}

pub(crate) fn label_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<LabelFamily>(sess, v, fname, span)
}

pub(crate) fn table_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<TableFamily>(sess, v, fname, span)
}

pub(crate) fn box_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<BoxFamily>(sess, v, fname, span)
}

pub(crate) fn polyline_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<PolylineFamily>(sess, v, fname, span)
}

pub(crate) fn linefill_resolve(
    sess: &BarSession,
    v: &Value,
    fname: &str,
    span: Span,
) -> Result<usize, EvalError> {
    resolve::<LinefillFamily>(sess, v, fname, span)
}
