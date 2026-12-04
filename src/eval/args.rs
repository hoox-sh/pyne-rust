// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Named-argument binding for builtins — the general positional-mapping
//! mechanism shared by the plot family and the `array.*` builtins.
//!
//! [`parse_args`] validates `args`/`named` against a positional spec table
//! and returns both halves recorded separately (the plots/`input.*` style:
//! positional values verbatim + named options in written order).
//!
//! [`bind_positional`] maps the named half back onto positional slots and
//! returns one merged positional vector — what list-style handlers consume.
//! This mirrors PYNE's `_merge_via_kwarg_order` (`builtins/base.py`) with two
//! deliberate differences: unknown names and duplicates are hard errors with a
//! span (PYNE silently drops unknown names and lets the positional win), and
//! a missing *required* parameter is an error instead of an implicit `None`.
//! Positional behavior is unchanged: positional arguments bind in written
//! order and are never reordered.
//!
//! Leading optional slots that only a named argument could fill are padded
//! with `na` (e.g. `array.new(initial_value=1)` binds `size` to `na` and the
//! callee returns an empty array, matching PYNE's na-size rule) — never with
//! another argument's value.

use super::{EvalError, Value};
use crate::lexer::Span;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OptKind {
    Any,
    Str,
    Int,
    Bool,
    IntOrStr,
    SeriesNum,
}

/// A tracked int/bool scalar binding is a series whose current slot carries
/// the scalar (`p = input.int(2)`); integral int (or fract-0 float) slots
/// satisfy the `Int`/`IntOrStr` gates, a bool slot satisfies `Bool` — the
/// current-value rule PYNE applies to int-typed arguments. Na slots do not
/// pass (matching how Na scalars fail these gates).
fn series_slot_integral(v: &Value) -> bool {
    match v {
        Value::Series(s) => match s.current_slot() {
            crate::eval::Slot::Int(_) => true,
            crate::eval::Slot::Float(f) => f.fract() == 0.0 && f.is_finite(),
            _ => false,
        },
        _ => false,
    }
}

fn series_slot_bool(v: &Value) -> bool {
    matches!(v, Value::Series(s) if matches!(s.current_slot(), crate::eval::Slot::Bool(_)))
}

fn opt_matches(kind: OptKind, v: &Value) -> bool {
    match (kind, v) {
        (OptKind::Any, _) => true,
        (OptKind::Str, Value::Str(_)) => true,
        (OptKind::Int, Value::Int(_)) => true,
        (OptKind::Int, Value::Float(f)) => f.fract() == 0.0,
        (OptKind::Int, _) => series_slot_integral(v),
        (OptKind::IntOrStr, Value::Int(_)) | (OptKind::IntOrStr, Value::Str(_)) => true,
        (OptKind::IntOrStr, Value::Float(f)) => f.fract() == 0.0,
        (OptKind::IntOrStr, _) => series_slot_integral(v),
        (OptKind::Bool, Value::Bool(_)) => true,
        (OptKind::Bool, _) => series_slot_bool(v),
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

pub(crate) struct ParamSpec {
    name: &'static str,
    kind: OptKind,
    required: bool,
}

pub(crate) const fn p(name: &'static str, kind: OptKind, required: bool) -> ParamSpec {
    ParamSpec {
        name,
        kind,
        required,
    }
}

/// Validate `args`/`named` against a positional spec. Returns the positional
/// values verbatim and the named options (in written order), both recorded.
type ParsedArgs = (Vec<Value>, Vec<(String, Value)>);

pub(crate) fn parse_args(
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
                "`{fname}` takes at most {} arguments, got {}",
                specs.len(),
                args.len()
            ),
        ));
    }
    for (i, spec) in specs.iter().enumerate() {
        // A required parameter counts as supplied when it arrives as a named
        // argument (`plot(series=close)`), not only when it is positional.
        if spec.required && i >= args.len() && !named.iter().any(|(n, _)| n == spec.name) {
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
                    super::type_name(v)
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
                    super::type_name(&value)
                ),
            ));
        }
        bound.push(spec.name);
        out_named.push((spec.name.to_string(), value));
    }
    Ok((args, out_named))
}

