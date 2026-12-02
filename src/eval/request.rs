// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `request.*` — data requests, backed by a host-provided
//! [`RequestProvider`]. This engine never performs I/O by itself: every
//! external datum comes through the provider trait. With the default
//! [`NoopRequestProvider`] every request resolves to Pine's canonical
//! no-data value (`na`, or an empty array for `security_lower_tf`), never to
//! fabricated prices.
//!
//! ## What is implemented
//!
//! - `request.security(symbol, timeframe, expression, gaps?, lookahead?,
//!   ignore_invalid_symbol?, ...)` — OHLCV requests with barmerge semantics:
//!   `gaps_on` (value only on the first chart bar of each HTF bucket, `na`
//!   elsewhere) and `lookahead_on` (each bucket's final values are visible for
//!   the whole bucket, i.e. lookahead bias) / `lookahead_off` (only the last
//!   *completed* bucket). `gaps`/`lookahead` accept any truthy value (Pine
//!   `barmerge.gaps_on` / `lookahead_on`). `currency`/`calc_bars_count` are
//!   accepted and ignored (PYNE behavior).
//!   - `expression` may be a string field name (`"open"|"high"|"low"|"close"|"volume"`
//!     or a derived source `"hl2"|"hlc3"|"ohlc4"|"hlcc4"`), in which case the
//!     field is taken from the provider bars (or the chart bars for the chart
//!     symbol) and aligned per the barmerge rules. Arbitrary expressions are
//!     evaluated on chart bars: for the same timeframe the value passes
//!     through unchanged; for a coarser timeframe a `Series` expression is
//!     read at the last chart bar of the relevant bucket (lookahead_off
//!     only). A **finer** timeframe yields `na` (use `security_lower_tf`).
//!   - Same-symbol requests are served from the chart's own bars without a
//!     provider (PYNE's chart passthrough); foreign symbols need a provider,
//!     otherwise `na`. An unavailable foreign symbol or a provider failure is
//!     always `na`; `ignore_invalid_symbol` only downgrades the
//!     unrecognized-timeframe spanned error to `na` (see `call_security`).
//! - `request.security_lower_tf(symbol, timeframe, expression,
//!   ignore_invalid_symbol?)` — array of the field values of all provider
//!   bars inside each chart bar's bucket, in time order. `na` when the
//!   provider cannot supply the data (or empty array for an empty bucket).
//!   `ignore_invalid_symbol` likewise only downgrades the
//!   unrecognized-timeframe spanned error to `na` (see `call_security_lower_tf`).
//!   Non-string expressions fall back to `close` (PYNE falls back to closes).
//! - `request.dividends|earnings|splits|financial|quandl|economic`
//!   `currency_rate` — scalar fundamentals via
//!   [`RequestProvider::fundamental`]; `na` when the provider has none
//!   (PYNE's `fetch_fundamental` contract).
//! - `request.seed(seed)` — reseeds the run's PRNG (affects later
//!   `math.random` calls). Returns `na` like PYNE.
//! - `request.footprint(num_ticks, va_percentage?, imbalance_percent?,
//!   symbol?)` — the current bar's order-flow footprint from the run's
//!   [`FootprintProvider`](crate::eval::FootprintProvider). The default
//!   provider derives deterministic rows from the bar's OHLCV+volume; a host
//!   with real order-flow data wires its own provider. A provider refusal or
//!   an empty footprint yields `na`. The returned
//!   [`Value::Footprint`](crate::eval::Value::Footprint) exposes the
//!   `footprint.*` methods (`poc`, `vah`, `val`, `rows`, volumes, `delta`,
//!   `get_row_by_price`).
//!
//! ## Divergences from PYNE (documented)
//!
//! - PYNE evaluates arbitrary expressions *on the HTF bars* (it re-runs them
//!   per HTF bucket); we cannot (expressions arrive pre-evaluated). For
//!   `lookahead_on` with a non-literal expression the engine yields `na`
//!   instead of leaking the bucket-final value. Simple OHLCV fields are
//!   resampled correctly in both modes.
//! - No `gaps`/`lookahead` "policy metadata" side channel is recorded; only
//!   the values are produced.
//! - Bar times are epoch **seconds** engine-wide (PYNE: ms).
//! - `request.footprint` is provider-backed; the default derivation is a
//!   documented chart-bar approximation, not exchange order flow.
//!
//! The same handlers run in the interpreter and in the IR (`CallDyn`).

use std::collections::HashMap;
use std::sync::Arc;

use crate::lexer::Span;

use super::args::{bind_positional, p, OptKind, ParamSpec};
use super::{Bar, Env, EvalError, Slot, Value};

// ───────────────────────────── provider contract ─────────────────────────────

/// Why a request could not be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// No provider is wired up (the engine default).
    NoProvider,
    /// The provider has no data for this request (unknown symbol, period …).
    Unavailable(String),
    /// The provider failed or returned unusable data.
    Failed(String),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::NoProvider => write!(f, "no request provider configured"),
            RequestError::Unavailable(m) => write!(f, "no data: {m}"),
            RequestError::Failed(m) => write!(f, "request provider failed: {m}"),
        }
    }
}
impl std::error::Error for RequestError {}

