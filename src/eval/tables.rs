// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 11c: `table.*` drawing objects — `table.new`, `table.cell`,
//! `table.cell_set_*`/`table.cell_get_text`, `table.clear`, `table.delete`,
//! and the table-level `set_*` family — recorded per run, with no rendering.
//!
//! Like the line/label families (`lines.rs`/`labels.rs`), calls are
//! validated here, recorded into the run's [`BarSession`], and surfaced as
//! [`EvalOutput::tables`](crate::eval::EvalOutput::tables) (one [`TableRecord`]
//! per `table.new`, with its cells inline) in execution order. Handles are
//! per-run integer ids (the index into the run's table table), exactly like
//! line/label/plot handles: they work as values (assignment, arrays) and are
//! meaningless across runs.
//!
//! Semantics mirror PYNE's `drawing.py` `table.*` handlers (`Table` /
//! `TableCell` dataclasses, `_handle_table_*`), with these deliberate
//! divergences:
//!
//! - **Argument order**: the Pine v6 signature
//!   `table.cell(table_id, column, row, ...)` — column before row — is used
//!   uniformly, including for `table.clear(table_id, start_column?,
//!   start_row?, end_column?, end_row?)` and for every `table.cell_set_*` /
//!   `table.cell_get_text` (PYNE's first six cell handlers read `(row,
//!   column)`, its later ones `(col, row)` — PYNE is internally inconsistent;
//!   the v6 reference and the majority of PYNE's handlers agree on
//!   column-then-row). Named arguments bind by name either way, so scripts
//!   that use kwargs (like PYNE's own corpus) are unaffected.
//! - **Errors, not silence**: unknown, out-of-range or already-deleted
//!   handles error with a span in every `table.*` entry point (`table.delete`
//!   included), matching this engine's line/label discipline; PYNE silently
//!   no-ops. Column/row indices must be integers in `[0, columns/rows)`;
//!   anything else (negative, `na`, non-number, out of range) errors with a
//!   span. PYNE clamps or stores blindly. `table.new` requires `columns` and
//!   `rows` ≥ 1 and a known `position` constant.
//! - **`set_*`/`cell_set_*` return `na`** (Pine's void); PYNE returns the
//!   `Table`/`TableCell` object.
//! - **Snapshots**: series arguments are snapshotted to their current scalar
//!   at call time (PYNE `_snapshot_scalar`), never stored as live series.
//! - **No GC cap**: PYNE marks the oldest tables deleted past
//!   `max_tables_count`; there is no declaration-driven cap here — every
//!   `table.new` is recorded. `table.all` (38c) returns the live handles;
//!   `table.merge_cells` (38c) records merged ranges on the table record.
//!   Copies are still not implemented; calling them yields the
//!   unknown-member error listing the supported surface.
//! - **Deleted tables keep their record** with `deleted: true` (PYNE stops
//!   exporting them; we keep them so hosts see the full lifecycle).
//! - **Cells are keyed by (column, row)** and stored inline in the table
//!   record (PYNE keeps a `cells` dict in the `Table` object). `table.clear`
//!   removes the matching cell records; `table.clear` with no range arguments
//!   removes every cell (PYNE's `len(args) < 5` behavior); a partial range
//!   (1–3 of the 4 range arguments) is an error here (PYNE silently clears
//!   everything).
//! - **Cell defaults** follow PYNE's `TableCell` dataclass, mapped onto this
//!   engine's values: `text ""`, `text_color`/`border_color` `#000000`,
//!   `bgcolor` `rgba(255,255,255,255)`, `border_width` 1, `width`/`height`
//!   unset, `text_halign` `align_left` and `text_valign` `align_top` (PYNE's
//!   bare `"left"`/`"top"` mapped onto the engine's `text.align_*` values,
//!   the same mapping label.* applies to PYNE's `"center"`), `text_size`
//!   `"auto"`, `text_font_family` `"default"`, `text_formatting` `""`,
//!   `tooltip` `""`. `text_halign`/`text_valign` validate against the full
//!   `text.align_*` set (as `label.set_textalign` does).
//! - **Table defaults** (PYNE `Table` dataclass): `position` `top_left`,
//!   `frame_color` `#000000`, `frame_width` 1, `border_color` `#000000`,
//!   `border_width` 1, `bgcolor` `rgba(255,255,255,255)`, `force_overlay`
//!   false. `position` validates against the nine `position.*` constants.
//! - **`text_size`/cell sizes** accept a string (`size.*`) or an integral
//!   number of points (normalized to `Int`), like label's `size`.
//! - **Colors are stored verbatim** (any value, including `na`), like
//!   line/label.
//! - **`text`/`tooltip`/font-family/formatting are coerced with `str`
//!   semantics** (`na` → `""`, strings pass through, other values
//!   stringified) — PYNE's `str(...)` coercion.
//!
//! Records are one per `table.new`; `set_*`/`cell`/`clear`/`delete` mutate
//! the record in place (`updated_bar` records the bar of the last mutation).

