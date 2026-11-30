// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29b: bare v6 time intrinsics — `timenow`, `time_close`,
//! `time_tradingday`, `year`, `month`, `weekofyear`, `dayofyear`,
//! `dayofmonth`, `dayofweek`, `hour`, `minute`, `second`,
//! `last_bar_index`, `last_bar_time`.
//!
//! All fourteen are seeded as full-history `Int` series per bar (like
//! `time`/`bar_index`), so `year[1]`, `time_close[1]` etc. read history and
//! headless (`eval_script*`, no bars) keeps scalar `Int(0)` seeds.
//!
//! Units: this engine's bar time is **epoch seconds** (PYNE: milliseconds) —
//! global divergence, documented in GLOSSARY/PARITY. `timenow` is the host
//! wall clock at run start, in seconds (PYNE: ms, host-seeded). `time_close`
//! is the *next* bar's open time, or `bar.time + 86_400` for the final bar —
//! PYNE's documented host fallback ("next bar open; last bar open plus one
//! day"), computed here from the in-memory bar slice, so it is exact for
//! in-order bars. `time_tradingday` is UTC midnight of the bar's day.
//! Calendar fields are computed in UTC (no tz database is linked).
//!
//! PYNE takes optional args (`year(time)`); this engine implements the bare
//! zero-arg series forms only. `weekofyear` is the ISO-8601 week number.
//! `dayofweek` uses the Pine convention 1 = Sunday … 7 = Saturday.

use super::timeframe;

/// Seed order (append-only; index-stable for the IR `GLOBAL_SEEDS` tail).
pub(crate) const NAMES: &[&str; 14] = &[
    "timenow",
    "time_close",
    "time_tradingday",
    "year",
    "month",
    "weekofyear",
    "dayofyear",
    "dayofmonth",
    "dayofweek",
    "hour",
    "minute",
    "second",
    "last_bar_index",
    "last_bar_time",
];

/// Per-bar values for the 14 intrinsics, in [`NAMES`] order.
/// `times` is the full bar-time column (epoch seconds, ascending); `now`
/// is the run's host wall clock (epoch seconds), captured once per run.
pub(crate) fn values(i: usize, times: &[i64], now: i64) -> [i64; NAMES.len()] {
    let t = times[i];
    let p = timeframe::bar_time_parts(t);
    let n = times.len() as i64;
    let close = if i + 1 < times.len() {
        times[i + 1]
    } else {
        t + 86_400
    };
    [
        now,
        close,
        p.tradingday,
        p.year,
        p.month,
        p.weekofyear,
        p.dayofyear,
        p.dayofmonth,
        p.dayofweek,
        p.hour,
        p.minute,
        p.second,
        n - 1,
        times[times.len() - 1],
    ]
}

/// Host wall clock in epoch seconds (run-constant).
pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