/// Kind of fundamental datum requested (see `request.dividends` etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FundamentalKind {
    Dividends,
    Earnings,
    Splits,
    /// `financial_id` + `period` (e.g. `"REVENUE"`, `"FY"`) via params.
    Financial,
    /// Quandl dataset code in the symbol slot; column via params.
    Quandl,
    /// Macro indicator; country in symbol, code in params.
    Economic,
    /// FX pair as `"FROM/TO"` in the symbol slot.
    CurrencyRate,
}

/// Named parameters for fundamental lookups. All keys are optional; the
/// engine fills the ones it knows per builtin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FundamentalParams {
    pub currency: Option<String>,
    pub financial_id: Option<String>,
    pub period: Option<String>,
    pub column: Option<String>,
    pub indicator_code: Option<String>,
}

/// Host-supplied data source. Implementations must be deterministic within
/// a run: the same `(symbol, timeframe)` asked twice returns the same bars.
pub trait RequestProvider: Send + Sync + std::fmt::Debug {
    /// Bars for `symbol` at `timeframe`, ascending by time. The provider
    /// owns bucketing; the engine only aligns them to chart bars.
    fn security_bars(&self, symbol: &str, timeframe: &str) -> Result<Vec<Bar>, RequestError>;
    /// One scalar fundamental, or `None` for "no data" (`na` in the script).
    fn fundamental(
        &self,
        kind: FundamentalKind,
        symbol: &str,
        params: &FundamentalParams,
    ) -> Result<Option<f64>, RequestError>;
}

/// Default provider: refuses everything. Every request yields `na`/empty.
/// `ignore_invalid_symbol` never reaches this layer; it only downgrades the
/// unrecognized-timeframe spanned error to `na` in the `call_security` /
/// `call_security_lower_tf` entry points, before any provider is consulted.
#[derive(Debug, Default)]
pub struct NoopRequestProvider;

impl RequestProvider for NoopRequestProvider {
    fn security_bars(&self, _symbol: &str, _timeframe: &str) -> Result<Vec<Bar>, RequestError> {
        Err(RequestError::NoProvider)
    }
    fn fundamental(
        &self,
        _kind: FundamentalKind,
        _symbol: &str,
        _params: &FundamentalParams,
    ) -> Result<Option<f64>, RequestError> {
        Err(RequestError::NoProvider)
    }
}

/// The chart symbol used when a request does not name one (mirrors PYNE's
/// `AAPL` host default for `syminfo.*`).
pub(crate) const DEFAULT_CHART_SYMBOL: &str = "AAPL";

// ───────────────────── provider cache (per run) ─────────────────────

#[derive(Clone, PartialEq, Eq, Hash)]
struct ProviderKey {
    symbol: String,
    timeframe: String,
}

type AlignKey = (String, String, String, bool, bool);

pub(crate) struct RequestCache {
    bars: HashMap<ProviderKey, Result<std::rc::Rc<Vec<Bar>>, String>>,
    alignment: HashMap<(String, String), std::rc::Rc<Alignment>>,
    /// Aligned per-chart-bar field series (symbol, tf, field, gaps, lookahead).
    aligned: HashMap<AlignKey, std::rc::Rc<Vec<Slot>>>,
}

impl RequestCache {
    pub(crate) fn new() -> Self {
        Self {
            bars: HashMap::new(),
            alignment: HashMap::new(),
            aligned: HashMap::new(),
        }
    }

    pub(crate) fn alignment(&self, symbol: &str, tf: &str) -> Option<std::rc::Rc<Alignment>> {
        self.alignment
            .get(&(symbol.to_string(), tf.to_string()))
            .cloned()
    }

    pub(crate) fn insert_alignment(&mut self, symbol: &str, tf: &str, a: std::rc::Rc<Alignment>) {
        self.alignment
            .insert((symbol.to_string(), tf.to_string()), a);
    }

    pub(crate) fn aligned(&self, key: &AlignKey) -> Option<std::rc::Rc<Vec<Slot>>> {
        self.aligned.get(key).cloned()
    }

    pub(crate) fn insert_aligned(&mut self, key: AlignKey, v: std::rc::Rc<Vec<Slot>>) {
        self.aligned.insert(key, v);
    }
}

// ───────────────────── internals ─────────────────────

fn str_arg(v: Option<&Value>, default: &str) -> String {
    match v {
        Some(Value::Str(s)) => s.to_string(),
        Some(Value::Color(s)) => s.to_string(),
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::Float(f)) => crate::ast::py_repr_float(*f),
        Some(Value::Bool(b)) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        _ => default.to_string(),
    }
}

fn bool_arg(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Int(i)) => *i != 0,
        Some(Value::Float(f)) => *f != 0.0 && !f.is_nan(),
        Some(Value::Str(s)) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        _ => false,
    }
}

/// `symbol`-like arguments must be scalar strings/numbers — a series or an
/// object is a hard error (matching the engine's type discipline). `na`
/// falls back to `default`.
fn symbol_arg(v: Option<&Value>, default: &str, span: Span) -> Result<String, EvalError> {
    match v {
        None | Some(Value::Na) => Ok(default.to_string()),
        Some(Value::Str(s)) => Ok(s.to_string()),
        Some(Value::Int(i)) => Ok(i.to_string()),
        Some(Value::Float(f)) => Ok(crate::ast::py_repr_float(*f)),
        Some(Value::Bool(b)) => Ok(if *b { "true".into() } else { "false".into() }),
        Some(other) => Err(EvalError::at(
            span,
            format!(
                "request.*: symbol must be a string, got {}",
                super::type_name(other)
            ),
        )),
    }
}

