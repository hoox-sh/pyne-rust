// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `timeframe.*` namespace — port of PYNE's `builtins/timeframe.py` and the
//! `timeframe.*` builtins in `builtins/utility.py` (slice 6b).
//!
//! SoT: `pynescript/ast/evaluator/builtins/timeframe.py` (`_period_flags`,
//! `timeframe_in_seconds`, `timeframe_from_seconds`, `timeframe_period_changed`,
//! `timeframe_bucket_id`, `timeframe_calendar_id`, `_period_id`) and
//! `utility.py` (`_builtin_timeframe_in_seconds`, `timeframe.change`), plus the
//! host flat-context injection in `runtime/host.py` (`_timeframe_context`).
//!
//! Chart timeframe lives in [`super::BarMeta::timeframe`] (epoch-second bars,
//! per `Bar`). Calendar buckets for the bare `D`/`W`/`M` frames (plus
//! `1D`/`1W`/`1M`) are computed on the UTC proleptic Gregorian calendar; the
//! Rust port carries no time-zone database, which is exactly PYNE's own
//! fallback when `syminfo.timezone` is unset/unknown (`_resolve_change_tz` →
//! UTC). DST therefore plays no role (UTC has none).
//!
//! Intentional divergences from PYNE (documented, not silent):
//! - `timeframe.in_seconds(na)` treats `na` as "argument missing" and falls
//!   back to the chart timeframe (PYNE stringifies `na` into the `ValueError`
//!   path; the empty-string / missing-argument path in PYNE falls back to the
//!   chart period, and `na` is the Pine null analogue).
//! - Extra positional arguments are rejected with an arity error instead of
//!   being silently ignored (PYNE reads `args[0]` and ignores the rest).
//! - `timeframe.change(na)` / unusable timeframe / missing bar time returns
//!   `false`, matching PYNE's soft-fail path.
//! - In headless single-shot mode (`eval_script`, not a bar loop) there is no
//!   bar context; `timeframe.change` reports `true` (bar index 0), matching
//!   the "bar 0 is a new period" rule with a synthetic bar 0.

use super::{BarMeta, Env, EvalError, Value};
use crate::ast::py_repr_float;
use crate::lexer::Span;

pub(crate) const SECONDS_PER_MINUTE: i64 = 60;
pub(crate) const SECONDS_PER_HOUR: i64 = 3_600;
pub(crate) const SECONDS_PER_DAY: i64 = 86_400;
pub(crate) const SECONDS_PER_WEEK: i64 = 604_800;
pub(crate) const SECONDS_PER_MONTH: i64 = 2_592_000; // PYNE SECONDS_PER_MONTH (30 days)

const TIMEFRAME_SHORTCUTS: &[(&str, i64)] = &[
    ("1H", SECONDS_PER_HOUR),
    ("H", SECONDS_PER_HOUR),
    ("D", SECONDS_PER_DAY),
    ("W", SECONDS_PER_WEEK),
    ("MO", SECONDS_PER_MONTH),
    ("M", SECONDS_PER_MONTH),
    ("1M", SECONDS_PER_MONTH),
    ("MONTH", SECONDS_PER_MONTH),
    ("MONTHS", SECONDS_PER_MONTH),
];

/// Insertion order matters (first match wins), mirroring the Python dict.
const TIMEFRAME_SUFFIXES: &[(&str, i64)] = &[
    ("S", 1),
    ("M", SECONDS_PER_MONTH),
    ("H", SECONDS_PER_HOUR),
    ("D", SECONDS_PER_DAY),
    ("W", SECONDS_PER_WEEK),
    ("MO", SECONDS_PER_MONTH),
];

