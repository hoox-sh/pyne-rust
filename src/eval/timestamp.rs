// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `timestamp(...)` — calendar-to-epoch builtin (PYNE `utility.py` port).
//!
//! Accepted forms (matching PYNE's `_builtin_timestamp`):
//!
//! - `timestamp(year, month, day[, hour[, minute[, second]]])` — components;
//!   overflow rolls (`month=13` → January next year, `hour=24` → next day,
//!   `month=0` → January), per PYNE's `timedelta` arithmetic. Year clamps to
//!   `1..=9999`. Components may be floats (truncated), bools and numeric
//!   strings; a `na` year/month/day yields `na`, a `na` hour/minute/second
//!   yields 0.
//! - `timestamp("Dec 01 2021 23:59:59")` and the other date-string forms PYNE
//!   accepts (month names, US comma forms, ISO with `T` or space,
//!   space-separated numerics, optional trailing/leading timezone designators
//!   like `GMT+10`, `UTC-5`, `+0530`, `Z`, `+08:00`). Unparseable strings are a
//!   hard error (`timestamp() could not parse date string`), matching PYNE's
//!   `_error`. The component path rolls overflow; the string path validates
//!   strictly (`2021-02-29` is an error, not a roll into March).
//! - `timestamp(timezone, year, month, day[, hour[, minute[, second]]])` —
//!   e.g. `timestamp("GMT", 2019, 8, 5, 12, 0)`; components are interpreted in
//!   that zone. Only `UTC`/`GMT` and fixed offsets (`UTC-5`, `GMT+10`,
//!   `UTC+05:30`, `+0530`, …) are supported; anything unrecognised resolves to
//!   UTC, mirroring PYNE's fallback when `zoneinfo` is unavailable or the
//!   name cannot be resolved.
//! - `timestamp(<single number>)` — returned unchanged (truncated to int),
//!   PYNE's pass-through case.
//!
//! Return type: **epoch seconds** (this engine's `Bar::time` unit), UTC.
//! PYNE returns epoch *milliseconds*; here seconds are the engine-wide unit
//! (`time`, bar timestamps), so returning ms would make `timestamp(...)`
//! uncomparable with `time`. Deliberate, documented divergence.
//!
//! Deliberate deltas vs PYNE (none silent):
//!
//! - **Units**: seconds, not milliseconds (see above).
//! - **Timezone database**: no IANA/zoneinfo database is linked. Fixed-offset
//!   specs are exact; IANA names (`America/New_York`) resolve to UTC — the
//!   same thing PYNE does when `zoneinfo` is missing or the name fails.
//! - **Named arguments**: rejected by the engine for all non-input builtins
//!   (same policy as every other builtin here); PYNE's
//!   `timestamp(timezone=…, year=…)` kwargs form is not available.
//! - **Extra positional args** beyond the 6 components are ignored (PYNE
//!   ignores `comp[6:]` the same way). Malformed/unknown arguments error with
//!   a span like every other engine builtin.
//! - **Out-of-range results** (absurd components) error with
//!   `Invalid date/time arguments` (PYNE raises `ValueError` → `_error`)
//!   instead of wrapping.

use crate::lexer::Span;

use super::timeframe::days_from_civil;
use super::{builtins::is_na_value, EvalError, Value};

// ---------------------------------------------------------------------------
// epoch math
// ---------------------------------------------------------------------------

/// PYNE `_normalize_year_month`: month 0 → January; month <1 or >12 rolls
/// across years; year clamped to `1..=9999`.
fn normalize_year_month(year: i64, month: i64) -> (i64, i64) {
    let mut y = year;
    let m = month;
    if m == 0 {
        return (y.clamp(1, 9999), 1);
    }
    if !(1..=12).contains(&m) {
        let m0 = m - 1;
        y += m0.div_euclid(12);
        y = y.clamp(1, 9999);
        return (y, m0.rem_euclid(12) + 1);
    }
    (y.clamp(1, 9999), m)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

/// `(year, month, day, hour, minute, second)` → UTC epoch seconds with
/// PYNE-style component rollover (day/hour/minute/second overflow rolls on
/// top of the normalized year/month anchor). `tz_offset_secs` is seconds east
/// of UTC for the zone the components are expressed in.
fn components_to_epoch(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    tz_offset_secs: i64,
) -> Result<i64, EvalError> {
    let (y, m) = normalize_year_month(year, month);
    let total = days_from_civil(y, m, 1) as i128 * 86_400
        + (day as i128 - 1) * 86_400
        + hour as i128 * 3600
        + minute as i128 * 60
        + second as i128
        - tz_offset_secs as i128;
    i64::try_from(total).map_err(|_| EvalError {
        message: "Invalid date/time arguments: out of range".to_string(),
        span: None,
    })
}

// ---------------------------------------------------------------------------
// timezone spec parsing (fixed offsets only — see module docs)
// ---------------------------------------------------------------------------

/// PYNE `_offset_from_digits`: 1–2 digits → hours; 3–4 digits → `H[H]MM`
/// (left-padded to 4). Offset in seconds east of UTC; minutes roll into hours.
fn offset_from_digits(sign: i64, digits: &str) -> Option<i64> {
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m) = if digits.len() <= 2 {
        (digits.parse::<i64>().ok()?, 0)
    } else {
        let padded = format!("{digits:0>4}");
        (
            padded[..2].parse::<i64>().ok()?,
            padded[2..].parse::<i64>().ok()?,
        )
    };
    Some(sign * (h * 3600 + m * 60))
}