use super::args::{p, parse_args, OptKind, ParamSpec};
use super::plots::handle_int;
use super::{BarSession, Env, EvalError, Value};
use crate::eval::type_name;
use crate::lexer::Span;

/// One recorded cell of a [`TableRecord`]. `PartialEq` works because [`Value`]
/// is `PartialEq`; records holding na never compare equal (same rule as
/// [`super::PlotRecord`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CellRecord {
    /// 0-based column index.
    pub column: usize,
    /// 0-based row index.
    pub row: usize,
    /// Coerced (`na` → `""`).
    pub text: String,
    /// Verbatim text color value.
    pub text_color: Value,
    /// Verbatim cell background value.
    pub bgcolor: Value,
    /// Verbatim cell border color value.
    pub border_color: Value,
    /// Border width in pixels (default 1).
    pub border_width: i64,
    /// Column span hint for this cell's width, in chart units (PYNE `int | float | None`); `na`-like absence is `None`.
    pub width: Option<Value>,
    /// Row span hint for this cell's height (see `width`); `None` when unset.
    pub height: Option<Value>,
    /// Horizontal text alignment (`text.align_*` value).
    pub text_halign: String,
    /// Vertical text alignment (`text.align_*` value).
    pub text_valign: String,
    /// Text size: the string `"auto"` (or another verbatim string) or an
    /// integral number of points (stored as `Int`).
    pub text_size: Value,
    /// PYNE default `"default"`.
    pub text_font_family: String,
    /// PYNE default `""`.
    pub text_formatting: String,
    /// Coerced (`na` → `""`).
    pub tooltip: String,
}

/// One merged cell range recorded by `table.merge_cells` (38c). Column/row
/// are 0-based and inclusive; the engine validates them against the table
/// bounds and rejects overlaps (Pine errors; PYNE soft-ignores).
#[derive(Clone, Debug, PartialEq)]
pub struct MergeRange {
    pub start_column: usize,
    pub start_row: usize,
    pub end_column: usize,
    pub end_row: usize,
}

/// One recorded `table.new` + `set_*`/`cell`/`clear`/`delete` mutations.
///
/// Cells are stored inline in source order of first write; `table.clear`
/// removes the matching entries. `#[derive(PartialEq)]` works because
/// [`Value`] is `PartialEq`; records holding na never compare equal.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRecord {
    /// Per-run id returned by `table.new` (index into the run's table table).
    pub handle: usize,
    /// Bar index the `table.new` call ran on.
    pub bar: usize,
    /// Bar index of the most recent mutation (`set_*`/`cell`/`clear`/`delete`);
    /// `== bar` until the table is touched.
    pub updated_bar: usize,
    /// One of the nine `position.*` values.
    pub position: String,
    /// Column count (≥ 1, validated).
    pub columns: usize,
    /// Row count (≥ 1, validated).
    pub rows: usize,
    /// Verbatim background value (PYNE default `rgba(255,255,255,255)`).
    pub bgcolor: Value,
    /// Verbatim frame color value (PYNE default `#000000`).
    pub frame_color: Value,
    /// Frame width in pixels (PYNE default 1).
    pub frame_width: i64,
    /// Verbatim border color value (PYNE default `#000000`).
    pub border_color: Value,
    /// Border width in pixels (PYNE default 1).
    pub border_width: i64,
    /// PYNE `force_overlay` kwarg, stored verbatim; no setter.
    pub force_overlay: bool,
    /// Live cells (entries removed by `table.clear` are gone), in insertion
    /// order. Updated in place by repeated `table.cell` calls.
    pub cells: Vec<CellRecord>,
    /// Merged ranges recorded by `table.merge_cells`, in insertion order.
    pub merged: Vec<MergeRange>,
    /// True after `table.delete(handle)`. The record is kept.
    pub deleted: bool,
}

