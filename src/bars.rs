// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Shared bars parsing for the `pyne` CLI and the `pyne-bench` harness.
//!
//! This file is not part of the library crate: each binary includes it with
//! `#[path = "../bars.rs"] mod bars;` so both share one copy of the parser
//! (no copy-paste drift between the user-facing CLI and the benchmark).
//! Everything here is `pub(crate)` to the including binary.
//!
//! CSV/JSON bars parsing, the shared deterministic `--bars-synth` generator,
//! the shared hand-rolled JSON value (parse + write), and `value_to_json`.
//! `CsvMode::Lenient` is the historical pyne-bench behaviour (unknown CSV
//! columns ignored, non-finite numbers tolerated); `CsvMode::Strict` is what
//! the CLI uses (unknown columns rejected, non-finite numbers rejected).

use pyne::eval::{Bar, HostColumnValue, HostColumns, Value};

/// Classify a JSON host-column value: numbers become `Number`, everything
/// else (null, bool, string, array, non-finite float) is `NonNumeric`.
fn host_json(item: &json::Json, name: &str) -> Option<HostColumnValue> {
    match item.get(name)? {
        json::Json::Int(i) => Some(HostColumnValue::Number(*i as f64)),
        json::Json::UInt(u) => Some(HostColumnValue::Number(*u as f64)),
        json::Json::Float(f) if f.is_finite() => Some(HostColumnValue::Number(*f)),
        _ => Some(HostColumnValue::NonNumeric),
    }
}

/// Classify a CSV host-column cell: a finite number is `Number`, anything
/// else present (including an empty cell) is `NonNumeric`.
fn host_cell(fields: &[&str], idx: Option<usize>) -> Option<HostColumnValue> {
    let raw = fields.get(idx?)?.trim();
    match raw.parse::<f64>() {
        Ok(f) if f.is_finite() => Some(HostColumnValue::Number(f)),
        _ => Some(HostColumnValue::NonNumeric),
    }
}

/// The fixed host-column names accepted at the parsing layer (SoT
/// `host_columns.py` — the three names, no open-ended set).
const HOST_COLUMNS: [&str; 3] = ["aggressor_side", "bid", "ask"];

/// How strictly to treat the CSV/JSON bars payload.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CsvMode {
    /// Historical pyne-bench behaviour: unknown CSV columns are ignored,
    /// non-finite numbers pass through. (Only pyne-bench uses this; the CLI
    /// always passes `Strict`.)
    #[allow(dead_code)]
    Lenient,
    /// CLI behaviour: unknown/duplicate CSV columns are rejected and every
    /// parsed number must be finite and fit `time` into an i64.
    Strict,
}

pub(crate) mod json {
    //! Minimal dependency-free JSON value, writer, and parser. Numbers keep a
    //! separate Int/Float representation so tolerance-0 comparison can be exact.