/// Parse the body after a leading `+`/`-`: `H`, `HH`, `HMM`/`HHMM`, or
/// `H:MM` / `HH:MM`. Returns seconds east of UTC.
fn parse_signed_offset(sign: char, rest: &str) -> Option<i64> {
    let sign: i64 = if sign == '-' { -1 } else { 1 };
    let rest = rest.trim();
    if let Some((h, m)) = rest.split_once(':') {
        if (1..=2).contains(&h.len())
            && h.bytes().all(|b| b.is_ascii_digit())
            && m.len() == 2
            && m.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(sign * (h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60));
        }
        return None;
    }
    offset_from_digits(sign, rest)
}

/// Resolve a Pine timezone spec to a fixed offset in seconds east of UTC.
/// Unrecognised names (including IANA names — no tz database is linked)
/// resolve to 0 (UTC), matching PYNE's fallback when `zoneinfo` is missing.
pub(crate) fn resolve_timezone_offset(spec: &str) -> i64 {
    let z = spec.trim();
    for known in ["UTC", "Etc/UTC", "GMT", "syminfo.timezone"] {
        if z.eq_ignore_ascii_case(known) {
            return 0;
        }
    }
    // Strip an optional leading UTC/GMT designator: "UTC+05:30", "GMT -5".
    let upper = z.to_ascii_uppercase();
    let mut body = z;
    for prefix in ["UTC", "GMT"] {
        if upper.starts_with(prefix) {
            let rest = z[prefix.len()..].trim_start();
            if rest.starts_with('+') || rest.starts_with('-') {
                body = rest;
            }
            break;
        }
    }
    if let Some(first) = body.chars().next() {
        if first == '+' || first == '-' {
            if let Some(off) = parse_signed_offset(first, &body[first.len_utf8()..]) {
                return off;
            }
        }
    }
    // Bare signed offset with no designator ("+0530").
    if let Some(first) = z.chars().next() {
        if (first == '+' || first == '-') && z.len() > 1 {
            if let Some(off) = parse_signed_offset(first, &z[first.len_utf8()..]) {
                return off;
            }
        }
    }
    0
}

// ---------------------------------------------------------------------------
// date-string parsing (PYNE `_parse_timestamp_string`)
// ---------------------------------------------------------------------------

const FORMATS: &[&str] = &[
    // Month name first
    "%b %d %Y %H:%M:%S",
    "%B %d %Y %H:%M:%S",
    "%b %d %Y %H:%M",
    "%B %d %Y %H:%M",
    "%b %d %Y",
    "%B %d %Y",
    // US comma forms: "January 1, 2024", "Jan 1, 2024 00:00"
    "%b %d, %Y %H:%M:%S",
    "%B %d, %Y %H:%M:%S",
    "%b %d, %Y %H:%M",
    "%B %d, %Y %H:%M",
    "%b %d, %Y",
    "%B %d, %Y",
    // Day first
    "%d %b %Y %H:%M:%S",
    "%d %B %Y %H:%M:%S",
    "%d %b %Y %H:%M",
    "%d %B %Y %H:%M",
    "%d %b %Y",
    "%d %B %Y",
    // Day first with comma after month name
    "%d %b, %Y %H:%M:%S",
    "%d %B, %Y %H:%M:%S",
    "%d %b, %Y %H:%M",
    "%d %B, %Y %H:%M",
    "%d %b, %Y",
    "%d %B, %Y",
    // ISO (space or T separator)
    "%Y-%m-%d %H:%M:%S",
    "%Y-%m-%d %H:%M",
    "%Y-%m-%dT%H:%M:%S",
    "%Y-%m-%dT%H:%M",
    "%Y-%m-%d",
    // Space-separated numeric: "2021 01 01"
    "%Y %m %d %H:%M:%S",
    "%Y %m %d %H:%M",
    "%Y %m %d",
];