const POSITIONS: &[&str] = &[
    "top_left",
    "top_center",
    "top_right",
    "middle_left",
    "middle_center",
    "middle_right",
    "bottom_left",
    "bottom_center",
    "bottom_right",
];
const ALIGNS: &[&str] = &[
    "align_left",
    "align_center",
    "align_right",
    "align_top",
    "align_bottom",
];

const NEW: &[ParamSpec] = &[
    p("position", OptKind::Str, true),
    p("columns", OptKind::Int, true),
    p("rows", OptKind::Int, true),
    p("bgcolor", OptKind::Any, false),
    p("frame_color", OptKind::Any, false),
    p("frame_width", OptKind::Int, false),
    p("border_color", OptKind::Any, false),
    p("border_width", OptKind::Int, false),
    p("force_overlay", OptKind::Bool, false),
];
const ID_ONLY: &[ParamSpec] = &[p("table_id", OptKind::Any, true)];
const CELL: &[ParamSpec] = &[
    p("table_id", OptKind::Any, true),
    p("column", OptKind::Int, true),
    p("row", OptKind::Int, true),
    p("text", OptKind::Any, false),
    p("width", OptKind::Any, false),
    p("height", OptKind::Any, false),
    p("text_color", OptKind::Any, false),
    p("text_halign", OptKind::Str, false),
    p("text_valign", OptKind::Str, false),
    p("text_size", OptKind::Any, false),
    p("bgcolor", OptKind::Any, false),
    p("tooltip", OptKind::Any, false),
    p("text_font_family", OptKind::Any, false),
    p("text_formatting", OptKind::Any, false),
];
const CLEAR: &[ParamSpec] = &[
    p("table_id", OptKind::Any, true),
    p("start_column", OptKind::Int, false),
    p("start_row", OptKind::Int, false),
    p("end_column", OptKind::Int, false),
    p("end_row", OptKind::Int, false),
];
const MERGE: &[ParamSpec] = &[
    p("table_id", OptKind::Any, true),
    p("start_column", OptKind::Int, true),
    p("start_row", OptKind::Int, true),
    p("end_column", OptKind::Int, true),
    p("end_row", OptKind::Int, true),
];

fn cell_value_spec(name: &'static str) -> [ParamSpec; 4] {
    [
        p("table_id", OptKind::Any, true),
        p("column", OptKind::Int, true),
        p("row", OptKind::Int, true),
        p(name, OptKind::Any, true),
    ]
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

/// Integer coercion shared by column/row/width-like arguments: `Int`,
/// integral `Float`, `Bool` (→ 0/1), or integral-valued series slots (already
/// unboxed by [`snapshot`]). Anything else is an error naming the parameter.
fn int_arg(v: Value, fname: &str, name: &str, span: Span) -> Result<i64, EvalError> {
    match snapshot(v) {
        Value::Int(i) => Ok(i),
        Value::Bool(b) => Ok(b as i64),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Ok(f as i64),
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be an integer, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Like [`int_arg`] but non-negative.
fn non_neg_arg(v: Value, fname: &str, name: &str, span: Span) -> Result<i64, EvalError> {
    let i = int_arg(v, fname, name, span)?;
    if i < 0 {
        return Err(EvalError::at(
            span,
            format!("`{fname}` argument `{name}` must be >= 0, got {i}"),
        ));
    }
    Ok(i)
}

/// `columns`/`rows` for `table.new`: integer ≥ 1.
fn dim_arg(v: Value, fname: &str, name: &str, span: Span) -> Result<usize, EvalError> {
    let i = int_arg(v, fname, name, span)?;
    if i < 1 {
        return Err(EvalError::at(
            span,
            format!("`{fname}` argument `{name}` must be a positive integer, got {i}"),
        ));
    }
    Ok(i as usize)
}

/// A cell coordinate bound to a live table: integer, `0 <= v < bound`.
fn cell_index(
    v: Value,
    bound: usize,
    table: usize,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<usize, EvalError> {
    let i = non_neg_arg(v, fname, name, span)?;
    if i as usize >= bound {
        return Err(EvalError::at(
            span,
            format!("`{fname}` argument `{name}` is out of range: {i} (table {table} has {bound})"),
        ));
    }
    Ok(i as usize)
}

/// Validate an optional enum-valued argument. Mirrors the label helper.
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

/// `position` argument: a string that must name one of the nine
/// `position.*` constants.
fn position_arg(
    v: Option<Value>,
    default: Option<&'static str>,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<String, EvalError> {
    enum_arg(v, default, POSITIONS, fname, name, span)
}

/// `str(v)` coercion for `text`/`tooltip`/font/formatting (PYNE `str(...)`).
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

/// `size`-style argument: `"auto"`/verbatim string or integral points
/// (normalized to `Int`). Mirrors label's `size_arg`.
fn size_arg(
    v: Option<Value>,
    default: Value,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<Value, EvalError> {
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
                "`{fname}` argument `{name}` must be an int (points) or a string (e.g. size.auto), got {}",
                type_name(&other)
            ),
        )),
    }
}

/// `width`/`height` cell arguments: absent stays `None`; present must be a
/// non-negative number (integral floats/bools normalize to `Int`).
fn size_dim_arg(
    v: Option<Value>,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<Option<Value>, EvalError> {
    let v = match v {
        None => return Ok(None),
        Some(v) => snapshot(v),
    };
    match v {
        Value::Int(i) if i >= 0 => Ok(Some(Value::Int(i))),
        Value::Bool(b) => Ok(Some(Value::Int(b as i64))),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() && f >= 0.0 => {
            Ok(Some(Value::Int(f as i64)))
        }
        other => Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `{name}` must be a non-negative integer, got {}",
                type_name(&other)
            ),
        )),
    }
}