fn tf_seconds(tf: &str) -> Option<i64> {
    super::timeframe::in_seconds(Some(tf)).ok()
}

fn bucket_of(t_secs: i64, tf: &str) -> Option<i64> {
    super::timeframe::period_id(t_secs as f64, tf)
}

/// Aggregated OHLCV of one HTF bucket.
#[derive(Clone, Copy)]
struct BucketAgg {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
}

impl BucketAgg {
    fn field(&self, field: &str) -> f64 {
        match field {
            "open" | "o" => self.open,
            "high" | "h" => self.high,
            "low" | "l" => self.low,
            "close" | "c" => self.close,
            "volume" | "vol" => self.volume,
            "hl2" => (self.high + self.low) / 2.0,
            "hlc3" => (self.high + self.low + self.close) / 3.0,
            "ohlc4" => (self.open + self.high + self.low + self.close) / 4.0,
            "hlcc4" => (self.high + self.low + self.close + self.close) / 4.0,
            _ => f64::NAN,
        }
    }
}

// ───────────────────── bucket aggregation / alignment ─────────────────────

/// Per-chart-bar alignment plan for one (symbol, timeframe) pair. Built
/// once per run and cached on the session.
pub(crate) struct Alignment {
    /// bucket id per chart bar (`None` when the chart bar's bucket cannot
    /// be determined, e.g. an unparseable chart timeframe).
    bucket_of: Vec<Option<i64>>,
    /// sorted bucket ids present in the source bars.
    bucket_ids: Vec<i64>,
    /// aggregated source bars per bucket.
    aggs: HashMap<i64, BucketAgg>,
    /// true on the first chart bar of each bucket.
    first_of_bucket: Vec<bool>,
    /// chart-bar index of the last bar of the bucket strictly before this
    /// bar's bucket (`None` before the first bucket completes).
    prev_bucket_end: Vec<Option<usize>>,
    /// true when the requested tf equals the chart tf.
    same_tf: bool,
}

impl Alignment {
    fn build(chart_bars: &[Bar], chart_tf: &str, source: &[Bar], tf: &str) -> Alignment {
        let chart_bucket: Vec<Option<i64>> =
            chart_bars.iter().map(|b| bucket_of(b.time, tf)).collect();
        let chart_self: Vec<Option<i64>> = chart_bars
            .iter()
            .map(|b| bucket_of(b.time, chart_tf))
            .collect();
        let same_tf =
            matches!((tf_seconds(tf), tf_seconds(chart_tf)), (Some(a), Some(b)) if a == b);
        // aggregate source bars into buckets
        let mut aggs: HashMap<i64, BucketAgg> = HashMap::new();
        for b in source {
            let Some(bk) = bucket_of(b.time, tf) else {
                continue;
            };
            match aggs.entry(bk) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(BucketAgg {
                        open: b.open,
                        high: b.high,
                        low: b.low,
                        close: b.close,
                        volume: b.volume,
                    });
                }
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    let agg = e.get_mut();
                    agg.high = agg.high.max(b.high);
                    agg.low = agg.low.min(b.low);
                    agg.close = b.close;
                    agg.volume += b.volume;
                }
            }
        }
        let mut bucket_ids: Vec<i64> = aggs.keys().copied().collect();
        bucket_ids.sort_unstable();
        let mut first_of_bucket = vec![true; chart_bars.len()];
        for i in 1..chart_bars.len() {
            first_of_bucket[i] = chart_bucket[i] != chart_bucket[i - 1];
        }
        // last chart-bar index of each bucket
        let mut last_idx: HashMap<i64, usize> = HashMap::new();
        for (i, b) in chart_bucket.iter().enumerate() {
            if let Some(b) = b {
                last_idx.insert(*b, i);
            }
        }
        // end index of the last fully-closed bucket strictly before this bar
        let mut prev_bucket_end: Vec<Option<usize>> = vec![None; chart_bars.len()];
        let mut prev_end: Option<usize> = None;
        let mut prev_bucket: Option<i64> = None;
        for i in 0..chart_bars.len() {
            let b = chart_bucket[i];
            if b != prev_bucket {
                if let Some(pb) = prev_bucket {
                    prev_end = last_idx.get(&pb).copied();
                }
                prev_bucket = b;
            }
            prev_bucket_end[i] = prev_end;
        }
        let _ = chart_self;
        Alignment {
            bucket_of: chart_bucket,
            bucket_ids,
            aggs,
            first_of_bucket,
            prev_bucket_end,
            same_tf,
        }
    }

    /// Bucket aggregates for a chart bar's bucket, per lookahead mode.
    fn agg_for(&self, i: usize, lookahead_on: bool) -> Option<&BucketAgg> {
        let b = self.bucket_of.get(i).copied().flatten()?;
        if lookahead_on {
            self.aggs.get(&b).or_else(|| self.agg_before(b))
        } else {
            self.agg_before(b)
        }
    }

    fn agg_before(&self, b: i64) -> Option<&BucketAgg> {
        let idx = self.bucket_ids.partition_point(|k| *k < b);
        if idx == 0 {
            None
        } else {
            self.aggs.get(&self.bucket_ids[idx - 1])
        }
    }
}

// ───────────────────── session plumbing ─────────────────────

fn session_of(env: &Env) -> Option<std::rc::Rc<std::cell::RefCell<super::BarSession>>> {
    env.session_rc()
}

