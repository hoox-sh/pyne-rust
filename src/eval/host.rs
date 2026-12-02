// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Host-provider / record model: `alert`, `log.*`, `footprint.*` and
//! `volume_row.*`.
//!
//! These builtins describe data the engine cannot invent from a scalar
//! script: alerts are delivered by a host, logs are consumed by a host, and
//! footprints come from an order-flow provider. The engine's contract is
//! therefore **record, never send**:
//!
//! - [`AlertEventRecord`] — one `alert(message, freq)` call per executed
//!   call site per bar, appended to the run's `BarSession` and exposed as
//!   [`EvalOutput::alert_events`](crate::eval::EvalOutput::alert_events).
//!   `freq` is validated against the three `alert.freq_*` constants and
//!   stored verbatim; frequency gating, webhooks, e-mail and every other
//!   delivery detail belong to the host. The engine never performs I/O.
//! - [`LogRecord`] — one `log.info` / `log.warning` / `log.error` call,
//!   with level, message and bar, exposed as
//!   [`EvalOutput::logs`](crate::eval::EvalOutput::logs). No console write
//!   happens here.
//! - [`Footprint`] / [`FootprintRow`] — the order-flow value model behind
//!   `request.footprint` and `volume_row.*`. A host wires a
//!   [`FootprintProvider`] through
//!   [`EvalOptions::footprint_provider`](crate::eval::EvalOptions::footprint_provider).
//!   The default [`DerivedFootprintProvider`] derives a deterministic
//!   footprint from each chart bar's OHLCV+volume, so `request.footprint`
//!   is never a fabricated `na` when no provider is configured.
//!
//! The same handlers run in the interpreter and in the IR (`CallDyn`), so
//! the records and values agree bar for bar.

use super::{Bar, BarSession, Env, EvalError, Value};
use crate::lexer::Span;
use std::collections::HashMap;
use std::rc::Rc;

/// `alert.freq_all` wire value.
pub const ALERT_FREQ_ALL: &str = "all";
/// `alert.freq_once_per_bar` wire value (the `alert()` default).
pub const ALERT_FREQ_ONCE_PER_BAR: &str = "once_per_bar";
/// `alert.freq_once_per_bar_close` wire value.
pub const ALERT_FREQ_ONCE_PER_BAR_CLOSE: &str = "once_per_bar_close";
/// Default value-area percentage for `request.footprint`.
pub const DEFAULT_VA_PERCENTAGE: f64 = 70.0;
/// Default imbalance threshold (percent of the opposite side) for the
/// `volume_row.has_*_imbalance` methods.
pub const DEFAULT_IMBALANCE_PERCENT: f64 = 300.0;

// ───────────────────────────── alert records ─────────────────────────────

/// One recorded `alert(message, freq)` call. One record per executed call
/// (per bar), in execution order — the `alert()` sibling of
/// [`AlertConditionRecord`](crate::eval::AlertConditionRecord).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertEventRecord {
    /// Bar index the call ran on.
    pub bar: usize,
    /// `message` argument (the empty string for an explicit `na`).
    pub message: String,
    /// One of [`ALERT_FREQ_ALL`], [`ALERT_FREQ_ONCE_PER_BAR`],
    /// [`ALERT_FREQ_ONCE_PER_BAR_CLOSE`], or the default when omitted.
    pub freq: String,
}

/// Validate the `freq` argument of `alert()`.
fn alert_freq(v: Option<&Value>, span: Span) -> Result<String, EvalError> {
    let Some(v) = v else {
        return Ok(ALERT_FREQ_ONCE_PER_BAR.to_string());
    };
    match v {
        Value::Na => Ok(ALERT_FREQ_ONCE_PER_BAR.to_string()),
        Value::Str(s) => match s.as_ref() {
            ALERT_FREQ_ALL | ALERT_FREQ_ONCE_PER_BAR | ALERT_FREQ_ONCE_PER_BAR_CLOSE => {
                Ok(s.to_string())
            }
            other => Err(EvalError::at(
                span,
                format!(
                    "`alert` frequency must be alert.freq_all, alert.freq_once_per_bar or alert.freq_once_per_bar_close, got {other:?}"
                ),
            )),
        },
        other => Err(EvalError::at(
            span,
            format!(
                "`alert` argument `freq` must be one of the alert.freq_* constants, got {}",
                super::type_name(other)
            ),
        )),
    }
}