/// Frame/border width: non-negative integer, default applied by caller.
fn width_arg(
    v: Option<Value>,
    default: i64,
    fname: &str,
    name: &str,
    span: Span,
) -> Result<i64, EvalError> {
    match v {
        None => Ok(default),
        Some(v) => non_neg_arg(v, fname, name, span),
    }
}

/// Resolve the `table_id` argument to a live table index in the run's
/// table. Unknown, out-of-range or already-deleted handles are errors (see
/// module docs — PYNE silently no-ops; this engine errors).
fn resolve(sess: &BarSession, v: &Value, fname: &str, span: Span) -> Result<usize, EvalError> {
    let raw = handle_int(v).ok_or_else(|| {
        EvalError::at(
            span,
            format!(
                "`{fname}` expects a table handle (the int returned by `table.new`), got {}",
                type_name(v)
            ),
        )
    })?;
    if raw < 0 || raw as usize >= sess.tables.len() {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: table handle {raw} was not created in this run"),
        ));
    }
    let idx = raw as usize;
    if sess.tables[idx].deleted {
        return Err(EvalError::at(
            span,
            format!("`{fname}`: table {raw} has been deleted"),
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

/// Validate the `column`/`row` pair for one table and return the indices.
fn cell_coords(
    args: &[Value],
    named: &[(String, Value)],
    columns: usize,
    rows: usize,
    table: usize,
    fname: &str,
    span: Span,
) -> Result<(usize, usize), EvalError> {
    let col = cell_index(
        bound(args, named, 1, "column").expect("required").clone(),
        columns,
        table,
        fname,
        "column",
        span,
    )?;
    let row = cell_index(
        bound(args, named, 2, "row").expect("required").clone(),
        rows,
        table,
        fname,
        "row",
        span,
    )?;
    Ok((col, row))
}

/// Find a cell by (column, row), or insert a default one and return its
/// index. Caller mutates `sess.tables[tidx].cells`.
fn default_cell(column: usize, row: usize) -> CellRecord {
    CellRecord {
        column,
        row,
        text: String::new(),
        text_color: Value::Color(super::builtins::intern_const("#000000")),
        bgcolor: Value::Color(super::builtins::intern_const("rgba(255,255,255,255)")),
        border_color: Value::Color(super::builtins::intern_const("#000000")),
        border_width: 1,
        width: None,
        height: None,
        text_halign: "align_left".to_string(),
        text_valign: "align_top".to_string(),
        text_size: Value::Str(super::builtins::intern_const("auto")),
        text_font_family: "default".to_string(),
        text_formatting: String::new(),
        tooltip: String::new(),
    }
}

fn table_new(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("table.new", NEW, args, named, span)?;
    let b = |name: &str, pos: usize| bound(&args, &named, pos, name).cloned();
    let position = position_arg(
        b("position", 0),
        Some("top_left"),
        "table.new",
        "position",
        span,
    )?;
    let columns = dim_arg(
        b("columns", 1).expect("required"),
        "table.new",
        "columns",
        span,
    )?;
    let rows = dim_arg(b("rows", 2).expect("required"), "table.new", "rows", span)?;
    let frame_width = width_arg(b("frame_width", 5), 1, "table.new", "frame_width", span)?;
    let border_width = width_arg(b("border_width", 7), 1, "table.new", "border_width", span)?;
    let bgcolor =
        b("bgcolor", 3)
            .map(snapshot)
            .unwrap_or(Value::Color(super::builtins::intern_const(
                "rgba(255,255,255,255)",
            )));
    let frame_color = b("frame_color", 4)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let border_color = b("border_color", 6)
        .map(snapshot)
        .unwrap_or(Value::Color(super::builtins::intern_const("#000000")));
    let force_overlay = match b("force_overlay", 8) {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(other) => {
            return Err(EvalError::at(
                span,
                format!(
                    "`table.new` argument `force_overlay` must be a bool, got {}",
                    type_name(&other)
                ),
            ))
        }
    };

    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let handle = s.tables.len();
    s.tables.push(TableRecord {
        handle,
        bar,
        updated_bar: bar,
        position,
        columns,
        rows,
        bgcolor,
        frame_color,
        frame_width,
        border_color,
        border_width,
        force_overlay,
        cells: Vec::new(),
        merged: Vec::new(),
        deleted: false,
    });
    Ok(Value::Int(handle as i64))
}

fn table_delete(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("table.delete", ID_ONLY, args, named, span)?;
    let id = bound(&args, &named, 0, "table_id")
        .expect("required")
        .clone();
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let idx = resolve(&s, &id, "table.delete", span)?;
    s.tables[idx].deleted = true;
    s.tables[idx].updated_bar = bar;
    Ok(Value::Na)
}

fn table_cell(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("table.cell", CELL, args, named, span)?;
    let bar = env.bar_index();
    let sess = ensure_session(env);

    // Resolve the table first to read its bounds for column/row validation.
    let tidx = {
        let s = sess.borrow();
        resolve(
            &s,
            bound(&args, &named, 0, "table_id").expect("required"),
            "table.cell",
            span,
        )?
    };
    let (columns, rows) = {
        let s = sess.borrow();
        (s.tables[tidx].columns, s.tables[tidx].rows)
    };
    let (col, row) = cell_coords(&args, &named, columns, rows, tidx, "table.cell", span)?;

    // Validate every provided argument before mutating.
    let text = bound(&args, &named, 3, "text").map(|v| str_arg(&snapshot(v.clone())));
    let width = size_dim_arg(
        bound(&args, &named, 4, "width").cloned(),
        "table.cell",
        "width",
        span,
    )?;
    let height = size_dim_arg(
        bound(&args, &named, 5, "height").cloned(),
        "table.cell",
        "height",
        span,
    )?;
    let text_color = bound(&args, &named, 6, "text_color").map(|v| snapshot(v.clone()));
    let text_halign = match bound(&args, &named, 7, "text_halign").cloned() {
        Some(v) => Some(enum_arg(
            Some(v),
            None,
            ALIGNS,
            "table.cell",
            "text_halign",
            span,
        )?),
        None => None,
    };
    let text_valign = match bound(&args, &named, 8, "text_valign").cloned() {
        Some(v) => Some(enum_arg(
            Some(v),
            None,
            ALIGNS,
            "table.cell",
            "text_valign",
            span,
        )?),
        None => None,
    };
    let text_size = match bound(&args, &named, 9, "text_size").cloned() {
        Some(v) => Some(size_arg(
            Some(v),
            Value::Str(super::builtins::intern_const("auto")),
            "table.cell",
            "text_size",
            span,
        )?),
        None => None,
    };
    let bgcolor = bound(&args, &named, 10, "bgcolor").map(|v| snapshot(v.clone()));
    let tooltip = bound(&args, &named, 11, "tooltip").map(|v| str_arg(&snapshot(v.clone())));
    let text_font_family =
        bound(&args, &named, 12, "text_font_family").map(|v| str_arg(&snapshot(v.clone())));
    let text_formatting =
        bound(&args, &named, 13, "text_formatting").map(|v| str_arg(&snapshot(v.clone())));

    let mut s = sess.borrow_mut();
    let t = &mut s.tables[tidx];
    let idx = match t.cells.iter().position(|c| c.column == col && c.row == row) {
        Some(i) => i,
        None => {
            t.cells.push(default_cell(col, row));
            t.cells.len() - 1
        }
    };
    let cell = &mut t.cells[idx];
    if let Some(text) = text {
        cell.text = text;
    }
    if let Some(width) = width {
        cell.width = Some(width);
    }
    if let Some(height) = height {
        cell.height = Some(height);
    }
    if let Some(v) = text_color {
        cell.text_color = v;
    }
    if let Some(v) = text_halign {
        cell.text_halign = v;
    }
    if let Some(v) = text_valign {
        cell.text_valign = v;
    }
    if let Some(v) = text_size {
        cell.text_size = v;
    }
    if let Some(v) = bgcolor {
        cell.bgcolor = v;
    }
    if let Some(v) = tooltip {
        cell.tooltip = v;
    }
    if let Some(v) = text_font_family {
        cell.text_font_family = v;
    }
    if let Some(v) = text_formatting {
        cell.text_formatting = v;
    }
    t.updated_bar = bar;
    Ok(Value::Na)
}

fn table_clear(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let (args, named) = parse_args("table.clear", CLEAR, args, named, span)?;
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let tidx = {
        let s = sess.borrow();
        resolve(
            &s,
            bound(&args, &named, 0, "table_id").expect("required"),
            "table.clear",
            span,
        )?
    };
    let range = [
        bound(&args, &named, 1, "start_column"),
        bound(&args, &named, 2, "start_row"),
        bound(&args, &named, 3, "end_column"),
        bound(&args, &named, 4, "end_row"),
    ];
    let provided = range.iter().filter(|v| v.is_some()).count();
    let mut s = sess.borrow_mut();
    let t = &mut s.tables[tidx];
    match provided {
        0 => t.cells.clear(),
        4 => {
            let names = ["start_column", "start_row", "end_column", "end_row"];
            let mut coords = [0usize; 4];
            for i in 0..4 {
                let v = range[i].expect("checked").clone();
                coords[i] = non_neg_arg(v, "table.clear", names[i], span)? as usize;
            }
            let [sc, sr, ec, er] = coords;
            if sc > ec {
                return Err(EvalError::at(
                    span,
                    format!("`table.clear` argument `start_column` ({sc}) must be <= `end_column` ({ec})"),
                ));
            }
            if sr > er {
                return Err(EvalError::at(
                    span,
                    format!("`table.clear` argument `start_row` ({sr}) must be <= `end_row` ({er})"),
                ));
            }
            t.cells.retain(|c| c.column < sc || c.column > ec || c.row < sr || c.row > er);
        }
        _ => {
            return Err(EvalError::at(
                span,
                format!(
                    "`table.clear` needs either no range arguments (clears all cells) or all of `start_column`, `start_row`, `end_column`, `end_row` ({provided} given)"
                ),
            ))
        }
    }
    t.updated_bar = bar;
    Ok(Value::Na)
}

/// `table.all()` (38c): an array of the run's live table handles, in
/// creation order. Deleted tables are excluded (PYNE `_active`).
fn table_all(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    parse_args("table.all", &[], args, named, span)?;
    let sess = ensure_session(env);
    let s = sess.borrow();
    let handles: Vec<Value> = s
        .tables
        .iter()
        .filter(|rec| !rec.deleted)
        .map(|rec| Value::Int(rec.handle as i64))
        .collect();
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        handles,
    ))))
}