fn clamp_i64(v: i128) -> i64 {
    v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn all_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `timeframe_in_seconds` — port of PYNE's `timeframe_in_seconds`.
///
/// `Err(message)` carries the PYNE `ValueError` message text.
pub(crate) fn in_seconds(tf: Option<&str>) -> Result<i64, String> {
    let trimmed = tf.map(str::trim).unwrap_or("");
    let s = if trimmed.is_empty() {
        "D".to_string()
    } else {
        trimmed.to_uppercase()
    };
    if let Some((_, v)) = TIMEFRAME_SHORTCUTS.iter().find(|(k, _)| *k == s) {
        return Ok(*v);
    }
    // NM (`3M`, `6M`, `12M`) is N months. Minutes are numeric-only.
    if let Some(pre) = s.strip_suffix('M') {
        if all_ascii_digits(pre) {
            return Ok(clamp_i64(
                pre.parse::<i128>().unwrap_or(0) * SECONDS_PER_MONTH as i128,
            ));
        }
    }
    if all_ascii_digits(&s) {
        return Ok(clamp_i64(
            s.parse::<i128>().unwrap_or(0) * SECONDS_PER_MINUTE as i128,
        ));
    }
    for (suffix, multiplier) in TIMEFRAME_SUFFIXES {
        if let Some(pre) = s.strip_suffix(suffix) {
            if let Ok(n) = pre.parse::<i128>() {
                return Ok(clamp_i64(n * *multiplier as i128));
            }
        }
    }
    match s.parse::<i128>() {
        Ok(n) => Ok(clamp_i64(n * SECONDS_PER_MINUTE as i128)),
        Err(_) => Err(format!("Invalid timeframe format: {s}")),
    }
}

/// `timeframe_from_seconds` — port of PYNE's `timeframe_from_seconds`.
pub(crate) fn from_seconds(seconds: i64) -> String {
    if seconds < SECONDS_PER_MINUTE {
        return seconds.to_string();
    }
    if seconds < SECONDS_PER_HOUR {
        return seconds.div_euclid(SECONDS_PER_MINUTE).to_string();
    }
    if seconds < SECONDS_PER_DAY {
        return format!("{}H", seconds.div_euclid(SECONDS_PER_HOUR));
    }
    if seconds < SECONDS_PER_WEEK {
        return format!("{}D", seconds.div_euclid(SECONDS_PER_DAY));
    }
    format!("{}W", seconds.div_euclid(SECONDS_PER_WEEK))
}

/// Flags derived from a period string — port of PYNE's `_period_flags`.
/// `period` keeps the caller's string verbatim (empty → `"D"`), matching PYNE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeriodFlags {
    pub period: String,
    pub main_period: String,
    pub multiplier: i64,
    pub isintraday: bool,
    pub isdaily: bool,
    pub isweekly: bool,
    pub ismonthly: bool,
    pub isseconds: bool,
    pub isinseconds: bool,
    pub isminutes: bool,
    pub ishours: bool,
    pub isdwm: bool,
}

