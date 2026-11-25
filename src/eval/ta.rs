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
//! OHLCV series history; bar 0 uses `high - low`).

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
];

/// Entry point. `tag` is the member name without the `ta.` prefix.
pub(crate) fn call(
    tag: &str,
    args: Vec<Value>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let bar = env.bar_index() as u64;
    let key = span.start as u64;

    if let Some((memo_bar, memo_val)) = env.ta_memo_get(key) {
        if memo_bar == bar {
            return Ok(memo_val);
        }
    }

    let result = dispatch(tag, &args, span, env)?;
    env.ta_memo_set(key, bar, deep_clone_value(&result));
    Ok(result)
}

fn dispatch(tag: &str, args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    let key = span.start as u64;
    match tag {
        "sma" => {
            let (src, len) = source_and_length(args, "ta.sma", span)?;
            let mut st = env.ta_state(key, || TaState::Sma {
                buf: VecDeque::new(),
                sum: 0.0,
                nan: 0,
            });
            if let TaState::Sma { buf, sum, nan } = &mut *st {
                let evicted = push_window(buf, src, len);
                // Keep `sum` NaN-free: add/subtract only non-na samples; the
                // `nan` counter gates output until the window is clean again.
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
                    return Ok(Value::Na);
                }
                return Ok(to_value(*sum / len as f64));
            }
            unreachable!()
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
            let len = match &args[1] {
                Value::Int(i) if *i >= 1 => *i as usize,
                Value::Float(f) if f.fract() == 0.0 && *f >= 1.0 => *f as usize,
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
            if let TaState::Cross { prev_a, prev_b, .. } = &mut *st {
                let out = match (*prev_a, *prev_b) {
                    (Some(pa), Some(pb))
                        if !a.is_nan() && !b.is_nan() && !pa.is_nan() && !pb.is_nan() =>
                    {
                        let over = pa <= pb && a > b;
                        let under = pa >= pb && a < b;
                        match kind {
                            CrossKind::Over => over,
                            CrossKind::Under => under,
                            CrossKind::Either => over || under,
                        }
                    }
                    _ => false,
                };
                *prev_a = Some(a);
                *prev_b = Some(b);
                return Ok(Value::Bool(out));
            }
            unreachable!()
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
                Some(Value::Int(i)) if *i >= 0 => *i as usize,
                Some(Value::Float(f)) if f.fract() == 0.0 && *f >= 0.0 => *f as usize,
                Some(Value::Na) => 0,
                Some(_) => {
                    return Err(EvalError::at(
                        span,
                        "ta.valuewhen: occurrence must be a non-negative integer",
                    ))
                }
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
            Ok(super::make_series(env, (span.start, span.end), out))
        }
        "wma" => {
            let (src, len) = source_and_length(args, "ta.wma", span)?;
            let mut st = env.ta_state(key, || TaState::Wma {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Wma { buf } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let denom = (len * (len + 1) / 2) as f64;
                let wsum: f64 = buf
                    .iter()
                    .enumerate()
                    .map(|(i, v)| v * (i + 1) as f64)
                    .sum();
                return Ok(Value::Float(wsum / denom));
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
            if let TaState::Rsi {
                prev,
                avg_gain,
                avg_loss,
                seed_gain,
                seed_loss,
            } = &mut *st
            {
                let Some(p) = *prev else {
                    *prev = Some(x);
                    return Ok(Value::Na);
                };
                let d = x - p;
                *prev = Some(x);
                if d.is_nan() {
                    return Ok(Value::Na);
                }
                let gain = d.max(0.0);
                let loss = (-d).max(0.0);
                match (*avg_gain, *avg_loss) {
                    (Some(ag), Some(al)) => {
                        let ag = (ag * (len - 1) as f64 + gain) / len as f64;
                        let al = (al * (len - 1) as f64 + loss) / len as f64;
                        *avg_gain = Some(ag);
                        *avg_loss = Some(al);
                        Ok(rsi_value(ag, al))
                    }
                    _ => {
                        seed_gain.push(gain);
                        seed_loss.push(loss);
                        if seed_gain.len() < len {
                            return Ok(Value::Na);
                        }
                        let ag = seed_gain.iter().sum::<f64>() / len as f64;
                        let al = seed_loss.iter().sum::<f64>() / len as f64;
                        *avg_gain = Some(ag);
                        *avg_loss = Some(al);
                        Ok(rsi_value(ag, al))
                    }
                }
            } else {
                unreachable!()
            }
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
    key: u64,
    args: &[Value],
    ema_like: bool,
    name: &str,
    span: Span,
) -> Result<Value, EvalError> {
    let (src, len) = source_and_length(args, name, span)?;
    let alpha = if ema_like {
        2.0 / (len as f64 + 1.0)
    } else {
        1.0 / len as f64
    };
    let mut st = env.ta_state(key, || TaState::Smoothed {
        prev: None,
        seed: Vec::new(),
    });
    if let TaState::Smoothed { prev, seed } = &mut *st {
        let v = rma_seed(seed, prev, src, len, alpha);
        return Ok(to_value(v));
    }
    unreachable!()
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

/// Positive-integer argument at position `idx` (series lengths are rejected).
fn int_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<usize, EvalError> {
    match args.get(idx) {
        Some(Value::Int(i)) if *i >= 1 => Ok(*i as usize),
        Some(Value::Float(f)) if f.fract() == 0.0 && *f >= 1.0 => Ok(*f as usize),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a positive integer", idx + 1),
        )),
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

fn src_val(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => *b as i64 as f64,
        Value::Series(s) => s.current(),
        _ => f64::NAN,
    }
}

fn length_arg(args: &[Value], name: &str, span: Span) -> Result<usize, EvalError> {
    match args.last() {
        None => Err(EvalError::at(
            span,
            format!("{name}: expected a length argument"),
        )),
        Some(Value::Int(i)) if *i >= 1 => Ok(*i as usize),
        Some(Value::Float(f)) if f.fract() == 0.0 && *f >= 1.0 => Ok(*f as usize),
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