/// `table.merge_cells(table_id, start_column, start_row, end_column,
/// end_row)` (38c). Column-before-row, like every other `table.*` entry
/// point in this engine. The four indices must be inside the table, the
/// start must not follow the end, and the range must not overlap an existing
/// merge (Pine errors; PYNE soft-ignores).
fn table_merge_cells(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let fname = "table.merge_cells";
    let (args, named) = parse_args(fname, MERGE, args, named, span)?;
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let tidx = {
        let s = sess.borrow();
        resolve(
            &s,
            bound(&args, &named, 0, "table_id").expect("required"),
            fname,
            span,
        )?
    };
    let (columns, rows) = {
        let s = sess.borrow();
        (s.tables[tidx].columns, s.tables[tidx].rows)
    };
    let start_column = cell_index(
        bound(&args, &named, 1, "start_column")
            .expect("required")
            .clone(),
        columns,
        tidx,
        fname,
        "start_column",
        span,
    )?;
    let start_row = cell_index(
        bound(&args, &named, 2, "start_row")
            .expect("required")
            .clone(),
        rows,
        tidx,
        fname,
        "start_row",
        span,
    )?;
    let end_column = cell_index(
        bound(&args, &named, 3, "end_column")
            .expect("required")
            .clone(),
        columns,
        tidx,
        fname,
        "end_column",
        span,
    )?;
    let end_row = cell_index(
        bound(&args, &named, 4, "end_row")
            .expect("required")
            .clone(),
        rows,
        tidx,
        fname,
        "end_row",
        span,
    )?;
    if start_column > end_column {
        return Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `start_column` ({start_column}) must be <= `end_column` ({end_column})"
            ),
        ));
    }
    if start_row > end_row {
        return Err(EvalError::at(
            span,
            format!(
                "`{fname}` argument `start_row` ({start_row}) must be <= `end_row` ({end_row})"
            ),
        ));
    }
    let mut s = sess.borrow_mut();
    let t = &mut s.tables[tidx];
    let overlaps = t.merged.iter().any(|r| {
        !(end_column < r.start_column
            || r.end_column < start_column
            || end_row < r.start_row
            || r.end_row < start_row)
    });
    if overlaps {
        return Err(EvalError::at(
            span,
            format!(
                "`{fname}`: range ({start_column}, {start_row})..({end_column}, {end_row}) overlaps an existing merged range"
            ),
        ));
    }
    t.merged.push(MergeRange {
        start_column,
        start_row,
        end_column,
        end_row,
    });
    t.updated_bar = bar;
    Ok(Value::Na)
}