/// Record one `alert` call. Returns `Value::Na` (Pine's void).
///
/// PYNE's `_builtin_alert` treats zero-argument `alert()` as a soft no-op
/// (a stray call in an otherwise-valid script must not abort the run), so
/// this engine does the same: no record is emitted for the empty call.
pub fn call_alert(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    if args.len() > 2 {
        return Err(EvalError::at(
            span,
            format!(
                "alert() takes at most 2 arguments (message, freq), got {}",
                args.len()
            ),
        ));
    }
    let message = match args.first() {
        // PYNE: zero-argument `alert()` is a soft no-op, not an error.
        None => return Ok(Value::Na),
        Some(Value::Str(s)) => s.to_string(),
        Some(Value::Na) => String::new(),
        Some(other) => {
            return Err(EvalError::at(
                span,
                format!(
                    "`alert` argument `message` must be a string, got {}",
                    super::type_name(other)
                ),
            ))
        }
    };
    let freq = alert_freq(args.get(1), span)?;
    let record = AlertEventRecord {
        bar: env.bar_index(),
        message,
        freq,
    };
    record_in_session(env, |sess| sess.alert_events.push(record));
    Ok(Value::Na)
}

// ────────────────────────────── log records ──────────────────────────────

/// Log severity for `log.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

impl LogLevel {
    /// Lower-case wire name (`"info"`, `"warning"`, `"error"`).
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Info => "info",
            LogLevel::Warning => "warning",
            LogLevel::Error => "error",
        }
    }
}

/// One recorded `log.info` / `log.warning` / `log.error` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRecord {
    /// Bar index the call ran on.
    pub bar: usize,
    /// Severity selected by the called member.
    pub level: LogLevel,
    /// `message` argument (the empty string for an explicit `na`).
    pub message: String,
}

/// Record one `log.<level>` call. Returns `Value::Na` (Pine's void).
pub fn call_log(
    level: LogLevel,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    if args.len() != 1 {
        return Err(EvalError::at(
            span,
            format!(
                "log.{}() takes exactly 1 argument (message), got {}",
                level.as_str(),
                args.len()
            ),
        ));
    }
    let message = match &args[0] {
        Value::Str(s) => s.to_string(),
        Value::Na => String::new(),
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "`log.{}` argument `message` must be a string, got {}",
                    level.as_str(),
                    super::type_name(other)
                ),
            ))
        }
    };
    let record = LogRecord {
        bar: env.bar_index(),
        level,
        message,
    };
    record_in_session(env, |sess| sess.logs.push(record));
    Ok(Value::Na)
}

/// Append to the run session, creating it lazily for single-shot
/// `eval_script` runs (mirrors `alertcondition`).
fn record_in_session(env: &mut Env, f: impl FnOnce(&mut BarSession)) {
    let sess = env
        .session
        .get_or_insert_with(|| Rc::new(std::cell::RefCell::new(BarSession::default())))
        .clone();
    f(&mut sess.borrow_mut());
}

// ─────────────────────────── footprint records ───────────────────────────

/// One price row of a footprint / volume profile.
///
/// `up_price`/`down_price` are the row's high/low bounds, `price` its
/// midpoint. Buy/sell volume are split deterministically by the default
/// provider and supplied verbatim by a host provider.
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintRow {
    /// Row midpoint (the nominal price of the row).
    pub price: f64,
    /// Highest price covered by the row.
    pub up_price: f64,
    /// Lowest price covered by the row.
    pub down_price: f64,
    /// Aggressive buy volume (trades at the ask).
    pub buy_volume: f64,
    /// Aggressive sell volume (trades at the bid).
    pub sell_volume: f64,
    /// Imbalance threshold in percent of the opposite side, copied from the
    /// owning footprint so `volume_row.has_*_imbalance` can answer without
    /// the footprint.
    pub imbalance_percent: f64,
}

