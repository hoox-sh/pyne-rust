// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Bare legacy indicators: `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev`.
//!
//! These are PYNE 0.7.6 indicators that Pine exposes as bare names (no `ta.`
//! qualifier) and that the classifier called out as still missing. Formulas
//! and warm-up/na rules follow the PYNE source of truth
//! (`pynescript/ast/evaluator/builtins/technical_submodules/*`):
//!
//! - `ao(fast=5, slow=34)` = `sma(hl2, fast) - sma(hl2, slow)`; `na` until
//!   the slow SMA window is clean.
//! - `apo(source, fast=12, slow=26)` = `ema(source, fast) - ema(source, slow)`;
//!   `na` until both EMAs seed.
//! - `aroon(length=14)`: `length+1`-bar window; `up`/`down` from the
//!   first-occurrence highest high / lowest low; returns `[down, up]`.
//! - `bb_pct(length=20, mult=2.0)`: close window; population stdev; `%B`
//!   clamped to `[0, 100]`; `upper == lower` → `50.0`.
//! - `cmo(source, length=14)`: `length+1`-bar window of signed deltas; any
//!   `na` in the window → `na`; zero denominator → `0.0`.
//! - `dev(source, length=20)`: mean absolute deviation over the last `length`
//!   samples; any `na` in the window → `na`.
//!
//! State is per call site, keyed by the call's span start (the same identity
//! `ta.*` uses), and the per-bar memo mirrors `ta.rs`: a site evaluated twice
//! in one bar returns the cached value without advancing state. The legacy
//! indicators need composite state (two SMAs / two EMAs / paired high-low
//! windows) that a single [`crate::eval::ta::TaState`] cannot hold, so they
//! live in their own span-keyed map (`Env::legacy_state`) while reusing
//! `TaState::Sma`/`Smoothed` and `ta::sma_step`/`smoothed_step` for the
//! smoothing math.
//!
//! Deliberate divergences from the PYNE source:
//! - `ao`/`apo` reuse the engine's `ta.sma`/`ta.ema` kernels, so an `na`
//!   sample pauses the EMA seed (does not reset it) and holds/returns `na`
//!   after seeding, exactly like `ta.ema` here.
//! - `aroon` treats any `na` high/low in the window as `na` instead of
//!   reproducing Python's `max`/`min` NaN quirks.
//! - `cmo` is strict on `na` (the PYNE loop turns a NaN delta into NaN, which
//!   the engine reports as `na`); `dev` is strict (PYNE parity).
//! - A non-integral / non-numeric / `na` period is a spanned error here
//!   (PYNE silently falls back to the default for `ao`/`aroon`); an integral
//!   period `< 1` is `na` (PYNE `None`).

use super::ta::{self, TaState};
use super::{Env, EvalError, SiteKey, Value};
use crate::lexer::Span;
use std::collections::VecDeque;

/// The six bare legacy indicator names.
pub(crate) const LEGACY_NAMES: &[&str] = &["ao", "apo", "aroon", "bb_pct", "cmo", "dev"];

/// Tag for a bare legacy indicator (`"ao"` → `"legacy.ao"`), or `None`.
pub(crate) fn builtin_tag(name: &str) -> Option<&'static str> {
    if !LEGACY_NAMES.contains(&name) {
        return None;
    }
    Some(match name {
        "ao" => "legacy.ao",
        "apo" => "legacy.apo",
        "aroon" => "legacy.aroon",
        "bb_pct" => "legacy.bb_pct",
        "cmo" => "legacy.cmo",
        "dev" => "legacy.dev",
        _ => unreachable!("LEGACY_NAMES and the tag table must stay in sync"),
    })
}

