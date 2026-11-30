// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `ta.*` — technical analysis builtins with per-call-site state.
//!
//! State lives in the bar session (`BarSession::ta`), keyed by the call
//! expression's span start, so every call site evolves independently and state
//! resets on each `eval_bars` run. A site evaluated twice in one bar (e.g.
//! inside an `if`) is memoized — the second call returns the cached value
//! without advancing state (Pine: call `ta.*` unconditionally).
//!
//! Window semantics (`na` is NaN internally): `sma`/`ema`/`rma`/`stdev` go
//! `na` while any window sample is na; `highest`/`lowest` skip `na` and go
//! `na` only when the window is entirely na. `ema`/`rma` seed from an SMA of
//! the first `length` non-na samples; `rsi` seeds from the SMA of the first
//! `length` gains/losses. `ta.tr` is stateless (prev close comes from the
//! OHLCV series history; bar 0 uses `high - low`). `ta.sar` holds the
//! Wilder acceleration state per call site (seed on the first bar, emit the
//! seed on the second, flip against the unclamped sar thereafter).
//! `ta.pivotlow`/`ta.pivothigh` hold a `left + right + 1` sample window;
//! na samples count towards the warm-up, na neighbours are skipped in the
//! confirmation scan, na center yields na.

use super::{Env, EvalError, Value};
use crate::lexer::Span;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub(crate) enum TaState {
    Sma {
        buf: VecDeque<f64>,
        sum: f64,
        nan: usize,
    },
    Smoothed {
        prev: Option<f64>,
        seed: Vec<f64>,
    },
    Stdev {
        buf: VecDeque<f64>,
    },
    Extreme {
        buf: VecDeque<f64>,
    },
    Prev {
        prev: Option<f64>,
    },
    Ago {
        buf: VecDeque<f64>,
    },
    Cross {
        prev_a: Option<f64>,
        prev_b: Option<f64>,
    },
    BarsSince {
        last_true: Option<u64>,
    },
    ValueWhen {
        hits: Vec<f64>,
    },
    Monotonic {
        buf: VecDeque<f64>,
    },
    Atr {
        prev_atr: Option<f64>,
        seed: Vec<f64>,
    },
    Rsi {
        prev: Option<f64>,
        avg_gain: Option<f64>,
        avg_loss: Option<f64>,
        seed_gain: Vec<f64>,
        seed_loss: Vec<f64>,
    },
    /// Windowed argmax/argmin offset (0 = current bar, negative = past).
    ExtremeIdx {
        buf: VecDeque<f64>,
    },
    Wma {
        buf: VecDeque<f64>,
    },
    Bb {
        buf: VecDeque<f64>,
    },
    /// EMA state reused for fast/slow/signal lines of ta.macd.
    Macd {
        fast: EmaSeed,
        slow: EmaSeed,
        signal: EmaSeed,
    },
    /// `ta.stoch` window of highs/lows (current bar's source is used as-is).
    Stoch {
        h: VecDeque<f64>,
        l: VecDeque<f64>,
    },
    /// `ta.dmi`: split DI leg (+DI/-DI) and ADX leg, each with its own
    /// previous-bar and RMA seed state (PYNE `_dmi_inc_update` keeps two
    /// independent legs; bar 0 uses 0.0 DM in the DI leg, na in the ADX leg).
    Dmi {
        di: Box<DmiLeg>,
        adx: Box<AdxLeg>,
    },
    /// `ta.supertrend`: ATR (Wilder RMA of TR) plus previous close.
    Supertrend {
        seen: bool,
        prev_c: Option<f64>,
        atr: RmaSeed,
    },
    /// `ta.kc` / `ta.kcw` Keltner state; middle = EMA(source) (hold-on-na),
    /// band width from TR via Wilder RMA. `kcw` uses its own call-site state.
    Kc {
        ema: RmaSeed,
        atr: RmaSeed,
        seen: bool,
        prev_c: Option<f64>,
    },
    /// `ta.linreg` raw window (skip-na OLS on read).
    Linreg {
        buf: VecDeque<f64>,
    },
    /// `ta.alma` raw window (weights rebuilt per bar, O(length)).
    Alma {
        buf: VecDeque<f64>,
    },
    /// `ta.vwma` window with running sums (na-tainted pairs excluded).
    Vwma {
        src: VecDeque<f64>,
        vol: VecDeque<f64>,
        sum_pv: f64,
        sum_vol: f64,
        na_count: usize,
    },
    /// `ta.swma` fixed 4-bar window.
    Swma {
        buf: VecDeque<f64>,
    },
    /// `ta.sar` — Parabolic SAR, PYNE `_sar_inc_update` bar role: first
    /// valid bar seeds (`sar = low`, `ep = high`, trend long) and returns
    /// na; the second bar emits the seed value; from bar 3, Wilder's step
    /// with EP/AF updated before the reversal check, the reversal against
    /// the unclamped sar, clamp to the previous two bars on non-reversal.
    /// na high/low on/after seeding holds the previous sar.
    Sar {
        started: bool,
        emitted: bool,
        sar: f64,
        ep: f64,
        trend: i8,
        af: f64,
        l1: f64,
        l2: f64,
        h1: f64,
        h2: f64,
    },
    /// `ta.pivotlow` / `ta.pivothigh` — left+right confirmation window,
    /// PYNE `_pivotlow_inc_update` / `_pivothigh_inc_update`. `n` counts
    /// every bar (na samples included) for the warm-up gate; `window` holds
    /// the last `left + right + 1` samples; the center is `window[left]`.
    /// Left neighbours may tie (left-side reject is strict `<`/`>`), right
    /// neighbours may not (right-side reject is `<=`/`>=`); na neighbours
    /// are skipped; a na center yields na.
    Pivot {
        window: VecDeque<f64>,
        n: u64,
        left: i64,
        right: i64,
    },
    /// `ta.cum` running sum; `na` samples contribute 0 (PYNE parity).
    Cum {
        sum: f64,
    },
    /// `ta.dema` — two cascaded EMAs; output `2*e1 - e2`.
    Dema {
        e1: EmaSeed,
        e2: EmaSeed,
    },
    /// `ta.tema` — three cascaded EMAs; output `3*e1 - 3*e2 + e3`.
    Tema {
        e1: EmaSeed,
        e2: EmaSeed,
        e3: EmaSeed,
    },
    /// `ta.hma` — half/full WMAs plus an outer WMA over `sqrt(length)`.
    Hma {
        half: VecDeque<f64>,
        full: VecDeque<f64>,
        outer: VecDeque<f64>,
    },
    /// `ta.cci` — typical-price window; needs `length` valid samples.
    Cci {
        buf: VecDeque<f64>,
    },
    /// `ta.willr` — highest-high / lowest-low windows over `length`.
    Willr {
        hh: VecDeque<f64>,
        ll: VecDeque<f64>,
    },
}

/// PYNE `_rma_state_step` kernel: SMA-seeded RMA where an `na` sample before
/// seeding is skipped (seed never progresses on `na`), and an `na` sample
/// after seeding returns the previous value (holds, does not advance).
/// Distinct from [`rma_seed`], which returns `na` on `na` input at any stage.
#[derive(Clone, Debug, Default)]
pub(crate) struct RmaSeed {
    prev: Option<f64>,
    seed: Vec<f64>,
}

impl RmaSeed {
    fn seeded(&self) -> bool {
        self.prev.is_some()
    }

    /// Step, but a NaN sample yields `None` without touching state — the
    /// `_atr_inc_update` behavior (the whole bar returns na, the RMA does
    /// not advance). Used for the TR input of kc/supertrend.
    fn step_skip_nan(&mut self, x: f64, len: usize, alpha: f64) -> Option<f64> {
        if x.is_nan() {
            return None;
        }
        self.step(x, len, alpha)
    }

    /// Step the kernel; `None` means "not seeded yet" (na out).
    fn step(&mut self, x: f64, len: usize, alpha: f64) -> Option<f64> {
        if x.is_nan() {
            return self.prev;
        }
        match self.prev {
            Some(p) => {
                let v = x * alpha + p * (1.0 - alpha);
                self.prev = Some(v);
                Some(v)
            }
            None => {
                self.seed.push(x);
                if self.seed.len() < len {
                    return None;
                }
                let m = self.seed.iter().sum::<f64>() / len as f64;
                self.prev = Some(m);
                Some(m)
            }
        }
    }
}

/// One DI leg of `ta.dmi`: previous bar + three SMA-seeded RMAs.
#[derive(Clone, Debug, Default)]
pub(crate) struct DmiLeg {
    prev: Option<(f64, f64, f64)>,
    atr: RmaSeed,
    plus_dm: RmaSeed,
    minus_dm: RmaSeed,
}

