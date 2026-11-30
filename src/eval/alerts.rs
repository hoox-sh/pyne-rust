// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7k: `alertcondition(condition, title?, message?)` — validation and
//! recording of alert conditions. Like the plot family, there is **no alert
//! runtime** here: calls are validated and recorded into the run's
//! [`BarSession`](crate::eval::BarSession); a host reads
//! [`EvalOutput::alerts`](crate::eval::EvalOutput::alerts) after the run.
//! Firing, frequency gating, webhooks and anything time-based are out of
//! scope on purpose.
//!
//! PYNE parity (`builtins/alerts.py` `_builtin_alertcondition`):
//! - `condition` is required; it is coerced to bool. The na/na-series
//!   condition is `false` (this engine's `truthy`, which is what `if` uses).
//! - `title`/`message` default to `"Alert"`; an explicit `na` also selects
//!   the default (PYNE treats `None` as absent).
//! - The call returns void; this engine returns `Value::Na`.
//!
//! Engine-strict deltas from PYNE (deliberate; same style as the plot
//! family's `parse_args`):
//! - More than three positional arguments is an error (PYNE silently ignores
//!   extras).
//! - Named arguments bind by name (`condition` / `title` / `message`); any
//!   other name is an error listing the allowed names. PYNE appends
//!   unmatched kwargs positionally, which reorders `title`/`message` when
//!   written in the opposite order — we do not reproduce that.
//! - A name supplied both positionally and by keyword is an error.
//! - `title`/`message` must be strings or `na`; PYNE `str()`s anything — we
//!   do not silently stringify e.g. a series.
//! - The recorded record keeps the *coerced bool* condition; PYNE stores the
//!   raw value in its `AlertCondition`. Consumers here only need the verdict.

use super::{BarSession, Env, EvalError, Value};
use crate::lexer::Span;

/// One recorded `alertcondition(...)` call. One record per executed call
/// (per bar), in execution order — mirrors [`crate::eval::PlotRecord`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertConditionRecord {
    /// Bar index the call ran on.
    pub bar: usize,
    /// Condition coerced with the engine's truthiness rules.
    pub condition: bool,
    /// `title` argument, or `"Alert"` when omitted/na (PYNE default).
    pub title: String,
    /// `message` argument, or `"Alert"` when omitted/na (PYNE default).
    pub message: String,
}

/// Named-argument slots in written order of their positional counterparts.
const ARG_NAMES: [&str; 3] = ["condition", "title", "message"];

fn str_slot(slot: Option<Value>, name: &str, span: Span) -> Result<String, EvalError> {
    match slot {
        None | Some(Value::Na) => Ok("Alert".to_string()),
        Some(Value::Str(s)) => Ok(s.to_string()),
        Some(other) => Err(EvalError::at(
            span,
            format!(
                "`alertcondition` argument `{name}` must be a string, got {}",
                super::type_name(&other)
            ),
        )),
    }
}

/// Validate and record one `alertcondition` call. Returns `Value::Na`
/// (Pine's void). Named arguments bind by name; unknown names, duplicates
/// and extra positionals are errors with a span.
pub fn call(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    if args.len() > 3 {
        return Err(EvalError::at(
            span,
            format!(
                "alertcondition() takes at most 3 arguments (condition, title, message), got {}",
                args.len()
            ),
        ));
    }
    let mut slots: [Option<Value>; 3] = [None, None, None];
    for (i, v) in args.into_iter().enumerate() {
        slots[i] = Some(v);
    }
    for (name, value) in named {
        let Some(idx) = ARG_NAMES.iter().position(|n| *n == name) else {
            return Err(EvalError::at(
                span,
                format!(
                    "unknown named argument `{name}` for `alertcondition` (allowed: condition, title, message)"
                ),
            ));
        };
        if slots[idx].is_some() {
            return Err(EvalError::at(
                span,
                format!("`alertcondition` argument `{name}` was already supplied positionally"),
            ));
        }
        slots[idx] = Some(value);
    }
    let condition = slots[0].take().ok_or_else(|| {
        EvalError::at(
            span,
            "alertcondition() requires at least a condition argument".to_string(),
        )
    })?;

    let bar = env.bar_index();
    let record = AlertConditionRecord {
        bar,
        condition: condition.truthy(),
        title: str_slot(slots[1].take(), "title", span)?,
        message: str_slot(slots[2].take(), "message", span)?,
    };

    let sess = env
        .session
        .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(BarSession::default())))
        .clone();
    sess.borrow_mut().alerts.push(record);
    Ok(Value::Na)
}