/// Per-call-site state for the legacy indicators.
#[derive(Debug)]
pub(crate) enum LegacyState {
    /// `ao`: two independent SMA windows over `hl2`.
    Ao { fast: TaState, slow: TaState },
    /// `apo`: two independent EMA states over the source.
    Apo { fast: TaState, slow: TaState },
    /// `aroon`: paired high/low windows of `length + 1` samples.
    Aroon {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `bb_pct`: close window of `length` samples.
    BbPct { buf: VecDeque<f64> },
    /// `cmo`: source window of `length + 1` samples (na slots kept).
    Cmo { buf: VecDeque<f64> },
    /// `dev`: source window of `length` samples.
    Dev { buf: VecDeque<f64> },
}

/// Entry point. `name` is the bare indicator name (`"ao"`, not `"legacy.ao"`).
pub(crate) fn call(
    name: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let bar = env.bar_index() as u64;
    let key = SiteKey::Span(span.start, span.end);
    if let Some((memo_bar, memo_val)) = env.ta_memo_get(key) {
        if memo_bar == bar {
            return Ok(memo_val);
        }
    }
    let result = dispatch(name, args, span, env, key)?;
    env.ta_memo_set(key, bar, clone_value(&result));
    Ok(result)
}

fn dispatch(
    name: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    match name {
        "ao" => ao(args, span, env, key),
        "apo" => apo(args, span, env, key),
        "aroon" => aroon(args, span, env, key),
        "bb_pct" => bb_pct(args, span, env, key),
        "cmo" => cmo(args, span, env, key),
        "dev" => dev(args, span, env, key),
        _ => Err(EvalError::at(
            span,
            format!("unknown legacy builtin `{name}`"),
        )),
    }
}

fn ao(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "ao", span)?;
    let fast = period_arg(args, 0, 5, "ao", span)?;
    let slow = period_arg(args, 1, 34, "ao", span)?;
    if fast == 0 || slow == 0 {
        return Ok(Value::Na);
    }
    let hl2 = hl2_value(env);
    let mut st = env.legacy_state(key, || LegacyState::Ao {
        fast: new_sma(),
        slow: new_sma(),
    });
    let LegacyState::Ao {
        fast: fast_state,
        slow: slow_state,
    } = &mut *st
    else {
        unreachable!("legacy.ao state must be Ao")
    };
    let fast_v = ta::sma_step(fast_state, hl2, fast);
    let slow_v = ta::sma_step(slow_state, hl2, slow);
    Ok(subtract(&fast_v, &slow_v))
}

fn apo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 3, "apo", span)?;
    let src = ta::src_val(&args[0]);
    let fast = period_arg(args, 1, 12, "apo", span)?;
    let slow = period_arg(args, 2, 26, "apo", span)?;
    if fast == 0 || slow == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Apo {
        fast: new_smoothed(),
        slow: new_smoothed(),
    });
    let LegacyState::Apo {
        fast: fast_state,
        slow: slow_state,
    } = &mut *st
    else {
        unreachable!("legacy.apo state must be Apo")
    };
    let fast_v = ta::smoothed_step(fast_state, src, fast, true);
    let slow_v = ta::smoothed_step(slow_state, src, slow, true);
    Ok(subtract(&fast_v, &slow_v))
}

fn aroon(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "aroon", span)?;
    let len = period_arg(args, 0, 14, "aroon", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let window = len + 1;
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::Aroon {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::Aroon { highs, lows } = &mut *st else {
        unreachable!("legacy.aroon state must be Aroon")
    };
    push_window(highs, high, window);
    push_window(lows, low, window);
    if highs.len() < window || lows.len() < window {
        return Ok(Value::Na);
    }
    if highs.iter().chain(lows.iter()).any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    // First occurrence wins on ties (strict `>`/`<` keeps the earlier index).
    let mut hh_i = 0usize;
    for (i, &v) in highs.iter().enumerate().skip(1) {
        if v > highs[hh_i] {
            hh_i = i;
        }
    }
    let mut ll_i = 0usize;
    for (i, &v) in lows.iter().enumerate().skip(1) {
        if v < lows[ll_i] {
            ll_i = i;
        }
    }
    let len_f = len as f64;
    let bars_since_hh = (window - 1 - hh_i) as f64;
    let bars_since_ll = (window - 1 - ll_i) as f64;
    let up = 100.0 * (len_f - bars_since_hh) / len_f;
    let down = 100.0 * (len_f - bars_since_ll) / len_f;
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        vec![to_value(down), to_value(up)],
    ))))
}

fn bb_pct(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "bb_pct", span)?;
    let len = period_arg(args, 0, 20, "bb_pct", span)?;
    let mult = number_arg(args, 1, 2.0, "bb_pct", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::BbPct {
        buf: VecDeque::new(),
    });
    let LegacyState::BbPct { buf } = &mut *st else {
        unreachable!("legacy.bb_pct state must be BbPct")
    };
    push_window(buf, close, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let variance = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / len as f64;
    let sd = variance.sqrt();
    let upper = mean + mult * sd;
    let lower = mean - mult * sd;
    if upper == lower {
        return Ok(Value::Float(50.0));
    }
    let pct = 100.0 * (close - lower) / (upper - lower);
    Ok(to_value(pct.clamp(0.0, 100.0)))
}

fn cmo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "cmo", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 14, "cmo", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let window = len + 1;
    let mut st = env.legacy_state(key, || LegacyState::Cmo {
        buf: VecDeque::new(),
    });
    let LegacyState::Cmo { buf } = &mut *st else {
        unreachable!("legacy.cmo state must be Cmo")
    };
    push_window(buf, src, window);
    if buf.len() < window || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mut up = 0.0;
    let mut down = 0.0;
    for (&a, &b) in buf.iter().zip(buf.iter().skip(1)) {
        let diff = b - a;
        if diff > 0.0 {
            up += diff;
        } else {
            down += -diff;
        }
    }
    let denom = up + down;
    if denom == 0.0 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value(100.0 * (up - down) / denom))
}