fn chart_timeframe(env: &Env) -> String {
    env.bar_meta_cloned().timeframe
}

fn chart_bars(env: &Env) -> Option<std::rc::Rc<Vec<Bar>>> {
    session_of(env).and_then(|s| s.borrow().chart_bars.clone())
}

fn chart_symbol(env: &Env) -> String {
    session_of(env)
        .and_then(|s| s.borrow().chart_symbol.clone())
        .unwrap_or_else(|| DEFAULT_CHART_SYMBOL.to_string())
}

fn provider_of(env: &Env) -> Arc<dyn RequestProvider> {
    session_of(env)
        .map(|s| s.borrow().request_provider.clone())
        .unwrap_or_else(|| Arc::new(NoopRequestProvider))
}

/// Fetch (and cache per run) the source bars for `(symbol, tf)`.
/// Same-symbol requests read the chart's own bars; anything else goes to
/// the provider. Provider failures are cached per run.
#[allow(clippy::too_many_arguments)]
/// Resolve the source bars for (symbol, tf). `None` means "no data
/// available" (headless run, or the provider refused) — callers map that to
/// `na`. The error channel is reserved for malformed requests.
fn source_bars(
    env: &mut Env,
    symbol: &str,
    tf: &str,
    for_lower_tf: bool,
    _span: Span,
) -> Option<std::rc::Rc<Vec<Bar>>> {
    let chart_tf = chart_timeframe(env);
    let same_symbol = symbol.eq_ignore_ascii_case(&chart_symbol(env));
    let chart_eq = tf_seconds(tf) == tf_seconds(&chart_tf) && tf_seconds(tf).is_some();
    if same_symbol && (chart_eq || !for_lower_tf) {
        // Chart bars are an authoritative source for the chart symbol.
        return chart_bars(env);
    }
    // Foreign symbol (or same symbol at a lower timeframe): provider only.
    let key = ProviderKey {
        symbol: symbol.to_string(),
        timeframe: tf.to_string(),
    };
    if let Some(sess) = session_of(env) {
        let cached = sess.borrow().request_cache.bars.get(&key).cloned();
        if let Some(cached) = cached {
            return cached.ok();
        }
    }
    let provider = provider_of(env);
    let key = ProviderKey {
        symbol: symbol.to_string(),
        timeframe: tf.to_string(),
    };
    let fetched = provider
        .security_bars(symbol, tf)
        .map(std::rc::Rc::new)
        .map_err(|e| e.to_string());
    if let Some(s) = session_of(env) {
        s.borrow_mut()
            .request_cache
            .bars
            .insert(key, fetched.clone());
    }
    fetched.ok()
}

/// Lazily build (and cache) the alignment plan for (symbol, tf).
fn alignment_for(
    env: &mut Env,
    symbol: &str,
    tf: &str,
    _span: Span,
) -> Option<std::rc::Rc<Alignment>> {
    if let Some(a) = session_of(env).and_then(|s| s.borrow().request_cache.alignment(symbol, tf)) {
        return Some(a);
    }
    let chart = chart_bars(env)?;
    let source = source_bars(env, symbol, tf, false, _span)?;
    let chart_tf = chart_timeframe(env);
    let alignment = std::rc::Rc::new(Alignment::build(&chart, &chart_tf, &source, tf));
    if let Some(s) = session_of(env) {
        s.borrow_mut()
            .request_cache
            .insert_alignment(symbol, tf, alignment.clone());
    }
    Some(alignment)
}

/// Aligned per-chart-bar slots for a named field.
fn field_series(
    env: &mut Env,
    symbol: &str,
    tf: &str,
    field: &str,
    gaps_on: bool,
    lookahead_on: bool,
    _span: Span,
) -> Option<Vec<Slot>> {
    let key = (
        symbol.to_string(),
        tf.to_string(),
        field.to_string(),
        gaps_on,
        lookahead_on,
    );
    if let Some(v) = session_of(env).and_then(|s| s.borrow().request_cache.aligned(&key)) {
        return Some((*v).clone());
    }
    let chart = chart_bars(env)?;
    let n = chart.len();
    let alignment = alignment_for(env, symbol, tf, _span)?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let slot = if gaps_on && !alignment.first_of_bucket[i] {
            Slot::Na
        } else if alignment.same_tf {
            // Same timeframe (chart or provider bars): this chart bar's own bucket.
            match alignment
                .bucket_of
                .get(i)
                .copied()
                .flatten()
                .and_then(|b| alignment.aggs.get(&b))
            {
                Some(agg) => Slot::Float(agg.field(field)),
                None => Slot::Na,
            }
        } else {
            match alignment.agg_for(i, lookahead_on) {
                Some(agg) => Slot::Float(agg.field(field)),
                None => Slot::Na,
            }
        };
        out.push(slot);
    }
    if let Some(s) = session_of(env) {
        s.borrow_mut()
            .request_cache
            .insert_aligned(key, std::rc::Rc::new(out.clone()));
    }
    Some(out)
}

fn field_of_bar(b: &Bar, field: &str) -> f64 {
    match field {
        "open" => b.open,
        "high" => b.high,
        "low" => b.low,
        "close" => b.close,
        "volume" => b.volume,
        "hl2" => (b.high + b.low) / 2.0,
        "hlc3" => (b.high + b.low + b.close) / 3.0,
        "ohlc4" => (b.open + b.high + b.low + b.close) / 4.0,
        "hlcc4" => (b.high + b.low + b.close + b.close) / 4.0,
        _ => f64::NAN,
    }
}