impl FootprintRow {
    /// `buy_volume + sell_volume`.
    pub fn total_volume(&self) -> f64 {
        self.buy_volume + self.sell_volume
    }
    /// `buy_volume - sell_volume`.
    pub fn delta(&self) -> f64 {
        self.buy_volume - self.sell_volume
    }
    /// A buy imbalance: buy volume is at least `imbalance_percent`% of sell
    /// volume. A row with sell volume 0 and any buy volume is imbalanced.
    ///
    /// The `.max(1.0)` clamp means `imbalance_percent < 100` behaves as
    /// `100`: the ratio doubles as a ≥1 majority multiplier, and letting it
    /// drop below 1 would invert the majority semantics (a minority-side
    /// row would count as "imbalanced"). The true semantics for `< 100` is
    /// unspecified — PYNE has no reference for it — and is flagged as
    /// needing a product decision.
    pub fn has_buy_imbalance(&self) -> bool {
        let ratio = (self.imbalance_percent / 100.0).max(1.0);
        if self.sell_volume <= 0.0 {
            self.buy_volume > 0.0
        } else {
            self.buy_volume >= self.sell_volume * ratio
        }
    }
    /// A sell imbalance: sell volume is at least `imbalance_percent`% of buy
    /// volume. A row with buy volume 0 and any sell volume is imbalanced.
    ///
    /// Like [`Self::has_buy_imbalance`], the ratio is clamped at 1.0, so
    /// `imbalance_percent < 100` behaves as `100`; the true semantics for
    /// `< 100` is unspecified and needs a product decision.
    pub fn has_sell_imbalance(&self) -> bool {
        let ratio = (self.imbalance_percent / 100.0).max(1.0);
        if self.buy_volume <= 0.0 {
            self.sell_volume > 0.0
        } else {
            self.sell_volume >= self.buy_volume * ratio
        }
    }
}

/// One bar's footprint: an ordered price ladder plus the derived aggregates
/// a script reads through `footprint.*`.
#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    /// Symbol the footprint was requested for (advisory for the default
    /// provider, which always derives from the chart bar).
    pub symbol: String,
    /// Rows ordered from the lowest price to the highest.
    pub rows: Vec<FootprintRow>,
    /// Value-area percentage used to compute `vah`/`val`.
    pub va_percentage: f64,
    /// Imbalance threshold copied into every row.
    pub imbalance_percent: f64,
    /// Point of control: price of the row with the highest total volume
    /// (ties broken by the lowest price).
    pub poc: f64,
    /// Value-area high: highest `up_price` among the value-area rows.
    pub vah: f64,
    /// Value-area low: lowest `down_price` among the value-area rows.
    pub val: f64,
    /// Sum of every row's total volume.
    pub total_volume: f64,
    /// Sum of every row's buy volume.
    pub buy_volume: f64,
    /// Sum of every row's sell volume.
    pub sell_volume: f64,
    /// `buy_volume - sell_volume`.
    pub delta: f64,
}

impl Footprint {
    /// Build a footprint from rows, computing every aggregate in one place
    /// so providers cannot disagree with the engine's accessors.
    ///
    /// Rows are sorted ascending by `price`. `va_percentage` is clamped to
    /// `0..=100`; an empty row list yields `na`-ish (`NaN`) aggregates.
    pub fn from_rows(
        symbol: impl Into<String>,
        mut rows: Vec<FootprintRow>,
        va_percentage: f64,
        imbalance_percent: f64,
    ) -> Self {
        rows.sort_by(|a, b| a.price.total_cmp(&b.price));
        for row in &mut rows {
            row.imbalance_percent = imbalance_percent;
        }
        let va_percentage = va_percentage.clamp(0.0, 100.0);
        if rows.is_empty() {
            return Self {
                symbol: symbol.into(),
                rows,
                va_percentage,
                imbalance_percent,
                poc: f64::NAN,
                vah: f64::NAN,
                val: f64::NAN,
                total_volume: 0.0,
                buy_volume: 0.0,
                sell_volume: 0.0,
                delta: 0.0,
            };
        }
        let total_volume: f64 = rows.iter().map(FootprintRow::total_volume).sum();
        let buy_volume: f64 = rows.iter().map(|r| r.buy_volume).sum();
        let sell_volume: f64 = rows.iter().map(|r| r.sell_volume).sum();
        let delta = buy_volume - sell_volume;

        // POC: highest total volume, ties to the lowest price.
        let mut poc = rows[0].price;
        let mut poc_vol = rows[0].total_volume();
        for row in &rows[1..] {
            let v = row.total_volume();
            if v > poc_vol || (v == poc_vol && row.price < poc) {
                poc = row.price;
                poc_vol = v;
            }
        }

        // Value area: take rows highest-volume first until the target share
        // is reached, then report the covered price band.
        let target = total_volume * (va_percentage / 100.0);
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|&a, &b| {
            rows[b]
                .total_volume()
                .total_cmp(&rows[a].total_volume())
                .then_with(|| rows[a].price.total_cmp(&rows[b].price))
        });
        let mut selected: Vec<usize> = Vec::new();
        let mut acc = 0.0;
        for idx in order {
            selected.push(idx);
            acc += rows[idx].total_volume();
            if acc >= target {
                break;
            }
        }
        let vah = selected
            .iter()
            .map(|&i| rows[i].up_price)
            .fold(f64::NEG_INFINITY, f64::max);
        let val = selected
            .iter()
            .map(|&i| rows[i].down_price)
            .fold(f64::INFINITY, f64::min);

