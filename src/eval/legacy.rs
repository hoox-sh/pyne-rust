// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Bare legacy indicators: `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev`
//! (batch 1) plus `dpo`, `emv`, `stochrsi`, `uo`, `kst`, `klinger`
//! (batch 2).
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
//! Batch 2 (see the per-function doc comments for the exact shape):
//!
//! - `dpo(length=20)`: `close[t - length//2] - sma(close, length)`; `na`
//!   until the `length`-bar close window is clean. This is the actual PYNE
//!   incremental form (`window[- (length//2 + 1)]`, i.e. `length//2` bars
//!   back); the classic "displace by `length/2 + 1`" wording counts the
//!   window edge differently.
//! - `emv(length=14)`: classic ease of movement
//!   `((high+low)/2 - (prevHigh+prevLow)/2) * (high-low) / volume`, then an
//!   SMA over the last `length` *valid* samples. PYNE computes
//!   `(distance / boxHeight) * (high-low) / volume`, whose `boxHeight`
//!   cancels to `distance / volume` — a deliberate divergence (documented on
//!   the function).
//! - `stochrsi(rsi_length=14, stoch_length=14)`: Wilder `ta.rsi` followed by
//!   `%K = 100 * (rsi - min) / (max - min)` over the last `stoch_length`
//!   valid RSI values; a flat RSI range → `50.0`. Scalar, not a dict.
//! - `uo(n1=7, n2=14, n3=28)`: Williams' ultimate oscillator,
//!   `100 * (4*a1 + 2*a2 + a3) / 7`, with per-bar
//!   `bp = close - min(low, prevClose)`,
//!   `tr = max(high, prevClose) - min(low, prevClose)`; `na` until more than
//!   `max(n1,n2,n3)` samples have been seen (the first sample has no
//!   previous close).
//! - `kst(l1=10, l2=15, l3=20, l4=30)`: `(roc1 + 2*roc2 + 3*roc3 + 4*roc4) / 10`
//!   with PYNE's ROC `(close - close[t-(len-1)]) / close[t-(len-1)] * 100`
//!   (lookback `len-1`, not `ta.roc`'s `len`); no smoothing.
//! - `klinger(fast=34, slow=55)`: classic Klinger, `vf = volume *
//!   |2*(DM/CM - 1)| * trend * 100` with `DM = high-low`,
//!   `CM = CM_prev + DM` while the `hlc3` trend persists else
//!   `DM_prev + DM`; `KO = ema(vf, fast) - ema(vf, slow)`. PYNE's `ta.klinger`
//!   instead EMA-smooths the *cumulative signed volume*, a different
//!   indicator (documented on the function).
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

/// The bare legacy indicator names (batch 1 + batch 2).
pub(crate) const LEGACY_NAMES: &[&str] = &[
    "ao", "apo", "aroon", "bb_pct", "cmo", "dev", "dpo", "emv", "stochrsi", "uo", "kst", "klinger",
];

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
        "dpo" => "legacy.dpo",
        "emv" => "legacy.emv",
        "stochrsi" => "legacy.stochrsi",
        "uo" => "legacy.uo",
        "kst" => "legacy.kst",
        "klinger" => "legacy.klinger",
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
    /// `dpo`: close window of `max(length, length//2 + 1)` samples.
    Dpo { buf: VecDeque<f64> },
    /// `emv`: previous high/low plus a ring of the last `length` valid
    /// per-bar samples (na samples are skipped, PYNE-style).
    Emv {
        prev_h: Option<f64>,
        prev_l: Option<f64>,
        window: VecDeque<f64>,
    },
    /// `stochrsi`: Wilder RSI state plus a ring of the last `stoch_length`
    /// valid RSI values.
    StochRsi { rsi: TaState, ring: VecDeque<f64> },
    /// `uo`: previous close plus a ring of `(bp, tr)` pairs (NaN = missing).
    Uo {
        prev_close: Option<f64>,
        window: VecDeque<(f64, f64)>,
    },
    /// `kst`: close window of `max(lengths)` samples.
    Kst { buf: VecDeque<f64> },
    /// `klinger`: `hlc3` trend/CM recurrence plus the fast/slow EMA legs over
    /// the volume force.
    Klinger {
        prev_hlc: Option<f64>,
        prev_trend: f64,
        prev_dm: f64,
        cm: f64,
        fast: TaState,
        slow: TaState,
    },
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
        "dpo" => dpo(args, span, env, key),
        "emv" => emv(args, span, env, key),
        "stochrsi" => stochrsi(args, span, env, key),
        "uo" => uo(args, span, env, key),
        "kst" => kst(args, span, env, key),
        "klinger" => klinger(args, span, env, key),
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