/// Write `slot` into this call site's site series and return the series.
fn series_from_slot(env: &mut Env, span: Span, slot: Slot) -> Value {
    super::make_series_slot(env, crate::eval::SiteKey::Span(span.start, span.end), slot)
}
// ──────────────────────────── handlers ────────────────────────────

fn field_of_expr(v: &Value) -> Option<&'static str> {
    let Value::Str(s) = v else { return None };
    match s.to_ascii_lowercase().as_str() {
        "open" | "o" => Some("open"),
        "high" | "h" => Some("high"),
        "low" | "l" => Some("low"),
        "close" | "c" => Some("close"),
        "volume" | "vol" => Some("volume"),
        "hl2" => Some("hl2"),
        "hlc3" => Some("hlc3"),
        "ohlc4" => Some("ohlc4"),
        "hlcc4" => Some("hlcc4"),
        _ => None,
    }
}

/// `request.security(symbol, timeframe, expression, gaps?, lookahead?, ignore_invalid_symbol?)`
pub fn call_security(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let args = bind("request.security", args, named, span)?;
    let raw = |i: usize| args.get(i).cloned();
    let symbol = symbol_arg(raw(0).as_ref(), DEFAULT_CHART_SYMBOL, span)?;
    let timeframe = str_arg(raw(1).as_ref(), "D");
    let expression = raw(2).unwrap_or(Value::Str(std::rc::Rc::from("close")));
    let gaps = bool_arg(raw(3).as_ref());
    let lookahead = bool_arg(raw(4).as_ref());
    let ignore_invalid = bool_arg(raw(5).as_ref());

    let chart_tf = chart_timeframe(env);
    let tf_secs = match tf_seconds(&timeframe) {
        Some(s) => s,
        None if ignore_invalid => return Ok(Value::Na),
        None => {
            return Err(EvalError::at(
                span,
                format!("request.security: unrecognized timeframe `{timeframe}`"),
            ))
        }
    };
    let chart_secs = tf_seconds(&chart_tf);
    // A finer timeframe cannot answer `security`; use `security_lower_tf`.
    if let Some(cs) = chart_secs {
        if tf_secs < cs {
            return Ok(Value::Na);
        }
    }

    // Field-string fast path (OHLCV/derived): full bucket alignment.
    if let Some(field) = field_of_expr(&expression) {
        return match field_series(env, &symbol, &timeframe, field, gaps, lookahead, span) {
            Some(slots) => {
                let i = env.bar_index();
                let slot = slots.get(i).copied().unwrap_or(Slot::Na);
                Ok(series_from_slot(env, span, slot))
            }
            // No data (headless / provider refused) → na.
            None => Ok(Value::Na),
        };
    }

    // Arbitrary expression: chart-context evaluation. (Only meaningful for
    // the chart's own symbol — a foreign symbol's expression cannot be
    // re-evaluated on its bars here, so it is `na` without same-symbol.)
    let same_symbol = symbol.eq_ignore_ascii_case(&chart_symbol(env));
    match &expression {
        Value::Series(sr) => {
            let same_tf = chart_secs == Some(tf_secs);
            if same_tf && same_symbol {
                return Ok(expression); // value is correct on the chart tf
            }
            if same_tf || !same_symbol {
                // foreign symbol: we cannot re-evaluate the expression on the
                // provider's bars — na, never the chart's values masquerading
                // as the foreign symbol's.
                return Ok(Value::Na);
            }
            if lookahead {
                // Bucket-final value is unknowable before the bucket ends.
                return Ok(Value::Na);
            }
            // lookahead_off: value at the last bar of the previous bucket.
            let alignment = match alignment_for(env, &symbol, &timeframe, span) {
                Some(a) => a,
                None => return Ok(Value::Na),
            };
            let i = env.bar_index();
            let slot_opt = alignment
                .prev_bucket_end
                .get(i)
                .copied()
                .flatten()
                .map(|j| sr.value_at(i - j));
            if gaps && !alignment.first_of_bucket.get(i).copied().unwrap_or(false) {
                return Ok(series_from_slot(env, span, Slot::Na));
            }
            Ok(match slot_opt {
                Some(v) => match crate::eval::Slot::from_value(&v) {
                    Some(slot) => series_from_slot(env, span, slot),
                    None => v,
                },
                None => series_from_slot(env, span, Slot::Na),
            })
        }
        // Scalar expression: timeless, pass through.
        _ => Ok(expression),
    }
}