        Self {
            symbol: symbol.into(),
            rows,
            va_percentage,
            imbalance_percent,
            poc,
            vah,
            val,
            total_volume,
            buy_volume,
            sell_volume,
            delta,
        }
    }

    /// The row whose `[down_price, up_price]` band contains `price`, or
    /// `None` when the price is outside the footprint.
    pub fn row_by_price(&self, price: f64) -> Option<&FootprintRow> {
        self.rows
            .iter()
            .find(|r| r.down_price <= price && price <= r.up_price)
    }
}

// ───────────────────────────── footprint provider ─────────────────────────────

/// One `request.footprint` resolution request.
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintRequest {
    /// Requested symbol. The default provider treats it as advisory.
    pub symbol: String,
    /// Number of price rows per bar (`request.footprint`'s `num_ticks`).
    pub num_ticks: usize,
    /// Value-area percentage (`request.footprint`'s `va_percentage`).
    pub va_percentage: f64,
    /// Imbalance threshold in percent (`request.footprint`'s
    /// `imbalance_percent`).
    pub imbalance_percent: f64,
}

/// Why a footprint request could not be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FootprintError {
    /// No provider is wired up (never returned by the engine default).
    NoProvider,
    /// The provider has no order-flow data for this symbol.
    Unavailable(String),
    /// The provider failed or returned unusable data.
    Failed(String),
}

impl std::fmt::Display for FootprintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FootprintError::NoProvider => write!(f, "no footprint provider configured"),
            FootprintError::Unavailable(m) => write!(f, "no footprint data: {m}"),
            FootprintError::Failed(m) => write!(f, "footprint provider failed: {m}"),
        }
    }
}
impl std::error::Error for FootprintError {}

/// Host-supplied order-flow source for `request.footprint`.
///
/// `bars` are the chart bars of the run, ascending by time. Implementations
/// must return exactly one slot per chart bar (`None` = no data for that
/// bar) so the engine can index the series by `bar_index`. The same request
/// must resolve deterministically within a run; the engine caches the
/// series per `(symbol, num_ticks, va_percentage, imbalance_percent)`.
pub trait FootprintProvider: Send + Sync + std::fmt::Debug {
    fn footprint_series(
        &self,
        request: &FootprintRequest,
        bars: &[Bar],
    ) -> Result<Vec<Option<Footprint>>, FootprintError>;
}

/// Hard ceiling on `num_ticks` for `request.footprint`. `derive_footprint`
/// allocates `num_ticks` rows per chart bar, so an unchecked value (e.g.
/// `1e19`) would abort the process on allocation; `call_footprint` rejects
/// larger values with a spanned error and `derive_footprint` clamps to this
/// cap as a second line of defense.
pub(crate) const MAX_FOOTPRINT_ROWS: usize = 1000;