/// `dpo(length=20)` = `close[t - length//2] - sma(close, length)`.
///
/// PYNE `_dpo_inc_update` keeps `max(length, length//2 + 1)` closes and reads
/// `window[-(length//2 + 1)]`, which is exactly `length//2` bars before the
/// current close. Strict on `na`: any `na` in the `length`-bar window → `na`.
fn dpo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "dpo", span)?;
    let len = period_arg(args, 0, 20, "dpo", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let cap = len.max(len / 2 + 1);
    let mut st = env.legacy_state(key, || LegacyState::Dpo {
        buf: VecDeque::new(),
    });
    let LegacyState::Dpo { buf } = &mut *st else {
        unreachable!("legacy.dpo state must be Dpo")
    };
    push_window(buf, close, cap);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let displaced = buf[buf.len() - 1 - len / 2];
    Ok(to_value(displaced - mean))
}

/// `emv(length=14)` = classic ease of movement, SMA-smoothed over the last
/// `length` valid samples.
///
/// Per-bar sample (PYNE guards): `na` on the first bar, a missing/`na`
/// high/low/volume, zero volume, or a zero-height bar. Otherwise
/// `distance * (high - low) / volume` with
/// `distance = (high+low)/2 - (prevHigh+prevLow)/2`.
///
/// Divergence from PYNE: `_emv` computes
/// `(distance / boxHeight) * (high - low) / volume`, so its `boxHeight`
/// cancels and it actually returns `distance / volume`. This port keeps the
/// classic `distance * (high - low) / volume` factor the card asks for; the
/// two differ by `high - low` whenever the bar has height.
fn emv(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "emv", span)?;
    let len = period_arg(args, 0, 14, "emv", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let volume = context_value(env, "volume");
    let mut st = env.legacy_state(key, || LegacyState::Emv {
        prev_h: None,
        prev_l: None,
        window: VecDeque::new(),
    });
    let LegacyState::Emv {
        prev_h,
        prev_l,
        window,
    } = &mut *st
    else {
        unreachable!("legacy.emv state must be Emv")
    };
    let box_height = high - low;
    let sample = match (*prev_h, *prev_l) {
        (Some(ph), Some(pl))
            if !high.is_nan()
                && !low.is_nan()
                && !volume.is_nan()
                && !ph.is_nan()
                && !pl.is_nan()
                && volume != 0.0
                && box_height != 0.0 =>
        {
            let distance = (high + low) * 0.5 - (ph + pl) * 0.5;
            Some(distance * box_height / volume)
        }
        _ => None,
    };
    if !high.is_nan() {
        *prev_h = Some(high);
    }
    if !low.is_nan() {
        *prev_l = Some(low);
    }
    if let Some(s) = sample {
        push_window(window, s, len);
    }
    if window.len() < len {
        return Ok(Value::Na);
    }
    let mean = window.iter().sum::<f64>() / len as f64;
    Ok(to_value(mean))
}

/// `stochrsi(rsi_length=14, stoch_length=14)` = Wilder RSI, then
/// `%K = 100 * (rsi - min) / (max - min)` over the last `stoch_length` valid
/// RSI values; a flat range → `50.0`.
///
/// Divergence from PYNE: `_builtin_ta_stochrsi` returns a dict
/// `{stochrsi, signal}`, uses a simple (non-Wilder) RSI, and maps a flat
/// range to `0.0`. The card specifies a scalar, Wilder RSI and `50.0`, so
/// this port returns a bare float. An `na` close follows `ta.rsi` here: the
/// shared `rsi_step` yields `na` on the `na` bar and the next one, then the
/// RSI resumes from the current close (the valid-RSI ring is not advanced).
fn stochrsi(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "stochrsi", span)?;
    let rsi_len = period_arg(args, 0, 14, "stochrsi", span)?;
    let stoch_len = period_arg(args, 1, 14, "stochrsi", span)?;
    if rsi_len == 0 || stoch_len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::StochRsi {
        rsi: new_rsi(),
        ring: VecDeque::new(),
    });
    let LegacyState::StochRsi { rsi, ring } = &mut *st else {
        unreachable!("legacy.stochrsi state must be StochRsi")
    };
    let rsi_f = match ta::rsi_step(rsi, close, rsi_len) {
        Value::Float(f) => f,
        _ => return Ok(Value::Na),
    };
    push_window(ring, rsi_f, stoch_len);
    if ring.len() < stoch_len {
        return Ok(Value::Na);
    }
    let mut hi = f64::NEG_INFINITY;
    let mut lo = f64::INFINITY;
    for &v in ring.iter() {
        hi = hi.max(v);
        lo = lo.min(v);
    }
    let range = hi - lo;
    if range == 0.0 {
        return Ok(Value::Float(50.0));
    }
    Ok(to_value(100.0 * (rsi_f - lo) / range))
}