/// `request.security_lower_tf(symbol, timeframe, expression, ignore_invalid_symbol?)`
/// → per chart bar, an array of the requested field for every lower-tf bar in
/// the bucket (time order). Non-string expressions fall back to `close`
/// (documented divergence: the engine cannot evaluate the expression per
/// LTF bar).
pub fn call_security_lower_tf(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let args = bind("request.security_lower_tf", args, named, span)?;
    let raw = |i: usize| args.get(i).cloned();
    let symbol = symbol_arg(raw(0).as_ref(), DEFAULT_CHART_SYMBOL, span)?;
    let timeframe = str_arg(raw(1).as_ref(), "5");
    let expression = raw(2).unwrap_or(Value::Str(std::rc::Rc::from("close")));
    let ignore_invalid = bool_arg(raw(3).as_ref());
    let field = field_of_expr(&expression).unwrap_or("close");

    if tf_seconds(&timeframe).is_none() {
        return if ignore_invalid {
            Ok(Value::Na)
        } else {
            Err(EvalError::at(
                span,
                format!("request.security_lower_tf: unrecognized timeframe `{timeframe}`"),
            ))
        };
    }
    let chart_tf = chart_timeframe(env);
    let chart = chart_bars(env);
    let same_symbol = symbol.eq_ignore_ascii_case(&chart_symbol(env));
    let same_tf =
        tf_seconds(&timeframe).is_some() && tf_seconds(&timeframe) == tf_seconds(&chart_tf);
    let source: std::rc::Rc<Vec<Bar>> = if same_symbol && same_tf {
        match chart.clone() {
            Some(c) => c,
            None => return Ok(Value::Na), // headless
        }
    } else {
        match source_bars(env, &symbol, &timeframe, true, span) {
            Some(bars) => bars,
            None => {
                return Ok(Value::Na);
            }
        }
    };
    let Some(chart) = chart else {
        return Ok(Value::Na); // headless
    };
    // Group source bars by the bucket of their chart-tf bucket; bars with no
    // chart bucket (outside chart range) are dropped.
    let mut by_bucket: HashMap<i64, Vec<f64>> = HashMap::new();
    for b in source.iter() {
        if let Some(bk) = bucket_of(b.time, &chart_tf) {
            by_bucket
                .entry(bk)
                .or_default()
                .push(field_of_bar(b, field));
        }
    }
    let i = env.bar_index();
    let chart_bucket = bucket_of(chart[i].time, &chart_tf);
    let values = chart_bucket
        .and_then(|bk| by_bucket.get(&bk).cloned())
        .unwrap_or_default();
    let arr: Vec<Value> = values.into_iter().map(Value::Float).collect();
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(arr))))
}

// ───────────────────────────── fundamentals ─────────────────────────────

fn fundamental_scalar(
    env: &mut Env,
    kind: FundamentalKind,
    symbol: String,
    params: FundamentalParams,
    _span: Span,
) -> Result<Value, EvalError> {
    let provider = provider_of(env);
    match provider.fundamental(kind, &symbol, &params) {
        Ok(Some(v)) => Ok(Value::Float(v)),
        Ok(None) => Ok(Value::Na),
        // PYNE never hard-errors fundamentals: a missing/failed feed is na.
        Err(_) => Ok(Value::Na),
    }
}

pub fn call_dividends(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.dividends", args, named, span)?;
    let symbol = symbol_arg(a.first(), DEFAULT_CHART_SYMBOL, span)?;
    let currency = a
        .get(1)
        .map(|v| str_arg(Some(v), ""))
        .filter(|s| !s.is_empty());
    fundamental_scalar(
        env,
        FundamentalKind::Dividends,
        symbol,
        FundamentalParams {
            currency,
            ..Default::default()
        },
        span,
    )
}

pub fn call_earnings(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.earnings", args, named, span)?;
    let symbol = symbol_arg(a.first(), DEFAULT_CHART_SYMBOL, span)?;
    let currency = a
        .get(1)
        .map(|v| str_arg(Some(v), ""))
        .filter(|s| !s.is_empty());
    fundamental_scalar(
        env,
        FundamentalKind::Earnings,
        symbol,
        FundamentalParams {
            currency,
            ..Default::default()
        },
        span,
    )
}

pub fn call_splits(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.splits", args, named, span)?;
    let symbol = symbol_arg(a.first(), DEFAULT_CHART_SYMBOL, span)?;
    let currency = a
        .get(1)
        .map(|v| str_arg(Some(v), ""))
        .filter(|s| !s.is_empty());
    fundamental_scalar(
        env,
        FundamentalKind::Splits,
        symbol,
        FundamentalParams {
            currency,
            ..Default::default()
        },
        span,
    )
}

pub fn call_financial(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.financial", args, named, span)?;
    let symbol = symbol_arg(a.first(), "AAPL", span)?;
    let financial_id = a
        .get(1)
        .map(|v| str_arg(Some(v), "REVENUE"))
        .unwrap_or_else(|| "REVENUE".into());
    let period = a
        .get(2)
        .map(|v| str_arg(Some(v), "FY"))
        .unwrap_or_else(|| "FY".into());
    fundamental_scalar(
        env,
        FundamentalKind::Financial,
        symbol,
        FundamentalParams {
            financial_id: Some(financial_id),
            period: Some(period),
            ..Default::default()
        },
        span,
    )
}

pub fn call_quandl(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.quandl", args, named, span)?;
    let code = symbol_arg(a.first(), "EIA/PET_RWTC_D", span)?;
    let column = a
        .get(1)
        .map(|v| str_arg(Some(v), "Value"))
        .unwrap_or_else(|| "Value".into());
    fundamental_scalar(
        env,
        FundamentalKind::Quandl,
        code,
        FundamentalParams {
            column: Some(column),
            ..Default::default()
        },
        span,
    )
}

pub fn call_economic(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.economic", args, named, span)?;
    let country = symbol_arg(a.first(), "US", span)?;
    let indicator_code = a
        .get(1)
        .map(|v| str_arg(Some(v), "UNRATE"))
        .unwrap_or_else(|| "UNRATE".into());
    fundamental_scalar(
        env,
        FundamentalKind::Economic,
        country,
        FundamentalParams {
            indicator_code: Some(indicator_code),
            ..Default::default()
        },
        span,
    )
}