fn dev(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "dev", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 20, "dev", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Dev {
        buf: VecDeque::new(),
    });
    let LegacyState::Dev { buf } = &mut *st else {
        unreachable!("legacy.dev state must be Dev")
    };
    push_window(buf, src, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let mad = buf.iter().map(|v| (v - mean).abs()).sum::<f64>() / len as f64;
    Ok(to_value(mad))
}

// ─────────────────────────── helpers ───────────────────────────

fn new_sma() -> TaState {
    TaState::Sma {
        buf: VecDeque::new(),
        sum: 0.0,
        nan: 0,
    }
}

fn new_smoothed() -> TaState {
    TaState::Smoothed {
        prev: None,
        seed: Vec::new(),
    }
}

fn push_window(buf: &mut VecDeque<f64>, v: f64, cap: usize) {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front();
    }
}

fn to_value(f: f64) -> Value {
    if f.is_nan() {
        Value::Na
    } else {
        Value::Float(f)
    }
}

/// `a - b`, or `na` if either side is `na` (the smoothing steps return
/// `Float` or `Na` only).
fn subtract(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => to_value(x - y),
        _ => Value::Na,
    }
}

/// Deep clone for the per-bar memo: arrays would otherwise share their inner
/// `Rc<RefCell<Vec<Value>>>` between the memo and the caller.
fn clone_value(v: &Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
            items.borrow().iter().map(clone_value).collect(),
        ))),
        other => other.clone(),
    }
}

fn context_value(env: &Env, name: &str) -> f64 {
    env.get(name).map(ta::src_val).unwrap_or(f64::NAN)
}

/// Current `hl2`; falls back to `(high + low) / 2` when the derived series is
/// not bound (single-shot `eval_script` has no OHLCV context).
fn hl2_value(env: &Env) -> f64 {
    if let Some(v) = env.get("hl2") {
        let x = ta::src_val(v);
        if !x.is_nan() {
            return x;
        }
    }
    let high = env.get("high").map(ta::src_val).unwrap_or(f64::NAN);
    let low = env.get("low").map(ta::src_val).unwrap_or(f64::NAN);
    (high + low) * 0.5
}

fn check_arity(
    args: &[Value],
    min: usize,
    max: usize,
    name: &str,
    span: Span,
) -> Result<(), EvalError> {
    let got = args.len();
    if got < min || got > max {
        let expected = if min == max {
            format!("{min}")
        } else {
            format!("{min}..={max}")
        };
        return Err(EvalError::at(
            span,
            format!("`{name}` takes {expected} argument(s), got {got}"),
        ));
    }
    Ok(())
}

/// Integral value of a period argument, or `None` when it is `na`/fractional/
/// non-numeric (callers turn `None` into a spanned error).
fn period_value(v: &Value) -> Option<i64> {
    let f = match v {
        Value::Int(i) => return Some(*i),
        Value::Float(f) => *f,
        Value::Series(s) => s.current(),
        _ => return None,
    };
    if f.is_finite() && f.fract() == 0.0 {
        Some(f as i64)
    } else {
        None
    }
}

/// Period argument at `idx`, or `default` when absent. Integral `< 1` is
/// reported as `0` (caller returns `na`); anything non-integral is an error.
fn period_arg(
    args: &[Value],
    idx: usize,
    default: usize,
    name: &str,
    span: Span,
) -> Result<usize, EvalError> {
    match args.get(idx) {
        None => Ok(default),
        Some(v) => match period_value(v) {
            Some(i) if i >= 1 => Ok(i as usize),
            Some(_) => Ok(0),
            None => Err(EvalError::at(
                span,
                format!("`{name}` argument #{} must be a positive integer", idx + 1),
            )),
        },
    }
}

/// Numeric argument at `idx`, or `default` when absent/`na`. Series use their
/// current bar; bool/string/other are a spanned error.
fn number_arg(
    args: &[Value],
    idx: usize,
    default: f64,
    name: &str,
    span: Span,
) -> Result<f64, EvalError> {
    match args.get(idx) {
        None | Some(Value::Na) => Ok(default),
        Some(Value::Int(i)) => Ok(*i as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(Value::Series(s)) => Ok(s.current()),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a number", idx + 1),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{builtin_tag, LEGACY_NAMES};

    #[test]
    fn tag_table_matches_names() {
        assert_eq!(LEGACY_NAMES.len(), 6);
        for name in LEGACY_NAMES {
            assert_eq!(
                builtin_tag(name),
                Some(match *name {
                    "ao" => "legacy.ao",
                    "apo" => "legacy.apo",
                    "aroon" => "legacy.aroon",
                    "bb_pct" => "legacy.bb_pct",
                    "cmo" => "legacy.cmo",
                    "dev" => "legacy.dev",
                    _ => unreachable!(),
                })
            );
        }
        assert_eq!(builtin_tag("sma"), None);
        assert_eq!(builtin_tag("ao "), None);
    }
}