/// Map the named arguments of a list-style builtin onto positional slots and
/// return the merged positional vector the callee's implementation consumes.
///
/// Positional arguments keep their written order; named arguments fill their
/// declared slots regardless of written order (`array.get(index=0, id=a)`
/// binds like `array.get(a, 0)`). Unknown names, duplicates and positional/
/// named collisions are hard errors with a span (see [`parse_args`]). Missing
/// *optional* slots below a named slot are padded with `na` so the callee's
/// own default/coercion logic sees them; missing *required* slots are an
/// error. Excess positional arguments are an error as in `parse_args`.
pub(crate) fn bind_positional(
    fname: &str,
    specs: &[ParamSpec],
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Vec<Value>, EvalError> {
    let (positional, named) = parse_args(fname, specs, args, named, span)?;
    if named.is_empty() {
        return Ok(positional);
    }
    let mut merged = positional;
    for (name, value) in named {
        let idx = specs
            .iter()
            .position(|s| s.name == name)
            .expect("parse_args rejects unknown names");
        // parse_args guarantees idx >= the positional length: every named
        // slot colliding with a positional slot was rejected above. Distinct
        // names map to distinct slots, so writing never clobbers.
        if merged.len() <= idx {
            merged.resize(idx + 1, Value::Na);
        }
        merged[idx] = value;
    }
    Ok(merged)
}

/// Arity-check message dialect. The `map`/`matrix`/scalar-builtin family and
/// the `ta.*`/`legacy` family have shipped two different wordings for the
/// same user-facing error since their slices landed, and both wordings are
/// pinned verbatim by error-message tests — so both are kept here instead of
/// reworded. Do not merge the dialects without updating those tests in the
/// same change.
#[derive(Clone, Copy)]
enum ArityStyle {
    /// `{name} takes exactly {min} argument(s)` when `min == max`, else
    /// `{name} takes {min}–{max} argument(s)` (en-dash; name printed bare).
    Plain,
    /// `` `{name}` takes {min} argument(s) `` when `min == max`, else
    /// `` `{name}` takes {min}..={max} argument(s) `` (name in backticks).
    Quoted,
}

fn arity_impl(
    name: &str,
    args: &[Value],
    min: usize,
    max: usize,
    span: Span,
    style: ArityStyle,
) -> Result<(), EvalError> {
    let n = args.len();
    if n < min || n > max {
        let expected = match (style, min == max) {
            (ArityStyle::Plain, true) => format!("exactly {min}"),
            (ArityStyle::Plain, false) => format!("{min}–{max}"),
            (ArityStyle::Quoted, true) => format!("{min}"),
            (ArityStyle::Quoted, false) => format!("{min}..={max}"),
        };
        let rendered = match style {
            ArityStyle::Plain => name.to_string(),
            ArityStyle::Quoted => format!("`{name}`"),
        };
        return Err(EvalError::at(
            span,
            format!("{rendered} takes {expected} argument(s), got {n}"),
        ));
    }
    Ok(())
}

/// Arity guard for the `map`/`matrix`/scalar-builtin family: bare name,
/// `exactly {min}` for fixed arity, en-dash range otherwise.
pub(crate) fn arity(
    name: &str,
    args: &[Value],
    min: usize,
    max: usize,
    span: Span,
) -> Result<(), EvalError> {
    arity_impl(name, args, min, max, span, ArityStyle::Plain)
}

/// Arity gate for the slice-33a `ta.*`/`legacy` remainder: a spanned error
/// naming the function (backticked) and the accepted range (`{min}..={max}`,
/// bare `{min}` when the arity is fixed).
pub(crate) fn check_arity(
    args: &[Value],
    min: usize,
    max: usize,
    name: &str,
    span: Span,
) -> Result<(), EvalError> {
    arity_impl(name, args, min, max, span, ArityStyle::Quoted)
}