pub fn call_currency_rate(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.currency_rate", args, named, span)?;
    let from = symbol_arg(a.first(), "USD", span)?;
    let to = a
        .get(1)
        .map(|v| str_arg(Some(v), "EUR"))
        .unwrap_or_else(|| "EUR".into());
    fundamental_scalar(
        env,
        FundamentalKind::CurrencyRate,
        format!("{from}/{to}"),
        FundamentalParams {
            currency: Some(to),
            ..Default::default()
        },
        span,
    )
}

/// `request.seed(seed)` — reseed the run's PRNG (affects later `math.random`
/// draws). Returns `na` (PYNE returns None).
pub fn call_seed(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let a = bind("request.seed", args, named, span)?;
    let seed = match a.first() {
        Some(Value::Int(i)) => *i as u64,
        Some(Value::Float(f)) => f.trunc() as i64 as u64,
        Some(Value::Bool(b)) => *b as u64,
        Some(Value::Str(s)) => s.parse::<u64>().unwrap_or(0),
        Some(Value::Na) | None => 0,
        _ => return Err(EvalError::at(span, "request.seed: seed must be a number")),
    };
    if let Some(s) = session_of(env) {
        s.borrow_mut().reseed_rng(seed);
    }
    Ok(Value::Na)
}

/// One `request.footprint` scalar argument: `na`/missing → `None`, a numeric
/// scalar or numeric series → `Some`.
fn footprint_number(v: Option<&Value>, name: &str, span: Span) -> Result<Option<f64>, EvalError> {
    match v {
        None | Some(Value::Na) => Ok(None),
        Some(Value::Int(i)) => Ok(Some(*i as f64)),
        Some(Value::Float(f)) => Ok(Some(*f)),
        Some(Value::Bool(b)) => Ok(Some(*b as i64 as f64)),
        Some(Value::Series(s)) => match s.current_slot() {
            Slot::Na => Ok(None),
            Slot::Int(i) => Ok(Some(i as f64)),
            Slot::Bool(b) => Ok(Some(b as i64 as f64)),
            Slot::Float(f) => Ok(Some(f)),
        },
        Some(other) => Err(EvalError::at(
            span,
            format!(
                "request.footprint: `{name}` must be a number, got {}",
                super::type_name(other)
            ),
        )),
    }
}

/// `request.footprint(num_ticks, va_percentage?, imbalance_percent?, symbol?)`
/// — the current chart bar's order-flow footprint from the run's
/// [`FootprintProvider`](super::host::FootprintProvider).
///
/// The provider returns one footprint per chart bar; the engine caches the
/// series per request and returns the entry at `bar_index` as a
/// [`Value::Footprint`](super::Value::Footprint). A provider refusal or an
/// empty row list yields `na` (the `request.*` no-data contract). The
/// default [`DerivedFootprintProvider`](super::host::DerivedFootprintProvider)
/// derives rows from the bar's OHLCV+volume, so a plain run is never `na`.
pub fn call_footprint(
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let args = bind("request.footprint", args, named, span)?;
    let num_ticks = match footprint_number(args.first(), "num_ticks", span)? {
        Some(v) if v.is_finite() && v.fract() == 0.0 && v >= 1.0 => {
            if v > super::host::MAX_FOOTPRINT_ROWS as f64 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "request.footprint: `num_ticks` must be at most {}, got {v}",
                        super::host::MAX_FOOTPRINT_ROWS
                    ),
                ));
            }
            v as usize
        }
        _ => {
            return Err(EvalError::at(
                span,
                "request.footprint: `num_ticks` is required and must be a positive integer"
                    .to_string(),
            ))
        }
    };
    let va_percentage = footprint_number(args.get(1), "va_percentage", span)?
        .unwrap_or(super::host::DEFAULT_VA_PERCENTAGE);
    if !(0.0..=100.0).contains(&va_percentage) {
        return Err(EvalError::at(
            span,
            format!(
                "request.footprint: `va_percentage` must be between 0 and 100, got {va_percentage}"
            ),
        ));
    }
    let mut imbalance_percent = super::host::DEFAULT_IMBALANCE_PERCENT;
    let mut symbol = chart_symbol(env);
    match args.get(2) {
        Some(Value::Str(_)) | Some(Value::Color(_)) => {
            // Provenance (named vs positional) is unrecoverable after
            // `bind`, so a string in slot 2 cannot be distinguished from a
            // misbound `imbalance_percent`; neither is a valid number
            // anyway, so reject it with a hint toward `symbol=`.
            return Err(EvalError::at(
                span,
                "request.footprint: `imbalance_percent` must be a number; pass the symbol via the named `symbol=` argument".to_string(),
            ));
        }
        other => {
            if let Some(v) = footprint_number(other, "imbalance_percent", span)? {
                imbalance_percent = v;
            }
        }
    }
    if let Some(v) = args.get(3) {
        symbol = symbol_arg(Some(v), &symbol, span)?;
    }
    if !imbalance_percent.is_finite() || imbalance_percent <= 0.0 {
        return Err(EvalError::at(
            span,
            format!(
                "request.footprint: `imbalance_percent` must be positive, got {imbalance_percent}"
            ),
        ));
    }

    let Some(sess_rc) = env.session_rc() else {
        return Ok(Value::Na);
    };
    let Some(chart) = sess_rc.borrow().chart_bars.clone() else {
        return Ok(Value::Na);
    };
    let key = super::host::FootprintKey::new(&symbol, num_ticks, va_percentage, imbalance_percent);
    let cached = sess_rc.borrow().footprint_cache.get(&key);
    let series = match cached {
        Some(series) => series,
        None => {
            let provider = sess_rc.borrow().footprint_provider.clone();
            let request = super::host::FootprintRequest {
                symbol: symbol.clone(),
                num_ticks,
                va_percentage,
                imbalance_percent,
            };
            let fetched = provider
                .footprint_series(&request, chart.as_slice())
                .ok()
                .map(std::rc::Rc::new);
            sess_rc
                .borrow_mut()
                .footprint_cache
                .insert(key, fetched.clone());
            fetched
        }
    };
    let i = env.bar_index();
    match series.and_then(|s| s.get(i).cloned().flatten()) {
        Some(fp) if !fp.rows.is_empty() => Ok(Value::Footprint(std::rc::Rc::new(fp))),
        _ => Ok(Value::Na),
    }
}