/// Shared shape for the `cell_set_*` family: resolve the table, validate the
/// (column, row) pair and the value, then write into the cell — creating it
/// when missing (PYNE `_table_cell_at` semantics).
fn cell_set(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    name: &'static str,
) -> Result<Value, EvalError> {
    let spec = cell_value_spec(name);
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let raw = snapshot(bound(&args, &named, 3, name).expect("required").clone());
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let tidx = {
        let s = sess.borrow();
        resolve(
            &s,
            bound(&args, &named, 0, "table_id").expect("required"),
            fname,
            span,
        )?
    };
    let (columns, rows) = {
        let s = sess.borrow();
        (s.tables[tidx].columns, s.tables[tidx].rows)
    };
    let (col, row) = cell_coords(&args, &named, columns, rows, tidx, fname, span)?;
    let mut s = sess.borrow_mut();
    let t = &mut s.tables[tidx];
    let idx = match t.cells.iter().position(|c| c.column == col && c.row == row) {
        Some(i) => i,
        None => {
            t.cells.push(default_cell(col, row));
            t.cells.len() - 1
        }
    };
    let cell = &mut t.cells[idx];
    match name {
        "text" => cell.text = str_arg(&raw),
        "text_color" => cell.text_color = raw,
        "bgcolor" => cell.bgcolor = raw,
        "border_color" => cell.border_color = raw,
        "border_width" => cell.border_width = non_neg_arg(raw, fname, name, span)?,
        "width" => cell.width = size_dim_arg(Some(raw), fname, name, span)?,
        "height" => cell.height = size_dim_arg(Some(raw), fname, name, span)?,
        "text_halign" => cell.text_halign = enum_arg(Some(raw), None, ALIGNS, fname, name, span)?,
        "text_valign" => cell.text_valign = enum_arg(Some(raw), None, ALIGNS, fname, name, span)?,
        "text_size" => {
            cell.text_size = size_arg(
                Some(raw),
                Value::Str(super::builtins::intern_const("auto")),
                fname,
                name,
                span,
            )?
        }
        "text_font_family" => cell.text_font_family = str_arg(&raw),
        "text_formatting" => cell.text_formatting = str_arg(&raw),
        "tooltip" => cell.tooltip = str_arg(&raw),
        _ => unreachable!("unknown cell_set_* field {name}"),
    }
    t.updated_bar = bar;
    Ok(Value::Na)
}