pub(crate) fn period_flags(period: &str) -> PeriodFlags {
    // PYNE: `p = (period or "D").strip().upper()` — the empty string is falsy.
    let p = {
        let t = period.trim();
        if t.is_empty() {
            "D".to_string()
        } else {
            t.to_uppercase()
        }
    };
    let p_norm = match p.as_str() {
        "1D" | "D" | "DAY" | "DAYS" => "D".to_string(),
        "1W" | "W" | "WEEK" | "WEEKS" => "W".to_string(),
        "1M" | "M" | "MO" | "MONTH" | "MONTHS" => "M".to_string(),
        other => other.to_string(),
    };

    let digits = all_ascii_digits;
    let strip_digits = |s: &str, suffix: &str| -> Option<String> {
        let pre = s.strip_suffix(suffix)?;
        if digits(pre) {
            Some(pre.to_string())
        } else {
            None
        }
    };

    let p_all_digits = all_ascii_digits(&p_norm);
    let pnum: Option<i128> = if p_all_digits {
        p_norm.parse::<i128>().ok()
    } else {
        None
    };

    let is_seconds = p_norm.ends_with('S') && strip_digits(&p_norm, "S").is_some();
    let is_nm_month = p_norm.ends_with('M') && strip_digits(&p_norm, "M").is_some();
    let mut is_minutes = p_all_digits;
    // PYNE: `endswith("H") or (isdigit() and >= 60 and % 60 == 0 and < 1440)`;
    // the digit-only branch is overwritten below, mirroring PYNE exactly.
    let mut is_hours =
        p_norm.ends_with('H') || pnum.is_some_and(|v| v >= 60 && v % 60 == 0 && v < 1440);
    let mut is_daily =
        matches!(p_norm.as_str(), "D" | "1D") || strip_digits(&p_norm, "D").is_some();
    let mut is_weekly =
        matches!(p_norm.as_str(), "W" | "1W") || strip_digits(&p_norm, "W").is_some();
    let mut is_monthly =
        matches!(p_norm.as_str(), "M" | "1M" | "MO") || p_norm.ends_with("MO") || is_nm_month;

    if p_all_digits {
        is_minutes = true;
        is_hours = pnum.is_some_and(|v| v >= 60);
        is_daily = false;
        is_weekly = false;
        is_monthly = false;
    }

    let is_intraday = is_seconds || is_minutes || is_hours;
    let is_dwm = is_daily || is_weekly || is_monthly;

    let multiplier: i64 = if p_all_digits {
        clamp_i64(pnum.unwrap_or(1))
    } else {
        let mut m: i64 = 1;
        for suffix in ["MO", "S", "H", "D", "W", "M"] {
            if let Some(pre) = p_norm.strip_suffix(suffix) {
                if digits(pre) {
                    let v: i128 = pre.parse().unwrap_or(0);
                    m = if v == 0 { 1 } else { clamp_i64(v) };
                    break;
                }
            }
        }
        m
    };

    let period_out = if period.is_empty() {
        "D".to_string()
    } else {
        period.to_string()
    };

    PeriodFlags {
        main_period: period_out.clone(),
        period: period_out,
        multiplier,
        isintraday: is_intraday,
        isdaily: is_daily,
        isweekly: is_weekly,
        ismonthly: is_monthly,
        isseconds: is_seconds,
        isinseconds: is_seconds,
        isminutes: is_minutes && !is_hours,
        ishours: is_hours && !is_daily,
        isdwm: is_dwm,
    }
}

// ---------------------------------------------------------------------------
// Calendar / bucket math (port of `timeframe_bucket_id` / `timeframe_calendar_id`
// / `_period_id` / `timeframe_period_changed`). Input times are epoch seconds
// (as `Bar::time` carries), but values that look like epoch milliseconds
// (|t| >= 1e11) are normalized like PYNE's `_normalize_time_ms`.
// ---------------------------------------------------------------------------

/// Days since 1970-01-01 → (year, month, day). Howard Hinnant's algorithm.
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Calendar parts of a bar time given as epoch **seconds** (UTC), the
/// engine's bar-time unit. Used by the bare v6 time intrinsics
/// (`year` … `second`, `weekofyear`, `dayofyear`, …).
#[derive(Debug, Clone, Copy)]
pub(crate) struct BarTimeParts {
    pub year: i64,
    pub month: i64,
    pub dayofmonth: i64,
    pub dayofyear: i64,
    pub dayofweek: i64,
    pub weekofyear: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub tradingday: i64,
}

/// Decompose epoch seconds (UTC) into calendar parts.
/// `dayofweek` uses the Pine convention: 1 = Sunday … 7 = Saturday.
pub(crate) fn bar_time_parts(t_secs: i64) -> BarTimeParts {
    let days = t_secs.div_euclid(86_400);
    let rem = t_secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let jan1 = days_from_civil(y, 1, 1);
    let (_, weekofyear) = iso_year_week(days);
    BarTimeParts {
        year: y,
        month: m as i64,
        dayofmonth: d as i64,
        dayofyear: days - jan1 + 1,
        dayofweek: (days + 4).rem_euclid(7) + 1, // 1970-01-01 was a Thursday (5)
        weekofyear,
        hour: rem / 3600,
        minute: (rem % 3600) / 60,
        second: rem % 60,
        tradingday: days * 86_400,
    }
}