fn month_from_name(name: &str) -> Option<i64> {
    match name.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

#[derive(Default, Clone, Copy)]
struct ParsedDate {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// PYNE `_normalize`: whitespace collapse, `0000-` → `0001-`, date/time colon
/// split, `15Aug` → `15 Aug`, `Sept`/`Janv` aliases.
fn normalize(s: &str) -> String {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let b = collapsed.as_bytes();
    let mut out = String::with_capacity(collapsed.len() + 8);
    let mut i = 0;
    while i < b.len() {
        // \b0000- → 0001-
        if collapsed[i..].starts_with("0000-") && (i == 0 || !is_word_byte(b[i - 1])) {
            out.push_str("0001-");
            i += 5;
            continue;
        }
        // (\d{4}-\d{2}-\d{2}):(\d{1,2}:\d{2}) → \1 \2
        if i + 10 < b.len()
            && b[i..i + 4].iter().all(|c| c.is_ascii_digit())
            && b[i + 4] == b'-'
            && b[i + 5].is_ascii_digit()
            && b[i + 6].is_ascii_digit()
            && b[i + 7] == b'-'
            && b[i + 8].is_ascii_digit()
            && b[i + 9].is_ascii_digit()
            && b[i + 10] == b':'
        {
            let rest = &collapsed[i + 11..];
            let rb = rest.as_bytes();
            let mut j = 0;
            while j < rb.len() && rb[j].is_ascii_digit() {
                j += 1;
            }
            if (1..=2).contains(&j)
                && j + 2 < rb.len()
                && rb[j] == b':'
                && rb[j + 1].is_ascii_digit()
                && rb[j + 2].is_ascii_digit()
            {
                out.push_str(&collapsed[i..i + 10]);
                out.push(' ');
                i += 10;
                continue;
            }
        }
        // (\d)([A-Za-z]{3,}) → \1 \2
        if b[i].is_ascii_digit() {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && b[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j - start >= 3 {
                out.push(b[i] as char);
                out.push(' ');
                i += 1;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    // \bSept\b → Sep, \bJanv\b → Jan (case-insensitive, word-ish)
    out.split(' ')
        .map(|w| {
            if w.eq_ignore_ascii_case("sept") {
                "Sep"
            } else if w.eq_ignore_ascii_case("janv") {
                "Jan"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse `s` with one strptime-style format. `None` on mismatch or
/// out-of-range component (mirrors `datetime.strptime` → ValueError).
fn parse_with_format(s: &str, fmt: &str) -> Option<ParsedDate> {
    let sb = s.as_bytes();
    let fb = fmt.as_bytes();
    let mut si = 0usize;
    let mut fi = 0usize;
    let mut out = ParsedDate {
        year: 1970,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };
    while fi < fb.len() {
        if fb[fi] == b'%' {
            let tok = *fb.get(fi + 1)?;
            fi += 2;
            match tok {
                b'Y' => {
                    if si + 4 > sb.len() || !sb[si..si + 4].iter().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    out.year = s[si..si + 4].parse().ok()?;
                    si += 4;
                }
                b'm' | b'd' | b'H' | b'M' | b'S' => {
                    let start = si;
                    while si < sb.len() && sb[si].is_ascii_digit() {
                        si += 1;
                    }
                    let len = si - start;
                    if len == 0 || len > 2 {
                        return None;
                    }
                    let v: i64 = s[start..si].parse().ok()?;
                    match tok {
                        b'm' => out.month = v,
                        b'd' => out.day = v,
                        b'H' => out.hour = v,
                        b'M' => out.minute = v,
                        _ => out.second = v,
                    }
                }
                b'b' | b'B' => {
                    let start = si;
                    while si < sb.len() && sb[si].is_ascii_alphabetic() {
                        si += 1;
                    }
                    if start == si {
                        return None;
                    }
                    out.month = month_from_name(&s[start..si])?;
                }
                _ => return None,
            }
        } else {
            if si >= sb.len() || !sb[si].eq_ignore_ascii_case(&fb[fi]) {
                return None;
            }
            si += 1;
            fi += 1;
        }
    }
    if si != sb.len() {
        return None; // unconverted data remains
    }
    if !(1..=12).contains(&out.month) {
        return None;
    }
    if out.day < 1 || out.day > days_in_month(out.year, out.month) {
        return None;
    }
    if out.hour > 23 || out.minute > 59 || out.second > 59 {
        return None;
    }
    if !(1..=9999).contains(&out.year) {
        return None;
    }
    Some(out)
}

fn try_formats(s: &str, tz_offset_secs: i64) -> Option<i64> {
    for fmt in FORMATS {
        if let Some(p) = parse_with_format(s, fmt) {
            let local = days_from_civil(p.year, p.month, p.day) as i128 * 86_400
                + p.hour as i128 * 3600
                + p.minute as i128 * 60
                + p.second as i128;
            return i64::try_from(local - tz_offset_secs as i128).ok();
        }
    }
    None
}

/// Strip a trailing/leading timezone designator, returning (date_part, offset_secs).
fn strip_timezone(s: &str) -> (String, i64) {
    // 1) leading "UTC " / "GMT " (offset 0 unless a suffix offset is also present)
    let lower = s.to_ascii_lowercase();
    let mut work: &str = s;
    if lower.starts_with("utc ") || lower.starts_with("gmt ") {
        work = s[4..].trim_start();
    }
    // 2) trailing GMT/UTC with offset: "GMT+10", "UTC-5", "UTC+05:30"
    if let Some(found) = strip_named_tz_suffix(work) {
        return found;
    }
    // 3) trailing Z (Zulu)
    if work.len() > 1 && (work.ends_with('Z') || work.ends_with('z')) {
        return (work[..work.len() - 1].trim_end().to_string(), 0);
    }
    // 4) spaced +HH:MM
    if let Some(found) = strip_suffix_offset(work, true) {
        return found;
    }
    // 5) spaced +HHMM / +H / +HH
    if let Some(found) = strip_suffix_offset(work, false) {
        return found;
    }
    // 6) ISO-attached after a digit: +08:00 / +0800 / +08
    if let Some(found) = strip_attached_offset(work) {
        return found;
    }
    // 7) bare trailing GMT/UTC without offset
    let lower_work = work.to_ascii_lowercase();
    for suffix in [" gmt", " utc"] {
        if lower_work.ends_with(suffix) {
            return (work[..work.len() - suffix.len()].trim_end().to_string(), 0);
        }
    }
    (work.to_string(), 0)
}

/// Trailing `GMT`/`UTC` with a mandatory signed offset; the designator may
/// abut the date (`00:00GMT+10`). Returns (date_part, offset_secs).
fn strip_named_tz_suffix(s: &str) -> Option<(String, i64)> {
    let upper = s.to_ascii_uppercase();
    for name in ["GMT", "UTC"] {
        let mut search_from = 0;
        while let Some(rel) = upper[search_from..].find(name) {
            let pos = search_from + rel;
            let after = s[pos + name.len()..].trim_start();
            let parsed = (|| {
                let b = after.as_bytes();
                let &sign = b.first()?;
                if sign != b'+' && sign != b'-' {
                    return None;
                }
                parse_signed_offset(sign as char, after[1..].trim())
            })();
            if let Some(off) = parsed {
                let date = s[..pos].trim_end();
                if !date.is_empty() {
                    return Some((date.to_string(), off));
                }
            }
            search_from = pos + 1;
        }
    }
    None
}

/// Trailing signed offset preceded by ASCII whitespace. With `with_colon =
/// true` only `+HH:MM` is accepted; otherwise `+H`, `+HH`, `+HMM`/`+HHMM`
/// (and colon input is rejected so the colon path owns it).
fn strip_suffix_offset(s: &str, with_colon: bool) -> Option<(String, i64)> {
    let b = s.as_bytes();
    let mut end = b.len();
    while end > 0 && b[end - 1] == b' ' {
        end -= 1;
    }
    let trimmed = &s[..end];
    let tb = trimmed.as_bytes();
    let mut j = tb.len();
    while j > 0 && tb[j - 1].is_ascii_digit() {
        j -= 1;
    }
    if j == tb.len() {
        return None; // no trailing digits
    }
    let digits_end = tb.len();
    let mut digits_start = j;
    let mut colon_pos = None;
    if digits_start >= 1 && tb[digits_start - 1] == b':' {
        colon_pos = Some(digits_start - 1);
        let mut k = digits_start - 1;
        while k > 0 && tb[k - 1].is_ascii_digit() {
            k -= 1;
        }
        if k == digits_start - 1 {
            return None; // ':' with no hours before it
        }
        digits_start = k;
    }
    if digits_start < 1 {
        return None;
    }
    let sign = tb[digits_start - 1];
    if sign != b'+' && sign != b'-' {
        return None;
    }
    let before_sign = digits_start - 1;
    if before_sign > 0 && tb[before_sign - 1] != b' ' {
        return None; // attached — handled by strip_attached_offset
    }
    if with_colon != colon_pos.is_some() {
        return None;
    }
    let body = &trimmed[digits_start..digits_end];
    let off = parse_signed_offset(sign as char, body)?;
    let date = trimmed[..before_sign].trim_end();
    if date.is_empty() {
        return None;
    }
    Some((date.to_string(), off))
}

/// ISO-attached offset after a digit: `+08:00`, `+0800`, `+08` (the last only
/// when the head looks like a time: `HH:MM` at the end, or contains `T`).
fn strip_attached_offset(s: &str) -> Option<(String, i64)> {
    let b = s.as_bytes();
    for sign_idx in (0..b.len()).rev() {
        let c = b[sign_idx];
        if c != b'+' && c != b'-' {
            continue;
        }
        if sign_idx == 0 || !b[sign_idx - 1].is_ascii_digit() {
            continue; // must directly follow a digit
        }
        let head = &s[..sign_idx];
        let rest = &s[sign_idx + 1..];
        if rest.len() == 5 && rest.as_bytes()[2] == b':' {
            if rest[..2].bytes().all(|c| c.is_ascii_digit())
                && rest[3..].bytes().all(|c| c.is_ascii_digit())
            {
                if let Some(off) = parse_signed_offset(c as char, rest) {
                    return Some((head.to_string(), off));
                }
            }
            continue;
        }
        if rest.len() == 4 && rest.bytes().all(|c| c.is_ascii_digit()) {
            if let Some(off) = parse_signed_offset(c as char, rest) {
                return Some((head.to_string(), off));
            }
            continue;
        }
        if rest.len() == 2 && rest.bytes().all(|c| c.is_ascii_digit()) {
            let hb = head.as_bytes();
            let ends_hhmm = hb.len() >= 5
                && hb[hb.len() - 5].is_ascii_digit()
                && hb[hb.len() - 4].is_ascii_digit()
                && hb[hb.len() - 3] == b':'
                && hb[hb.len() - 2].is_ascii_digit()
                && hb[hb.len() - 1].is_ascii_digit();
            if ends_hhmm || head.ends_with('T') || head.contains('T') {
                if let Some(off) = parse_signed_offset(c as char, rest) {
                    return Some((head.to_string(), off));
                }
            }
            continue;
        }
    }
    None
}

/// PYNE `_parse_timestamp_string`. Returns epoch **seconds** (PYNE: ms).
pub(crate) fn parse_date_string(text: &str) -> Option<i64> {
    let s0 = text.trim();
    if s0.is_empty() {
        return None;
    }
    let norm = normalize(s0);
    // ISO-without-offset fast path first (PYNE tries this before stripping).
    if let Some(t) = try_formats(&norm, 0) {
        return Some(t);
    }
    let (stripped, offset) = strip_timezone(&norm);
    let stripped = normalize(&stripped);
    if stripped.is_empty() {
        return None;
    }
    try_formats(&stripped, offset)
}

// ---------------------------------------------------------------------------
// component coercion (PYNE `_coerce_timestamp_component`)
// ---------------------------------------------------------------------------

fn is_numeric_str(s: &str) -> bool {
    let bytes = s.trim().as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == int_start {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac_start {
            return false;
        }
    }
    i == bytes.len()
}

/// Coerce one component to int-or-na. `None` = na (PYNE returns None for both
/// `na` input and, for required components, unparseable values are the only
/// hard error). Unparseable non-empty strings hard-error, as does a wrong-typed
/// value — PYNE raises `_error`.
fn coerce_component(v: &Value, span: Span) -> Result<Option<i64>, EvalError> {
    match v {
        Value::Str(s) => {
            let t = s.trim();
            if t.is_empty() {
                return Ok(None);
            }
            match t.parse::<f64>() {
                Ok(f) if !f.is_nan() => Ok(Some(f as i64)),
                _ => Err(EvalError::at(span, "timestamp() arguments must be numeric")),
            }
        }
        other => {
            if is_na_value(other) {
                return Ok(None);
            }
            match other {
                Value::Int(i) => Ok(Some(*i)),
                Value::Bool(b) => Ok(Some(*b as i64)),
                Value::Float(f) => Ok(Some(*f as i64)),
                Value::Series(sr) => match sr.current_slot() {
                    super::Slot::Int(i) => Ok(Some(i)),
                    super::Slot::Bool(b) => Ok(Some(b as i64)),
                    super::Slot::Float(f) => {
                        if f.is_nan() {
                            Ok(None)
                        } else {
                            Ok(Some(f as i64))
                        }
                    }
                    super::Slot::Na => Ok(None),
                },
                _ => Err(EvalError::at(span, "timestamp() arguments must be numeric")),
            }
        }
    }
}

fn is_plain_number(v: &Value) -> bool {
    matches!(v, Value::Int(_) | Value::Float(_))
}

// ---------------------------------------------------------------------------
// entry point
// ---------------------------------------------------------------------------

pub(crate) fn call(args: &[Value], span: Span) -> Result<Value, EvalError> {
    let n = args.len();

    // Fast path (PYNE's hot path): all-plain-number components.
    if n >= 3 && args.iter().all(is_plain_number) {
        let g = |i: usize| -> i64 {
            match args.get(i) {
                Some(Value::Int(i)) => *i,
                Some(Value::Float(f)) => *f as i64,
                _ => 0,
            }
        };
        let (y, m, d) = (g(0), g(1), g(2));
        let (h, mi, s) = (g(3), g(4), g(5));
        return components_to_epoch(y, m, d, h, mi, s, 0)
            .map(Value::Int)
            .map_err(|e| EvalError::at(span, e.message));
    }

    // Single argument
    if n == 1 {
        if let Value::Str(s) = &args[0] {
            return match parse_date_string(s) {
                Some(t) => Ok(Value::Int(t)),
                None => Err(EvalError::at(
                    span,
                    "timestamp() could not parse date string",
                )),
            };
        }
        return Ok(match coerce_component(&args[0], span)? {
            Some(c) => Value::Int(c),
            None => Value::Na,
        });
    }

    // General path: optional leading timezone slot.
    let mut comp: Vec<&Value> = args.iter().collect();
    let mut tz_offset: i64 = 0;
    if let Some(first) = comp.first() {
        match first {
            Value::Str(s) => {
                let stripped = s.trim();
                let is_num = is_numeric_str(stripped);
                if comp.len() >= 4 && !is_num {
                    tz_offset = resolve_timezone_offset(stripped);
                    comp.remove(0);
                } else if comp.len() < 4 || !is_num {
                    // Short non-numeric form is the date string itself.
                    return match parse_date_string(stripped) {
                        Some(t) => Ok(Value::Int(t)),
                        None => Err(EvalError::at(
                            span,
                            "timestamp() could not parse date string",
                        )),
                    };
                }
                // numeric string with >= 4 args: it is the year; fall through
            }
            v if is_na_value(v) => {
                // na in the leading slot with enough args: omitted timezone.
                if comp.len() >= 4 {
                    comp.remove(0);
                }
            }
            _ => {
                if comp.len() >= 4 && coerce_component(first, span)?.is_none() {
                    // Non-numeric leading slot that is not coercible (e.g. bool
                    // na placeholder or na series in the tz position): PYNE
                    // treats it as an omitted timezone (UTC).
                    tz_offset = 0;
                    comp.remove(0);
                }
            }
        }
    }

    if comp.len() < 3 {
        return Err(EvalError::at(span, "timestamp() requires year, month, day"));
    }
    let year = coerce_component(comp[0], span)?;
    let month = coerce_component(comp[1], span)?;
    let day = coerce_component(comp[2], span)?;
    let hour = match comp.get(3) {
        Some(v) => coerce_component(v, span)?.unwrap_or(0),
        None => 0,
    };
    let minute = match comp.get(4) {
        Some(v) => coerce_component(v, span)?.unwrap_or(0),
        None => 0,
    };
    let second = match comp.get(5) {
        Some(v) => coerce_component(v, span)?.unwrap_or(0),
        None => 0,
    };
    let (year, month, day) = match (year, month, day) {
        (Some(y), Some(m), Some(d)) => (y, m, d),
        // na in a required component → na (PYNE soft fail)
        _ => return Ok(Value::Na),
    };
    components_to_epoch(year, month, day, hour, minute, second, tz_offset)
        .map(Value::Int)
        .map_err(|e| EvalError::at(span, e.message))
}