    use std::fmt::Write as _;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Json {
        Null,
        Bool(bool),
        Int(i64),
        /// Unsigned 64-bit integers that do not fit an i64 (e.g. large seeds).
        /// Only the CLI's `--format json` writer produces it; the parser
        /// never does. (Allowed to be dead in the bench binary.)
        #[allow(dead_code)]
        UInt(u64),
        Float(f64),
        Str(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Array(a) => Some(a),
                _ => None,
            }
        }
        pub fn as_f64(&self) -> Option<f64> {
            match self {
                Json::Int(i) => Some(*i as f64),
                Json::UInt(u) => Some(*u as f64),
                Json::Float(f) => Some(*f),
                _ => None,
            }
        }
        pub fn to_compact(&self) -> String {
            let mut s = String::new();
            write_value(self, &mut s);
            s
        }
    }

    pub fn parse(input: &str) -> Result<Json, String> {
        let mut p = Parser {
            b: input.as_bytes(),
            i: 0,
        };
        p.ws();
        let v = p.value(0)?;
        p.ws();
        if p.i != p.b.len() {
            return Err(format!("trailing data at byte {}", p.i));
        }
        Ok(v)
    }

    struct Parser<'a> {
        b: &'a [u8],
        i: usize,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }

        fn peek(&self) -> Option<u8> {
            self.b.get(self.i).copied()
        }

        fn expect_lit(&mut self, lit: &str) -> Result<(), String> {
            if self.b[self.i..].starts_with(lit.as_bytes()) {
                self.i += lit.len();
                Ok(())
            } else {
                Err(format!("expected `{lit}` at byte {}", self.i))
            }
        }

        fn value(&mut self, depth: usize) -> Result<Json, String> {
            if depth > 100 {
                return Err("nesting too deep".into());
            }
            self.ws();
            match self.peek() {
                Some(b'{') => self.object(depth),
                Some(b'[') => self.array(depth),
                Some(b'"') => Ok(Json::Str(self.string()?)),
                Some(b't') => {
                    self.expect_lit("true")?;
                    Ok(Json::Bool(true))
                }
                Some(b'f') => {
                    self.expect_lit("false")?;
                    Ok(Json::Bool(false))
                }
                Some(b'n') => {
                    self.expect_lit("null")?;
                    Ok(Json::Null)
                }
                Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
                Some(c) => Err(format!("unexpected byte `{}` at {}", c as char, self.i)),
                None => Err("unexpected end of input".into()),
            }
        }

        fn object(&mut self, depth: usize) -> Result<Json, String> {
            self.i += 1; // `{`
            let mut pairs = Vec::new();
            self.ws();
            if self.peek() == Some(b'}') {
                self.i += 1;
                return Ok(Json::Object(pairs));
            }
            loop {
                self.ws();
                if self.peek() != Some(b'"') {
                    return Err(format!("expected object key at byte {}", self.i));
                }
                let key = self.string()?;
                self.ws();
                if self.peek() != Some(b':') {
                    return Err(format!("expected `:` at byte {}", self.i));
                }
                self.i += 1;
                let value = self.value(depth + 1)?;
                pairs.push((key, value));
                self.ws();
                match self.peek() {
                    Some(b',') => {
                        self.i += 1;
                    }
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(Json::Object(pairs));
                    }
                    _ => return Err(format!("expected `,` or `}}` at byte {}", self.i)),
                }
            }
        }

        fn array(&mut self, depth: usize) -> Result<Json, String> {
            self.i += 1; // `[`
            let mut items = Vec::new();
            self.ws();
            if self.peek() == Some(b']') {
                self.i += 1;
                return Ok(Json::Array(items));
            }
            loop {
                items.push(self.value(depth + 1)?);
                self.ws();
                match self.peek() {
                    Some(b',') => {
                        self.i += 1;
                    }
                    Some(b']') => {
                        self.i += 1;
                        return Ok(Json::Array(items));
                    }
                    _ => return Err(format!("expected `,` or `]` at byte {}", self.i)),
                }
            }
        }

        fn string(&mut self) -> Result<String, String> {
            self.i += 1; // opening quote
            let mut out = String::new();
            loop {
                match self.peek() {
                    None => return Err("unterminated string".into()),
                    Some(b'"') => {
                        self.i += 1;
                        return Ok(out);
                    }
                    Some(b'\\') => {
                        self.i += 1;
                        match self.peek() {
                            Some(b'"') => {
                                out.push('"');
                                self.i += 1;
                            }
                            Some(b'\\') => {
                                out.push('\\');
                                self.i += 1;
                            }
                            Some(b'/') => {
                                out.push('/');
                                self.i += 1;
                            }
                            Some(b'b') => {
                                out.push('\u{8}');
                                self.i += 1;
                            }
                            Some(b'f') => {
                                out.push('\u{c}');
                                self.i += 1;
                            }
                            Some(b'n') => {
                                out.push('\n');
                                self.i += 1;
                            }
                            Some(b'r') => {
                                out.push('\r');
                                self.i += 1;
                            }
                            Some(b't') => {
                                out.push('\t');
                                self.i += 1;
                            }
                            Some(b'u') => {
                                self.i += 1;
                                let hi = self.hex4()?;
                                let cp = if (0xD800..0xDC00).contains(&hi) {
                                    if self.peek() == Some(b'\\') {
                                        self.i += 1;
                                        if self.peek() == Some(b'u') {
                                            self.i += 1;
                                            let lo = self.hex4()?;
                                            if !(0xDC00..0xE000).contains(&lo) {
                                                return Err("bad low surrogate".into());
                                            }
                                            0x10000 + (((hi - 0xD800) << 10) | (lo - 0xDC00))
                                        } else {
                                            return Err("expected low surrogate".into());
                                        }
                                    } else {
                                        return Err("expected low surrogate".into());
                                    }
                                } else {
                                    hi
                                };
                                out.push(
                                    char::from_u32(cp)
                                        .ok_or_else(|| "bad code point".to_string())?,
                                );
                            }
                            other => {
                                return Err(format!(
                                    "bad escape `\\{}`",
                                    other.map(|c| c as char).unwrap_or('?')
                                ))
                            }
                        }
                    }
                    Some(c) if c < 0x20 => return Err(format!("control byte 0x{c:02x} in string")),
                    Some(_) => {
                        // Decode exactly one scalar from the lead byte; validating the
                        // tail of the remaining buffer here would make parsing O(n²).
                        let len = Self::utf8_len(self.b[self.i])?;
                        let end = self.i + len;
                        if end > self.b.len() {
                            return Err("truncated utf-8 sequence".into());
                        }
                        let s = std::str::from_utf8(&self.b[self.i..end])
                            .map_err(|_| "invalid utf-8 in string".to_string())?;
                        let ch = s.chars().next().ok_or("invalid utf-8 in string")?;
                        out.push(ch);
                        self.i = end;
                    }
                }
            }
        }

        fn utf8_len(b: u8) -> Result<usize, String> {
            match b {
                0x00..=0x7F => Ok(1),
                0xC0..=0xDF => Ok(2),
                0xE0..=0xEF => Ok(3),
                0xF0..=0xF7 => Ok(4),
                _ => Err("invalid utf-8 lead byte".to_string()),
            }
        }

        fn hex4(&mut self) -> Result<u32, String> {
            let mut v: u32 = 0;
            for _ in 0..4 {
                let c = self.peek().ok_or("truncated \\u escape")?;
                let d = (c as char).to_digit(16).ok_or("bad hex in \\u escape")?;
                v = v * 16 + d;
                self.i += 1;
            }
            Ok(v)
        }

        fn number(&mut self) -> Result<Json, String> {
            let start = self.i;
            if self.peek() == Some(b'-') {
                self.i += 1;
            }
            let mut seen_dot = false;
            let mut seen_exp = false;
            while let Some(c) = self.peek() {
                match c {
                    b'0'..=b'9' => self.i += 1,
                    b'.' if !seen_dot && !seen_exp => {
                        seen_dot = true;
                        self.i += 1;
                    }
                    b'e' | b'E' if !seen_exp => {
                        seen_exp = true;
                        self.i += 1;
                        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                            self.i += 1;
                        }
                    }
                    _ => break,
                }
            }
            let text = std::str::from_utf8(&self.b[start..self.i])
                .map_err(|_| "bad number utf-8".to_string())?;
            if text == "-" || text.is_empty() {
                return Err(format!("bad number at byte {start}"));
            }
            if seen_dot || seen_exp {
                text.parse::<f64>()
                    .map(Json::Float)
                    .map_err(|_| format!("bad number `{text}`"))
            } else {
                match text.parse::<i64>() {
                    Ok(i) => Ok(Json::Int(i)),
                    Err(_) => text
                        .parse::<f64>()
                        .map(Json::Float)
                        .map_err(|_| format!("bad number `{text}`")),
                }
            }
        }
    }

    fn write_value(v: &Json, out: &mut String) {
        match v {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Int(i) => {
                let _ = write!(out, "{i}");
            }
            Json::UInt(u) => {
                let _ = write!(out, "{u}");
            }
            Json::Float(f) => {
                if f.is_finite() {
                    let _ = write!(out, "{f}");
                } else {
                    out.push_str("null");
                }
            }
            Json::Str(s) => write_string(s, out),
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_value(item, out);
                }
                out.push(']');
            }
            Json::Object(pairs) => {
                out.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(k, out);
                    out.push(':');
                    write_value(v, out);
                }
                out.push('}');
            }
        }
    }

    fn write_string(s: &str, out: &mut String) {
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
}