fn cell_get_text(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let spec = [
        p("table_id", OptKind::Any, true),
        p("column", OptKind::Int, true),
        p("row", OptKind::Int, true),
    ];
    let (args, named) = parse_args("table.cell_get_text", &spec, args, named, span)?;
    let sess = ensure_session(env);
    let (tidx, columns, rows) = {
        let s = sess.borrow();
        let tidx = resolve(
            &s,
            bound(&args, &named, 0, "table_id").expect("required"),
            "table.cell_get_text",
            span,
        )?;
        (tidx, s.tables[tidx].columns, s.tables[tidx].rows)
    };
    let (col, row) = cell_coords(
        &args,
        &named,
        columns,
        rows,
        tidx,
        "table.cell_get_text",
        span,
    )?;
    let s = sess.borrow();
    let t = &s.tables[tidx];
    match t.cells.iter().find(|c| c.column == col && c.row == row) {
        Some(cell) => Ok(Value::Str(std::rc::Rc::from(cell.text.clone()))),
        None => Ok(Value::Str(std::rc::Rc::from(String::new()))),
    }
}

/// Shared shape for the table-level `set_*` family. `position` validates
/// against the nine `position.*` values; the color setters store the value
/// verbatim (like line/label colors); the width setters take non-negative ints.
fn table_set(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
    fname: &'static str,
    name: &'static str,
) -> Result<Value, EvalError> {
    let spec = [
        p("table_id", OptKind::Any, true),
        p(name, OptKind::Any, true),
    ];
    let (args, named) = parse_args(fname, &spec, args, named, span)?;
    let raw = snapshot(bound(&args, &named, 1, name).expect("required").clone());
    let bar = env.bar_index();
    let sess = ensure_session(env);
    let mut s = sess.borrow_mut();
    let tidx = resolve(
        &s,
        bound(&args, &named, 0, "table_id").expect("required"),
        fname,
        span,
    )?;
    let t = &mut s.tables[tidx];
    match name {
        "position" => t.position = enum_arg(Some(raw), None, POSITIONS, fname, name, span)?,
        "bgcolor" => t.bgcolor = raw,
        "border_color" => t.border_color = raw,
        "frame_color" => t.frame_color = raw,
        "border_width" => t.border_width = non_neg_arg(raw, fname, name, span)?,
        "frame_width" => t.frame_width = non_neg_arg(raw, fname, name, span)?,
        _ => unreachable!("unknown table set_* field {name}"),
    }
    t.updated_bar = bar;
    Ok(Value::Na)
}