/// `uo(n1=7, n2=14, n3=28)` = `100 * (4*a1 + 2*a2 + a3) / 7`.
///
/// Per-bar `bp = close - min(low, prevClose)` and
/// `tr = max(high, prevClose) - min(low, prevClose)` (PYNE `_uo_avg`); each
/// `a` is the `bp`/`tr` ratio over its window. `na` until more than
/// `max(n1,n2,n3)` samples exist, because the oldest sample has no previous
/// close; a zero `tr` window → `na`.
fn uo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "uo", span)?;
    let n1 = period_arg(args, 0, 7, "uo", span)?;
    let n2 = period_arg(args, 1, 14, "uo", span)?;
    let n3 = period_arg(args, 2, 28, "uo", span)?;
    if n1 == 0 || n2 == 0 || n3 == 0 {
        return Ok(Value::Na);
    }
    let need = n1.max(n2).max(n3);
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Uo {
        prev_close: None,
        window: VecDeque::new(),
    });
    let LegacyState::Uo { prev_close, window } = &mut *st else {
        unreachable!("legacy.uo state must be Uo")
    };
    let pair = match *prev_close {
        Some(pc) if !pc.is_nan() && !high.is_nan() && !low.is_nan() && !close.is_nan() => {
            let low_ref = low.min(pc);
            let high_ref = high.max(pc);
            (close - low_ref, high_ref - low_ref)
        }
        _ => (f64::NAN, f64::NAN),
    };
    *prev_close = Some(close);
    push_pair_window(window, pair, need);
    if window.len() < need {
        return Ok(Value::Na);
    }
    let avg = |length: usize| -> Option<f64> {
        let mut bp = 0.0;
        let mut tr = 0.0;
        for &(b, t) in window.iter().skip(window.len() - length) {
            if b.is_nan() || t.is_nan() {
                return None;
            }
            bp += b;
            tr += t;
        }
        if tr == 0.0 {
            None
        } else {
            Some(bp / tr)
        }
    };
    let (Some(a1), Some(a2), Some(a3)) = (avg(n1), avg(n2), avg(n3)) else {
        return Ok(Value::Na);
    };
    Ok(to_value(100.0 * (4.0 * a1 + 2.0 * a2 + a3) / 7.0))
}

/// `kst(l1=10, l2=15, l3=20, l4=30)` =
/// `(roc1 + 2*roc2 + 3*roc3 + 4*roc4) / 10`.
///
/// ROC follows PYNE's `_kst_inc_update`: `(close - close[t-(len-1)]) /
/// close[t-(len-1)] * 100` (lookback `len-1`, not `ta.roc`'s `len`); a zero
/// base yields `0.0`. No smoothing. `na` until `max(lengths)` closes are in
/// the window and every base is clean.
fn kst(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 4, "kst", span)?;
    let lengths = [
        period_arg(args, 0, 10, "kst", span)?,
        period_arg(args, 1, 15, "kst", span)?,
        period_arg(args, 2, 20, "kst", span)?,
        period_arg(args, 3, 30, "kst", span)?,
    ];
    if lengths.contains(&0) {
        return Ok(Value::Na);
    }
    let keep = lengths.iter().copied().max().unwrap_or(0);
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Kst {
        buf: VecDeque::new(),
    });
    let LegacyState::Kst { buf } = &mut *st else {
        unreachable!("legacy.kst state must be Kst")
    };
    push_window(buf, close, keep);
    if buf.len() < keep || close.is_nan() {
        return Ok(Value::Na);
    }
    let mut rocs = [0.0f64; 4];
    for (slot, &len) in rocs.iter_mut().zip(lengths.iter()) {
        let base = buf[buf.len() - len];
        if base.is_nan() {
            return Ok(Value::Na);
        }
        *slot = if base == 0.0 {
            0.0
        } else {
            (close - base) / base * 100.0
        };
    }
    let value = (rocs[0] + 2.0 * rocs[1] + 3.0 * rocs[2] + 4.0 * rocs[3]) / 10.0;
    Ok(to_value(value))
}