pub(crate) use json::Json;

/// Deterministic synthetic bars (same shape as the perf harness fixture):
/// a gentle sine-like close with derived OHLC, volume in [100, 149],
/// and daily time steps starting at 2023-11-14 (1_700_000_000 epoch).
pub(crate) fn synth_bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let i = i as f64;
            let close = 100.0 + 20.0 * (i * 0.05).sin() + (i % 7.0) - 3.0;
            let open = close - 0.5 + (i % 3.0) * 0.25;
            let high = close.max(open) + 1.5;
            let low = close.min(open) - 1.5;
            Bar::new(
                open,
                high,
                low,
                close,
                100.0 + (i % 50.0),
                1_700_000_000 + (i as i64) * 86_400,
            )
        })
        .collect()
}

/// 2^63 as f64; times at or above this (or below its negation) do not fit an i64.
const I64_UPPER_EXCLUSIVE: f64 = 9_223_372_036_854_775_808.0;

fn finite(label: &str, v: f64) -> Result<(), String> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(format!("{label}: not a finite number"))
    }
}

fn time_i64(t: f64, label: &str) -> Result<i64, String> {
    if !t.is_finite() {
        return Err(format!("{label}: `time` is not a finite number"));
    }
    if !(-I64_UPPER_EXCLUSIVE..I64_UPPER_EXCLUSIVE).contains(&t) {
        return Err(format!(
            "{label}: `time` {t} is out of range for epoch seconds"
        ));
    }
    Ok(t as i64)
}