/// `table.*` entry point. `tag` is the full dotted builtin (`table.new`, …).
pub fn call(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "table.new" => table_new(args, named, span, env),
        "table.delete" => table_delete(args, named, span, env),
        "table.all" => table_all(args, named, span, env),
        "table.merge_cells" => table_merge_cells(args, named, span, env),
        "table.cell" => table_cell(args, named, span, env),
        "table.clear" => table_clear(args, named, span, env),
        "table.cell_set_text" => cell_set(args, named, span, env, "table.cell_set_text", "text"),
        "table.cell_set_text_color" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_color",
            "text_color",
        ),
        "table.cell_set_bgcolor" => {
            cell_set(args, named, span, env, "table.cell_set_bgcolor", "bgcolor")
        }
        "table.cell_set_border_color" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_border_color",
            "border_color",
        ),
        "table.cell_set_border_width" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_border_width",
            "border_width",
        ),
        "table.cell_set_width" => cell_set(args, named, span, env, "table.cell_set_width", "width"),
        "table.cell_set_height" => {
            cell_set(args, named, span, env, "table.cell_set_height", "height")
        }
        "table.cell_set_text_halign" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_halign",
            "text_halign",
        ),
        "table.cell_set_text_valign" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_valign",
            "text_valign",
        ),
        "table.cell_set_text_size" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_size",
            "text_size",
        ),
        "table.cell_set_text_font_family" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_font_family",
            "text_font_family",
        ),
        "table.cell_set_text_formatting" => cell_set(
            args,
            named,
            span,
            env,
            "table.cell_set_text_formatting",
            "text_formatting",
        ),
        "table.cell_set_tooltip" => {
            cell_set(args, named, span, env, "table.cell_set_tooltip", "tooltip")
        }
        "table.cell_get_text" => cell_get_text(args, named, span, env),
        "table.set_position" => table_set(args, named, span, env, "table.set_position", "position"),
        "table.set_bgcolor" => table_set(args, named, span, env, "table.set_bgcolor", "bgcolor"),
        "table.set_border_color" => table_set(
            args,
            named,
            span,
            env,
            "table.set_border_color",
            "border_color",
        ),
        "table.set_border_width" => table_set(
            args,
            named,
            span,
            env,
            "table.set_border_width",
            "border_width",
        ),
        "table.set_frame_color" => table_set(
            args,
            named,
            span,
            env,
            "table.set_frame_color",
            "frame_color",
        ),
        "table.set_frame_width" => table_set(
            args,
            named,
            span,
            env,
            "table.set_frame_width",
            "frame_width",
        ),
        other => Err(EvalError::at(
            span,
            format!("internal error: unknown table builtin `{other}`"),
        )),
    }
}

/// True when `tag` is a `table.*` builtin tag owned by this module.
pub(crate) fn is_table_tag(tag: &str) -> bool {
    tag.starts_with("table.")
}