/// `klinger(fast=34, slow=55)` = classic Klinger oscillator.
///
/// `hlc3 = (high+low+close)/3`, `trend = sign(hlc3 - prevHlc3)`,
/// `dm = high-low`, `cm = cm_prev + dm` while the trend is unchanged else
/// `dm_prev + dm`, and
/// `vf = volume * |2*(dm/cm - 1)| * trend * 100`; the oscillator is
/// `ema(vf, fast) - ema(vf, slow)` (SMA-seeded EMAs, like `ta.ema`).
///
/// Divergence from PYNE: `_builtin_ta_klinger` EMA-smooths the *cumulative
/// signed volume* (`cum += sign(close-prevClose)*volume`) and subtracts the
/// two EMAs of that cumulant — a different indicator that ignores high/low
/// and the CM/DM force. This port implements the classic volume-force form
/// the card asks for. A zero `dm` bar contributes `vf = 0`; a missing OHLCV
/// sample returns `na` without advancing the recurrence.
fn klinger(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "klinger", span)?;
    let fast_len = period_arg(args, 0, 34, "klinger", span)?;
    let slow_len = period_arg(args, 1, 55, "klinger", span)?;
    if fast_len == 0 || slow_len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let volume = context_value(env, "volume");
    if high.is_nan() || low.is_nan() || close.is_nan() || volume.is_nan() {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Klinger {
        prev_hlc: None,
        prev_trend: 0.0,
        prev_dm: 0.0,
        cm: 0.0,
        fast: new_smoothed(),
        slow: new_smoothed(),
    });
    let LegacyState::Klinger {
        prev_hlc,
        prev_trend,
        prev_dm,
        cm,
        fast,
        slow,
    } = &mut *st
    else {
        unreachable!("legacy.klinger state must be Klinger")
    };
    let hlc = (high + low + close) / 3.0;
    let dm = high - low;
    let trend = match *prev_hlc {
        Some(prev) if hlc > prev => 1.0,
        Some(prev) if hlc < prev => -1.0,
        Some(_) => 0.0,
        None => 0.0,
    };
    let next_cm = match *prev_hlc {
        None => dm,
        Some(_) if trend == *prev_trend => *cm + dm,
        Some(_) => *prev_dm + dm,
    };
    // Canonical Klinger force: VF = volume * |2*(DM/CM - 1)| * trend * 100.
    let vf = if dm == 0.0 {
        0.0
    } else {
        volume * (2.0 * (dm / next_cm - 1.0)).abs() * trend * 100.0
    };
    *prev_hlc = Some(hlc);
    *prev_trend = trend;
    *prev_dm = dm;
    *cm = next_cm;
    let fast_v = ta::smoothed_step(fast, vf, fast_len, true);
    let slow_v = ta::smoothed_step(slow, vf, slow_len, true);
    Ok(subtract(&fast_v, &slow_v))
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

fn new_rsi() -> TaState {
    TaState::Rsi {
        prev: None,
        avg_gain: None,
        avg_loss: None,
        seed_gain: Vec::new(),
        seed_loss: Vec::new(),
    }
}

fn push_window(buf: &mut VecDeque<f64>, v: f64, cap: usize) {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front();
    }
}

fn push_pair_window(buf: &mut VecDeque<(f64, f64)>, v: (f64, f64), cap: usize) {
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
        assert_eq!(LEGACY_NAMES.len(), 12);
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
                    "dpo" => "legacy.dpo",
                    "emv" => "legacy.emv",
                    "stochrsi" => "legacy.stochrsi",
                    "uo" => "legacy.uo",
                    "kst" => "legacy.kst",
                    "klinger" => "legacy.klinger",
                    _ => unreachable!(),
                })
            );
        }
        assert_eq!(builtin_tag("sma"), None);
        assert_eq!(builtin_tag("ao "), None);
    }
}