pub(crate) fn parse_bars_json(text: &str, mode: CsvMode) -> Result<Vec<Bar>, String> {
    let parsed = json::parse(text).map_err(|e| format!("bars JSON: {e}"))?;
    let items = parsed
        .as_array()
        .ok_or_else(|| "bars JSON must be an array of objects".to_string())?;
    let mut bars = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let field = |name: &str| -> Result<f64, String> {
            item.get(name)
                .and_then(Json::as_f64)
                .ok_or_else(|| format!("bar {i}: missing or non-numeric `{name}`"))
        };
        let (open, high, low, close, volume, time) = (
            field("open")?,
            field("high")?,
            field("low")?,
            field("close")?,
            field("volume")?,
            field("time")?,
        );
        if mode == CsvMode::Strict {
            finite(&format!("bar {i}: `open`"), open)?;
            finite(&format!("bar {i}: `high`"), high)?;
            finite(&format!("bar {i}: `low`"), low)?;
            finite(&format!("bar {i}: `close`"), close)?;
            finite(&format!("bar {i}: `volume`"), volume)?;
        }
        let time = match mode {
            CsvMode::Strict => time_i64(time, &format!("bar {i}"))?,
            CsvMode::Lenient => time as i64,
        };
        let host = HostColumns {
            aggressor_side: host_json(item, "aggressor_side"),
            bid: host_json(item, "bid"),
            ask: host_json(item, "ask"),
        };
        bars.push(Bar::new(open, high, low, close, volume, time).with_host(host));
    }
    Ok(bars)
}