/// Deterministic default provider: derives one footprint per chart bar
/// from that bar's OHLCV+volume.
///
/// The derivation is intentionally simple and documented so the engine has
/// a stable, provider-free answer for `request.footprint`:
///
/// - `num_ticks` rows span `[low, high]`; row `k` covers
///   `low + k*step .. low + (k+1)*step`, with `price` at its midpoint.
/// - A row's share of the bar volume is weighted by `1 / (1 + |price -
///   close| / step)`, normalized so the rows sum to `bar.volume`.
/// - The buy/sell split of a row follows the close's position in the bar:
///   rows below the close lean buy, rows above lean sell
///   (`buy_frac = clamp(0.5 + 0.5*(close-price)/range, 0, 1)`).
/// - A zero-range bar collapses to one row at the bar price with a 60/40
///   split in the direction of the bar (up bar leans buy, down bar leans
///   sell).
///
/// This is a chart-bar approximation, not exchange order flow; a host that
/// has real footprints must wire its own [`FootprintProvider`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DerivedFootprintProvider;

impl FootprintProvider for DerivedFootprintProvider {
    fn footprint_series(
        &self,
        request: &FootprintRequest,
        bars: &[Bar],
    ) -> Result<Vec<Option<Footprint>>, FootprintError> {
        Ok(bars
            .iter()
            .map(|bar| {
                let mut fp = derive_footprint(
                    bar,
                    request.num_ticks,
                    request.va_percentage,
                    request.imbalance_percent,
                );
                fp.symbol = request.symbol.clone();
                Some(fp)
            })
            .collect())
    }
}

/// Derive a deterministic footprint from one OHLCV bar (see
/// [`DerivedFootprintProvider`] for the exact rule).
pub fn derive_footprint(
    bar: &Bar,
    num_ticks: usize,
    va_percentage: f64,
    imbalance_percent: f64,
) -> Footprint {
    let symbol = String::new();
    let n = num_ticks.clamp(1, MAX_FOOTPRINT_ROWS);
    let high = bar.high.max(bar.low);
    let low = bar.low.min(bar.high);
    let range = high - low;
    if range <= 0.0 || range.is_nan() || n == 1 {
        let price = (high + low) / 2.0;
        let buy_frac = if bar.close >= bar.open { 0.6 } else { 0.4 };
        let total = if bar.volume.is_finite() {
            bar.volume.max(0.0)
        } else {
            0.0
        };
        let row = FootprintRow {
            price,
            up_price: high,
            down_price: low,
            buy_volume: total * buy_frac,
            sell_volume: total * (1.0 - buy_frac),
            imbalance_percent,
        };
        return Footprint::from_rows(symbol, vec![row], va_percentage, imbalance_percent);
    }
    let step = range / n as f64;
    let weights: Vec<f64> = (0..n)
        .map(|k| {
            let price = low + (k as f64 + 0.5) * step;
            1.0 / (1.0 + (price - bar.close).abs() / step)
        })
        .collect();
    let weight_sum: f64 = weights.iter().sum();
    let total = if bar.volume.is_finite() {
        bar.volume.max(0.0)
    } else {
        0.0
    };
    let mut rows = Vec::with_capacity(n);
    for (k, w) in weights.into_iter().enumerate() {
        let row_low = low + k as f64 * step;
        let row_high = row_low + step;
        let price = (row_low + row_high) / 2.0;
        let row_volume = if weight_sum > 0.0 {
            total * w / weight_sum
        } else {
            0.0
        };
        let buy_frac = (0.5 + 0.5 * (bar.close - price) / range).clamp(0.0, 1.0);
        rows.push(FootprintRow {
            price,
            up_price: row_high,
            down_price: row_low,
            buy_volume: row_volume * buy_frac,
            sell_volume: row_volume * (1.0 - buy_frac),
            imbalance_percent,
        });
    }
    Footprint::from_rows(symbol, rows, va_percentage, imbalance_percent)
}

// ─────────────────────────── per-run footprint cache ───────────────────────────

/// Cache key for a provider series. Floats are quantized to milli-units so
/// the key stays `Eq + Hash`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FootprintKey {
    symbol: String,
    num_ticks: usize,
    va_milli: i64,
    imbalance_milli: i64,
}