// ─────────────────────── named-arg plumbing ───────────────────────

/// `ParamSpec`s for the `request.*` family. All optional (PYNE defaults
/// every parameter); unknown names are hard errors like the other tables.
const SECURITY_SPEC: &[ParamSpec] = &[
    p("symbol", OptKind::Any, false),
    p("timeframe", OptKind::Any, false),
    p("expression", OptKind::Any, false),
    p("gaps", OptKind::Any, false),
    p("lookahead", OptKind::Any, false),
    p("ignore_invalid_symbol", OptKind::Any, false),
    p("currency", OptKind::Any, false),
    p("calc_bars_count", OptKind::Any, false),
];
const SECURITY_LTF_SPEC: &[ParamSpec] = &[
    p("symbol", OptKind::Any, false),
    p("timeframe", OptKind::Any, false),
    p("expression", OptKind::Any, false),
    p("ignore_invalid_symbol", OptKind::Any, false),
];
const DIVIDENDS_SPEC: &[ParamSpec] = &[
    p("symbol", OptKind::Any, false),
    p("currency", OptKind::Any, false),
];
const FINANCIAL_SPEC: &[ParamSpec] = &[
    p("symbol", OptKind::Any, false),
    p("financial_id", OptKind::Any, false),
    p("period", OptKind::Any, false),
];
const QUANDL_SPEC: &[ParamSpec] = &[
    p("quandl_code", OptKind::Any, false),
    p("column", OptKind::Any, false),
];
const ECONOMIC_SPEC: &[ParamSpec] = &[
    p("country", OptKind::Any, false),
    p("indicator_code", OptKind::Any, false),
];
const CURRENCY_RATE_SPEC: &[ParamSpec] = &[
    p("from_currency", OptKind::Any, false),
    p("to_currency", OptKind::Any, false),
];
const SEED_SPEC: &[ParamSpec] = &[p("seed", OptKind::Any, false)];
const FOOTPRINT_SPEC: &[ParamSpec] = &[
    p("num_ticks", OptKind::Any, false),
    p("va_percentage", OptKind::Any, false),
    p("imbalance_percent", OptKind::Any, false),
    p("symbol", OptKind::Any, false),
];

fn request_spec(tag: &str) -> &'static [ParamSpec] {
    match tag {
        "request.security" => SECURITY_SPEC,
        "request.security_lower_tf" => SECURITY_LTF_SPEC,
        "request.dividends" | "request.earnings" | "request.splits" => DIVIDENDS_SPEC,
        "request.financial" => FINANCIAL_SPEC,
        "request.quandl" => QUANDL_SPEC,
        "request.economic" => ECONOMIC_SPEC,
        "request.currency_rate" => CURRENCY_RATE_SPEC,
        "request.seed" => SEED_SPEC,
        "request.footprint" => FOOTPRINT_SPEC,
        _ => &[],
    }
}

/// Bind positional + named arguments per the spec (spreads missing optional
/// slots with `na`). Unknown names and positional overflow are hard errors.
fn bind(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
) -> Result<Vec<Value>, EvalError> {
    bind_positional(tag, request_spec(tag), args, named, span)
}

pub fn is_request_tag(tag: &str) -> bool {
    matches!(
        tag,
        "request.security"
            | "request.security_lower_tf"
            | "request.dividends"
            | "request.earnings"
            | "request.splits"
            | "request.financial"
            | "request.quandl"
            | "request.economic"
            | "request.currency_rate"
            | "request.seed"
            | "request.footprint"
    )
}

/// Dispatch a request builtin. Both engines call this.
pub fn call_request(
    tag: &str,
    args: Vec<Value>,
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    match tag {
        "request.security" => call_security(args, named, span, env),
        "request.security_lower_tf" => call_security_lower_tf(args, named, span, env),
        "request.dividends" => call_dividends(args, named, span, env),
        "request.earnings" => call_earnings(args, named, span, env),
        "request.splits" => call_splits(args, named, span, env),
        "request.financial" => call_financial(args, named, span, env),
        "request.quandl" => call_quandl(args, named, span, env),
        "request.economic" => call_economic(args, named, span, env),
        "request.currency_rate" => call_currency_rate(args, named, span, env),
        "request.seed" => call_seed(args, named, span, env),
        "request.footprint" => call_footprint(args, named, span, env),
        _ => Err(EvalError::at(
            span,
            format!("unknown request builtin `{tag}`"),
        )),
    }
}