/// The ADX leg of `ta.dmi`: same previous-bar and RMA shape, plus a bar
/// counter for the ADX warm-up gate and a fourth RMA for DX.
#[derive(Clone, Debug, Default)]
pub(crate) struct AdxLeg {
    prev: Option<(f64, f64, f64)>,
    /// Bar counter (1-based) for the ADX leg warm-up gate.
    n: u64,
    atr: RmaSeed,
    plus_dm: RmaSeed,
    minus_dm: RmaSeed,
    dx: RmaSeed,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EmaSeed {
    prev: Option<f64>,
    seed: Vec<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrossKind {
    Over,
    Under,
    Either,
}

pub(crate) const TA_MEMBERS: &[&str] = &[
    "sma",
    "ema",
    "rma",
    "stdev",
    "stdev.p",
    "highest",
    "lowest",
    "change",
    "mom",
    "crossover",
    "crossunder",
    "cross",
    "barssince",
    "valuewhen",
    "rising",
    "falling",
    "atr",
    "tr",
    "rsi",
    "highestbars",
    "lowestbars",
    "wma",
    "bb",
    "bbw",
    "macd",
    "stoch",
    "dmi",
    "supertrend",
    "kc",
    "kcw",
    "linreg",
    "vwma",
    "alma",
    "swma",
    "sar",
    "pivotlow",
    "pivothigh",
    "cum",
    "roc",
    "dema",
    "tema",
    "hma",
    "cci",
    "willr",
];

/// Entry point. `tag` is the member name without the `ta.` prefix.
pub(crate) fn call(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    call_site(tag, args, span, env, None, None)
}

/// IR entry point with pre-assigned flat state-site slots for this call
/// (`ta_site` for the ta-state slot, `series_site` for the result series).
pub(crate) fn call_site(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    ta_site: Option<u32>,
    series_site: Option<u32>,
) -> Result<Value, EvalError> {
    let bar = env.bar_index() as u64;
    let key = ta_site.map_or_else(
        || crate::eval::SiteKey::Span(span.start, span.end),
        crate::eval::SiteKey::Slot,
    );
    let series_key = series_site.map_or_else(
        || crate::eval::SiteKey::Span(span.start, span.end),
        crate::eval::SiteKey::Slot,
    );

    if let Some((memo_bar, memo_val)) = env.ta_memo_get(key) {
        if memo_bar == bar {
            return Ok(memo_val);
        }
    }

    let result = dispatch(tag, args, span, env, key, series_key)?;
    env.ta_memo_set(key, bar, deep_clone_value(&result));
    Ok(result)
}

fn dispatch(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: crate::eval::SiteKey,
    series_key: crate::eval::SiteKey,
) -> Result<Value, EvalError> {
    match tag {
        "sma" => {
            let (src, len) = source_and_length(args, "ta.sma", span)?;
            let mut st = env.ta_state(key, || TaState::Sma {
                buf: VecDeque::new(),
                sum: 0.0,
                nan: 0,
            });
            Ok(sma_step(&mut st, src, len))
        }
        "ema" => smoothed(env, key, args, true, "ta.ema", span),
        "rma" => smoothed(env, key, args, false, "ta.rma", span),
        "stdev" | "stdev.p" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!("ta.stdev takes 2 or 3 arguments, got {}", args.len()),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_value(&args[1]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "ta.stdev: length must be a positive integer",
                    ))
                }
            };
            let biased = if tag == "stdev.p" {
                true
            } else {
                match args.get(2) {
                    None => true, // PYNE parity: population by default
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Na) => true,
                    Some(Value::Int(i)) => *i != 0,
                    Some(Value::Float(f)) => *f != 0.0,
                    Some(Value::Series(s)) => {
                        let f = s.current();
                        !f.is_nan() && f != 0.0
                    }
                    Some(_) => return Err(EvalError::at(span, "ta.stdev: biased must be a bool")),
                }
            };
            let mut st = env.ta_state(key, || TaState::Stdev {
                buf: VecDeque::new(),
            });
            if let TaState::Stdev { buf, .. } = &mut *st {
                push_window(buf, src, len);
                return Ok(stddev_of(buf, len, biased));
            }
            unreachable!()
        }
        "highest" | "lowest" => {
            let name = if tag == "highest" {
                "ta.highest"
            } else {
                "ta.lowest"
            };
            let (src, len) = source_and_length(args, name, span)?;
            let want_max = tag == "highest";
            let mut st = env.ta_state(key, || TaState::Extreme {
                buf: VecDeque::new(),
            });
            if let TaState::Extreme { buf, .. } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len {
                    return Ok(Value::Na);
                }
                let vals: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                if vals.is_empty() {
                    return Ok(Value::Na);
                }
                let best = if want_max {
                    vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                } else {
                    vals.iter().copied().fold(f64::INFINITY, f64::min)
                };
                return Ok(Value::Float(best));
            }
            unreachable!()
        }
        "change" => {
            let (src,) = one_source(args, "ta.change", span)?;
            let mut st = env.ta_state(key, || TaState::Prev { prev: None });
            if let TaState::Prev { prev } = &mut *st {
                let out = match *prev {
                    Some(p) if !p.is_nan() && !src.is_nan() => Value::Float(src - p),
                    Some(_) => Value::Na,
                    None => Value::Na,
                };
                *prev = Some(src);
                return Ok(out);
            }
            unreachable!()
        }
        "mom" => {
            let (src, len) = source_and_length(args, "ta.mom", span)?;
            let mut st = env.ta_state(key, || TaState::Ago {
                buf: VecDeque::new(),
            });
            if let TaState::Ago { buf } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Na);
                }
                let back = buf[0];
                return Ok(if src.is_nan() || back.is_nan() {
                    Value::Na
                } else {
                    Value::Float(src - back)
                });
            }
            unreachable!()
        }
        // PYNE `_roc_inc_update`: 100 * (src - src[len]) / src[len];
        // na when history is short, the back value is 0/na, or src is na.
        "roc" => {
            let (src, len) = source_and_length(args, "ta.roc", span)?;
            let mut st = env.ta_state(key, || TaState::Ago {
                buf: VecDeque::new(),
            });
            if let TaState::Ago { buf } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Na);
                }
                let back = buf[0];
                return Ok(if src.is_nan() || back.is_nan() || back == 0.0 {
                    Value::Na
                } else {
                    Value::Float(100.0 * (src - back) / back)
                });
            }
            unreachable!()
        }
        // PYNE `_cum_inc_update`: running sum; `na` contributes 0;
        // never na (all-na still yields 0.0).
        "cum" => {
            let (src,) = one_source(args, "ta.cum", span)?;
            let mut st = env.ta_state(key, || TaState::Cum { sum: 0.0 });
            if let TaState::Cum { sum } = &mut *st {
                if !src.is_nan() {
                    *sum += src;
                }
                return Ok(Value::Float(*sum));
            }
            unreachable!()
        }
        "crossover" | "crossunder" | "cross" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!("ta.{tag} takes 2 arguments, got {}", args.len()),
                ));
            }
            let (a, b) = (src_val(&args[0]), src_val(&args[1]));
            let kind = match tag {
                "crossover" => CrossKind::Over,
                "crossunder" => CrossKind::Under,
                _ => CrossKind::Either,
            };
            let mut st = env.ta_state(key, || TaState::Cross {
                prev_a: None,
                prev_b: None,
            });
            Ok(Value::Bool(cross_step(&mut st, a, b, kind)))
        }
        "barssince" => {
            let (cond,) = one_source(args, "ta.barssince", span)?;
            let truthy = !cond.is_nan() && cond != 0.0;
            let bar = env.bar_index() as u64;
            let mut st = env.ta_state(key, || TaState::BarsSince { last_true: None });
            if let TaState::BarsSince { last_true } = &mut *st {
                if truthy {
                    *last_true = Some(bar);
                    return Ok(Value::Int(0));
                }
                return Ok(match *last_true {
                    Some(t) => Value::Int((bar - t) as i64),
                    None => Value::Na,
                });
            }
            unreachable!()
        }
        "valuewhen" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!("ta.valuewhen takes 2 or 3 arguments, got {}", args.len()),
                ));
            }
            let occurrence = match args.get(2) {
                None => 0usize,
                Some(Value::Na) => 0,
                Some(v) => match period_value(v) {
                    Some(i) if i >= 0 => i as usize,
                    _ => {
                        return Err(EvalError::at(
                            span,
                            "ta.valuewhen: occurrence must be a non-negative integer",
                        ))
                    }
                },
            };
            let cond = src_val(&args[0]);
            let truthy = !cond.is_nan() && cond != 0.0;
            let src = src_val(&args[1]);
            let mut st = env.ta_state(key, || TaState::ValueWhen { hits: Vec::new() });
            if let TaState::ValueWhen { hits } = &mut *st {
                if truthy {
                    hits.push(src);
                }
                if hits.len() > occurrence {
                    let v = hits[hits.len() - 1 - occurrence];
                    return Ok(if v.is_nan() {
                        Value::Na
                    } else {
                        Value::Float(v)
                    });
                }
                return Ok(Value::Na);
            }
            unreachable!()
        }
        "rising" | "falling" => {
            let name = if tag == "rising" {
                "ta.rising"
            } else {
                "ta.falling"
            };
            let (src, len) = source_and_length(args, name, span)?;
            let rising = tag == "rising";
            let mut st = env.ta_state(key, || TaState::Monotonic {
                buf: VecDeque::new(),
            });
            if let TaState::Monotonic { buf, .. } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Bool(false));
                }
                let ok = buf.iter().zip(buf.iter().skip(1)).all(
                    |(a, b)| {
                        if rising {
                            a < b
                        } else {
                            a > b
                        }
                    },
                );
                return Ok(Value::Bool(ok));
            }
            unreachable!()
        }
        "highestbars" | "lowestbars" => {
            let want_max = tag == "highestbars";
            let name = if want_max {
                "ta.highestbars"
            } else {
                "ta.lowestbars"
            };
            let (src, len) = bars_args(args, name, want_max, span, env)?;
            let mut st = env.ta_state(key, || TaState::ExtremeIdx {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::ExtremeIdx { buf, .. } = &mut *st else {
                    unreachable!()
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    // rightmost occurrence wins on ties (matches PYNE/Pine)
                    let mut best: Option<usize> = None;
                    for (i, v) in buf.iter().enumerate() {
                        if v.is_nan() {
                            continue;
                        }
                        let better = match best {
                            None => true,
                            Some(b) => {
                                if want_max {
                                    *v >= buf[b]
                                } else {
                                    *v <= buf[b]
                                }
                            }
                        };
                        if better {
                            best = Some(i);
                        }
                    }
                    match best {
                        None => f64::NAN,
                        Some(i) => {
                            let back = buf.len() - 1 - i;
                            if back == 0 {
                                0.0
                            } else {
                                -(back as f64)
                            }
                        }
                    }
                }
            };
            drop(st);
            Ok(super::make_series(env, series_key, out))
        }
        "wma" => {
            let (src, len) = source_and_length(args, "ta.wma", span)?;
            let mut st = env.ta_state(key, || TaState::Wma {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Wma { buf } = &mut *st {
                push_window(buf, src, len);
                return Ok(to_value(wma_of(buf, len)));
            }
            unreachable!()
        }
        "bb" | "bbw" => {
            let name = if tag == "bb" { "ta.bb" } else { "ta.bbw" };
            if args.len() != 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "`{name}` takes exactly 3 arguments (source, length, mult), got {}",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = int_arg(args, 1, name, span)?;
            let mult = num_arg_at(args, 2, name, span)?;
            let mut st = env.ta_state(key, || TaState::Bb {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Bb { buf } = &mut *st {
                push_window(buf, src, len);
                let bad = buf.len() < len || buf.iter().any(|v| v.is_nan());
                let (mid, up, lo) = if bad {
                    (f64::NAN, f64::NAN, f64::NAN)
                } else {
                    let n = len as f64;
                    let mean = buf.iter().sum::<f64>() / n;
                    let var = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
                    let sd = var.sqrt();
                    (mean, mean + mult * sd, mean - mult * sd)
                };
                if tag == "bb" {
                    let mk = |v: f64| {
                        if v.is_nan() {
                            Value::Na
                        } else {
                            Value::Float(v)
                        }
                    };
                    return Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                        vec![mk(mid), mk(up), mk(lo)],
                    ))));
                }
                if bad || mid == 0.0 {
                    return Ok(Value::Na);
                }
                return Ok(to_value((up - lo) / mid));
            }
            unreachable!()
        }
        "macd" => {
            let name = "ta.macd";
            if args.len() != 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "`{name}` takes exactly 4 arguments (source, fast, slow, signal), got {}",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let fast = int_arg(args, 1, name, span)?;
            let slow = int_arg(args, 2, name, span)?;
            let signal = int_arg(args, 3, name, span)?;
            let mut st = env.ta_state(key, || TaState::Macd {
                fast: EmaSeed::default(),
                slow: EmaSeed::default(),
                signal: EmaSeed::default(),
            });
            if let TaState::Macd {
                fast: fe,
                slow: se,
                signal: ge,
            } = &mut *st
            {
                let f = ema_seed_update(fe, src, fast, 2.0 / (fast as f64 + 1.0));
                let s = ema_seed_update(se, src, slow, 2.0 / (slow as f64 + 1.0));
                let macd = if f.is_nan() || s.is_nan() {
                    f64::NAN
                } else {
                    f - s
                };
                let sig = ema_seed_update(ge, macd, signal, 2.0 / (signal as f64 + 1.0));
                let hist = if macd.is_nan() || sig.is_nan() {
                    f64::NAN
                } else {
                    macd - sig
                };
                let mk = |v: f64| {
                    if v.is_nan() {
                        Value::Na
                    } else {
                        Value::Float(v)
                    }
                };
                return Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                    vec![mk(macd), mk(sig), mk(hist)],
                ))));
            }
            unreachable!()
        }
        "stoch" => {
            // ta.stoch(length) | ta.stoch(kLength, dPeriod) | ta.stoch(source, high, low, length)
            let (src, high, low, len) = match args.len() {
                1 | 2 => {
                    let len = match args.len() {
                        1 => period_value(&args[0]),
                        2 => {
                            // PYNE: both args must be period-like; dPeriod is
                            // accepted and ignored (returns %K only).
                            if is_period_like(&args[0]) && is_period_like(&args[1]) {
                                period_value(&args[0])
                            } else {
                                return Err(EvalError::at(
                                    span,
                                    "ta.stoch expects (length), (kLength, dPeriod) or (source, high, low, length)",
                                ));
                            }
                        }
                        _ => unreachable!(),
                    };
                    let len = match len {
                        Some(l) => l,
                        None => {
                            return Err(EvalError::at(span, "ta.stoch length must be an integer"))
                        }
                    };
                    let c = context_series_value(env, "close", "ta.stoch", span)?;
                    let h = context_series_value(env, "high", "ta.stoch", span)?;
                    let l = context_series_value(env, "low", "ta.stoch", span)?;
                    (c, h, l, len)
                }
                4 => {
                    let len = match period_value(&args[3]) {
                        Some(l) => l,
                        None => {
                            return Err(EvalError::at(span, "ta.stoch length must be an integer"))
                        }
                    };
                    (src_val(&args[0]), src_val(&args[1]), src_val(&args[2]), len)
                }
                _ => return Err(EvalError::at(
                    span,
                    "ta.stoch expects (length), (kLength, dPeriod) or (source, high, low, length)",
                )),
            };
            if len < 1 {
                // PYNE: non-positive length yields na, not an error.
                return Ok(Value::Na);
            }
            let len = len as usize;
            let mut st = env.ta_state(key, || TaState::Stoch {
                h: VecDeque::with_capacity(len),
                l: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Stoch { h, l } = &mut *st else {
                    unreachable!()
                };
                push_window(h, high, len);
                push_window(l, low, len);
                if h.len() < len
                    || l.len() < len
                    || h.iter().any(|v| v.is_nan())
                    || l.iter().any(|v| v.is_nan())
                    || src.is_nan()
                {
                    f64::NAN
                } else {
                    let hh = h.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let ll = l.iter().copied().fold(f64::INFINITY, f64::min);
                    if hh == ll {
                        50.0
                    } else {
                        100.0 * (src - ll) / (hh - ll)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "dmi" => {
            // ta.dmi(diLength, adxSmoothing) — legacy 4-arg (high, low, close, length)
            let (h, l, c, di_len, adx_len) = match args.len() {
                2 => {
                    // PYNE soft-na: any non-integral / < 1 period → [na, na, na]
                    let soft = |v: &Value| period_value(v).filter(|&i| i >= 1).map(|i| i as usize);
                    match (soft(&args[0]), soft(&args[1])) {
                        (Some(di), Some(adx)) => {
                            let h = context_series_value(env, "high", "ta.dmi", span)?;
                            let l = context_series_value(env, "low", "ta.dmi", span)?;
                            let c = context_series_value(env, "close", "ta.dmi", span)?;
                            (h, l, c, di, adx)
                        }
                        _ => {
                            return Ok(triple(f64::NAN, f64::NAN, f64::NAN));
                        }
                    }
                }
                4 => {
                    let di_len = match period_value(&args[3]) {
                        Some(i) if i >= 1 => i as usize,
                        _ => return Ok(triple(f64::NAN, f64::NAN, f64::NAN)),
                    };
                    // na legs are handled inside the DMI legs (PYNE semantics):
                    // DI leg coerces na OHLC to 0.0 for the current bar;
                    // ADX leg keeps na. Only a fully-unusable bar (prev na) skips.
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    (h, l, c, di_len, di_len)
                }
                _ => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "ta.dmi takes (diLength, adxSmoothing) or (high, low, close, length), got {} arguments",
                            args.len()
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Dmi {
                di: Box::new(DmiLeg::default()),
                adx: Box::new(AdxLeg::default()),
            });
            let TaState::Dmi { di, adx } = &mut *st else {
                unreachable!()
            };
            let di_alpha = 1.0 / di_len as f64;
            let adx_alpha = 1.0 / adx_len as f64;
            // DI leg: bar 0 / na bars contribute 0.0 DM, na TR.
            let prev_di = di.prev;
            let (tr_di, pdm, mdm) = dm_step(h, l, prev_di, true);
            di.prev = Some((h, l, c));
            let atr = di.atr.step(tr_di, di_len, di_alpha);
            let psd = di.plus_dm.step(pdm, di_len, di_alpha);
            let msd = di.minus_dm.step(mdm, di_len, di_alpha);
            let (plus_di, minus_di) = match atr {
                None => (f64::NAN, f64::NAN),
                Some(0.0) => (0.0, 0.0),
                Some(a) => (
                    100.0 * psd.unwrap_or(0.0) / a,
                    100.0 * msd.unwrap_or(0.0) / a,
                ),
            };
            // ADX leg: bar 0 / na bars contribute na DM, na TR; ADX reports
            // 0.0 until the leg is warm (n >= adx len and its TR RMA seeded).
            adx.n += 1;
            let prev_adx = adx.prev;
            let (tr_adx, pdm_a, mdm_a) = dm_step(h, l, prev_adx, false);
            adx.prev = Some((h, l, c));
            let atr_a = adx.atr.step(tr_adx, adx_len, adx_alpha);
            let psd_a = adx.plus_dm.step(pdm_a, adx_len, adx_alpha);
            let msd_a = adx.minus_dm.step(mdm_a, adx_len, adx_alpha);
            let adx_val = if adx.n < adx_len as u64 || !adx.atr.seeded() {
                0.0
            } else {
                let dx = match (atr_a, psd_a, msd_a) {
                    (Some(a), Some(p), Some(m)) if a != 0.0 => {
                        let dp = 100.0 * p / a;
                        let dn = 100.0 * m / a;
                        let denom = dp + dn;
                        if denom == 0.0 {
                            0.0
                        } else {
                            100.0 * (dp - dn).abs() / denom
                        }
                    }
                    (Some(0.0), _, _) => 0.0,
                    _ => f64::NAN,
                };
                adx.dx.step(dx, adx_len, adx_alpha).unwrap_or(0.0)
            };
            drop(st);
            Ok(triple(plus_di, minus_di, adx_val))
        }
        "supertrend" => {
            let (h, l, c, factor, atr_len) = supertrend_args(args, env, span)?;
            let mut st = env.ta_state(key, || TaState::Supertrend {
                seen: false,
                prev_c: None,
                atr: RmaSeed::default(),
            });
            let out = {
                let TaState::Supertrend { seen, prev_c, atr } = &mut *st else {
                    unreachable!()
                };
                let tr = tr_step(h, l, c, seen, prev_c);
                let atr_v = atr.step_skip_nan(tr, atr_len, 1.0 / atr_len as f64);
                // PYNE: na ATR collapses the band onto the mid line.
                let atr_f = atr_v.unwrap_or(0.0);
                let h2 = if h.is_finite() { h } else { 0.0 };
                let l2 = if l.is_finite() { l } else { 0.0 };
                let c2 = if c.is_finite() { c } else { h2 };
                let mid = (h2 + l2) / 2.0;
                let direction: i64 = if c2 >= mid { -1 } else { 1 };
                let value = if direction < 0 {
                    mid - factor * atr_f
                } else {
                    mid + factor * atr_f
                };
                (value, direction)
            };
            drop(st);
            Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                vec![mk_num(out.0), Value::Int(out.1)],
            ))))
        }
        "kc" | "kcw" => {
            let name = if tag == "kc" { "ta.kc" } else { "ta.kcw" };
            let (src, h, l, c, len, mult) = kc_args(args, env, span, name)?;
            let mut st = env.ta_state(key, || TaState::Kc {
                ema: RmaSeed::default(),
                atr: RmaSeed::default(),
                seen: false,
                prev_c: None,
            });
            let (middle, upper, lower) = kc_core(&mut st, src, h, l, c, len, mult);
            drop(st);
            if tag == "kcw" {
                if middle.is_nan() || upper.is_nan() || lower.is_nan() {
                    return Ok(Value::Na);
                }
                return Ok(Value::Float(upper - lower));
            }
            Ok(triple(middle, upper, lower))
        }
        "linreg" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.linreg takes (source, length) or (source, length, offset), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let length = match period_value(&args[1]) {
                Some(i) => i,
                None => return Err(EvalError::at(span, "ta.linreg length must be an integer")),
            };
            let offset = match args.get(2) {
                None => 0.0,
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => f.trunc(),
                Some(Value::Bool(b)) => *b as i64 as f64,
                Some(Value::Na) => 0.0,
                Some(Value::Series(v)) => v.current().trunc(),
                Some(_) => return Err(EvalError::at(span, "ta.linreg offset must be an integer")),
            };
            if length < 2 {
                // PYNE: length < 2 → na (not an error).
                return Ok(Value::Na);
            }
            let length = length as usize;
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Linreg {
                buf: VecDeque::with_capacity(length),
            });
            let out = {
                let TaState::Linreg { buf } = &mut *st else {
                    unreachable!()
                };
                push_window(buf, src, length);
                if buf.len() < length {
                    f64::NAN
                } else {
                    // Skip-na OLS over the valid samples, x = 0..n-1 (PYNE).
                    let valid: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                    let n = valid.len();
                    if n < 2 {
                        f64::NAN
                    } else {
                        let nf = n as f64;
                        let mean_x = (nf - 1.0) / 2.0;
                        let mean_y = valid.iter().sum::<f64>() / nf;
                        let mut sxx = 0.0;
                        let mut sxy = 0.0;
                        for (i, y) in valid.iter().enumerate() {
                            let dx = i as f64 - mean_x;
                            sxx += dx * dx;
                            sxy += dx * (y - mean_y);
                        }
                        let slope = if sxx == 0.0 { 0.0 } else { sxy / sxx };
                        mean_y + slope * ((nf - 1.0 - offset) - mean_x)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "vwma" => {
            let (src, vol, len) = match args.len() {
                1 => {
                    if !is_period_like(&args[0]) {
                        return Err(EvalError::at(
                            span,
                            "ta.vwma takes (source, length), (length) or (source, volume, length)",
                        ));
                    }
                    let len = match period_value(&args[0]) {
                        Some(i) if i >= 1 => i as usize,
                        _ => {
                            return Err(EvalError::at(
                                span,
                                "ta.vwma length must be a positive integer",
                            ))
                        }
                    };
                    let src = context_series_value(env, "close", "ta.vwma", span)?;
                    let vol = context_series_value(env, "volume", "ta.vwma", span)?;
                    (src, vol, len)
                }
                2 => {
                    let len = required_positive(args, 1, "ta.vwma", span)?;
                    let src = src_val(&args[0]);
                    let vol = context_series_value(env, "volume", "ta.vwma", span)?;
                    (src, vol, len)
                }
                3 => {
                    let src = src_val(&args[0]);
                    // A period-like 2nd argument means "use context volume".
                    let vol = if is_period_like(&args[1]) {
                        context_series_value(env, "volume", "ta.vwma", span)?
                    } else {
                        src_val(&args[1])
                    };
                    let len = required_positive(args, 2, "ta.vwma", span)?;
                    (src, vol, len)
                }
                _ => {
                    return Err(EvalError::at(
                        span,
                        "ta.vwma takes (source, length), (length) or (source, volume, length)",
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Vwma {
                src: VecDeque::with_capacity(len),
                vol: VecDeque::with_capacity(len),
                sum_pv: 0.0,
                sum_vol: 0.0,
                na_count: 0,
            });
            let out = {
                let TaState::Vwma {
                    src: sbuf,
                    vol: vbuf,
                    sum_pv,
                    sum_vol,
                    na_count,
                } = &mut *st
                else {
                    unreachable!()
                };
                let pair_na = src.is_nan() || vol.is_nan();
                sbuf.push_back(src);
                vbuf.push_back(vol);
                if !pair_na {
                    *sum_pv += src * vol;
                    *sum_vol += vol;
                } else {
                    *na_count += 1;
                }
                if sbuf.len() > len {
                    let so = sbuf.pop_front().expect("non-empty");
                    let vo = vbuf.pop_front().expect("non-empty");
                    if so.is_nan() || vo.is_nan() {
                        *na_count -= 1;
                    } else {
                        *sum_pv -= so * vo;
                        *sum_vol -= vo;
                    }
                }
                if sbuf.len() < len || *na_count > 0 || *sum_vol == 0.0 {
                    f64::NAN
                } else {
                    *sum_pv / *sum_vol
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "alma" => {
            if args.len() < 2 || args.len() > 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.alma takes (source, length) optionally with offset and sigma, got {} arguments",
                        args.len()
                    ),
                ));
            }
            let length = match period_value(&args[1]) {
                Some(i) => i,
                None => return Err(EvalError::at(span, "ta.alma length must be an integer")),
            };
            if length < 1 {
                // PYNE: non-positive length → na, not an error.
                return Ok(Value::Na);
            }
            let length = length as usize;
            let offset = alma_param(args.get(2), 0.85);
            let sigma = alma_param(args.get(3), 6.0);
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Alma {
                buf: VecDeque::with_capacity(length),
            });
            let out = {
                let TaState::Alma { buf } = &mut *st else {
                    unreachable!()
                };
                push_window(buf, src, length);
                if buf.len() < length || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    let m = offset * (length as f64 - 1.0);
                    let weights: Vec<f64> = if sigma == 0.0 {
                        // PYNE incremental path: sigma == 0 → equal weights.
                        vec![1.0; length]
                    } else {
                        let s = length as f64 / sigma;
                        (0..length)
                            .map(|i| {
                                let d = i as f64 - m;
                                (-(d * d) / (2.0 * s * s)).exp()
                            })
                            .collect()
                    };
                    let wsum: f64 = weights.iter().sum();
                    if wsum == 0.0 {
                        f64::NAN
                    } else {
                        buf.iter()
                            .zip(weights.iter())
                            .map(|(v, w)| v * w)
                            .sum::<f64>()
                            / wsum
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "swma" => {
            if args.len() != 1 {
                return Err(EvalError::at(
                    span,
                    format!("ta.swma takes 1 argument, got {}", args.len()),
                ));
            }
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Swma {
                buf: VecDeque::with_capacity(4),
            });
            let out = {
                let TaState::Swma { buf } = &mut *st else {
                    unreachable!()
                };
                push_window(buf, src, 4);
                if buf.len() < 4 || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    (buf[0] + 2.0 * buf[1] + 2.0 * buf[2] + buf[3]) / 6.0
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "dema" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.dema takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.dema", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let alpha = 2.0 / (len as f64 + 1.0);
            let mut st = env.ta_state(key, || TaState::Dema {
                e1: EmaSeed::default(),
                e2: EmaSeed::default(),
            });
            let out = {
                let TaState::Dema { e1, e2 } = &mut *st else {
                    unreachable!()
                };
                let e1v = ema_seed_update(e1, src, len, alpha);
                let e2v = ema_seed_update(e2, e1v, len, alpha);
                if e1v.is_nan() || e2v.is_nan() {
                    f64::NAN
                } else {
                    2.0 * e1v - e2v
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "tema" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.tema takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.tema", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let alpha = 2.0 / (len as f64 + 1.0);
            let mut st = env.ta_state(key, || TaState::Tema {
                e1: EmaSeed::default(),
                e2: EmaSeed::default(),
                e3: EmaSeed::default(),
            });
            let out = {
                let TaState::Tema { e1, e2, e3 } = &mut *st else {
                    unreachable!()
                };
                let e1v = ema_seed_update(e1, src, len, alpha);
                let e2v = ema_seed_update(e2, e1v, len, alpha);
                let e3v = ema_seed_update(e3, e2v, len, alpha);
                if e1v.is_nan() || e2v.is_nan() || e3v.is_nan() {
                    f64::NAN
                } else {
                    3.0 * e1v - 3.0 * e2v + e3v
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "hma" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.hma takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.hma", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            // PYNE: half = max(1, floor(len / 2)), sqrt_n = max(1, int(sqrt(len))).
            let half = (len / 2).max(1);
            let sqrt_n = ((len as f64).sqrt() as usize).max(1);
            let mut st = env.ta_state(key, || TaState::Hma {
                half: VecDeque::with_capacity(half),
                full: VecDeque::with_capacity(len),
                outer: VecDeque::with_capacity(sqrt_n),
            });
            let out = {
                let TaState::Hma {
                    half: hwin,
                    full,
                    outer,
                } = &mut *st
                else {
                    unreachable!()
                };
                push_window(hwin, src, half);
                push_window(full, src, len);
                let wh = wma_of(hwin, half);
                let wf = wma_of(full, len);
                let raw = if wh.is_nan() || wf.is_nan() {
                    f64::NAN
                } else {
                    2.0 * wh - wf
                };
                push_window(outer, raw, sqrt_n);
                wma_of(outer, sqrt_n)
            };
            drop(st);
            Ok(to_value(out))
        }
        "cci" => {
            let name = "ta.cci";
            let (tp, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let h = context_series_value(env, "high", name, span)?;
                    let l = context_series_value(env, "low", name, span)?;
                    let c = context_series_value(env, "close", name, span)?;
                    ((h + l + c) / 3.0, len)
                }
                2 => {
                    let len = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (src_val(&args[0]), len)
                }
                4 => {
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    let len = match period_len(&args[3], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    ((h + l + c) / 3.0, len)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "ta.cci takes (length), (source, length) or (high, low, close, length), got {n} arguments"
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Cci {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Cci { buf } = &mut *st else {
                    unreachable!()
                };
                push_window(buf, tp, len);
                let count = buf.iter().filter(|v| !v.is_nan()).count();
                if buf.len() < len || count != len {
                    f64::NAN
                } else {
                    let sma = buf.iter().sum::<f64>() / len as f64;
                    let mean_dev = buf.iter().map(|v| (v - sma).abs()).sum::<f64>() / len as f64;
                    if mean_dev == 0.0 {
                        0.0
                    } else {
                        (tp - sma) / (0.015 * mean_dev)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "willr" => {
            let name = "ta.willr";
            let (h, l, c, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let h = context_series_value(env, "high", name, span)?;
                    let l = context_series_value(env, "low", name, span)?;
                    let c = context_series_value(env, "close", name, span)?;
                    (h, l, c, len)
                }
                4 => {
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    let len = match period_len(&args[3], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (h, l, c, len)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                        "ta.willr takes (length) or (high, low, close, length), got {n} arguments"
                    ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Willr {
                hh: VecDeque::with_capacity(len),
                ll: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Willr { hh, ll } = &mut *st else {
                    unreachable!()
                };
                push_window(hh, h, len);
                push_window(ll, l, len);
                let poisoned = hh.iter().chain(ll.iter()).any(|v| v.is_nan());
                if hh.len() < len || poisoned {
                    f64::NAN
                } else {
                    let hh_v = hh.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let ll_v = ll.iter().copied().fold(f64::INFINITY, f64::min);
                    if hh_v == ll_v {
                        0.0
                    } else if c.is_nan() {
                        f64::NAN
                    } else {
                        -100.0 * (hh_v - c) / (hh_v - ll_v)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "sar" => {
            let (high, low, start, increment, maximum) = sar_args(args, env, span)?;
            let mut st = env.ta_state(key, || TaState::Sar {
                started: false,
                emitted: false,
                sar: 0.0,
                ep: 0.0,
                trend: 1,
                af: start,
                l1: 0.0,
                l2: 0.0,
                h1: 0.0,
                h2: 0.0,
            });
            let out = sar_step(&mut st, high, low, start, increment, maximum);
            Ok(out)
        }
        "pivotlow" | "pivothigh" => {
            let is_high = tag == "pivothigh";
            let name = if is_high {
                "ta.pivothigh"
            } else {
                "ta.pivotlow"
            };
            let (src, left, right) = pivot_args(args, is_high, name, span, env)?;
            if left < 0 || right < 0 {
                // PYNE: negative offsets yield na (no error, no state).
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Pivot {
                window: VecDeque::new(),
                n: 0,
                left,
                right,
            });
            let out = pivot_step(&mut st, src, is_high);
            Ok(out)
        }
        "tr" => {
            if !args.is_empty() {
                return Err(EvalError::at(span, "ta.tr takes no arguments"));
            }
            Ok(tr_of_bar(env))
        }
        "atr" => {
            let len = length_arg(args, "ta.atr", span)?;
            let tr = match tr_of_bar(env) {
                Value::Float(f) => f,
                Value::Na => f64::NAN,
                _ => unreachable!(),
            };
            let mut st = env.ta_state(key, || TaState::Atr {
                prev_atr: None,
                seed: Vec::new(),
            });
            if let TaState::Atr { prev_atr, seed, .. } = &mut *st {
                // TR comes from the OHLCV series history, not from stored state
                return Ok(to_value(rma_seed(
                    seed,
                    prev_atr,
                    tr,
                    len,
                    1.0 / len as f64,
                )));
            }
            unreachable!()
        }
        "rsi" => {
            let (x, len) = source_and_length(args, "ta.rsi", span)?;
            let mut st = env.ta_state(key, || TaState::Rsi {
                prev: None,
                avg_gain: None,
                avg_loss: None,
                seed_gain: Vec::new(),
                seed_loss: Vec::new(),
            });
            Ok(rsi_step(&mut st, x, len))
        }
        other => Err(EvalError::at(
            span,
            format!(
                "unknown ta function `ta.{other}` (supported: {})",
                TA_MEMBERS.join(", ")
            ),
        )),
    }
}

fn push_window(buf: &mut VecDeque<f64>, v: f64, cap: usize) -> Option<f64> {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front()
    } else {
        None
    }
}

/// Strict WMA over a complete window: NaN when short or when any sample is
/// na. Weights run 1..=len from oldest to newest.
fn wma_of(buf: &VecDeque<f64>, len: usize) -> f64 {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let denom = (len * (len + 1) / 2) as f64;
    buf.iter()
        .enumerate()
        .map(|(i, v)| v * (i + 1) as f64)
        .sum::<f64>()
        / denom
}

/// Parse a `ta.*` length argument: integral and >= 1 → `Some(len)`; integral
/// but < 1 → `None` (callers return `Value::Na`, per PYNE); na or
/// non-integral → spanned `EvalError`.
fn period_len(v: &Value, name: &str, span: Span) -> Result<Option<usize>, EvalError> {
    match period_value(v) {
        Some(i) if i >= 1 => Ok(Some(i as usize)),
        Some(_) => Ok(None),
        None => Err(EvalError::at(
            span,
            format!("{name}: length must be an integer"),
        )),
    }
}

fn stddev_of(buf: &VecDeque<f64>, len: usize, biased: bool) -> Value {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Value::Na;
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let denom = if biased { len as f64 } else { (len - 1) as f64 };
    let var = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / denom;
    Value::Float(var.sqrt())
}

/// SMA-seeded Wilder/EMA recursion shared by ema/rma/atr/macd.
/// `alpha` is the smoothing factor; returns NaN until `len` samples are seeded.
fn rma_seed(seed: &mut Vec<f64>, prev: &mut Option<f64>, x: f64, len: usize, alpha: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN; // na in → na out; state unchanged
    }
    match prev {
        Some(p) => {
            let next = x * alpha + *p * (1.0 - alpha);
            *prev = Some(next);
            next
        }
        None => {
            seed.push(x);
            if seed.len() < len {
                return f64::NAN;
            }
            let seed_mean = seed.iter().sum::<f64>() / len as f64;
            *prev = Some(seed_mean);
            seed_mean
        }
    }
}

fn ema_seed_update(state: &mut EmaSeed, x: f64, len: usize, alpha: f64) -> f64 {
    rma_seed(&mut state.seed, &mut state.prev, x, len, alpha)
}

/// `ema_like`: true → EMA (alpha = 2/(n+1)); false → RMA/Wilder (alpha = 1/n).
/// Both seed from an SMA of the first `length` non-na samples (Pine v6).
fn smoothed(
    env: &mut Env,
    key: crate::eval::SiteKey,
    args: &[Value],
    ema_like: bool,
    name: &str,
    span: Span,
) -> Result<Value, EvalError> {
    let (src, len) = source_and_length(args, name, span)?;
    let mut st = env.ta_state(key, || TaState::Smoothed {
        prev: None,
        seed: Vec::new(),
    });
    Ok(smoothed_step(&mut st, src, len, ema_like))
}

/// Shared ta math step for SMA — used by both the generic dispatch and the
/// fused IR op. Keep the NaN bookkeeping exact: `sum` stays NaN-free, the
/// `nan` counter gates the output window.
pub(crate) fn sma_step(st: &mut TaState, src: f64, len: usize) -> Value {
    let TaState::Sma { buf, sum, nan } = st else {
        unreachable!()
    };
    let evicted = push_window(buf, src, len);
    // Keep `sum` NaN-free: add/subtract only non-na samples; the `nan`
    // counter gates output until the window is clean again.
    if src.is_nan() {
        *nan += 1;
    } else {
        *sum += src;
    }
    if let Some(old) = evicted {
        if old.is_nan() {
            *nan -= 1;
        } else {
            *sum -= old;
        }
    }
    if buf.len() < len || *nan > 0 {
        return Value::Na;
    }
    to_value(*sum / len as f64)
}

/// Shared ta math step for EMA/RMA — used by both the generic dispatch and
/// the fused IR op. `ema_like` selects alpha = 2/(len+1); otherwise alpha = 1/len.
pub(crate) fn smoothed_step(st: &mut TaState, src: f64, len: usize, ema_like: bool) -> Value {
    let TaState::Smoothed { prev, seed } = st else {
        unreachable!()
    };
    let alpha = if ema_like {
        2.0 / (len as f64 + 1.0)
    } else {
        1.0 / len as f64
    };
    to_value(rma_seed(seed, prev, src, len, alpha))
}

/// Shared ta math step for RSI (Wilder). Mirrors the generic rsi arm exactly.
pub(crate) fn rsi_step(st: &mut TaState, src: f64, len: usize) -> Value {
    let TaState::Rsi {
        prev,
        avg_gain,
        avg_loss,
        seed_gain,
        seed_loss,
    } = st
    else {
        unreachable!()
    };
    let Some(p) = *prev else {
        *prev = Some(src);
        return Value::Na;
    };
    let d = src - p;
    *prev = Some(src);
    if d.is_nan() {
        return Value::Na;
    }
    let gain = d.max(0.0);
    let loss = (-d).max(0.0);
    match (*avg_gain, *avg_loss) {
        (Some(ag), Some(al)) => {
            let ag = (ag * (len - 1) as f64 + gain) / len as f64;
            let al = (al * (len - 1) as f64 + loss) / len as f64;
            *avg_gain = Some(ag);
            *avg_loss = Some(al);
            rsi_value(ag, al)
        }
        _ => {
            seed_gain.push(gain);
            seed_loss.push(loss);
            if seed_gain.len() < len {
                return Value::Na;
            }
            let ag = seed_gain.iter().sum::<f64>() / len as f64;
            let al = seed_loss.iter().sum::<f64>() / len as f64;
            *avg_gain = Some(ag);
            *avg_loss = Some(al);
            rsi_value(ag, al)
        }
    }
}

/// Shared ta math step for crossover/crossunder/cross. Returns the boolean
/// result; same semantics as the generic dispatch arm.
pub(crate) fn cross_step(st: &mut TaState, a: f64, b: f64, kind: CrossKind) -> bool {
    let TaState::Cross { prev_a, prev_b } = st else {
        unreachable!()
    };
    let over = |pa: f64, pb: f64, a: f64, b: f64| pa <= pb && a > b;
    let under = |pa: f64, pb: f64, a: f64, b: f64| pa >= pb && a < b;
    let out = match (*prev_a, *prev_b) {
        (Some(pa), Some(pb)) if !a.is_nan() && !b.is_nan() && !pa.is_nan() && !pb.is_nan() => {
            match kind {
                CrossKind::Over => over(pa, pb, a, b),
                CrossKind::Under => under(pa, pb, a, b),
                CrossKind::Either => over(pa, pb, a, b) || under(pa, pb, a, b),
            }
        }
        _ => false,
    };
    *prev_a = Some(a);
    *prev_b = Some(b);
    out
}

fn to_value(f: f64) -> Value {
    if f.is_nan() {
        Value::Na
    } else {
        Value::Float(f)
    }
}

/// Deep clone for the per-bar memo: arrays would otherwise share the inner
/// `Rc<RefCell<Vec<Value>>>` between the memo and callers.
fn deep_clone_value(v: &Value) -> Value {
    match v {
        Value::Array(a) => {
            let inner = a.borrow();
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                inner.iter().map(deep_clone_value).collect(),
            )))
        }
        other => other.clone(),
    }
}

/// TR from the current bar: max(h - l, |h - prev_c|, |l - prev_c|).
/// First bar (no previous close) yields h - l.
fn tr_of_bar(env: &Env) -> Value {
    let get = |name: &str| -> Option<f64> {
        match env.get(name) {
            Some(Value::Series(s)) => Some(s.current()),
            Some(Value::Int(i)) => Some(*i as f64),
            Some(Value::Float(f)) => Some(*f),
            Some(Value::Na) => Some(f64::NAN),
            _ => None,
        }
    };
    let prev_close = match env.get("close") {
        Some(Value::Series(s)) => {
            let v = s.at(1);
            if v.is_nan() {
                None
            } else {
                Some(v)
            }
        }
        _ => None,
    };
    let (h, l) = match (get("high"), get("low")) {
        (Some(h), Some(l)) => (h, l),
        _ => return Value::Na,
    };
    let out = match prev_close {
        Some(pc) => (h - l).max((h - pc).abs()).max((l - pc).abs()),
        None => h - l,
    };
    Value::Float(out)
}

fn source_and_length(args: &[Value], name: &str, span: Span) -> Result<(f64, usize), EvalError> {
    if args.len() < 2 {
        return Err(EvalError::at(
            span,
            format!("{name} takes a source and a length"),
        ));
    }
    if args.len() > 3 {
        return Err(EvalError::at(
            span,
            format!("{name} takes at most 3 arguments"),
        ));
    }
    let len = length_arg(args, name, span)?;
    Ok((src_val(&args[0]), len))
}

fn one_source(args: &[Value], name: &str, span: Span) -> Result<(f64,), EvalError> {
    if args.len() != 1 {
        return Err(EvalError::at(
            span,
            format!("{name} takes 1 argument, got {}", args.len()),
        ));
    }
    Ok((src_val(&args[0]),))
}

/// Positive-integer argument at position `idx` (a series counts via its
/// current value, mirroring the rest of the engine's scalar contexts).
fn int_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<usize, EvalError> {
    match args.get(idx) {
        Some(v) => match period_value(v) {
            Some(i) if i >= 1 => Ok(i as usize),
            _ => Err(EvalError::at(
                span,
                format!("`{name}` argument #{} must be a positive integer", idx + 1),
            )),
        },
        None => Err(EvalError::at(
            span,
            format!("`{name}` is missing required argument #{}", idx + 1),
        )),
    }
}

/// Numeric argument (int/float/series/na) at position `idx` → f64.
fn num_arg_at(args: &[Value], idx: usize, name: &str, span: Span) -> Result<f64, EvalError> {
    match args.get(idx) {
        Some(Value::Bool(_)) | Some(Value::Str(_)) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a number", idx + 1),
        )),
        Some(v) => Ok(src_val(v)),
        None => Err(EvalError::at(
            span,
            format!("`{name}` is missing required argument #{}", idx + 1),
        )),
    }
}

pub(crate) fn src_val(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => *b as i64 as f64,
        Value::Series(s) => s.current(),
        _ => f64::NAN,
    }
}

fn length_arg(args: &[Value], name: &str, span: Span) -> Result<usize, EvalError> {
    let as_len = |f: f64| (f.fract() == 0.0 && f >= 1.0).then_some(f as usize);
    match args.last() {
        None => Err(EvalError::at(
            span,
            format!("{name}: expected a length argument"),
        )),
        Some(Value::Int(i)) if *i >= 1 => Ok(*i as usize),
        Some(Value::Float(f)) => as_len(*f).ok_or_else(|| {
            EvalError::at(span, format!("{name}: length must be a positive integer"))
        }),
        Some(Value::Series(sr)) => as_len(sr.current()).ok_or_else(|| {
            EvalError::at(span, format!("{name}: length must be a positive integer"))
        }),
        Some(_) => Err(EvalError::at(
            span,
            format!("{name}: length must be a positive integer"),
        )),
    }
}

fn rsi_value(avg_gain: f64, avg_loss: f64) -> Value {
    if avg_loss == 0.0 {
        return Value::Float(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    let rs = avg_gain / avg_loss;
    Value::Float(100.0 - 100.0 / (1.0 + rs))
}

/// Args for highestbars/lowestbars: either `(length)` (source defaults to
/// high/low) or `(source, length)`.
fn bars_args(
    args: &[Value],
    name: &str,
    want_high: bool,
    span: Span,
    env: &Env,
) -> Result<(f64, usize), EvalError> {
    match args.len() {
        0 => Err(EvalError::at(
            span,
            format!("`{name}` takes a length argument, or (source, length)"),
        )),
        1 => {
            let len = int_arg(args, 0, name, span)?;
            let src_name = if want_high { "high" } else { "low" };
            let src = match env.get(src_name) {
                Some(Value::Series(s)) => s.current(),
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                _ => {
                    return Err(EvalError::at(
                        span,
                        format!("`{name}` with a single argument requires the `{src_name}` series (only available under eval_bars)"),
                    ))
                }
            };
            Ok((src, len))
        }
        2 => {
            let len = int_arg(args, 1, name, span)?;
            Ok((src_val(&args[0]), len))
        }
        _ => Err(EvalError::at(
            span,
            format!(
                "`{name}` takes (source, length) or (length), got {} arguments",
                args.len()
            ),
        )),
    }
}

// ────────────── slice 7e helpers (ta.sar / ta.pivotlow / ta.pivothigh) ──────────────

/// Python-semantics min: keeps `a` when `b < a` is false (a NaN `a` wins).
/// PYNE clamps SAR with `min(sar, l1, l2)` / `max(...)` over possibly-NaN f64.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python-semantics max: keeps `a` when `b > a` is false (a NaN `a` wins).
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `ta.sar` arguments. PYNE accepts `ta.sar(start, increment, maximum)` when
/// all three are numbers (an na literal counts as a number there, so it is
/// accepted here too; a bool poisons the form, as in PYNE), reading the
/// context `high`/`low`; otherwise the legacy
/// `ta.sar(high, low, start, increment, maximum)` form.
fn sar_args(args: &[Value], env: &Env, span: Span) -> Result<(f64, f64, f64, f64, f64), EvalError> {
    let name = "ta.sar";
    let numeric = |v: &Value| {
        matches!(
            v,
            Value::Int(_) | Value::Float(_) | Value::Na | Value::Series(_)
        )
    };
    if args.len() == 3 && args.iter().all(numeric) {
        let high = context_series_value(env, "high", name, span)?;
        let low = context_series_value(env, "low", name, span)?;
        return Ok((
            high,
            low,
            src_val(&args[0]),
            src_val(&args[1]),
            src_val(&args[2]),
        ));
    }
    if args.len() == 5 {
        let high = src_val(&args[0]);
        let low = src_val(&args[1]);
        let start = num_arg_at(args, 2, name, span)?;
        let increment = num_arg_at(args, 3, name, span)?;
        let maximum = num_arg_at(args, 4, name, span)?;
        return Ok((high, low, start, increment, maximum));
    }
    Err(EvalError::at(
        span,
        format!(
            "ta.sar expects start, increment, max (or high, low, start, increment, max), got {} arguments",
            args.len()
        ),
    ))
}

/// `ta.pivotlow` / `ta.pivothigh` arguments.
///
/// 2-arg: both operands integral → source is the context `low`/`high`.
/// 3-arg: `(source, leftbars, rightbars)`; the bars must be integral;
/// na → error, mirroring PYNE `pine_expect_int`. Integral *series* (a
/// tracked int scalar such as `lbL = input.int(2)`) are accepted and read
/// at the current bar, mirroring PYNE's last-sample rule; scalar bools and
/// non-integral values stay rejected. Negative bars are accepted here and
/// mapped to na by the caller (PYNE returns na, not an error).
fn pivot_args(
    args: &[Value],
    is_high: bool,
    name: &str,
    span: Span,
    env: &Env,
) -> Result<(f64, i64, i64), EvalError> {
    let arity_err = || {
        EvalError::at(
            span,
            format!(
                "{name} requires 2 or 3 arguments: [source,] leftbars, rightbars, got {}",
                args.len()
            ),
        )
    };
    match args.len() {
        2 => match (period_value(&args[0]), period_value(&args[1])) {
            (Some(l), Some(r)) => {
                let ctx = if is_high { "high" } else { "low" };
                let src = context_series_value(env, ctx, name, span)?;
                Ok((src, l, r))
            }
            // PYNE: non-period-like 2-arg falls through to the arity error.
            _ => Err(arity_err()),
        },
        3 => {
            let src = src_val(&args[0]);
            let l = pivot_bars_arg(&args[1], name, span, "leftbars")?;
            let r = pivot_bars_arg(&args[2], name, span, "rightbars")?;
            Ok((src, l, r))
        }
        _ => Err(arity_err()),
    }
}

fn pivot_bars_arg(v: &Value, name: &str, span: Span, which: &str) -> Result<i64, EvalError> {
    // Length gates accept an integral series (tracked int scalars), reading
    // the current bar's value — PYNE reads the last sample of a series.
    match period_value(v) {
        Some(i) => Ok(i),
        None => Err(EvalError::at(
            span,
            format!("{name}: {which} must be an integer"),
        )),
    }
}

/// `ta.sar` kernel — mirrors PYNE `_sar_inc_update` bar for bar. `h`/`l`
/// NaN is a na bar. See the `Sar` variant docs for the state machine.
#[allow(clippy::too_many_arguments)]
fn sar_step(st: &mut TaState, h: f64, l: f64, start: f64, increment: f64, maximum: f64) -> Value {
    let TaState::Sar {
        started,
        emitted,
        sar,
        ep,
        trend,
        af,
        l1,
        l2,
        h1,
        h2,
    } = st
    else {
        unreachable!()
    };
    if !*started {
        if h.is_nan() || l.is_nan() {
            return Value::Na;
        }
        *sar = l;
        *ep = h;
        *trend = 1;
        *af = start;
        *l1 = l;
        *l2 = l;
        *h1 = h;
        *h2 = h;
        *started = true;
        return Value::Na;
    }
    if !*emitted {
        // PYNE quirk: an na sample on the second bar still emits the seed
        // value, and the clamp window records 0.0 for BOTH extremes —
        // PYNE wraps `float(h), float(l)` in one try, so an na on either
        // side lands both in the except branch.
        let (emit_h, emit_l) = if h.is_nan() || l.is_nan() {
            (0.0, 0.0)
        } else {
            (h, l)
        };
        *l2 = *l1;
        *l1 = emit_l;
        *h2 = *h1;
        *h1 = emit_h;
        *emitted = true;
        return to_value(*sar);
    }
    if h.is_nan() || l.is_nan() {
        // na bar: hold the previous sar; the clamp window is not rolled.
        return to_value(*sar);
    }
    let prev = *sar;
    let mut s = prev + *af * (*ep - prev);
    let mut new_ep = *ep;
    let mut new_af = *af;
    let mut new_trend = *trend;
    if *trend == 1 {
        if h > new_ep {
            new_ep = h;
            new_af = py_min(new_af + increment, maximum);
        }
        if l < s {
            new_trend = -1;
            s = new_ep;
            new_ep = l;
            new_af = start;
        } else {
            s = py_min(py_min(s, *l1), *l2);
        }
    } else {
        if l < new_ep {
            new_ep = l;
            new_af = py_min(new_af + increment, maximum);
        }
        if h > s {
            new_trend = 1;
            s = new_ep;
            new_ep = h;
            new_af = start;
        } else {
            s = py_max(py_max(s, *h1), *h2);
        }
    }
    *l2 = *l1;
    *l1 = l;
    *h2 = *h1;
    *h1 = h;
    *sar = s;
    *ep = new_ep;
    *trend = new_trend;
    *af = new_af;
    to_value(s)
}

/// `ta.pivotlow` / `ta.pivothigh` confirmation kernel (PYNE
/// `_pivot_confirm_window`): once more than `left + right` bars have been
/// fed, the center of the `left + right + 1` window is a pivot when the
/// left neighbours strictly exceed/are-below it (ties allowed on the left)
/// and the right neighbours strictly clear it (ties rejected on the right).
/// na neighbours are skipped; a na center yields na.
fn pivot_step(st: &mut TaState, sample: f64, is_high: bool) -> Value {
    let TaState::Pivot {
        window,
        n,
        left,
        right,
    } = st
    else {
        unreachable!()
    };
    window.push_back(sample);
    let (l, r) = (*left as i128, *right as i128);
    while (window.len() as i128) > l + r + 1 {
        window.pop_front();
    }
    *n += 1;
    if (*n as i128) <= l + r {
        return Value::Na;
    }
    let center = *left as usize;
    let val = window[center];
    if val.is_nan() {
        return Value::Na;
    }
    for (j, &other) in window.iter().enumerate() {
        if j == center || other.is_nan() {
            continue;
        }
        let reject = if j < center {
            if is_high {
                other > val
            } else {
                other < val
            }
        } else if is_high {
            other >= val
        } else {
            other <= val
        };
        if reject {
            return Value::Na;
        }
    }
    to_value(val)
}

// ──────────────────────────── slice 4l helpers ────────────────────────────

/// Integral argument as `i64` (no range policy); bool counts as non-integral.
fn integral_arg(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.fract() == 0.0 && f.abs() <= i64::MAX as f64 => Some(*f as i64),
        _ => None,
    }
}

/// Integer value of a period/length argument: integral ints/floats, or a
/// series whose *current* value is integral (tracked scalar bindings such as
/// `len = input.float(14.0)`). Scalar slots read the current bar, mirroring
/// PYNE `_expect_int` / `pine_expect_int`, which unwrap a series' `.current`
/// before coercing. Used for both length gates and (via [`is_period_like`])
/// form selection, matching PYNE's `_is_period_like`.
fn period_value(v: &Value) -> Option<i64> {
    match v {
        Value::Series(s) => {
            let f = s.current();
            if f.fract() == 0.0 && f.abs() <= i64::MAX as f64 {
                Some(f as i64)
            } else {
                None
            }
        }
        other => integral_arg(other),
    }
}

/// PYNE `_is_period_like`: integral number (bool excluded), any sign, or a
/// series whose current value is integral. Used both for length gates and for
/// form selection, mirroring PYNE (a tracked scalar binding such as
/// `len = input.float(14.0)` selects the length-flavored form there too).
fn is_period_like(v: &Value) -> bool {
    period_value(v).is_some()
}

/// Integral argument that must be >= 1; span error otherwise.
fn required_positive(
    args: &[Value],
    idx: usize,
    name: &str,
    span: Span,
) -> Result<usize, EvalError> {
    // Integral series slots read the current bar (PYNE `_expect_int`).
    match period_value(&args[idx]) {
        Some(i) if i >= 1 => Ok(i as usize),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a positive integer", idx + 1),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be an integer", idx + 1),
        )),
    }
}

/// Context series current value (e.g. `high`/`low`/`close`/`volume`).
/// Missing context (no `eval_bars`) is a span error, like `highestbars(3)`.
fn context_series_value(
    env: &Env,
    name: &str,
    fn_name: &str,
    span: Span,
) -> Result<f64, EvalError> {
    match env.get(name) {
        Some(Value::Series(s)) => Ok(s.current()),
        Some(Value::Int(i)) => Ok(*i as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(Value::Na) => Ok(f64::NAN),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{fn_name}`: `{name}` must be a series"),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{fn_name}` requires the `{name}` series (only available under eval_bars)"),
        )),
    }
}

/// Wilder TR for one bar (bar 0 uses `h - l`; later bars need the previous
/// close). `None` prev means "first bar or previous bar was na".
/// Returns NaN when this bar's OHLC is na or the previous close is unknown.
fn tr_of(h: f64, l: f64, c: f64, prev_c: Option<f64>, seen: bool) -> f64 {
    let finite = h.is_finite() && l.is_finite() && c.is_finite();
    if !finite {
        return f64::NAN;
    }
    match prev_c {
        Some(pc) if pc.is_finite() => (h - l).max((h - pc).abs()).max((l - pc).abs()),
        Some(_) => f64::NAN,
        None if !seen => h - l,
        None => f64::NAN,
    }
}

/// Advance `prev_c` bookkeeping for TR consumers; returns the TR for this bar.
fn tr_step(h: f64, l: f64, c: f64, seen: &mut bool, prev_c: &mut Option<f64>) -> f64 {
    let c_ok = c.is_finite();
    let tr = tr_of(h, l, c, *prev_c, *seen);
    *seen = true;
    *prev_c = if c_ok { Some(c) } else { None };
    tr
}

/// Wilder DM step for one bar. `zero_dm` selects the DI leg (`true`) vs the
/// ADX leg (`false`) — they differ on bars with na OHLC, exactly as PYNE does:
///
/// - If the *previous* bar is na (bar 0 or after an na bar): `tr` is na and
///   `+DM`/`-DM` are `0.0` (DI leg) or `na` (ADX leg). The bar contributes
///   nothing to the RMAs.
/// - If the *current* bar's high/low is na but the previous bar is finite:
///   the DI leg coerces na → 0.0 and computes a real TR/DM; the ADX leg
///   keeps na (TR/DM are na; the RMAs hold their previous values).
/// - The current bar's close is stored (PYNE stores raw values) and only
///   affects the *next* bar's TR.
///
/// `tr` is NaN whenever this bar feeds nothing to the RMA.
fn dm_step(h: f64, l: f64, prev: Option<(f64, f64, f64)>, zero_dm: bool) -> (f64, f64, f64) {
    let dm = if zero_dm { 0.0 } else { f64::NAN };
    let (ph, pl, pc) = match prev {
        Some(p) if p.0.is_finite() && p.1.is_finite() && p.2.is_finite() => p,
        _ => return (f64::NAN, dm, dm),
    };
    // A na current-bar high/low poisons the ADX leg but is coerced to 0.0 by
    // the DI leg (PYNE `_dmi_inc_update` vs `_adx_inc_update`).
    let (hf, lf) = if zero_dm {
        (
            if h.is_nan() { 0.0 } else { h },
            if l.is_nan() { 0.0 } else { l },
        )
    } else if h.is_nan() || l.is_nan() {
        return (f64::NAN, f64::NAN, f64::NAN);
    } else {
        (h, l)
    };
    let tr = (hf - lf).max((hf - pc).abs()).max((lf - pc).abs());
    let hd = hf - ph;
    let ld = pl - lf;
    let pdm = if hd > ld && hd > 0.0 { hd } else { 0.0 };
    let mdm = if ld > hd && ld > 0.0 { ld } else { 0.0 };
    (tr, pdm, mdm)
}

fn mk_num(v: f64) -> Value {
    if v.is_nan() {
        Value::Na
    } else {
        Value::Float(v)
    }
}

fn triple(a: f64, b: f64, c: f64) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
        mk_num(a),
        mk_num(b),
        mk_num(c),
    ])))
}

/// KC core shared by `ta.kc` and `ta.kcw`. `ema_src` is the EMA source (the
/// `source` argument); `(h, l, c)` feed the ATR (context OHLC for the
/// reference 3-arg form, the passed series for the legacy 4-arg form).
/// Returns `(middle, upper, lower)`; all three are NaN until the EMA seeds.
fn kc_core(
    st: &mut TaState,
    ema_src: f64,
    h: f64,
    l: f64,
    c: f64,
    len: usize,
    mult: f64,
) -> (f64, f64, f64) {
    let TaState::Kc {
        ema,
        atr: atr_state,
        seen,
        prev_c,
    } = st
    else {
        unreachable!()
    };
    let middle = ema.step(ema_src, len, 2.0 / (len as f64 + 1.0));
    let tr = tr_step(h, l, c, seen, prev_c);
    let atr = atr_state.step_skip_nan(tr, len, 1.0 / len as f64);
    match middle {
        None => (f64::NAN, f64::NAN, f64::NAN),
        Some(m) => {
            // PYNE: atr still warming up (None) → zero-width channel around
            // the mid line; a finite ATR widens it; NaN ATR poisons the bands.
            let width = match atr {
                None => 0.0,
                Some(a) => a * mult,
            };
            (m, m + width, m - width)
        }
    }
}

/// Parse the KC argument list. Returns `(ema_src, atr_h, atr_l, atr_c, len, mult)`.
fn kc_args(
    args: &[Value],
    env: &Env,
    span: Span,
    name: &str,
) -> Result<(f64, f64, f64, f64, usize, f64), EvalError> {
    let err = || {
        EvalError::at(
            span,
            format!("`{name}` takes (source, length, mult) or (high, low, close, length[, mult])"),
        )
    };
    let parse_mult = |v: Option<&Value>| -> Result<f64, EvalError> {
        match v {
            None => Ok(1.0),
            Some(Value::Int(i)) => Ok(*i as f64),
            Some(Value::Float(f)) => Ok(*f),
            Some(Value::Na) => Ok(f64::NAN),
            Some(Value::Series(sr)) => Ok(sr.current()),
            Some(_) => Err(EvalError::at(
                span,
                format!("`{name}` mult must be a number"),
            )),
        }
    };
    match args.len() {
        3 => {
            if !is_period_like(&args[1]) {
                return Err(err());
            }
            let len = required_positive(args, 1, name, span)?;
            let src = src_val(&args[0]);
            let mult = parse_mult(Some(&args[2]))?;
            let h = context_series_value(env, "high", name, span)?;
            let l = context_series_value(env, "low", name, span)?;
            // PYNE `_kc_inc_update` feeds the ATR the *source* as its close
            // leg (context high/low only), not the context close.
            Ok((src, h, l, src, len, mult))
        }
        4 | 5 => {
            let h = src_val(&args[0]);
            let l = src_val(&args[1]);
            let c = src_val(&args[2]);
            let len = required_positive(args, 3, name, span)?;
            let mult = parse_mult(args.get(4))?;
            Ok((c, h, l, c, len, mult))
        }
        _ => Err(err()),
    }
}

/// Parse `supertrend` arguments → `(high, low, close, factor, atr_period)`.
///
/// `factor` and `atrPeriod` accept a series (tracked scalar binding such as
/// `f = input.float(3.0)`), read at the current bar — PYNE `_expect_int` /
/// numeric coercion unwrap the series' `.current` the same way. `atrPeriod`
/// must be integral per bar; `factor` may be any number. Scalar behavior is
/// unchanged (bool/na factor stays an error; na atrPeriod stays an error).
fn supertrend_args(
    args: &[Value],
    env: &Env,
    span: Span,
) -> Result<(f64, f64, f64, f64, usize), EvalError> {
    let name = "ta.supertrend";
    match args.len() {
        2 => {
            let factor = match &args[0] {
                Value::Int(i) => *i as f64,
                Value::Float(f) => *f,
                Value::Series(s) => s.current(),
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` takes (factor, atrPeriod); factor must be a number",
                    ))
                }
            };
            let atr_len = match period_value(&args[1]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` atrPeriod must be a positive integer",
                    ))
                }
            };
            let h = context_series_value(env, "high", name, span)?;
            let l = context_series_value(env, "low", name, span)?;
            let c = context_series_value(env, "close", name, span)?;
            Ok((h, l, c, factor, atr_len))
        }
        n if n >= 4 => {
            let h = src_val(&args[0]);
            let l = src_val(&args[1]);
            let atr_len = match period_value(&args[2]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` length must be a positive integer",
                    ))
                }
            };
            let factor = match args.get(3) {
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                Some(Value::Series(s)) => s.current(),
                _ => 3.0,
            };
            // Legacy form closes on the context close when available.
            let c = match env.get("close") {
                Some(Value::Series(s)) => s.current(),
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                _ => h,
            };
            Ok((h, l, c, factor, atr_len))
        }
        _ => Err(EvalError::at(
            span,
            "`ta.supertrend` takes (factor, atrPeriod) or (high, low, length, multiplier)",
        )),
    }
}

/// Parse alma's offset/sigma: int/float/bool honored; a series reads its
/// current-bar value; na or anything else falls back to the PYNE default
/// (0.85 / 6.0). (PYNE's `isinstance(…, (int, float))` check falls back to
/// the default for series; the card for this slice widens series args to the
/// current-bar value instead, consistent with linreg's offset handling.)
fn alma_param(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Int(i)) => *i as f64,
        Some(Value::Float(f)) => *f,
        Some(Value::Bool(b)) => *b as i64 as f64,
        Some(Value::Series(s)) => s.current(),
        _ => default,
    }
}