pub(crate) fn parse_bars_csv(text: &str, mode: CsvMode) -> Result<Vec<Bar>, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or("empty bars CSV")?;
    let cols: Vec<String> = header
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    if mode == CsvMode::Strict {
        let mut seen = std::collections::HashSet::new();
        for c in &cols {
            if !seen.insert(c.as_str()) {
                return Err(format!("bars CSV: duplicate column `{c}`"));
            }
        }
        let unknown: Vec<&str> = cols
            .iter()
            .map(String::as_str)
            .filter(|c| {
                !matches!(*c, "open" | "high" | "low" | "close" | "volume" | "time")
                    && !HOST_COLUMNS.contains(c)
            })
            .collect();
        if !unknown.is_empty() {
            return Err(format!(
                "bars CSV: unknown column(s): {} (allowed: open, high, low, close, volume, time, aggressor_side, bid, ask)",
                unknown.join(", ")
            ));
        }
    }
    let index = |name: &str| -> Result<usize, String> {
        cols.iter()
            .position(|c| c == name)
            .ok_or_else(|| format!("bars CSV missing column `{name}`"))
    };
    let (i_open, i_high, i_low, i_close, i_vol, i_time) = (
        index("open")?,
        index("high")?,
        index("low")?,
        index("close")?,
        index("volume")?,
        index("time")?,
    );
    let host_idx = |name: &str| cols.iter().position(|c| c == name);
    let (i_aggressor, i_bid, i_ask) =
        (host_idx("aggressor_side"), host_idx("bid"), host_idx("ask"));
    let mut bars = Vec::new();
    for (lineno, line) in lines.enumerate() {
        let lineno = lineno + 2;
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        let get = |idx: usize| -> Result<f64, String> {
            fields
                .get(idx)
                .ok_or_else(|| format!("bars CSV line {lineno}: missing field"))?
                .parse::<f64>()
                .map_err(|_| format!("bars CSV line {lineno}: bad number `{}`", fields[idx]))
        };
        let (open, high, low, close, volume, time) = (
            get(i_open)?,
            get(i_high)?,
            get(i_low)?,
            get(i_close)?,
            get(i_vol)?,
            get(i_time)?,
        );
        if mode == CsvMode::Strict {
            finite(&format!("bars CSV line {lineno}: `open`"), open)?;
            finite(&format!("bars CSV line {lineno}: `high`"), high)?;
            finite(&format!("bars CSV line {lineno}: `low`"), low)?;
            finite(&format!("bars CSV line {lineno}: `close`"), close)?;
            finite(&format!("bars CSV line {lineno}: `volume`"), volume)?;
        }
        let time = match mode {
            CsvMode::Strict => time_i64(time, &format!("bars CSV line {lineno}"))?,
            CsvMode::Lenient => time as i64,
        };
        let host = HostColumns {
            aggressor_side: host_cell(&fields, i_aggressor),
            bid: host_cell(&fields, i_bid),
            ask: host_cell(&fields, i_ask),
        };
        bars.push(Bar::new(open, high, low, close, volume, time).with_host(host));
    }
    Ok(bars)
}

pub(crate) fn value_to_json(v: &Value) -> Json {
    match v {
        Value::Na => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(i) => Json::Int(*i),
        Value::Float(f) => {
            if f.is_finite() {
                Json::Float(*f)
            } else {
                Json::Null
            }
        }
        Value::Str(s) | Value::Color(s) => Json::Str(s.to_string()),
        Value::Array(items) => Json::Array(items.borrow().iter().map(value_to_json).collect()),
        Value::Series(sr) => {
            let c = sr.current();
            if c.is_finite() {
                Json::Float(c)
            } else {
                Json::Null
            }
        }
        // Objects, functions, namespaces: not representable as JSON numbers;
        // emit a deterministic tag so parity is still comparable.
        other => Json::Str(format!("{other}")),
    }
}

/// Fallible twin of [`value_to_json`] for the CLI's `--format json` output.
///
/// The approved CLI scope requires non-finite floats to be **rejected**, not
/// mapped to `null` (which would be indistinguishable from `na`). This variant
/// returns `Err` naming a non-finite float instead of writing a `null`.
/// Keep it in sync with `value_to_json`; they differ only on non-finite
/// floats. (`value_to_json` keeps the map-to-`null` behaviour for the
/// internal pyne-bench harness, which does not call this — hence the allow.)
#[allow(dead_code)]
pub(crate) fn value_to_json_checked(v: &Value) -> Result<Json, String> {
    fn finite(f: f64) -> Result<Json, String> {
        if f.is_finite() {
            Ok(Json::Float(f))
        } else {
            Err(format!(
                "non-finite value ({f}) cannot be represented in JSON"
            ))
        }
    }
    match v {
        Value::Na => Ok(Json::Null),
        Value::Bool(b) => Ok(Json::Bool(*b)),
        Value::Int(i) => Ok(Json::Int(*i)),
        Value::Float(f) => finite(*f),
        Value::Str(s) | Value::Color(s) => Ok(Json::Str(s.to_string())),
        Value::Array(items) => Ok(Json::Array(
            items
                .borrow()
                .iter()
                .map(value_to_json_checked)
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::Series(sr) => finite(sr.current()),
        other => Ok(Json::Str(format!("{other}"))),
    }
}