impl FootprintKey {
    pub(crate) fn new(
        symbol: &str,
        num_ticks: usize,
        va_percentage: f64,
        imbalance_percent: f64,
    ) -> Self {
        Self {
            symbol: symbol.to_string(),
            num_ticks,
            va_milli: (va_percentage * 1000.0).round() as i64,
            imbalance_milli: (imbalance_percent * 1000.0).round() as i64,
        }
    }
}

/// Per-run memo of provider series. `None` means the provider refused; the
/// refusal is cached too, exactly like `request.*`.
#[derive(Default)]
pub(crate) struct FootprintCache {
    series: HashMap<FootprintKey, Option<Rc<Vec<Option<Footprint>>>>>,
}

impl FootprintCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn get(&self, key: &FootprintKey) -> Option<Option<Rc<Vec<Option<Footprint>>>>> {
        self.series.get(key).cloned()
    }
    pub(crate) fn insert(&mut self, key: FootprintKey, value: Option<Rc<Vec<Option<Footprint>>>>) {
        self.series.insert(key, value);
    }
}

// ─────────────────────────────── dispatch ───────────────────────────────

/// The footprint members exposed both as receiver methods (`fp.poc()`) and
/// as static namespace calls (`footprint.poc(fp)`).
pub const FOOTPRINT_MEMBERS: &[&str] = &[
    "poc",
    "vah",
    "val",
    "rows",
    "buy_volume",
    "sell_volume",
    "total_volume",
    "delta",
    "get_row_by_price",
];

/// The volume-row members (same two spellings as [`FOOTPRINT_MEMBERS`]).
pub const VOLUME_ROW_MEMBERS: &[&str] = &[
    "up_price",
    "down_price",
    "buy_volume",
    "sell_volume",
    "total_volume",
    "delta",
    "has_buy_imbalance",
    "has_sell_imbalance",
];

/// `true` for every tag owned by this module (`alert`, `log.*`,
/// `footprint.*`, `volume_row.*`). Both engines use this to route the call
/// before generic builtin dispatch.
pub fn is_host_tag(tag: &str) -> bool {
    tag == "alert"
        || tag.starts_with("log.")
        || tag.starts_with("footprint.")
        || tag.starts_with("volume_row.")
}

/// Static tag for a footprint member, or `None` when the member is unknown.
pub fn footprint_method_tag(member: &str) -> Option<&'static str> {
    Some(match member {
        "poc" => "footprint.poc",
        "vah" => "footprint.vah",
        "val" => "footprint.val",
        "rows" => "footprint.rows",
        "buy_volume" => "footprint.buy_volume",
        "sell_volume" => "footprint.sell_volume",
        "total_volume" => "footprint.total_volume",
        "delta" => "footprint.delta",
        "get_row_by_price" => "footprint.get_row_by_price",
        _ => return None,
    })
}

/// Static tag for a volume-row member, or `None` when the member is unknown.
pub fn volume_row_method_tag(member: &str) -> Option<&'static str> {
    Some(match member {
        "up_price" => "volume_row.up_price",
        "down_price" => "volume_row.down_price",
        "buy_volume" => "volume_row.buy_volume",
        "sell_volume" => "volume_row.sell_volume",
        "total_volume" => "volume_row.total_volume",
        "delta" => "volume_row.delta",
        "has_buy_imbalance" => "volume_row.has_buy_imbalance",
        "has_sell_imbalance" => "volume_row.has_sell_imbalance",
        _ => return None,
    })
}

fn footprint_arg<'a>(
    args: &'a [Value],
    fname: &str,
    span: Span,
) -> Result<&'a Footprint, EvalError> {
    match args.first() {
        Some(Value::Footprint(fp)) => Ok(fp),
        Some(other) => Err(EvalError::at(
            span,
            format!(
                "`{fname}` expects a footprint receiver, got {}",
                super::type_name(other)
            ),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{fname}` requires a footprint receiver"),
        )),
    }
}

fn volume_row_arg<'a>(
    args: &'a [Value],
    fname: &str,
    span: Span,
) -> Result<&'a FootprintRow, EvalError> {
    match args.first() {
        Some(Value::VolumeRow(row)) => Ok(row),
        Some(other) => Err(EvalError::at(
            span,
            format!(
                "`{fname}` expects a volume_row receiver, got {}",
                super::type_name(other)
            ),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{fname}` requires a volume_row receiver"),
        )),
    }
}