/// (year, month, day) → days since 1970-01-01. Howard Hinnant's algorithm.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let mp = if m > 2 { m - 3 } else { m + 9 }; // [0, 11]
    let doy = (153 * mp + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Python's `date.toordinal()` for a day count since 1970-01-01.
fn ordinal(days_since_epoch: i64) -> i64 {
    days_since_epoch + 719_163
}

/// ISO-8601 week-numbering year and week for a day count since 1970-01-01.
pub(crate) fn iso_year_week(days: i64) -> (i64, i64) {
    // 1970-01-01 was a Thursday (ISO weekday 4).
    let wd = (days + 3).rem_euclid(7) + 1; // Monday=1 .. Sunday=7
    let thursday = days + (4 - wd);
    let (iso_year, _, _) = civil_from_days(thursday);
    let jan4 = days_from_civil(iso_year, 1, 4); // Jan 4 is always in ISO week 1
    let jan4_wd = (jan4 + 3).rem_euclid(7) + 1;
    let week1_monday = jan4 - (jan4_wd - 1);
    let week = (days - week1_monday).div_euclid(7) + 1;
    (iso_year, week)
}

/// Normalize to epoch milliseconds, PYNE's `_normalize_time_ms`.
/// Returns `None` for NaN (PYNE returns None → "no change detectable").
fn normalize_ms(t_secs: f64) -> Option<f64> {
    if t_secs.is_nan() {
        return None;
    }
    Some(if t_secs < 1.0e11 {
        t_secs * 1000.0
    } else {
        t_secs
    })
}

/// Bare `D`/`W`/`M` (and their `1D`/`1W`/`1M` spellings) resolve on the UTC
/// calendar; anything else keeps fixed-width buckets. PYNE compares the
/// stripped string case-sensitively.
fn is_calendar_tf(tf: &str) -> bool {
    matches!(tf, "D" | "W" | "M" | "1D" | "1W" | "1M")
}

fn calendar_id(ms: f64, tf: &str) -> Option<i64> {
    let days = (ms / 86_400_000.0).floor() as i64;
    match tf {
        "D" | "1D" => Some(ordinal(days)),
        "W" | "1W" => {
            let (iy, iw) = iso_year_week(days);
            Some(iy * 100 + iw)
        }
        "M" | "1M" => {
            let (y, m, _) = civil_from_days(days);
            Some(y * 12 + m as i64)
        }
        _ => None,
    }
}

/// `_period_id`: calendar id for bare D/W/M, else fixed-width bucket id.
pub(crate) fn period_id(t_secs: f64, tf: &str) -> Option<i64> {
    let ms = normalize_ms(t_secs)?;
    if is_calendar_tf(tf) {
        return calendar_id(ms, tf);
    }
    let secs = in_seconds(Some(tf)).ok()?;
    if secs <= 0 {
        return None;
    }
    Some((ms / (secs as f64 * 1000.0)).floor() as i64)
}

/// `timeframe_period_changed` — true on the first bar of a new `tf` period.
/// Bar 0 is a new period; unusable input → `false`.
pub(crate) fn period_changed(
    curr_secs: f64,
    prev_secs: Option<f64>,
    tf: &str,
    bar_index: Option<i64>,
) -> bool {
    let Some(curr_id) = period_id(curr_secs, tf) else {
        return false;
    };
    match bar_index {
        Some(bi) => {
            if bi <= 0 {
                return true;
            }
            let Some(prev) = prev_secs else { return false };
            match period_id(prev, tf) {
                Some(prev_id) => curr_id != prev_id,
                None => false,
            }
        }
        None => match prev_secs {
            None => true,
            Some(prev) => match period_id(prev, tf) {
                Some(prev_id) => curr_id != prev_id,
                None => false,
            },
        },
    }
}

// ---------------------------------------------------------------------------
// Value coercion helpers shared by the builtin handlers.
// ---------------------------------------------------------------------------

/// Coerce a call argument to its timeframe text, mirroring PYNE's
/// `str(raw).strip()` (after unwrapping `.current`). `None` = `na`.
fn text_of_arg(v: &Value) -> Result<Option<String>, String> {
    match v {
        Value::Na => Ok(None),
        Value::Str(s) => Ok(Some(s.trim().to_string())),
        Value::Int(i) => Ok(Some(i.to_string())),
        Value::Float(f) => Ok(Some(py_repr_float(*f))),
        // Python: str(True) == "True"; upper-cased later just like PYNE.
        Value::Bool(b) => Ok(Some(if *b { "True".into() } else { "False".into() })),
        Value::Series(sr) => {
            let c = sr.current();
            if c.is_nan() {
                Ok(None)
            } else {
                Ok(Some(py_repr_float(c)))
            }
        }
        Value::Color(s) => Ok(Some(s.to_string())),
        other => Err(format!(
            "timeframe argument must be a string, number or bool, got {}",
            super::type_name(other)
        )),
    }
}

/// Current bar time as f64 seconds, or `None` when missing/unusable.
fn epoch_secs(v: Option<Value>) -> Option<f64> {
    match v? {
        Value::Int(i) => Some(i as f64),
        Value::Float(f) if f.is_finite() => Some(f),
        Value::Bool(b) => Some(if b { 1.0 } else { 0.0 }),
        Value::Str(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        Value::Series(sr) => {
            let c = sr.current();
            if c.is_finite() {
                Some(c)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn int_seconds_arg(v: &Value, span: Span) -> Result<i64, EvalError> {
    match v {
        Value::Int(i) => Ok(*i),
        Value::Float(f) if f.is_finite() => Ok(*f as i64),
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Series(sr) => {
            let c = sr.current();
            if c.is_finite() {
                Ok(c as i64)
            } else {
                Err(EvalError::at(
                    span,
                    "timeframe.from_seconds expects a finite number of seconds, got na",
                ))
            }
        }
        Value::Str(s) => s.trim().parse::<i64>().map_err(|_| {
            EvalError::at(
                span,
                format!("timeframe.from_seconds expects an integer, got {s:?}"),
            )
        }),
        Value::Na => Err(EvalError::at(
            span,
            "timeframe.from_seconds expects an integer number of seconds, got na",
        )),
        other => Err(EvalError::at(
            span,
            format!(
                "timeframe.from_seconds expects an integer number of seconds, got {}",
                super::type_name(other)
            ),
        )),
    }
}

// ---------------------------------------------------------------------------
// Namespace member + call dispatch
// ---------------------------------------------------------------------------

/// The single declaration of the `timeframe.*` member set. The membership
/// predicate, the resolver's acceptance gate, and the `supported: …` list in
/// the error message all derive from this — nothing else may enumerate them.
pub(crate) const TIMEFRAME_MEMBERS: &[&str] = &[
    "period",
    "main_period",
    "multiplier",
    "isintraday",
    "isdaily",
    "isweekly",
    "ismonthly",
    "isseconds",
    "isinseconds",
    "isminutes",
    "ishours",
    "isdwm",
    "in_seconds",
    "from_seconds",
    "change",
];

/// `` `period`, `main_period`, … `` — the exact `supported:` payload used in
/// the unknown-member error. Derived from [`TIMEFRAME_MEMBERS`]; built only on
/// the error path.
fn supported_members() -> String {
    TIMEFRAME_MEMBERS
        .iter()
        .map(|m| format!("`{m}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Member probe for the PYNE qualified-path rule (`timeframe.<attr>` known
/// to the built-in namespace, regardless of any local shadowing). Shares
/// [`TIMEFRAME_MEMBERS`] with the resolver.
pub(crate) fn member_known(attr: &str) -> bool {
    TIMEFRAME_MEMBERS.contains(&attr)
}

/// Resolve `timeframe.<attr>` against the chart timeframe in `meta`.
/// The accepted set is exactly [`TIMEFRAME_MEMBERS`]; the match below is
/// total over it (any future member added to the const without a value arm
/// trips the `unreachable!` in the equivalence test).
pub(crate) fn member(meta: &BarMeta, attr: &str, span: Span) -> Result<Value, EvalError> {
    if !TIMEFRAME_MEMBERS.contains(&attr) {
        return Err(EvalError::at(
            span,
            format!(
                "unknown member `timeframe.{attr}` (supported: {})",
                supported_members()
            ),
        ));
    }
    let f = period_flags(&meta.timeframe);
    let value = match attr {
        "period" => Value::Str(std::rc::Rc::from(f.period)),
        "main_period" => Value::Str(std::rc::Rc::from(f.main_period)),
        "multiplier" => Value::Int(f.multiplier),
        "isintraday" => Value::Bool(f.isintraday),
        "isdaily" => Value::Bool(f.isdaily),
        "isweekly" => Value::Bool(f.isweekly),
        "ismonthly" => Value::Bool(f.ismonthly),
        "isseconds" => Value::Bool(f.isseconds),
        "isinseconds" => Value::Bool(f.isinseconds),
        "isminutes" => Value::Bool(f.isminutes),
        "ishours" => Value::Bool(f.ishours),
        "isdwm" => Value::Bool(f.isdwm),
        "in_seconds" => Value::Builtin("timeframe.in_seconds"),
        "from_seconds" => Value::Builtin("timeframe.from_seconds"),
        "change" => Value::Builtin("timeframe.change"),
        _ => unreachable!("TIMEFRAME_MEMBERS and member() are out of sync: {attr}"),
    };
    Ok(value)
}

/// Dispatch `timeframe.<rest>(args)` from the builtins call path.
/// `rest` is the member after the `timeframe.` prefix.
pub(crate) fn call(rest: &str, args: &[Value], span: Span, env: &Env) -> Result<Value, EvalError> {
    match rest {
        "in_seconds" => {
            if args.len() > 1 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "timeframe.in_seconds takes at most 1 argument, got {}",
                        args.len()
                    ),
                ));
            }
            let tf = match args.first() {
                None => None,
                Some(v) => text_of_arg(v).map_err(|m| EvalError::at(span, m))?,
            };
            let chart = env.chart_timeframe();
            let effective = match tf.as_deref() {
                Some(s) if !s.is_empty() => s,
                _ => chart.as_str(),
            };
            in_seconds(Some(effective))
                .map(Value::Int)
                .map_err(|msg| EvalError::at(span, msg))
        }
        "from_seconds" => {
            if args.len() != 1 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "timeframe.from_seconds takes exactly 1 argument, got {}",
                        args.len()
                    ),
                ));
            }
            let secs = int_seconds_arg(&args[0], span)?;
            Ok(Value::Str(std::rc::Rc::from(from_seconds(secs))))
        }
        "change" => {
            if args.len() > 1 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "timeframe.change takes at most 1 argument, got {}",
                        args.len()
                    ),
                ));
            }
            // PYNE (`_builtin_timeframe_change`): no argument → false.
            let Some(first) = args.first() else {
                return Ok(Value::Bool(false));
            };
            let tf = match text_of_arg(first).map_err(|m| EvalError::at(span, m))? {
                Some(s) if !s.is_empty() => s,
                _ => return Ok(Value::Bool(false)), // na / empty tf → soft-false
            };
            let Some(curr) = epoch_secs(env.get("time").cloned()) else {
                return Ok(Value::Bool(false));
            };
            let meta = env.bar_meta_cloned();
            let changed = period_changed(
                curr,
                meta.prev_time.map(|t| t as f64),
                &tf,
                Some(meta.index as i64),
            );
            Ok(Value::Bool(changed))
        }
        _ => Err(EvalError::at(
            span,
            format!("unknown builtin `timeframe.{rest}`"),
        )),
    }
}
