// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Per-bar host columns — port of PYNE's `host_columns.py` (`HOST_COLUMN_NAMES`)
//! and the ingest rules shared by the interpret host (`host.py` `_host_extra_columns`
//! and the per-bar `bid`/`ask`/`aggressor_side` scan) and the compile host.
//!
//! SoT: `pynescript/src/pynescript/host_columns.py` and
//! `pynescript/src/pynescript/runtime/host.py`.
//!
//! Exactly three fixed names, deliberately not an open-ended extension API:
//!
//! - `aggressor_side` — only on the `1T` timeframe (exact match on the
//!   upper-cased chart timeframe). Per bar the host value survives only when
//!   it is the number `1` or `2`; anything else (absent key, bool, string,
//!   other number, null) stays `na`. No carry-forward.
//! - `bid` / `ask` — any timeframe. A bar whose key is present sets the
//!   running value when the value is a non-bool number; a present but
//!   non-numeric / null / bool value resets the running value to `na`; a bar
//!   without the key keeps the last value seen; `na` before the first key.
//!
//! Bool inputs are rejected everywhere — a uniform rule that is stricter
//! than the SoT: the SoT admits a bare `True` as `1` for `aggressor_side` on
//! **both** of its paths (`raw in (1, 2)` admits Python `True`) and for
//! `bid`/`ask` on its interpret path; only `bid`/`ask` on its compile path
//! rejects bools. This engine rejects bools on all three. Recorded in
//! PARITY.md.
//!
//! Values are resolved per bar into [`Slot`]s by [`resolve`], which both bar
//! loops (interpreter and IR) call so the two hosts agree bit-for-bit.

use super::{Bar, Slot};

/// A per-bar host-column value as supplied by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostColumnValue {
    /// A usable number (finite; bools and non-finite values are mapped to
    /// [`HostColumnValue::NonNumeric`] by the ingest paths).
    Number(f64),
    /// Key present but the value is not a usable number (null, string, bool,
    /// array, …). Resets `bid`/`ask` to `na`; always `na` for `aggressor_side`.
    NonNumeric,
}

/// The three fixed host columns, per bar. `None` = key absent on that bar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostColumns {
    pub aggressor_side: Option<HostColumnValue>,
    pub bid: Option<HostColumnValue>,
    pub ask: Option<HostColumnValue>,
}

impl HostColumns {
    /// `true` when no key is present on this bar.
    pub fn is_absent(&self) -> bool {
        self.aggressor_side.is_none() && self.bid.is_none() && self.ask.is_none()
    }
}

/// Classify a JSON-ish host value for a host column. `None` maps to
/// `NonNumeric` (key present, value null); callers pass `Some(..)` per key
/// presence. Bool and non-finite numbers are `NonNumeric`.
impl HostColumnValue {
    pub fn from_f64(v: f64) -> Self {
        if v.is_finite() {
            HostColumnValue::Number(v)
        } else {
            HostColumnValue::NonNumeric
        }
    }
}

/// The per-bar seed slots for the three host columns, in
/// `[aggressor_side, bid, ask]` order.
pub(crate) struct HostColumnSlots {
    pub aggressor_side: Vec<Slot>,
    pub bid: Vec<Slot>,
    pub ask: Vec<Slot>,
}

/// The three fixed host-column names, in seed order (`aggressor_side`,
/// `bid`, `ask`). Mirrors `HOST_COLUMN_NAMES` in the SoT `host_columns.py`.
pub(crate) const HOST_COLUMN_NAMES: [&str; 3] = ["aggressor_side", "bid", "ask"];

/// Resolve the host columns of `bars` into per-bar slots.
///
/// `timeframe` is the chart timeframe (already normalized by the caller; the
/// `1T` check upper-cases a copy because callers pass raw spellings like
/// `"1t"`). `aggressor_side` is gated on the `1T` timeframe exactly; every
/// other timeframe seeds `na` on every bar regardless of host values.
pub(crate) fn resolve(bars: &[Bar], timeframe: &str) -> HostColumnSlots {
    let aggressor_live = timeframe.trim().eq_ignore_ascii_case("1T");
    let mut aggressor = Vec::with_capacity(bars.len());
    let mut bid = Vec::with_capacity(bars.len());
    let mut ask = Vec::with_capacity(bars.len());
    let mut last_bid: Option<f64> = None;
    let mut last_ask: Option<f64> = None;
    for bar in bars {
        aggressor.push(match bar.host.aggressor_side {
            Some(HostColumnValue::Number(n)) if aggressor_live && (n == 1.0 || n == 2.0) => {
                Slot::Int(n as i64)
            }
            _ => Slot::Na,
        });
        match bar.host.bid {
            Some(HostColumnValue::Number(n)) => last_bid = Some(n),
            Some(HostColumnValue::NonNumeric) => last_bid = None,
            None => {}
        }
        match bar.host.ask {
            Some(HostColumnValue::Number(n)) => last_ask = Some(n),
            Some(HostColumnValue::NonNumeric) => last_ask = None,
            None => {}
        }
        bid.push(last_bid.map(Slot::Float).unwrap_or(Slot::Na));
        ask.push(last_ask.map(Slot::Float).unwrap_or(Slot::Na));
    }
    HostColumnSlots {
        aggressor_side: aggressor,
        bid,
        ask,
    }
}