fn number_value(v: f64) -> Value {
    if v.is_nan() {
        Value::Na
    } else {
        Value::Float(v)
    }
}

/// Dispatch one host-provider tag. `args` includes the receiver for the
/// `footprint.*` / `volume_row.*` method forms.
pub fn call(tag: &str, args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    if tag == "alert" {
        return call_alert(args, span, env);
    }
    if let Some(member) = tag.strip_prefix("log.") {
        let level = match member {
            "info" => LogLevel::Info,
            "warning" => LogLevel::Warning,
            "error" => LogLevel::Error,
            _ => {
                return Err(EvalError::at(
                    span,
                    format!("unknown member `log.{member}` (supported: info, warning, error)"),
                ))
            }
        };
        return call_log(level, args, span, env);
    }
    if let Some(member) = tag.strip_prefix("footprint.") {
        return call_footprint_member(member, args, span);
    }
    if let Some(member) = tag.strip_prefix("volume_row.") {
        return call_volume_row_member(member, args, span);
    }
    Err(EvalError::at(
        span,
        format!("unknown host-provider builtin `{tag}`"),
    ))
}

fn call_footprint_member(member: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    let fp = footprint_arg(args, &format!("footprint.{member}"), span)?;
    match member {
        "poc" => Ok(number_value(fp.poc)),
        "vah" => Ok(number_value(fp.vah)),
        "val" => Ok(number_value(fp.val)),
        "total_volume" => Ok(Value::Float(fp.total_volume)),
        "buy_volume" => Ok(Value::Float(fp.buy_volume)),
        "sell_volume" => Ok(Value::Float(fp.sell_volume)),
        "delta" => Ok(Value::Float(fp.delta)),
        "rows" => {
            let rows: Vec<Value> = fp
                .rows
                .iter()
                .map(|row| Value::VolumeRow(Rc::new(row.clone())))
                .collect();
            Ok(Value::Array(Rc::new(std::cell::RefCell::new(rows))))
        }
        "get_row_by_price" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "footprint.get_row_by_price() takes exactly 1 argument (price), got {}",
                        args.len() - 1
                    ),
                ));
            }
            let price = match &args[1] {
                Value::Int(i) => *i as f64,
                Value::Float(f) => *f,
                Value::Bool(b) => *b as i64 as f64,
                Value::Series(s) => match s.current_slot() {
                    super::Slot::Na => return Ok(Value::Na),
                    super::Slot::Int(i) => i as f64,
                    super::Slot::Bool(b) => b as i64 as f64,
                    super::Slot::Float(f) => f,
                },
                other => {
                    return Err(EvalError::at(
                        span,
                        format!(
                        "`footprint.get_row_by_price` argument `price` must be a number, got {}",
                        super::type_name(other)
                    ),
                    ))
                }
            };
            match fp.row_by_price(price) {
                Some(row) => Ok(Value::VolumeRow(Rc::new(row.clone()))),
                None => Ok(Value::Na),
            }
        }
        other => Err(EvalError::at(
            span,
            format!(
                "unknown member `footprint.{other}` (supported: {})",
                FOOTPRINT_MEMBERS.join(", ")
            ),
        )),
    }
}

fn call_volume_row_member(member: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    let row = volume_row_arg(args, &format!("volume_row.{member}"), span)?;
    match member {
        "up_price" => Ok(Value::Float(row.up_price)),
        "down_price" => Ok(Value::Float(row.down_price)),
        "buy_volume" => Ok(Value::Float(row.buy_volume)),
        "sell_volume" => Ok(Value::Float(row.sell_volume)),
        "total_volume" => Ok(Value::Float(row.total_volume())),
        "delta" => Ok(Value::Float(row.delta())),
        "has_buy_imbalance" => Ok(Value::Bool(row.has_buy_imbalance())),
        "has_sell_imbalance" => Ok(Value::Bool(row.has_sell_imbalance())),
        other => Err(EvalError::at(
            span,
            format!(
                "unknown member `volume_row.{other}` (supported: {})",
                VOLUME_ROW_MEMBERS.join(", ")
            ),
        )),
    }
}
