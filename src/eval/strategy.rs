// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 8a+8b+40b: strategy core — market and pending entries, bracket /
//! stop / limit / trailing exits, costs, and position/equity state reads for
//! backtests.
//!
//! Scope:
//! - `strategy.entry` — market orders plus resting `limit` / `stop` /
//!   stop-limit entries. `qty_percent` (project extension; PYNE has no entry
//!   percent) sizes from current equity at the placement mark, capped at 100,
//!   and wins over `qty`.
//! - `strategy.close` / `strategy.close_all` — **market** orders only.
//! - `strategy.order` — raw market/limit/stop/stop-limit orders with optional
//!   OCA (`cancel` / `reduce`) groups. Raw fills are **net** orders: an
//!   opposite position is covered first and only the leftover opens (unlike
//!   `strategy.entry`, which target-positions). A missing `qty` resolves from
//!   the declaration's default order size; an invalid direction or qty is a
//!   silent no-op (PYNE `invalid_direction` / `invalid_qty`).
//! - `strategy.cancel(id)` / `strategy.cancel_all()` — drop resting orders by
//!   exact id / wholesale. Unknown ids are a no-op (PYNE).
//! - Anything else answers with a clear "not implemented" [`EvalError`],
//!   never a panic and never a silent no-op.
//! - `strategy.exit` — `stop` / `limit` absolute prices and/or
//!   `loss` / `profit` in **ticks** (`ticks * MINTICK` = 0.01, the PYNE
//!   headless-host default tick; this engine has no per-symbol tick grid).
//!   `trail_price` activates a trailing stop; `trail_points` (wins) /
//!   `trail_offset` give the distance in ticks. `qty` (absolute, capped at
//!   the open size) or `qty_percent` (percent of the open size, or of the
//!   `from_entry` legs when `from_entry` is given; `qty_percent` wins over
//!   `qty` when both are set; values > 100 are capped; `<= 0` is a soft
//!   no-op). `from_entry` restricts which legs are reduced.
//! - State reads: `strategy.position_size`, `strategy.position_avg_price`,
//!   `strategy.equity`, `strategy.netprofit`, `strategy.openprofit`,
//!   `strategy.closedtrades`, `strategy.opentrades`, `strategy.wintrades`,
//!   `strategy.losstrades`, `strategy.initial_capital`,
//!   `strategy.account_currency`. The numeric reads are per-bar **series**
//!   (so `strategy.position_size[1]` works, like any Pine series); the two
//!   scalars are constants of the run.
//! - Trade records land on [`StrategyResult`] (`EvalOutput.strategy`), with a
//!   per-bar equity curve and final stats.
//!
//! Fill semantics (matches PYNE, verified against the reference runtime):
//! a market order placed during bar *N* becomes active on bar *N+1* and
//! fills at that bar's **open** (`process_pending_orders` runs at the top of
//! the bar, before the script body). The same rule applies to
//! `strategy.close`/`close_all` and to pending entry/exit orders. Orders
//! placed on the last bar never fill. Every fill is shifted adversely by
//! `slippage` ticks and then quoted on the nearest `MINTICK` tick
//! (PYNE `_apply_fill`).
//!
//! Resting stop/limit exits and entries fill when the bar's range crosses
//! the level — at the level, or at the **open** when the bar gaps through it:
//! - sell stop (exit long): fills when `low <= stop`, at `stop`, or at the
//!   open when `open < stop`;
//! - buy stop (exit short): fills when `high >= stop`, at `stop`, or at the
//!   open when `open > stop`;
//! - sell limit (exit long): fills when `high >= limit`, at `limit`, or at
//!   the open when `open > limit`;
//! - buy limit (exit short): fills when `low <= limit`, at `limit`, or at the
//!   open when `open < limit`;
//! - stop-limit activates at `stop` and fills at `limit` only when the bar
//!   still trades through it.
//!
//! A trailing exit ratchets before the fill test: a long exit's sell stop
//! becomes `high − offset` (only rising), a short exit's buy stop becomes
//! `low + offset` (only falling). `trail_price` delays arming until the
//! favorable extreme reaches it; a fixed `stop` is the initial floor/ceiling.
//! Resting `strategy.exit` bracket prices are rounded outward from the mark
//! on the tick grid (PYNE `_round_order_price`).
//!
//! An order never fills on the bar it is placed. Stop/limit legs of one
//! `strategy.exit` bracket are inserted limit-first and share an OCA-cancel
//! group (`oca = exit id`): the first leg to fill cancels its sibling for
//! good (same-bar and later bars). Exit fills are **reduce-only**: they
//! close only matching open legs (`from_entry` filter), never open or flip a
//! position, and never fill while flat (the order stays pending). Exit fills
//! are attributed to the base exit id (PYNE attributes bracket fills to the
//! leg id, e.g. `id:limit` — deliberate divergence). One `exit` call replaces
//! any resting exit orders with the same base id (insertion-ordered bracket
//! legs), matching PYNE's "one exit order per id" upsert.
//!
//! Accounting:
//! - `equity = initial_capital + netprofit + openprofit`, marked to the
//!   current bar's close (PYNE `_mark_price` = ctx close).
//! - `openprofit = Σ (mark − leg_entry) × leg_qty × sign − leg_commission`
//!   over open legs (VWAP entry; entry commission is a drag until close).
//! - `netprofit` is the sum of realized trade profits; a trade's profit is
//!   `(exit − entry) × qty × sign − entry_commission − exit_commission`
//!   (PYNE `_close_position`). `percent`, `cash_per_order` and
//!   `cash_per_contract` commission types are modelled.
//! - `wintrades`/`losstrades` count closed trades with profit > 0 / < 0
//!   (scratch trades count in neither, like PYNE's `eventrades`).
//!
//! `leverage` (or a `margin_long` / `margin_short` pair, from which leverage
//! is derived) feeds `strategy.leverage`, `capital_held` and
//! `margin_liquidation_price` (`entry × (1 ∓ 1/leverage)`).
//!
//! OCA groups span `strategy.exit` and raw `strategy.order`: pass the same
//! `oca_name` to both. An exit bracket without `oca_name` defaults its group
//! to its own `id` (PYNE behaviour); its legs are always cancel-type. A fill
//! in one member cancels every sibling, or subtracts the filled quantity for
//! `strategy.oca.reduce`.
//!
//! `when=` is honoured on `entry`/`close`/`close_all`/`exit`/`order`/
//! `cancel`/`cancel_all`: a falsy value makes the call a no-op before it
//! touches the book (PYNE v6 accepts and ignores it; this engine implements
//! the documented v5 behaviour). `comment_profit`/`comment_loss` set the
//! limit / stop leg comment of a bracket (`comment` is the fallback; a
//! single-leg exit uses the matching key). `alert_profit`/`alert_loss`/
//! `alert_message` are parsed and validated but this engine has no
//! order-fill alert delivery channel, so they emit nothing (documented).
//! Any other unknown kwarg is an error naming the supported set.
//!
//! `strategy(..., process_orders_on_close=true)` fills market orders placed
//! during bar N at bar N's **close** (after the script body) instead of bar
//! N+1's open; resting stop/limit orders keep the next-bar rule.
//! `pyramiding` (default 0) caps same-direction legs at `pyramiding + 1`;
//! `pyramiding = 0` keeps PYNE's single-leg VWAP merge.
//!
//! Margin calls: with `leverage > 1`, a bar whose adverse extreme reaches
//! `strategy.margin_liquidation_price` force-closes the whole position at
//! that price (or at the open on a gap), records the trade with exit id
//! `margin_call`, and cancels every resting order. At 1x there is no
//! liquidation (the read is `na`). PYNE 0.7.6 models the read only.
//!
//! `strategy.entry(qty_percent=…)` is a project extension (PYNE ignores the
//! kwarg); it sizes from equity rather than from a target position.
//!
//! [`strategy.position_avg_price`] reads `na` while flat. `position_size` is
//! signed (+long / −short) and `0` while flat.
//!
//! ## Slice 32c: trade detail, performance percentages, risk gates
//!
//! - Trade detail: `strategy.closedtrades.<attr>(i)` and
//!   `strategy.opentrades.<attr>(i)` for every PYNE attribute
//!   (`entry_bar_index`, `entry_time`, `entry_price`, `entry_id`,
//!   `entry_comment`, `exit_*`, `profit`, `size`, `commission`,
//!   `max_drawdown`, `max_runup`). `closedtrades.first_index` is a plain
//!   property (`0`: the list is never truncated). Out-of-range indices answer
//!   `0` / `""` like PYNE.
//!   The trade collections stay **numeric series** (`strategy.closedtrades`
//!   is the count), so the member dispatch hangs off the tagged series
//!   buffer ([`Series::strategy_tag`]) instead of shadowing the count.
//! - Performance reads: `grossprofit(_percent)`, `grossloss(_percent)`,
//!   `netprofit_percent`, `openprofit_percent`, `avg_trade(_percent)`,
//!   `avg_winning_trade(_percent)`, `avg_losing_trade(_percent)`,
//!   `eventrades`, `max_drawdown(_percent)`, `max_runup(_percent)`,
//!   `max_contracts_held_{all,long,short}`, `leverage`,
//!   `position_entry_name`, `margin_liquidation_price`. Percentages are of
//!   **initial capital** (PYNE `_pct_of_initial`), never of current equity.
//! - Drawdown/runup are measured on the equity curve with the starting
//!   capital as the first sample (peak/trough baseline). PYNE seeds its
//!   peak/trough at a hard-coded `1_000_000`; this engine seeds them at
//!   `initial_capital`, so a custom capital reports the real drawdown.
//! - Per-trade `max_drawdown`/`max_runup` are the max adverse / favorable
//!   excursion observed while the leg was open, from each bar's high/low and
//!   the leg's size at that moment (PYNE `update_open_trade_extremes`).
//! - `strategy.risk.*` is implemented: `allow_entry_in`,
//!   `max_position_size(percent)`, `max_drawdown(value, type)`,
//!   `max_intraday_loss(value, type)`, `max_intraday_filled_orders(n)` and
//!   `max_cons_loss_days(n)`. Gates run when an entry opens (PYNE
//!   `_risk_allows_entry`); day-scoped state rolls on the UTC calendar day
//!   of the bar time (PYNE reads `syminfo.timezone`, which this engine has
//!   no per-symbol source for — documented divergence). PYNE never
//!   increments its fill counter; this engine counts every fill.
//! - `strategy.opentrades.capital_held` reads the per-bar notional/leverage
//!   buffer as a series (history reads work), exposed through the tagged
//!   collection's auxiliary buffer.
//! - `strategy.convert_to_account` / `strategy.convert_to_symbol` are the
//!   documented identity conversion: this engine has no FX/symbol metadata,
//!   so they return the numeric `value` unchanged (PYNE's handlers are the
//!   same identity mock). Missing `value` defaults to `1.0`; an `na`/garbage
//!   value answers `na`.
//! - `strategy.default_entry_qty(percent_equity)` implements the documented
//!   percent-of-equity sizing: `equity * (percent_equity/100) * leverage /
//!   mark`. PYNE's handler is a mock (`initial_capital * pct/100 / 100`,
//!   fixed price ≈100) — documented divergence.

use std::rc::Rc;

use super::{Env, EvalError, Series, Slot, Value};
use crate::lexer::Span;

/// PYNE's headless-host `syminfo.mintick` default. This engine has no
/// per-symbol tick grid, so `profit`/`loss` ticks are converted with a
/// fixed 0.01 (documented divergence — PYNE uses `syminfo.mintick`).
const MINTICK: f64 = 0.01;

// ──────────────────────────────────────────────────────────── trade records

/// One closed round-trip (or partial) trade. `entry_id` is the entry order's
/// `id`; `exit_id` is the id of the closing order (PYNE leaves its internal
/// `exit_id` empty — we record the closer's id). `commission` is the
/// entry + exit commission charged for this trade.
#[derive(Clone, Debug, PartialEq)]
pub struct StrategyTrade {
    pub entry_bar: usize,
    pub entry_time: i64,
    pub entry_price: f64,
    pub exit_bar: usize,
    pub exit_time: i64,
    pub exit_price: f64,
    /// `"long"` or `"short"`.
    pub direction: &'static str,
    pub size: f64,
    pub profit: f64,
    pub entry_id: Rc<str>,
    pub exit_id: Rc<str>,
    pub entry_comment: Rc<str>,
    pub exit_comment: Rc<str>,
    pub commission: f64,
    /// Max adverse excursion (currency) while the leg was open.
    pub max_drawdown: f64,
    /// Max favorable excursion (currency) while the leg was open.
    pub max_runup: f64,
}

/// The per-run strategy ledger: trades, per-bar equity curve and final
/// aggregates. Present on `EvalOutput.strategy` iff the script declared
/// `strategy(...)`; `None` for indicators/libraries.
#[derive(Clone, Debug, PartialEq)]
pub struct StrategyResult {
    /// All closed trades, in close order.
    pub trades: Vec<StrategyTrade>,
    /// One equity point per bar (mark-to-market at that bar's close).
    pub equity_curve: Vec<f64>,
    pub initial_capital: f64,
    pub account_currency: String,
    pub net_profit: f64,
    pub gross_profit: f64,
    pub gross_loss: f64,
    /// Unrealized profit at the last bar.
    pub open_profit: f64,
    /// Last equity-curve point (`initial_capital` when no bars ran).
    pub final_equity: f64,
    pub closed_trades: usize,
    pub open_trades: usize,
    pub win_trades: usize,
    pub loss_trades: usize,
    /// Trades closed at exactly zero profit (PYNE `eventrades`).
    pub event_trades: usize,
    /// Peak-to-trough equity drop over the run (currency).
    pub max_drawdown: f64,
    pub max_drawdown_percent: f64,
    /// Trough-to-peak equity rise over the run (currency).
    pub max_runup: f64,
    pub max_runup_percent: f64,
    /// `strategy(..., leverage=…)`, `1.0` when unset.
    pub leverage: f64,
    /// Largest position ever held (contracts), overall / long / short.
    pub max_contracts_held_all: f64,
    pub max_contracts_held_long: f64,
    pub max_contracts_held_short: f64,
}

// ───────────────────────────────────────────────────────────── state pieces

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Direction {
    Flat,
    Long,
    Short,
}

impl Direction {
    fn sign(self) -> f64 {
        match self {
            Direction::Long => 1.0,
            Direction::Short => -1.0,
            Direction::Flat => 0.0,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Direction::Long => "long",
            Direction::Short => "short",
            Direction::Flat => "flat",
        }
    }
    fn opposite(self) -> Direction {
        match self {
            Direction::Long => Direction::Short,
            Direction::Short => Direction::Long,
            Direction::Flat => Direction::Flat,
        }
    }
}

#[derive(Clone, Debug)]
struct OpenLeg {
    entry_id: Rc<str>,
    entry_bar: usize,
    entry_time: i64,
    entry_price: f64,
    direction: Direction,
    size: f64,
    /// Entry commission allocated to this leg (PYNE `OpenTrade.commission`).
    /// Charged as an `openprofit` drag until the leg closes, then realized.
    commission: f64,
    entry_comment: Rc<str>,
    /// Max adverse excursion (currency) seen while open (PYNE MAE).
    max_drawdown: f64,
    /// Max favorable excursion (currency) seen while open (PYNE MFE).
    max_runup: f64,
}

/// `strategy.risk.allow_entry_in` gate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AllowEntry {
    All,
    Long,
    Short,
}

/// What condition fills a pending order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OrderKind {
    /// Fill at next bar's open (entries, `strategy.close`, market exits).
    Market,
    /// Fill when the bar's range crosses `limit_price` (limit exits).
    Limit,
    /// Fill when the bar's range crosses `stop_price` (stop exits).
    Stop,
    /// Stop-limit: activate at `stop_price`, fill at `limit_price` only when
    /// the bar still trades through it (PYNE `stop-limit`).
    StopLimit,
}

#[derive(Debug)]
struct PendingOrder {
    /// Leg id used for replacement matching: `base` for single-leg orders,
    /// `base:limit` / `base:stop` for bracket legs.
    id: Rc<str>,
    /// Base exit id for bracket legs (the `id` the script passed to
    /// `strategy.exit`). `None` for entries and plain close orders. Trades
    /// record this as `exit_id` (all exit kinds — PYNE records `base:limit`
    /// for bracket fills; documented divergence).
    exit_id: Option<Rc<str>>,
    /// `Long` = buy side, `Short` = sell side.
    direction: Direction,
    /// `true` for `strategy.entry` (closes an opposing position first),
    /// `false` for exits/closes (reduce only) and raw orders.
    is_entry: bool,
    /// `true` for `strategy.order`: cover an opposite position first, open
    /// the leftover (a net order); same-direction fills merge like entries.
    is_raw: bool,
    kind: OrderKind,
    limit_price: Option<f64>,
    stop_price: Option<f64>,
    /// OCA group: when one order in the group fills, siblings are cancelled
    /// or reduced. Exit brackets share a cancel group; `strategy.order` may
    /// name its own group.
    oca: Option<Rc<str>>,
    /// `true` = `strategy.oca.reduce` (subtract the filled qty from
    /// siblings); `false` = `strategy.oca.cancel` (drop siblings on fill).
    oca_reduce: bool,
    /// Leg filter inherited from `strategy.exit(from_entry=…)`.
    from_entry: Option<Rc<str>>,
    /// Trailing-stop distance in **price units** (`ticks * MINTICK`). `None`
    /// for a fixed stop; `Some(> 0)` makes a `Stop` order ratchet.
    trail_offset: Option<f64>,
    /// `trail_price` activation level; `None` arms the trail immediately.
    trail_activation: Option<f64>,
    /// Set once the trail has armed (`trail_activation` reached, or absent).
    trail_active: bool,
    qty: f64,
    comment: Rc<str>,
    placed_bar: usize,
}

impl PendingOrder {
    /// True when a positive trailing distance is configured (PYNE `is_trail`).
    fn is_trail(&self) -> bool {
        self.trail_offset.is_some_and(|o| o > 0.0)
    }
}

/// Fill context for one pending order filling on this bar.
#[derive(Clone, Copy, Debug)]
struct FillCtx {
    price: f64,
    bar_index: usize,
    bar_time: i64,
}

/// Per-run strategy state. Lives in the run's `BarSession`.
#[derive(Debug)]
pub(crate) struct StrategyState {
    // ── declaration-derived ──
    initial_capital: f64,
    account_currency: String,
    default_qty_type: String, // "fixed" | "percent_of_equity" | "cash"
    default_qty_value: f64,
    /// PYNE `pyramiding` (default 0): max extra same-direction legs.
    pyramiding: i64,
    // ── position ──
    direction: Direction,
    legs: Vec<OpenLeg>,
    entry_price_vwap: f64, // valid when !legs.is_empty()
    pending: Vec<PendingOrder>,
    // ── closed-trade stats ──
    trades: Vec<StrategyTrade>,
    net_profit: f64,
    gross_profit: f64,
    gross_loss: f64,
    win_trades: usize,
    loss_trades: usize,
    /// Trades closed at exactly zero profit (PYNE `eventrades`).
    event_trades: usize,
    // ── equity extremes (max drawdown / runup) ──
    equity_peak: f64,
    equity_trough: f64,
    max_drawdown: f64,
    max_drawdown_percent: f64,
    max_runup: f64,
    max_runup_percent: f64,
    // ── position bookkeeping ──
    /// Id of the entry that opened the current position (PYNE
    /// `position_entry_name`); empty while flat.
    position_entry_name: Rc<str>,
    max_contracts_held_all: f64,
    max_contracts_held_long: f64,
    max_contracts_held_short: f64,
    /// `strategy(..., leverage=…)`, `1.0` when unset.
    leverage: f64,
    /// Set when `end_bar` filled orders at the close: the bar's series slots
    /// are rewritten at the top of the next bar, so the fill bar's trailing
    /// script output keeps the pre-fill snapshot while later history reads
    /// the settled values (TradingView ordering).
    pending_series_settle: bool,
    /// `strategy(..., commission_type=…)`, normalized to `percent` /
    /// `cash_per_order` / `cash_per_contract`.
    commission_type: String,
    /// `strategy(..., commission_value=…)`, charged on entry and exit fills.
    commission_value: f64,
    /// `strategy(..., slippage=…)` in ticks; applied adversely to every fill.
    slippage_ticks: i64,
    /// `strategy(..., process_orders_on_close=…)`: fill market orders placed
    /// on this bar at this bar's close, after the script body.
    process_orders_on_close: bool,
    /// Bar index / time of the bar currently being evaluated (set by
    /// [`StrategyState::begin_bar`]); lets `end_bar` settle close fills
    /// without changing its call signature (the IR and JIT call it with the
    /// close alone).
    cur_bar_index: usize,
    cur_bar_time: i64,
    /// `strategy(..., margin_long=…)` / `margin_short=…` (percent of
    /// notional). `leverage` wins when both are declared; otherwise leverage
    /// is derived as `100 / margin`.
    margin_long: f64,
    margin_short: f64,
    // ── strategy.risk.* configuration ──
    risk_allow_entry_in: AllowEntry,
    risk_max_position_size_pct: Option<f64>,
    risk_max_intraday_filled_orders: Option<i64>,
    risk_max_intraday_loss_pct: Option<f64>,
    risk_max_intraday_loss_cash: Option<f64>,
    risk_max_drawdown: Option<f64>,
    risk_max_drawdown_pct: Option<f64>,
    risk_max_cons_loss_days: Option<i64>,
    /// Permanent halt (drawdown / consecutive loss days) or the day-scoped
    /// intraday-loss halt, cleared on the next calendar day.
    entries_blocked: bool,
    // ── day-scoped risk state (UTC calendar day of the bar time) ──
    calendar_day: Option<i64>,
    fills_day: Option<i64>,
    last_trade_day: Option<i64>,
    day_pnl: f64,
    day_filled_orders: i64,
    consecutive_loss_days: i64,
    /// Set when `apply_declaration` changes `initial_capital` (possible only
    /// when a declaration re-applies). Lets `end_bar` skip its equity
    /// recompute when nothing that feeds it changed since `begin_bar`.
    decl_capital_dirty: bool,
    /// When false, the nine per-bar strategy series buffers
    /// (`buf_position_size` … `buf_losstrades`) are not written. They exist
    /// solely to back `strategy.*` series reads from scripts; a module that
    /// never reads them cannot observe them, so the compiled backend clears
    /// this flag (the VM leaves it `true`). `equity_curve` is always written.
    pub(crate) series_live: bool,
    /// Scratch buffer for the close_position leg filter so a close
    /// does not allocate a fresh Vec per call.
    leg_scratch: Vec<OpenLeg>,
    /// Scratch buffer reusing the pending-order Vec's capacity between
    /// bars (avoids a fresh Vec per order-carrying bar).
    pending_scratch: Vec<PendingOrder>,
    // ── per-bar series buffers (absolute bar index) ──
    buf_position_size: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_price: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_equity: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_netprofit: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_openprofit: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_closedtrades: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_opentrades: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_wintrades: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_losstrades: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_eventrades: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_netprofit_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_openprofit_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_grossprofit: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_grossprofit_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_grossloss: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_grossloss_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_trade: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_trade_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_winning: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_winning_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_losing: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_avg_losing_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_drawdown: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_drawdown_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_runup: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_runup_pct: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_contracts_all: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_contracts_long: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_max_contracts_short: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_capital_held: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    buf_liquidation: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    // ── equity curve (one point per bar) ──
    equity_curve: Vec<f64>,
    last_open_profit: f64,
}

impl Default for StrategyState {
    fn default() -> Self {
        Self::new()
    }
}

impl StrategyState {
    pub(crate) fn new() -> Self {
        let buf = || std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        StrategyState {
            initial_capital: 1_000_000.0,
            account_currency: "USD".to_string(),
            default_qty_type: "fixed".to_string(),
            default_qty_value: 1.0,
            pyramiding: 0,
            direction: Direction::Flat,
            legs: Vec::new(),
            entry_price_vwap: 0.0,
            pending: Vec::new(),
            trades: Vec::new(),
            net_profit: 0.0,
            gross_profit: 0.0,
            gross_loss: 0.0,
            win_trades: 0,
            loss_trades: 0,
            event_trades: 0,
            equity_peak: f64::NAN,
            equity_trough: f64::NAN,
            max_drawdown: 0.0,
            max_drawdown_percent: 0.0,
            max_runup: 0.0,
            max_runup_percent: 0.0,
            position_entry_name: empty_rc_str(),
            max_contracts_held_all: 0.0,
            max_contracts_held_long: 0.0,
            max_contracts_held_short: 0.0,
            leverage: 1.0,
            pending_series_settle: false,
            commission_type: "percent".to_string(),
            commission_value: 0.0,
            slippage_ticks: 0,
            process_orders_on_close: false,
            cur_bar_index: 0,
            cur_bar_time: 0,
            margin_long: 100.0,
            margin_short: 100.0,
            risk_allow_entry_in: AllowEntry::All,
            risk_max_position_size_pct: None,
            risk_max_intraday_filled_orders: None,
            risk_max_intraday_loss_pct: None,
            risk_max_intraday_loss_cash: None,
            risk_max_drawdown: None,
            risk_max_drawdown_pct: None,
            risk_max_cons_loss_days: None,
            entries_blocked: false,
            calendar_day: None,
            fills_day: None,
            last_trade_day: None,
            day_pnl: 0.0,
            day_filled_orders: 0,
            consecutive_loss_days: 0,
            decl_capital_dirty: false,
            series_live: true,
            buf_position_size: buf(),
            buf_avg_price: buf(),
            buf_equity: buf(),
            buf_netprofit: buf(),
            buf_openprofit: buf(),
            buf_closedtrades: buf(),
            buf_opentrades: buf(),
            buf_wintrades: buf(),
            buf_losstrades: buf(),
            buf_eventrades: buf(),
            buf_netprofit_pct: buf(),
            buf_openprofit_pct: buf(),
            buf_grossprofit: buf(),
            buf_grossprofit_pct: buf(),
            buf_grossloss: buf(),
            buf_grossloss_pct: buf(),
            buf_avg_trade: buf(),
            buf_avg_trade_pct: buf(),
            buf_avg_winning: buf(),
            buf_avg_winning_pct: buf(),
            buf_avg_losing: buf(),
            buf_avg_losing_pct: buf(),
            buf_max_drawdown: buf(),
            buf_max_drawdown_pct: buf(),
            buf_max_runup: buf(),
            buf_max_runup_pct: buf(),
            buf_max_contracts_all: buf(),
            buf_max_contracts_long: buf(),
            buf_max_contracts_short: buf(),
            buf_capital_held: buf(),
            buf_liquidation: buf(),
            equity_curve: Vec::new(),
            last_open_profit: 0.0,
            leg_scratch: Vec::new(),
            pending_scratch: Vec::new(),
        }
    }

    /// Reserve capacity for a run of `bars` bars: the per-bar series
    /// buffers and the equity curve grow by one element every bar, so
    /// pre-sizing avoids every growth re-allocation. Trade/leg/pending
    /// vecs stay small in most strategies; a modest headroom is reserved.
    pub(crate) fn presize(&mut self, bars: usize) {
        self.equity_curve.reserve(bars);
        for buf in [
            &self.buf_position_size,
            &self.buf_avg_price,
            &self.buf_equity,
            &self.buf_netprofit,
            &self.buf_openprofit,
            &self.buf_closedtrades,
            &self.buf_opentrades,
            &self.buf_wintrades,
            &self.buf_losstrades,
            &self.buf_eventrades,
            &self.buf_netprofit_pct,
            &self.buf_openprofit_pct,
            &self.buf_grossprofit,
            &self.buf_grossprofit_pct,
            &self.buf_grossloss,
            &self.buf_grossloss_pct,
            &self.buf_avg_trade,
            &self.buf_avg_trade_pct,
            &self.buf_avg_winning,
            &self.buf_avg_winning_pct,
            &self.buf_avg_losing,
            &self.buf_avg_losing_pct,
            &self.buf_max_drawdown,
            &self.buf_max_drawdown_pct,
            &self.buf_max_runup,
            &self.buf_max_runup_pct,
            &self.buf_max_contracts_all,
            &self.buf_max_contracts_long,
            &self.buf_max_contracts_short,
            &self.buf_capital_held,
            &self.buf_liquidation,
        ] {
            buf.borrow_mut().reserve(bars);
        }
        self.legs.reserve(64);
        self.pending.reserve(64);
        self.trades.reserve(256);
        self.leg_scratch.reserve(64);
    }

    fn position_size(&self) -> f64 {
        self.legs.iter().map(|l| l.size).sum()
    }

    fn signed_size(&self) -> f64 {
        self.position_size() * self.direction.sign()
    }

    fn avg_price(&self) -> Option<f64> {
        if self.legs.is_empty() {
            None
        } else {
            Some(self.entry_price_vwap)
        }
    }

    fn open_profit(&self, mark: f64) -> f64 {
        if self.legs.is_empty() {
            return 0.0;
        }
        let sign = self.direction.sign();
        self.legs
            .iter()
            .map(|l| (mark - l.entry_price) * l.size * sign - l.commission)
            .sum()
    }

    /// PYNE `_calc_commission`: commission for a fill of `qty` at `price`.
    /// `percent` is percent of notional; `cash_per_order` is flat; unknown
    /// types charge nothing (PYNE).
    fn commission(&self, qty: f64, price: f64) -> f64 {
        let val = self.commission_value;
        if val == 0.0 || !val.is_finite() {
            return 0.0;
        }
        let q = qty.abs();
        let p = price.abs();
        match self.commission_type.as_str() {
            "percent" => q * p * (val / 100.0),
            "cash_per_order" => val,
            "cash_per_contract" => val * q,
            _ => 0.0,
        }
    }

    /// PYNE `_apply_slippage`: shift the fill adversely by `slippage_ticks`.
    fn apply_slippage(&self, price: f64, direction: Direction) -> f64 {
        if self.slippage_ticks <= 0 {
            return price;
        }
        let slip = self.slippage_ticks as f64 * MINTICK;
        match direction {
            Direction::Long => price + slip,
            Direction::Short => price - slip,
            Direction::Flat => price,
        }
    }

    /// `strategy.opentrades.capital_held`: notional locked by open legs,
    /// divided by leverage (PYNE `capital_held`).
    fn capital_held(&self) -> f64 {
        let notional: f64 = self
            .legs
            .iter()
            .map(|l| (l.entry_price * l.size).abs())
            .sum();
        let lev = if self.leverage > 0.0 {
            self.leverage
        } else {
            1.0
        };
        notional / lev
    }

    /// PYNE `margin_liquidation_price`: `na` while flat, `na` at 1x (cash
    /// book), else `entry * (1 ∓ 1/leverage)` for long / short.
    fn margin_liquidation_price(&self) -> f64 {
        if self.legs.is_empty() || self.position_size() <= 0.0 {
            return f64::NAN;
        }
        let lev = if self.leverage > 0.0 {
            self.leverage
        } else {
            1.0
        };
        if lev <= 1.0 {
            return f64::NAN;
        }
        let entry = self.entry_price_vwap;
        if !entry.is_finite() || entry <= 0.0 {
            return f64::NAN;
        }
        match self.direction {
            Direction::Long => entry * (1.0 - 1.0 / lev),
            Direction::Short => entry * (1.0 + 1.0 / lev),
            Direction::Flat => f64::NAN,
        }
    }

    /// PYNE `_pct_of_initial`: `100 * amount / initial_capital`, `0` when the
    /// capital is zero (never a divide-by-zero).
    fn pct_of_initial(&self, amount: f64) -> f64 {
        if self.initial_capital == 0.0 {
            0.0
        } else {
            100.0 * amount / self.initial_capital
        }
    }

    fn avg_trade(&self) -> f64 {
        let n = self.trades.len();
        if n == 0 {
            0.0
        } else {
            self.net_profit / n as f64
        }
    }

    fn avg_winning_trade(&self) -> f64 {
        if self.win_trades == 0 {
            0.0
        } else {
            self.gross_profit / self.win_trades as f64
        }
    }

    fn avg_losing_trade(&self) -> f64 {
        if self.loss_trades == 0 {
            0.0
        } else {
            self.gross_loss / self.loss_trades as f64
        }
    }

    /// Fold one equity sample into the running peak/trough and the max
    /// drawdown / runup (PYNE `_track_equity_curve`). The first sample seeds
    /// both extremes (the starting capital is the baseline, not PYNE's
    /// hard-coded 1e6).
    fn track_extreme(&mut self, equity: f64) {
        if !equity.is_finite() {
            return;
        }
        if !self.equity_peak.is_finite() {
            self.equity_peak = equity;
            self.equity_trough = equity;
            return;
        }
        if equity > self.equity_peak {
            self.equity_peak = equity;
        }
        if equity < self.equity_trough {
            self.equity_trough = equity;
        }
        let dd = self.equity_peak - equity;
        if dd > self.max_drawdown {
            self.max_drawdown = dd;
            if self.equity_peak > 0.0 {
                self.max_drawdown_percent = 100.0 * dd / self.equity_peak;
            }
        }
        let ru = equity - self.equity_trough;
        if ru > self.max_runup {
            self.max_runup = ru;
            if self.equity_trough > 0.0 {
                self.max_runup_percent = 100.0 * ru / self.equity_trough;
            }
        }
    }

    /// Recompute the equity extremes from the curve. Called once when the
    /// `strategy(...)` declaration changes `initial_capital` (bar 0), so the
    /// baseline matches the declared capital.
    fn recompute_extremes(&mut self) {
        self.equity_peak = f64::NAN;
        self.equity_trough = f64::NAN;
        self.max_drawdown = 0.0;
        self.max_drawdown_percent = 0.0;
        self.max_runup = 0.0;
        self.max_runup_percent = 0.0;
        let base = self.initial_capital;
        self.track_extreme(base);
        let curve = std::mem::take(&mut self.equity_curve);
        for &eq in &curve {
            self.track_extreme(eq);
        }
        self.equity_curve = curve;
    }

    /// Update each open leg's MAE/MFE from this bar's high/low (PYNE
    /// `update_open_trade_extremes`, using the leg's current size).
    fn update_leg_extremes(&mut self, high: f64, low: f64) {
        if self.legs.is_empty() || !high.is_finite() || !low.is_finite() {
            return;
        }
        for leg in &mut self.legs {
            let ep = leg.entry_price;
            let sz = leg.size;
            if !sz.is_finite() || sz <= 0.0 || !ep.is_finite() {
                continue;
            }
            let (fav, adv) = match leg.direction {
                Direction::Long => ((high - ep) * sz, (ep - low) * sz),
                Direction::Short => ((ep - low) * sz, (high - ep) * sz),
                Direction::Flat => continue,
            };
            if fav > leg.max_runup {
                leg.max_runup = fav;
            }
            if adv > leg.max_drawdown {
                leg.max_drawdown = adv;
            }
        }
    }

    /// PYNE `note_position_size`: track the largest position ever held.
    fn note_position_size(&mut self) {
        let size = self.position_size();
        if size > self.max_contracts_held_all {
            self.max_contracts_held_all = size;
        }
        match self.direction {
            Direction::Long if size > self.max_contracts_held_long => {
                self.max_contracts_held_long = size
            }
            Direction::Short if size > self.max_contracts_held_short => {
                self.max_contracts_held_short = size
            }
            _ => {}
        }
    }

    /// True when `strategy.risk.max_drawdown` / `max_cons_loss_days` forbids
    /// entries for good (PYNE `_permanent_risk_halt`).
    fn permanent_risk_halt(&self) -> bool {
        if let Some(v) = self.risk_max_drawdown {
            if self.max_drawdown >= v {
                return true;
            }
        }
        if let Some(v) = self.risk_max_drawdown_pct {
            if self.max_drawdown_percent >= v {
                return true;
            }
        }
        if let Some(n) = self.risk_max_cons_loss_days {
            if self.consecutive_loss_days >= n {
                return true;
            }
        }
        false
    }

    /// Day roll (UTC calendar day of the bar time): close out the previous
    /// day's P&L into the consecutive-loss-day counter, reset the day-scoped
    /// counters and clear every halt except the permanent ones (PYNE
    /// `StrategyRiskCore._ensure_calendar_day`).
    fn roll_day(&mut self, bar_time: i64) {
        let day = day_bucket(bar_time);
        match self.calendar_day {
            None => {
                self.calendar_day = Some(day);
                self.fills_day = Some(day);
            }
            Some(cur) if cur == day => {}
            Some(_) => {
                if let Some(last) = self.last_trade_day {
                    if last != day {
                        if self.day_pnl < 0.0 {
                            self.consecutive_loss_days += 1;
                        } else if self.day_pnl > 0.0 {
                            self.consecutive_loss_days = 0;
                        }
                        if let Some(n) = self.risk_max_cons_loss_days {
                            if self.consecutive_loss_days >= n {
                                self.entries_blocked = true;
                            }
                        }
                        self.last_trade_day = Some(day);
                    }
                }
                self.calendar_day = Some(day);
                self.fills_day = Some(day);
                self.day_pnl = 0.0;
                self.day_filled_orders = 0;
                self.entries_blocked = self.permanent_risk_halt();
            }
        }
    }

    /// PYNE `_risk_allows_entry`: every `strategy.risk.*` gate, evaluated
    /// when an entry is about to open at `price`.
    fn risk_allows_entry(&mut self, direction: Direction, price: f64) -> bool {
        match self.risk_allow_entry_in {
            AllowEntry::All => {}
            AllowEntry::Long if direction != Direction::Long => return false,
            AllowEntry::Short if direction != Direction::Short => return false,
            _ => {}
        }
        if self.entries_blocked {
            return false;
        }
        // PYNE marks the book at the fill price before checking drawdown.
        let eq = self.initial_capital + self.net_profit + self.open_profit(price);
        self.track_extreme(eq);
        if let Some(v) = self.risk_max_drawdown {
            if self.max_drawdown >= v {
                self.entries_blocked = true;
                return false;
            }
        }
        if let Some(v) = self.risk_max_drawdown_pct {
            if self.max_drawdown_percent >= v {
                self.entries_blocked = true;
                return false;
            }
        }
        if let Some(n) = self.risk_max_cons_loss_days {
            if self.consecutive_loss_days >= n {
                self.entries_blocked = true;
                return false;
            }
        }
        if let Some(pct) = self.risk_max_intraday_loss_pct {
            if self.day_pnl < 0.0
                && self.initial_capital > 0.0
                && 100.0 * (-self.day_pnl) / self.initial_capital >= pct
            {
                self.entries_blocked = true;
                return false;
            }
        }
        if let Some(cash) = self.risk_max_intraday_loss_cash {
            if self.day_pnl < 0.0 && -self.day_pnl >= cash {
                self.entries_blocked = true;
                return false;
            }
        }
        if let Some(n) = self.risk_max_intraday_filled_orders {
            if self.day_filled_orders >= n {
                return false;
            }
        }
        true
    }

    /// Apply `strategy.risk.max_position_size` to an entry quantity: cap so
    /// `qty * price <= equity * pct / 100` (PYNE).
    fn cap_entry_qty(&self, qty: f64, price: f64) -> f64 {
        let Some(pct) = self.risk_max_position_size_pct else {
            return qty;
        };
        if !pct.is_finite() || pct <= 0.0 || !price.is_finite() || price <= 0.0 {
            return qty;
        }
        let equity = self.initial_capital + self.net_profit + self.open_profit(price);
        let max_qty = (equity * (pct / 100.0)) / price;
        if qty > max_qty {
            max_qty.max(0.0)
        } else {
            qty
        }
    }

    /// Run at the top of each bar, before the script body: fill pending
    /// orders against this bar's OHLC, then snapshot the per-bar series.
    pub(crate) fn begin_bar(
        &mut self,
        bar_index: usize,
        bar_time: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
    ) {
        // Settle the previous bar's close fills into its series slots now:
        // its trailing output was already unboxed, so this only affects
        // history reads from this bar onward.
        if self.pending_series_settle {
            self.pending_series_settle = false;
            if self.series_live {
                let equity = self
                    .equity_curve
                    .last()
                    .copied()
                    .unwrap_or(self.initial_capital);
                self.emit_bar_series(equity, self.last_open_profit, true);
            }
        }
        self.cur_bar_index = bar_index;
        self.cur_bar_time = bar_time;
        self.roll_day(bar_time);
        let mut orders = std::mem::take(&mut self.pending);
        let mut unfilled = std::mem::take(&mut self.pending_scratch);
        unfilled.clear();
        while !orders.is_empty() {
            let mut order = orders.remove(0);
            // An order placed this bar must not fill this bar.
            if order.placed_bar == bar_index {
                unfilled.push(order);
                continue;
            }
            // Exit orders are reduce-only: they may only fill against a
            // position they reduce. (Entries and raw orders get their own
            // path: both may open.)
            if !order.is_entry && !order.is_raw {
                let signed = self.signed_size();
                let reduces = match order.direction {
                    Direction::Short => signed > 0.0,
                    Direction::Long => signed < 0.0,
                    Direction::Flat => false,
                };
                if !reduces {
                    unfilled.push(order);
                    continue;
                }
            }
            // Trail: ratchet the stop from this bar's favorable extreme
            // before testing the fill (PYNE intratick convention).
            if order.is_trail() {
                self.update_trail_stop(&mut order, high, low);
            }
            match self.trigger_fill(&order, open, high, low) {
                Some(raw_price) => {
                    // PYNE `_apply_fill`: slippage shifts the fill adversely,
                    // then the price is quoted on the nearest tick.
                    let fill_price = round_tick(
                        self.apply_slippage(raw_price, order.direction),
                        RoundMode::Nearest,
                    );
                    let group = order.oca.clone();
                    let reduce = order.oca_reduce;
                    let filled_qty = order.qty;
                    self.fill_order(
                        order,
                        FillCtx {
                            price: fill_price,
                            bar_index,
                            bar_time,
                        },
                    );
                    // PYNE updates each open leg's MAE/MFE right after a
                    // fill, so a leg opened and closed on the same bar keeps
                    // that bar's envelope.
                    self.update_leg_extremes(high, low);
                    self.day_filled_orders += 1;
                    if let Some(group) = group {
                        if reduce {
                            reduce_oca(&mut orders, &mut unfilled, &group, filled_qty);
                        } else {
                            cancel_oca(&mut orders, &mut unfilled, &group);
                        }
                    }
                }
                None => unfilled.push(order),
            }
        }
        self.pending_scratch = orders;
        self.pending = unfilled;
        // Forced liquidation: with leverage > 1 a bar whose adverse extreme
        // reaches the liquidation price closes the whole position before the
        // per-bar snapshot (so `position_size` reads flat on that bar).
        self.enforce_margin_call(open, high, low);
        // Mark to market at this bar's close and push the per-bar series.
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        self.equity_curve.push(equity);
        self.track_extreme(equity);

        if self.series_live {
            self.emit_bar_series(equity, open_profit, false);
        }
    }

    /// Write (or overwrite, when `overwrite` is set) this bar's strategy
    /// series slots from the current state. `begin_bar` pushes them before
    /// the body; `end_bar` overwrites them after an end-of-bar close fill so
    /// the next bar's history reads the settled values while the script body
    /// of the fill bar saw the pre-fill snapshot (TradingView semantics).
    fn emit_bar_series(&self, equity: f64, open_profit: f64, overwrite: bool) {
        let signed = self.signed_size();
        write_slot(&self.buf_position_size, Slot::Float(signed), overwrite);
        write_slot(
            &self.buf_avg_price,
            match self.avg_price() {
                Some(p) => Slot::Float(p),
                None => Slot::Na,
            },
            overwrite,
        );
        write_slot(&self.buf_equity, Slot::Float(equity), overwrite);
        write_slot(&self.buf_netprofit, Slot::Float(self.net_profit), overwrite);
        write_slot(&self.buf_openprofit, Slot::Float(open_profit), overwrite);
        write_slot(
            &self.buf_closedtrades,
            Slot::Int(self.trades.len() as i64),
            overwrite,
        );
        write_slot(
            &self.buf_opentrades,
            Slot::Int(self.legs.len() as i64),
            overwrite,
        );
        write_slot(
            &self.buf_wintrades,
            Slot::Int(self.win_trades as i64),
            overwrite,
        );
        write_slot(
            &self.buf_losstrades,
            Slot::Int(self.loss_trades as i64),
            overwrite,
        );
        write_slot(
            &self.buf_eventrades,
            Slot::Int(self.event_trades as i64),
            overwrite,
        );
        // Performance percentages are of initial capital (PYNE).
        write_slot(
            &self.buf_netprofit_pct,
            Slot::Float(self.pct_of_initial(self.net_profit)),
            overwrite,
        );
        write_slot(
            &self.buf_openprofit_pct,
            Slot::Float(self.pct_of_initial(open_profit)),
            overwrite,
        );
        write_slot(
            &self.buf_grossprofit,
            Slot::Float(self.gross_profit),
            overwrite,
        );
        write_slot(
            &self.buf_grossprofit_pct,
            Slot::Float(self.pct_of_initial(self.gross_profit)),
            overwrite,
        );
        write_slot(&self.buf_grossloss, Slot::Float(self.gross_loss), overwrite);
        write_slot(
            &self.buf_grossloss_pct,
            Slot::Float(self.pct_of_initial(self.gross_loss)),
            overwrite,
        );
        let avg_trade = self.avg_trade();
        let avg_win = self.avg_winning_trade();
        let avg_loss = self.avg_losing_trade();
        write_slot(&self.buf_avg_trade, Slot::Float(avg_trade), overwrite);
        write_slot(
            &self.buf_avg_trade_pct,
            Slot::Float(self.pct_of_initial(avg_trade)),
            overwrite,
        );
        write_slot(&self.buf_avg_winning, Slot::Float(avg_win), overwrite);
        write_slot(
            &self.buf_avg_winning_pct,
            Slot::Float(self.pct_of_initial(avg_win)),
            overwrite,
        );
        write_slot(&self.buf_avg_losing, Slot::Float(avg_loss), overwrite);
        write_slot(
            &self.buf_avg_losing_pct,
            Slot::Float(self.pct_of_initial(avg_loss)),
            overwrite,
        );
        write_slot(
            &self.buf_max_drawdown,
            Slot::Float(self.max_drawdown),
            overwrite,
        );
        write_slot(
            &self.buf_max_drawdown_pct,
            Slot::Float(self.max_drawdown_percent),
            overwrite,
        );
        write_slot(&self.buf_max_runup, Slot::Float(self.max_runup), overwrite);
        write_slot(
            &self.buf_max_runup_pct,
            Slot::Float(self.max_runup_percent),
            overwrite,
        );
        write_slot(
            &self.buf_max_contracts_all,
            Slot::Float(self.max_contracts_held_all),
            overwrite,
        );
        write_slot(
            &self.buf_max_contracts_long,
            Slot::Float(self.max_contracts_held_long),
            overwrite,
        );
        write_slot(
            &self.buf_max_contracts_short,
            Slot::Float(self.max_contracts_held_short),
            overwrite,
        );
        write_slot(
            &self.buf_capital_held,
            Slot::Float(self.capital_held()),
            overwrite,
        );
        write_slot(
            &self.buf_liquidation,
            match self.margin_liquidation_price() {
                p if p.is_finite() => Slot::Float(p),
                _ => Slot::Na,
            },
            overwrite,
        );
    }

    /// Settle the per-bar snapshot after the script body ran. Two things can
    /// move it: a `strategy(...)` declaration may raise `initial_capital`
    /// after `begin_bar` snapshotted bar 0, and — when
    /// `process_orders_on_close` is set — market orders placed during this
    /// bar fill at this bar's close. Both overwrite the bar's series slots
    /// in place and redo the equity extremes.
    pub(crate) fn end_bar(&mut self, close: f64) {
        let mut filled = false;
        if self.process_orders_on_close && !self.pending.is_empty() {
            filled = self.fill_orders_on_close(close);
        }
        let capital_dirty = std::mem::take(&mut self.decl_capital_dirty);
        if !filled && !capital_dirty {
            // Nothing that feeds the snapshot changed after `begin_bar`.
            return;
        }
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        if let Some(last) = self.equity_curve.last_mut() {
            *last = equity;
        }
        if capital_dirty {
            // Bar 0's snapshot predates the declaration: correct it in place
            // so the bar's own output sees the declared capital.
            if self.series_live {
                self.emit_bar_series(equity, open_profit, true);
            }
        } else {
            // Close fills are settled into the previous bar's slots at the
            // top of the next bar, keeping this bar's trailing output
            // pre-fill (TradingView evaluates the script before the close).
            self.pending_series_settle = true;
        }
        // The bar's final equity is only known now; rebuild the extremes from
        // the curve so a pre-fill sample cannot skew the drawdown/runup.
        self.recompute_extremes();
    }

    /// `process_orders_on_close`: fill market orders placed during the
    /// current bar at its close. Resting stop/limit orders keep the
    /// next-bar rule, and exit orders stay reduce-only. Returns whether any
    /// order filled.
    fn fill_orders_on_close(&mut self, close: f64) -> bool {
        let mut orders = std::mem::take(&mut self.pending);
        let mut keep = std::mem::take(&mut self.pending_scratch);
        keep.clear();
        let bar_index = self.cur_bar_index;
        let bar_time = self.cur_bar_time;
        let mut filled = false;
        while !orders.is_empty() {
            let order = orders.remove(0);
            if order.kind != OrderKind::Market || order.placed_bar != bar_index {
                keep.push(order);
                continue;
            }
            // Exit orders are reduce-only (same rule as `begin_bar`).
            if !order.is_entry && !order.is_raw {
                let signed = self.signed_size();
                let reduces = match order.direction {
                    Direction::Short => signed > 0.0,
                    Direction::Long => signed < 0.0,
                    Direction::Flat => false,
                };
                if !reduces {
                    keep.push(order);
                    continue;
                }
            }
            if !order.qty.is_finite() || order.qty <= 0.0 {
                continue; // invalid qty never fills
            }
            let price = round_tick(
                self.apply_slippage(close, order.direction),
                RoundMode::Nearest,
            );
            let group = order.oca.clone();
            let reduce = order.oca_reduce;
            let qty = order.qty;
            self.fill_order(
                order,
                FillCtx {
                    price,
                    bar_index,
                    bar_time,
                },
            );
            self.day_filled_orders += 1;
            filled = true;
            if let Some(group) = group {
                if reduce {
                    reduce_oca(&mut orders, &mut keep, &group, qty);
                } else {
                    cancel_oca(&mut orders, &mut keep, &group);
                }
            }
        }
        self.pending_scratch = orders;
        self.pending = keep;
        filled
    }

    /// Forced liquidation (TradingView margin call; PYNE 0.7.6 only models
    /// the read). With `leverage > 1`, a bar whose adverse extreme reaches
    /// [`Self::margin_liquidation_price`] closes the whole position at that
    /// price (or at the open when the bar gapped through it), records the
    /// trade under exit id `margin_call`, and cancels every resting order so
    /// a stale bracket cannot hit a later re-entry.
    fn enforce_margin_call(&mut self, open: f64, high: f64, low: f64) -> bool {
        if self.legs.is_empty() {
            return false;
        }
        let liq = self.margin_liquidation_price();
        if !liq.is_finite() {
            return false;
        }
        let (triggered, raw) = match self.direction {
            Direction::Long => (low <= liq, if open < liq { open } else { liq }),
            Direction::Short => (high >= liq, if open > liq { open } else { liq }),
            Direction::Flat => return false,
        };
        if !triggered {
            return false;
        }
        let price = round_tick(
            self.apply_slippage(raw, self.direction.opposite()),
            RoundMode::Nearest,
        );
        let qty = self.position_size();
        let exit_id: Rc<str> = Rc::from("margin_call");
        let comment: Rc<str> = Rc::from("margin call");
        self.close_position(
            qty,
            FillCtx {
                price,
                bar_index: self.cur_bar_index,
                bar_time: self.cur_bar_time,
            },
            &exit_id,
            &comment,
            None,
        );
        self.pending.clear();
        true
    }

    /// Ratchet a trailing stop from this bar's favorable extreme (PYNE
    /// `_update_trail_stop`). A long exit is a sell stop (`direction =
    /// Short`): `stop = high - offset`, only rising. A short exit is a buy
    /// stop (`direction = Long`): `stop = low + offset`, only falling. A
    /// fixed `stop_price` set at placement is the initial floor/ceiling.
    fn update_trail_stop(&mut self, order: &mut PendingOrder, high: f64, low: f64) {
        if !order.is_trail() {
            return;
        }
        let offset = order.trail_offset.unwrap_or(0.0);
        if offset <= 0.0 {
            return;
        }
        if !order.trail_active {
            match order.trail_activation {
                None => order.trail_active = true,
                Some(act) => match order.direction {
                    Direction::Short if high >= act => order.trail_active = true,
                    Direction::Long if low <= act => order.trail_active = true,
                    _ => return,
                },
            }
        }
        match order.direction {
            Direction::Short => {
                let candidate = high - offset;
                if order.stop_price.is_none_or(|s| candidate > s) {
                    order.stop_price = Some(candidate);
                }
            }
            Direction::Long => {
                let candidate = low + offset;
                if order.stop_price.is_none_or(|s| candidate < s) {
                    order.stop_price = Some(candidate);
                }
            }
            Direction::Flat => {}
        }
    }

    /// Fill price if the order triggers on this bar, else `None`.
    /// Market fills at the open; limit/stop fill at the level, or at the
    /// open when the bar gapped through (PYNE `_trigger_price`).
    fn trigger_fill(&self, order: &PendingOrder, open: f64, high: f64, low: f64) -> Option<f64> {
        match order.kind {
            OrderKind::Market => Some(open),
            OrderKind::Limit => {
                let limit = order.limit_price?;
                match order.direction {
                    Direction::Long => {
                        if low <= limit {
                            Some(if open < limit { open } else { limit })
                        } else {
                            None
                        }
                    }
                    Direction::Short => {
                        if high >= limit {
                            Some(if open > limit { open } else { limit })
                        } else {
                            None
                        }
                    }
                    Direction::Flat => None,
                }
            }
            OrderKind::Stop => {
                let stop = order.stop_price?;
                match order.direction {
                    Direction::Long => {
                        if high >= stop {
                            Some(if open > stop { open } else { stop })
                        } else {
                            None
                        }
                    }
                    Direction::Short => {
                        if low <= stop {
                            Some(if open < stop { open } else { stop })
                        } else {
                            None
                        }
                    }
                    Direction::Flat => None,
                }
            }
            OrderKind::StopLimit => {
                let stop = order.stop_price?;
                let limit = order.limit_price?;
                match order.direction {
                    Direction::Long => (high >= stop && low <= limit).then_some(limit),
                    Direction::Short => (low <= stop && high >= limit).then_some(limit),
                    Direction::Flat => None,
                }
            }
        }
    }

    fn fill_order(&mut self, order: PendingOrder, ctx: FillCtx) {
        if !order.qty.is_finite() || order.qty <= 0.0 {
            return; // invalid qty never fills (validated at placement too)
        }
        match order.direction {
            Direction::Long | Direction::Short => {
                if order.is_entry {
                    self.fill_entry(order, ctx);
                } else if order.is_raw {
                    self.fill_raw(order, ctx);
                } else {
                    let exit_id = match &order.exit_id {
                        Some(id) => id.clone(),
                        None => order.id.clone(),
                    };
                    self.close_position(
                        order.qty,
                        ctx,
                        &exit_id,
                        &order.comment,
                        order.from_entry.as_deref(),
                    );
                }
            }
            Direction::Flat => {}
        }
    }

    /// Raw `strategy.order` semantics (PYNE net order): cover an opposite
    /// position up to the filled qty, then open only the leftover. Same
    /// direction or flat behaves like an entry fill (VWAP merge / pyramid).
    fn fill_raw(&mut self, order: PendingOrder, ctx: FillCtx) {
        let want = order.direction;
        // A raw order that opens anything is gated as an entry; a pure cover
        // is not (PYNE checks the opening side at fill).
        let will_open = match self.direction {
            Direction::Flat => true,
            d => d == want || order.qty > self.position_size(),
        };
        if will_open && !self.risk_allows_entry(want, ctx.price) {
            return;
        }
        if self.direction != Direction::Flat && self.direction != want {
            let cover = order.qty.min(self.position_size());
            if cover > 0.0 {
                self.close_position(cover, ctx, &order.id, &order.comment, None);
            }
            let leftover = order.qty - cover;
            if leftover > 1e-12 {
                let mut rest = order;
                rest.qty = leftover;
                self.fill_entry(rest, ctx);
            }
        } else {
            self.fill_entry(order, ctx);
        }
    }

    /// Entry semantics: a fill against an opposite open position closes it
    /// entirely, then opens the full entry quantity in the new direction
    /// (reference Pine target-position). Same-direction fills merge into the
    /// open leg(s) — VWAP when pyramiding is off (PYNE's single-leg merge).
    fn fill_entry(&mut self, mut order: PendingOrder, ctx: FillCtx) {
        let want = order.direction;
        let price = ctx.price;
        // `strategy.risk.*` gates run before the order touches the book, so a
        // blocked reversal leaves the opposite position untouched (PYNE).
        if !self.risk_allows_entry(want, price) {
            return;
        }
        let qty = self.cap_entry_qty(order.qty, price);
        if !qty.is_finite() || qty <= 1e-12 {
            return;
        }
        order.qty = qty;
        let entry_comm = self.commission(qty, price);
        if self.direction != Direction::Flat && self.direction != want {
            let qty = self.position_size();
            self.close_position(qty, ctx, &order.id, &order.comment, None);
        }
        if self.direction == want && !self.legs.is_empty() {
            if self.pyramiding > 0 {
                if (self.legs.len() as i64) < self.pyramiding + 1 {
                    self.push_leg(order, price, ctx.bar_index, ctx.bar_time, entry_comm);
                }
                // at the pyramiding cap: the extra leg is dropped
                self.refresh_vwap();
                return;
            }
            // VWAP merge into the single leg (PYNE F2).
            let old_size: f64 = self.legs.iter().map(|l| l.size).sum();
            let old_val: f64 = self.legs.iter().map(|l| l.entry_price * l.size).sum();
            let old_comm: f64 = self.legs.iter().map(|l| l.commission).sum();
            let new_size = old_size + order.qty;
            self.entry_price_vwap = (old_val + price * order.qty) / new_size;
            if let Some(leg) = self.legs.first_mut() {
                leg.size = new_size;
                leg.entry_price = self.entry_price_vwap;
                leg.commission = old_comm + entry_comm;
            }
            self.note_position_size();
            return;
        }
        // Flat (or fresh after a reversal): open the leg.
        debug_assert!(self.legs.is_empty());
        self.direction = want;
        self.entry_price_vwap = price;
        self.push_leg(order, price, ctx.bar_index, ctx.bar_time, entry_comm);
    }

    fn push_leg(
        &mut self,
        order: PendingOrder,
        price: f64,
        bar_index: usize,
        bar_time: i64,
        commission: f64,
    ) {
        let entry_id = order.id;
        self.position_entry_name = Rc::clone(&entry_id);
        self.legs.push(OpenLeg {
            entry_id,
            entry_bar: bar_index,
            entry_time: bar_time,
            entry_price: price,
            direction: order.direction,
            size: order.qty,
            commission,
            entry_comment: order.comment,
            max_drawdown: 0.0,
            max_runup: 0.0,
        });
        self.note_position_size();
    }

    fn refresh_vwap(&mut self) {
        let total: f64 = self.legs.iter().map(|l| l.size).sum();
        if total > 0.0 {
            self.entry_price_vwap = self
                .legs
                .iter()
                .map(|l| l.entry_price * l.size)
                .sum::<f64>()
                / total;
        }
    }

    /// Close up to `qty` of the open position (FIFO). No-op while flat.
    /// `from_entry`, when set, restricts the reduction to legs whose
    /// `entry_id` matches; non-matching legs are left untouched.
    fn close_position(
        &mut self,
        qty: f64,
        ctx: FillCtx,
        exit_id: &Rc<str>,
        exit_comment: &Rc<str>,
        from_entry: Option<&str>,
    ) -> f64 {
        let price = ctx.price;
        let bar_index = ctx.bar_index;
        let bar_time = ctx.bar_time;
        if self.legs.is_empty() || qty <= 0.0 {
            return 0.0;
        }
        let total: f64 = match from_entry {
            Some(fe) => self
                .legs
                .iter()
                .filter(|l| l.entry_id.as_ref() == fe)
                .map(|l| l.size)
                .sum(),
            None => self.position_size(),
        };
        if total <= 0.0 {
            return 0.0;
        }
        let mut remaining = qty.min(total);
        let closed = remaining;
        let sign = self.direction.sign();
        let exit_comm_total = self.commission(closed, price);
        let mut new_legs = std::mem::take(&mut self.leg_scratch);
        new_legs.clear();
        let mut old_legs = std::mem::take(&mut self.legs);
        for leg in old_legs.drain(..) {
            if remaining <= 0.0 || from_entry.is_some_and(|fe| leg.entry_id.as_ref() != fe) {
                new_legs.push(leg);
                continue;
            }
            let take = leg.size.min(remaining);
            // PYNE pro-rates the leg's entry commission and this fill's exit
            // commission across the closed quantity; both reduce the profit.
            let entry_comm = if leg.size > 0.0 {
                leg.commission * (take / leg.size)
            } else {
                0.0
            };
            let exit_comm = if closed > 0.0 {
                exit_comm_total * (take / closed)
            } else {
                0.0
            };
            let gross = (price - leg.entry_price) * take * sign;
            let profit = gross - entry_comm - exit_comm;
            self.trades.push(StrategyTrade {
                entry_bar: leg.entry_bar,
                entry_time: leg.entry_time,
                entry_price: leg.entry_price,
                exit_bar: bar_index,
                exit_time: bar_time,
                exit_price: price,
                direction: leg.direction.as_str(),
                size: take,
                profit,
                entry_id: leg.entry_id.clone(),
                exit_id: exit_id.clone(),
                entry_comment: leg.entry_comment.clone(),
                exit_comment: exit_comment.clone(),
                commission: entry_comm + exit_comm,
                max_drawdown: leg.max_drawdown,
                max_runup: leg.max_runup,
            });
            self.net_profit += profit;
            if profit > 0.0 {
                self.gross_profit += profit;
                self.win_trades += 1;
            } else if profit < 0.0 {
                self.gross_loss += -profit;
                self.loss_trades += 1;
            } else {
                self.event_trades += 1;
            }
            // PYNE `note_closed_trade_day`: day P&L feeds the intraday-loss
            // and consecutive-loss-day gates; the day roll resets it.
            if self.last_trade_day.is_none() {
                self.last_trade_day = Some(day_bucket(bar_time));
            }
            self.day_pnl += profit;
            remaining -= take;
            let left = leg.size - take;
            if left > 1e-12 {
                new_legs.push(OpenLeg {
                    size: left,
                    commission: leg.commission - entry_comm,
                    ..leg
                });
            }
        }
        self.leg_scratch = std::mem::take(&mut old_legs);
        self.legs = new_legs;
        if self.legs.is_empty() {
            self.direction = Direction::Flat;
            self.entry_price_vwap = 0.0;
            self.position_entry_name = empty_rc_str();
        } else {
            self.refresh_vwap();
            // PYNE resets `position_entry_name` to the oldest surviving leg.
            self.position_entry_name = Rc::clone(&self.legs[0].entry_id);
        }
        closed
    }

    fn series_read(buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>) -> Value {
        Value::Series(Series::from_buf(std::rc::Rc::clone(buf)))
    }

    /// A series tagged with the `strategy.<collection>` provenance so
    /// `<collection>.<attr>(i)` dispatches to the trade-detail accessors
    /// while the value itself stays the numeric count.
    fn series_read_tagged(
        buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
        tag: &'static str,
    ) -> Value {
        Value::Series(Series::from_buf_tagged(std::rc::Rc::clone(buf), tag))
    }

    /// A tagged strategy collection plus an auxiliary per-bar property buffer
    /// (`strategy.opentrades.capital_held`).
    fn series_read_tagged_aux(
        buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
        tag: &'static str,
        aux: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    ) -> Value {
        Value::Series(Series::from_buf_tagged_aux(
            std::rc::Rc::clone(buf),
            tag,
            std::rc::Rc::clone(aux),
        ))
    }

    pub(crate) fn into_result(self) -> StrategyResult {
        let final_equity = self
            .equity_curve
            .last()
            .copied()
            .unwrap_or(self.initial_capital);
        let closed_trades = self.trades.len();
        StrategyResult {
            trades: self.trades,
            equity_curve: self.equity_curve,
            initial_capital: self.initial_capital,
            account_currency: self.account_currency,
            net_profit: self.net_profit,
            gross_profit: self.gross_profit,
            gross_loss: self.gross_loss,
            open_profit: self.last_open_profit,
            final_equity,
            closed_trades,
            open_trades: self.legs.len(),
            win_trades: self.win_trades,
            loss_trades: self.loss_trades,
            event_trades: self.event_trades,
            max_drawdown: self.max_drawdown,
            max_drawdown_percent: self.max_drawdown_percent,
            max_runup: self.max_runup,
            max_runup_percent: self.max_runup_percent,
            leverage: self.leverage,
            max_contracts_held_all: self.max_contracts_held_all,
            max_contracts_held_long: self.max_contracts_held_long,
            max_contracts_held_short: self.max_contracts_held_short,
        }
    }
}

/// UTC calendar-day id for a millisecond timestamp (PYNE `_day_bucket`; this
/// engine has no per-symbol `syminfo.timezone`, so the bucket is UTC —
/// documented divergence).
fn day_bucket(ts: i64) -> i64 {
    ts.div_euclid(86_400_000)
}

/// Round a price to the tick grid (PYNE `_round_tick`). `nearest` is half
/// away from zero; `up` ceils and `down` floors with a small epsilon so a
/// value already on the grid stays put.
fn round_tick(price: f64, mode: RoundMode) -> f64 {
    if !price.is_finite() || MINTICK <= 0.0 {
        return price;
    }
    let scaled = price / MINTICK;
    let r = match mode {
        RoundMode::Up => (scaled - 1e-9).ceil(),
        RoundMode::Down => (scaled + 1e-9).floor(),
        RoundMode::Nearest => {
            if scaled >= 0.0 {
                (scaled + 0.5).floor()
            } else {
                (scaled - 0.5).ceil()
            }
        }
    };
    r * MINTICK
}

#[derive(Clone, Copy)]
enum RoundMode {
    Nearest,
    Up,
    Down,
}

/// PYNE `_round_order_price`: round a resting order price outward (away from
/// the current mark) so a bracket triggers no later than the raw level.
fn round_order_price(price: f64, mark: f64) -> f64 {
    if !price.is_finite() {
        return price;
    }
    if price > mark {
        round_tick(price, RoundMode::Up)
    } else if price < mark {
        round_tick(price, RoundMode::Down)
    } else {
        round_tick(price, RoundMode::Nearest)
    }
}

#[inline(always)]
fn write_slot(buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>, slot: Slot, overwrite: bool) {
    let mut buf = buf.borrow_mut();
    if overwrite {
        if let Some(last) = buf.last_mut() {
            *last = slot;
            return;
        }
    }
    buf.push(slot);
}

/// OCA-cancel: drop every resting sibling of `group` (both the orders still
/// awaiting a trigger this bar and those already deferred to next bar).
fn cancel_oca(orders: &mut Vec<PendingOrder>, unfilled: &mut Vec<PendingOrder>, group: &str) {
    orders.retain(|o| o.oca.as_deref() != Some(group));
    unfilled.retain(|o| o.oca.as_deref() != Some(group));
}

/// OCA-reduce: subtract the filled qty from every sibling of `group`; a
/// sibling reduced to zero (or below) is dropped.
fn reduce_oca(
    orders: &mut Vec<PendingOrder>,
    unfilled: &mut Vec<PendingOrder>,
    group: &str,
    filled_qty: f64,
) {
    for o in orders.iter_mut().chain(unfilled.iter_mut()) {
        if o.oca.as_deref() == Some(group) {
            o.qty = (o.qty - filled_qty).max(0.0);
        }
    }
    let keep = |o: &PendingOrder| o.oca.as_deref() != Some(group) || o.qty > 1e-12;
    orders.retain(keep);
    unfilled.retain(keep);
}

// ────────────────────────────────────────────────── declaration handling

/// Apply the `strategy(...)` declaration kwargs to the run's strategy state.
/// Called on every bar (declarations re-execute); application is idempotent.
/// `initial_capital` fails closed (PYNE raises); `default_qty_value`,
/// `pyramiding`, commission and slippage soft-default on garbage (PYNE
/// behaviour). `leverage` wins over `margin_long`/`margin_short`; without
/// `leverage`, the wider margin derives it (`100 / margin`).
pub(crate) fn apply_declaration(
    state: &mut StrategyState,
    options: &[(String, Value)],
    span: Span,
) -> Result<(), EvalError> {
    let opt = |key: &str| options.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    if let Some(v) = opt("initial_capital") {
        let cap = parse_number(v)
            .ok_or_else(|| EvalError::at(span, "strategy: `initial_capital` must be a number"))?;
        if state.initial_capital != cap {
            state.decl_capital_dirty = true;
        }
        state.initial_capital = cap;
    }
    if let Some(v) = opt("currency") {
        state.account_currency = value_to_string(v);
    }
    if let Some(v) = opt("default_qty_type") {
        let raw = value_to_string(v).to_lowercase();
        let name = raw.trim().trim_start_matches("strategy.").to_string();
        let norm = match name.as_str() {
            "fixed" => Some("fixed"),
            "percent_of_equity" | "percent" | "percentage" => Some("percent_of_equity"),
            "cash" => Some("cash"),
            _ => None, // unknown: keep previous value (PYNE behaviour)
        };
        if let Some(n) = norm {
            state.default_qty_type = n.to_string();
        }
    }
    if let Some(v) = opt("default_qty_value") {
        if let Some(n) = parse_number(v) {
            state.default_qty_value = n;
        } // non-numeric: keep previous (PYNE soft default)
    }
    if let Some(v) = opt("pyramiding") {
        let p = match v {
            Value::Int(i) => *i,
            Value::Bool(b) => *b as i64,
            Value::Float(f) if f.is_finite() => *f as i64,
            Value::Float(_) => 0,
            Value::Str(s) => s.trim().parse::<f64>().ok().map(|f| f as i64).unwrap_or(0),
            Value::Na => 0,
            _ => 0,
        };
        state.pyramiding = p.max(0);
    }
    // `leverage` feeds `strategy.leverage`, `capital_held` and
    // `margin_liquidation_price`. `leverage` wins when declared; otherwise
    // `margin_long` / `margin_short` derive it (PYNE `_apply_strategy_declaration`).
    if let Some(v) = opt("leverage") {
        let lev = parse_number(v).unwrap_or(1.0);
        let lev = if !lev.is_finite() || lev < 1.0 {
            1.0
        } else {
            lev
        };
        state.leverage = lev;
        state.margin_long = 100.0 / lev;
        state.margin_short = 100.0 / lev;
    } else {
        let has_ml = opt("margin_long").is_some();
        if let Some(v) = opt("margin_long") {
            let ml = parse_number(v).unwrap_or(100.0);
            if ml.is_finite() && ml > 0.0 {
                state.margin_long = ml;
                state.leverage = (100.0 / ml).max(1.0);
            }
        }
        if let Some(v) = opt("margin_short") {
            let ms = parse_number(v).unwrap_or(100.0);
            if ms.is_finite() && ms > 0.0 {
                state.margin_short = ms;
                state.leverage = if has_ml {
                    (100.0 / state.margin_long.max(state.margin_short)).max(1.0)
                } else {
                    (100.0 / ms).max(1.0)
                };
            }
        }
    }
    // Commission / slippage are declaration constants; non-numeric values
    // soft-default (PYNE) instead of aborting the script.
    if let Some(v) = opt("commission_type") {
        let raw = value_to_string(v);
        let raw = raw.trim().to_ascii_lowercase();
        state.commission_type = raw
            .strip_prefix("strategy.commission.")
            .unwrap_or(&raw)
            .to_string();
    }
    if let Some(v) = opt("commission_value") {
        if let Some(n) = parse_number(v) {
            if n.is_finite() {
                state.commission_value = n;
            }
        }
    }
    if let Some(v) = opt("slippage") {
        state.slippage_ticks = parse_number(v).map(|f| f as i64).unwrap_or(0);
    }
    // `process_orders_on_close` is a soft boolean (PYNE leaves it unmodelled;
    // TradingView: market orders fill at the placement bar's close).
    if let Some(v) = opt("process_orders_on_close") {
        state.process_orders_on_close = soft_bool(v);
    }
    Ok(())
}

/// Soft boolean for declaration kwargs: booleans and numbers follow Pine
/// truthiness; a non-empty non-`"false"` string is true (PYNE's sanitizer
/// leaves unresolved identifiers as strings, which must not abort the run).
fn soft_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => f.is_finite() && *f != 0.0,
        Value::Na => false,
        Value::Str(s) => !matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "" | "false" | "0" | "na" | "nan" | "none"
        ),
        Value::Series(s) => soft_bool(&s.current_value()),
        _ => false,
    }
}

fn parse_number(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Str(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        Value::Series(s) => parse_number(&s.current_value()),
        _ => None,
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::Series(s) => value_to_string(&s.current_value()),
        Value::Str(s) => s.to_string(),
        Value::Color(s) => s.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        Value::Na => "na".to_string(),
        other => format!("{other:?}"),
    }
}

// ──────────────────────────────────────────────────────────── member reads

const SUPPORTED_MEMBERS: &str = "position_size, position_avg_price, equity, netprofit, netprofit_percent, openprofit, openprofit_percent, grossprofit, grossprofit_percent, grossloss, grossloss_percent, closedtrades, opentrades, opentrades.capital_held, wintrades, losstrades, eventrades, avg_trade, avg_trade_percent, avg_winning_trade, avg_winning_trade_percent, avg_losing_trade, avg_losing_trade_percent, max_drawdown, max_drawdown_percent, max_runup, max_runup_percent, max_contracts_held_all, max_contracts_held_long, max_contracts_held_short, margin_liquidation_price, leverage, position_entry_name, initial_capital, account_currency, risk, convert_to_account, convert_to_symbol, default_entry_qty";
const SUPPORTED_CALLS: &str = "entry, close, close_all, exit, order, cancel, cancel_all, convert_to_account, convert_to_symbol, default_entry_qty, closedtrades.<attr>(i), opentrades.<attr>(i), risk.<gate>(…)";

/// Function-member names accepted by [`member`] (built-ins plus collection
/// state). Shared with `member_known` and the equivalence test; the state
/// members are matched by [`member`] in its two inner matches.
pub(crate) const KNOWN: &[&str] = &[
    "entry",
    "close",
    "close_all",
    "exit",
    "order",
    "cancel",
    "cancel_all",
    "convert_to_account",
    "convert_to_symbol",
    "default_entry_qty",
    "risk",
    "position_size",
    "position_avg_price",
    "equity",
    "netprofit",
    "netprofit_percent",
    "openprofit",
    "openprofit_percent",
    "grossprofit",
    "grossprofit_percent",
    "grossloss",
    "grossloss_percent",
    "closedtrades",
    "opentrades",
    "wintrades",
    "losstrades",
    "eventrades",
    "avg_trade",
    "avg_trade_percent",
    "avg_winning_trade",
    "avg_winning_trade_percent",
    "avg_losing_trade",
    "avg_losing_trade_percent",
    "max_drawdown",
    "max_drawdown_percent",
    "max_runup",
    "max_runup_percent",
    "max_contracts_held_all",
    "max_contracts_held_long",
    "max_contracts_held_short",
    "margin_liquidation_price",
    "leverage",
    "position_entry_name",
    "initial_capital",
    "account_currency",
];

/// Member probe for the PYNE qualified-path rule (`strategy.<attr>` known to
/// the built-in namespace, regardless of any local shadowing). Consults the
/// same tables as the resolver: [`KNOWN`] plus the declaration-sentinel table
/// in `builtins` that `declaration_constant` falls back to. Allocates nothing.
pub(crate) fn member_known(attr: &str) -> bool {
    KNOWN.contains(&attr) || super::builtins::STRATEGY_DECL_MEMBERS.contains(&attr)
}

/// Resolve `strategy.<attr>`. Function members come back as `Value::Builtin`
/// (the call path dispatches on the tag); state reads come back as per-bar
/// `Series` (numeric) or scalar constants (`initial_capital`/`account_currency`).
pub(crate) fn member(env: &Env, attr: &str, span: Span) -> Result<Value, EvalError> {
    match attr {
        "entry" => return Ok(Value::Builtin("strategy.entry")),
        "close" => return Ok(Value::Builtin("strategy.close")),
        "close_all" => return Ok(Value::Builtin("strategy.close_all")),
        "exit" => return Ok(Value::Builtin("strategy.exit")),
        "order" => return Ok(Value::Builtin("strategy.order")),
        "cancel" => return Ok(Value::Builtin("strategy.cancel")),
        "cancel_all" => return Ok(Value::Builtin("strategy.cancel_all")),
        "convert_to_account" => return Ok(Value::Builtin("strategy.convert_to_account")),
        "convert_to_symbol" => return Ok(Value::Builtin("strategy.convert_to_symbol")),
        "default_entry_qty" => return Ok(Value::Builtin("strategy.default_entry_qty")),
        // Nested call namespace; its members resolve through
        // `nested_member` (both engines route namespace lookups there).
        "risk" => return Ok(Value::Namespace("strategy.risk")),
        _ => {}
    }
    let Some(sess) = env.session_rc() else {
        // Single-shot evaluation outside a bar loop: scalar defaults.
        return scalar_default(attr, span);
    };
    let st = &sess.borrow().strategy;
    match attr {
        "position_size" => Ok(StrategyState::series_read(&st.buf_position_size)),
        "position_avg_price" => Ok(StrategyState::series_read(&st.buf_avg_price)),
        "equity" => Ok(StrategyState::series_read(&st.buf_equity)),
        "netprofit" => Ok(StrategyState::series_read(&st.buf_netprofit)),
        "openprofit" => Ok(StrategyState::series_read(&st.buf_openprofit)),
        // Tagged so `.entry_price(i)` etc. dispatch on the collection without
        // shadowing the numeric count (see `trade_detail_tag`).
        "closedtrades" => Ok(StrategyState::series_read_tagged(
            &st.buf_closedtrades,
            "closedtrades",
        )),
        "opentrades" => Ok(StrategyState::series_read_tagged_aux(
            &st.buf_opentrades,
            "opentrades",
            &st.buf_capital_held,
        )),
        "wintrades" => Ok(StrategyState::series_read(&st.buf_wintrades)),
        "losstrades" => Ok(StrategyState::series_read(&st.buf_losstrades)),
        "eventrades" => Ok(StrategyState::series_read(&st.buf_eventrades)),
        "netprofit_percent" => Ok(StrategyState::series_read(&st.buf_netprofit_pct)),
        "openprofit_percent" => Ok(StrategyState::series_read(&st.buf_openprofit_pct)),
        "grossprofit" => Ok(StrategyState::series_read(&st.buf_grossprofit)),
        "grossprofit_percent" => Ok(StrategyState::series_read(&st.buf_grossprofit_pct)),
        "grossloss" => Ok(StrategyState::series_read(&st.buf_grossloss)),
        "grossloss_percent" => Ok(StrategyState::series_read(&st.buf_grossloss_pct)),
        "avg_trade" => Ok(StrategyState::series_read(&st.buf_avg_trade)),
        "avg_trade_percent" => Ok(StrategyState::series_read(&st.buf_avg_trade_pct)),
        "avg_winning_trade" => Ok(StrategyState::series_read(&st.buf_avg_winning)),
        "avg_winning_trade_percent" => Ok(StrategyState::series_read(&st.buf_avg_winning_pct)),
        "avg_losing_trade" => Ok(StrategyState::series_read(&st.buf_avg_losing)),
        "avg_losing_trade_percent" => Ok(StrategyState::series_read(&st.buf_avg_losing_pct)),
        "max_drawdown" => Ok(StrategyState::series_read(&st.buf_max_drawdown)),
        "max_drawdown_percent" => Ok(StrategyState::series_read(&st.buf_max_drawdown_pct)),
        "max_runup" => Ok(StrategyState::series_read(&st.buf_max_runup)),
        "max_runup_percent" => Ok(StrategyState::series_read(&st.buf_max_runup_pct)),
        "max_contracts_held_all" => Ok(StrategyState::series_read(&st.buf_max_contracts_all)),
        "max_contracts_held_long" => Ok(StrategyState::series_read(&st.buf_max_contracts_long)),
        "max_contracts_held_short" => Ok(StrategyState::series_read(&st.buf_max_contracts_short)),
        "margin_liquidation_price" => Ok(StrategyState::series_read(&st.buf_liquidation)),
        "leverage" => Ok(Value::Float(if st.leverage > 0.0 {
            st.leverage
        } else {
            1.0
        })),
        "position_entry_name" => Ok(Value::Str(Rc::clone(&st.position_entry_name))),
        "initial_capital" => Ok(Value::Float(st.initial_capital)),
        "account_currency" => Ok(Value::Str(std::rc::Rc::from(st.account_currency.clone()))),
        _ => declaration_constant(attr, span),
    }
}

fn scalar_default(attr: &str, span: Span) -> Result<Value, EvalError> {
    match attr {
        "position_size"
        | "netprofit"
        | "netprofit_percent"
        | "openprofit"
        | "openprofit_percent"
        | "equity"
        | "grossprofit"
        | "grossprofit_percent"
        | "grossloss"
        | "grossloss_percent"
        | "avg_trade"
        | "avg_trade_percent"
        | "avg_winning_trade"
        | "avg_winning_trade_percent"
        | "avg_losing_trade"
        | "avg_losing_trade_percent"
        | "max_drawdown"
        | "max_drawdown_percent"
        | "max_runup"
        | "max_runup_percent"
        | "max_contracts_held_all"
        | "max_contracts_held_long"
        | "max_contracts_held_short"
        | "leverage" => Ok(Value::Float(if attr == "leverage" { 1.0 } else { 0.0 })),
        "position_avg_price" | "margin_liquidation_price" => Ok(Value::Na),
        "closedtrades" | "opentrades" | "wintrades" | "losstrades" | "eventrades" => {
            Ok(Value::Int(0))
        }
        "position_entry_name" => Ok(Value::Str(empty_rc_str())),
        "initial_capital" => Ok(Value::Float(1_000_000.0)),
        "account_currency" => Ok(Value::Str(super::builtins::intern_const("USD"))),
        _ => declaration_constant(attr, span),
    }
}

// ──────────────────────────────────────────────── nested namespace members

/// Resolve `strategy.<inner>.<attr>` for the nested call namespaces.
///
/// `strategy.closedtrades.*` / `strategy.opentrades.*` never reach here: the
/// trade collections stay numeric series and their members dispatch through
/// the tagged-series hook ([`trade_detail_tag`]) so `strategy.closedtrades`
/// keeps working as the count. `strategy.risk.*` resolves here in both
/// engines (the VM routes namespace members through
/// `eval::namespace_member`).
pub(crate) fn nested_member(
    inner: &str,
    attr: &str,
    span: Span,
) -> Option<Result<Value, EvalError>> {
    match inner {
        "risk" => Some(risk_member(attr, span)),
        _ => None,
    }
}

/// `strategy.risk.<gate>` member names. Shared with the membership probe and
/// the equivalence test.
pub(crate) const RISK_MEMBERS: &[&str] = &[
    "allow_entry_in",
    "max_cons_loss_days",
    "max_drawdown",
    "max_intraday_filled_orders",
    "max_intraday_loss",
    "max_position_size",
];

/// `strategy.risk.<gate>` function handles.
fn risk_member(attr: &str, span: Span) -> Result<Value, EvalError> {
    if !RISK_MEMBERS.contains(&attr) {
        return Err(EvalError::at(
            span,
            format!(
                "unknown member `strategy.risk.{attr}` (supported: {})",
                RISK_MEMBERS.join(", ")
            ),
        ));
    }
    let tag = match attr {
        "allow_entry_in" => "strategy.risk.allow_entry_in",
        "max_cons_loss_days" => "strategy.risk.max_cons_loss_days",
        "max_drawdown" => "strategy.risk.max_drawdown",
        "max_intraday_filled_orders" => "strategy.risk.max_intraday_filled_orders",
        "max_intraday_loss" => "strategy.risk.max_intraday_loss",
        "max_position_size" => "strategy.risk.max_position_size",
        _ => unreachable!("RISK_MEMBERS and risk_member are out of sync: {attr}"),
    };
    Ok(Value::Builtin(tag))
}

/// Tagged-series hook: the trade-detail accessor a
/// `strategy.closedtrades` / `strategy.opentrades` series exposes. Returns the
/// callable builtin tag (`None` for a non-trade member). `first_index` is a
/// plain property handled next to this in `methods.rs`.
pub(crate) fn trade_detail_tag(collection: &str, attr: &str) -> Option<&'static str> {
    Some(match (collection, attr) {
        ("closedtrades", "entry_bar_index") => "strategy.closedtrades.entry_bar_index",
        ("closedtrades", "entry_time") => "strategy.closedtrades.entry_time",
        ("closedtrades", "entry_price") => "strategy.closedtrades.entry_price",
        ("closedtrades", "entry_id") => "strategy.closedtrades.entry_id",
        ("closedtrades", "entry_comment") => "strategy.closedtrades.entry_comment",
        ("closedtrades", "exit_bar_index") => "strategy.closedtrades.exit_bar_index",
        ("closedtrades", "exit_time") => "strategy.closedtrades.exit_time",
        ("closedtrades", "exit_price") => "strategy.closedtrades.exit_price",
        ("closedtrades", "exit_id") => "strategy.closedtrades.exit_id",
        ("closedtrades", "exit_comment") => "strategy.closedtrades.exit_comment",
        ("closedtrades", "profit") => "strategy.closedtrades.profit",
        ("closedtrades", "size") => "strategy.closedtrades.size",
        ("closedtrades", "commission") => "strategy.closedtrades.commission",
        ("closedtrades", "max_drawdown") => "strategy.closedtrades.max_drawdown",
        ("closedtrades", "max_runup") => "strategy.closedtrades.max_runup",
        ("opentrades", "entry_bar_index") => "strategy.opentrades.entry_bar_index",
        ("opentrades", "entry_time") => "strategy.opentrades.entry_time",
        ("opentrades", "entry_price") => "strategy.opentrades.entry_price",
        ("opentrades", "entry_id") => "strategy.opentrades.entry_id",
        ("opentrades", "entry_comment") => "strategy.opentrades.entry_comment",
        ("opentrades", "profit") => "strategy.opentrades.profit",
        ("opentrades", "size") => "strategy.opentrades.size",
        ("opentrades", "commission") => "strategy.opentrades.commission",
        ("opentrades", "max_drawdown") => "strategy.opentrades.max_drawdown",
        ("opentrades", "max_runup") => "strategy.opentrades.max_runup",
        _ => return None,
    })
}

/// Declaration-time constants (`strategy.long`, `strategy.percent_of_equity`,
/// `strategy.oca`, …) live in `builtins::namespace_member`; anything that is
/// not a runtime read, a call, or one of those constants is a hard error
/// listing the full supported set.
fn declaration_constant(attr: &str, span: Span) -> Result<Value, EvalError> {
    match super::builtins::namespace_member("strategy", attr, span) {
        Ok(v) => Ok(v),
        Err(_) => Err(unknown_member(attr, span)),
    }
}

fn unknown_member(attr: &str, span: Span) -> EvalError {
    EvalError::at(
        span,
        format!(
            "unknown member `strategy.{attr}` (supported: {SUPPORTED_MEMBERS}; calls: {SUPPORTED_CALLS})"
        ),
    )
}

// ──────────────────────────────────────────────────────────── call handling

/// `strategy.entry` / `strategy.close` / `strategy.close_all` /
/// `strategy.exit` / `strategy.order` / `strategy.cancel` /
/// `strategy.cancel_all`. Returns `na` (Pine void). The caller has already
/// resolved the tag; named arguments are supported (the Pine-idiomatic form).
pub(crate) fn call(
    tag: &str,
    args: &[Value],
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let sess = env
        .session_rc()
        .ok_or_else(|| EvalError::at(span, "strategy calls require a bar loop (eval_bars*)"))?;
    let bar_index = env.bar_index();
    let mark = current_mark(env);
    let mut sess = sess.borrow_mut();
    let st = &mut sess.strategy;
    match tag {
        "strategy.entry" => {
            check_named(
                &named,
                &[
                    "id",
                    "direction",
                    "qty",
                    "limit",
                    "stop",
                    "comment",
                    "qty_percent",
                ],
                span,
            )?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let id = string_arg(args, &named, 0, "id", "entry");
            let direction = entry_direction(args, &named, span)?;
            // Entry order levels (PYNE `_handle_strategy_entry`): positional
            // id, direction, qty, limit, stop, … or named kwargs.
            let limit = arg_or_named(args, &named, 3, "limit").and_then(opt_price_value);
            let stop = arg_or_named(args, &named, 4, "stop").and_then(opt_price_value);
            let kind = match (limit, stop) {
                (Some(_), Some(_)) => OrderKind::StopLimit,
                (None, Some(_)) => OrderKind::Stop,
                (Some(_), None) => OrderKind::Limit,
                (None, None) => OrderKind::Market,
            };
            // PYNE sizes a pending entry's default qty off the limit price
            // when present, else the mark.
            let px_hint = limit.unwrap_or(mark);
            // Market entries placed while positioned in the same direction
            // are dropped at placement unless pyramiding allows more legs.
            // Pending limit/stop entries are always enqueued (PYNE defers the
            // pyramiding decision to the fill).
            if kind == OrderKind::Market {
                let in_same = st.direction == direction && !st.legs.is_empty();
                if in_same && !(st.pyramiding > 0 && (st.legs.len() as i64) < st.pyramiding + 1) {
                    return Ok(Value::Na);
                }
            }
            // `qty_percent` (project extension; PYNE has no entry percent)
            // wins over `qty`: size = equity * pct/100 * leverage / price.
            let raw_pct = named
                .iter()
                .find(|(k, _)| k == "qty_percent")
                .map(|(_, v)| v);
            let qty = match raw_pct.and_then(opt_price_value) {
                Some(pct) => match entry_qty_percent(st, pct, px_hint) {
                    Some(q) => q,
                    None => return Ok(Value::Na),
                },
                None => match entry_qty(st, args, &named, span, px_hint)? {
                    Some(q) => q,
                    None => return Ok(Value::Na), // unresolvable default — no order
                },
            };
            let comment = opt_string(&named, "comment", span)?;
            // PYNE's pending book is keyed by id: re-placing an entry replaces
            // its resting order instead of stacking duplicates.
            st.pending.retain(|o| o.id.as_ref() != id.as_ref());
            st.pending.push(PendingOrder {
                id,
                exit_id: None,
                direction,
                is_entry: true,
                is_raw: false,
                oca_reduce: false,
                kind,
                limit_price: limit,
                stop_price: stop,
                oca: None,
                from_entry: None,
                trail_offset: None,
                trail_activation: None,
                trail_active: false,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.close" => {
            check_named(&named, &["id", "qty", "comment"], span)?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let id = string_arg(args, &named, 0, "id", "close");
            let qty = close_qty(args, &named, span)?;
            let comment = opt_string(&named, "comment", span)?;
            if st.legs.is_empty() {
                return Ok(Value::Na); // flat: nothing to close (PYNE no-op)
            }
            let side = st.direction.opposite();
            let qty = qty.unwrap_or_else(|| st.position_size());
            st.pending.push(PendingOrder {
                id,
                exit_id: None,
                direction: side,
                is_entry: false,
                is_raw: false,
                oca_reduce: false,
                kind: OrderKind::Market,
                limit_price: None,
                stop_price: None,
                oca: None,
                from_entry: None,
                trail_offset: None,
                trail_activation: None,
                trail_active: false,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.close_all" => {
            check_named(&named, &["comment"], span)?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let comment = opt_string(&named, "comment", span)?;
            if st.legs.is_empty() {
                return Ok(Value::Na);
            }
            let side = st.direction.opposite();
            let qty = st.position_size();
            st.pending.push(PendingOrder {
                id: Rc::from("close_all"),
                exit_id: None,
                direction: side,
                is_entry: false,
                is_raw: false,
                oca_reduce: false,
                kind: OrderKind::Market,
                limit_price: None,
                stop_price: None,
                oca: None,
                from_entry: None,
                trail_offset: None,
                trail_activation: None,
                trail_active: false,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.order" => {
            check_named(
                &named,
                &[
                    "id",
                    "direction",
                    "qty",
                    "limit",
                    "stop",
                    "oca_name",
                    "oca_type",
                    "comment",
                    "disable_alert",
                ],
                span,
            )?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let id = string_arg(args, &named, 0, "id", "order");
            let Some(direction) = order_direction(args, &named) else {
                // PYNE emits `invalid_direction` and places no order.
                return Ok(Value::Na);
            };
            let Some(qty) = order_qty(st, arg_or_named(args, &named, 2, "qty"), mark) else {
                // PYNE `invalid_qty`, or an unresolvable default: no order.
                return Ok(Value::Na);
            };
            let limit = arg_or_named(args, &named, 3, "limit").and_then(opt_price_value);
            let stop = arg_or_named(args, &named, 4, "stop").and_then(opt_price_value);
            let kind = match (limit, stop) {
                (Some(_), Some(_)) => OrderKind::StopLimit,
                (None, Some(_)) => OrderKind::Stop,
                (Some(_), None) => OrderKind::Limit,
                (None, None) => OrderKind::Market,
            };
            // OCA only acts when both a name and a cancel/reduce type are
            // present; `strategy.oca.none` (the PYNE default) is inert.
            let (oca, oca_reduce) = match (
                opt_name_arg(arg_or_named(args, &named, 5, "oca_name")),
                oca_type_arg(arg_or_named(args, &named, 6, "oca_type")),
            ) {
                (Some(name), Some(reduce)) => (Some(name), reduce),
                _ => (None, false),
            };
            let comment = opt_comment(
                named
                    .iter()
                    .find(|(k, _)| k == "comment")
                    .map(|(_, v)| v)
                    .or_else(|| args.get(7)),
            );
            // PYNE's pending book is keyed by id: a same-id order replaces
            // the resting one.
            st.pending.retain(|o| o.id.as_ref() != id.as_ref());
            st.pending.push(PendingOrder {
                id,
                exit_id: None,
                direction,
                is_entry: false,
                is_raw: true,
                kind,
                limit_price: limit,
                stop_price: stop,
                oca,
                oca_reduce,
                from_entry: None,
                trail_offset: None,
                trail_activation: None,
                trail_active: false,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.cancel" => {
            check_named(&named, &["id"], span)?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let id = string_arg(args, &named, 0, "id", "");
            // Exact-id cancel (PYNE keyed book): unknown ids are a no-op.
            st.pending.retain(|o| o.id.as_ref() != id.as_ref());
            Ok(Value::Na)
        }
        "strategy.cancel_all" => {
            check_named(&named, &[], span)?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            st.pending.clear();
            Ok(Value::Na)
        }
        "strategy.exit" => {
            check_named(
                &named,
                &[
                    "id",
                    "from_entry",
                    "qty",
                    "qty_percent",
                    "profit",
                    "limit",
                    "loss",
                    "stop",
                    "comment",
                    "comment_profit",
                    "comment_loss",
                    "alert_profit",
                    "alert_loss",
                    "trail_price",
                    "trail_points",
                    "trail_offset",
                    "oca_name",
                    "alert_message",
                ],
                span,
            )?;
            if !when_allows(&named) {
                return Ok(Value::Na);
            }
            let named_get =
                |key: &str| named.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
            let base = string_arg(args, &named, 0, "id", "exit");
            // from_entry: `na` / empty string → None.
            let raw_from = named_get("from_entry").or_else(|| args.get(1).cloned());
            let from_entry: Option<Rc<str>> = match raw_from {
                None | Some(Value::Na) => None,
                Some(Value::Str(s)) => {
                    let t = s.trim();
                    if t.is_empty() {
                        None
                    } else {
                        Some(Rc::from(t))
                    }
                }
                Some(other) => {
                    let t = value_to_string(&other);
                    let t = t.trim();
                    if t.is_empty() || t.eq_ignore_ascii_case("na") {
                        None
                    } else {
                        Some(Rc::from(t))
                    }
                }
            };
            // Positional Pine order: id, from_entry, qty, qty_percent,
            // profit, limit, loss, stop (PYNE interpret rules).
            let has_named_level = named.iter().any(|(k, _)| {
                matches!(
                    k.as_str(),
                    "limit"
                        | "stop"
                        | "profit"
                        | "loss"
                        | "trail_price"
                        | "trail_points"
                        | "trail_offset"
                )
            });
            let raw_pct = named_get("qty_percent").or_else(|| {
                if args.len() > 3 && (has_named_level || args.len() == 4 || args.len() > 5) {
                    Some(args[3].clone())
                } else {
                    None
                }
            });
            let full_positional = args.len() > 5 || (raw_pct.is_some() && args.len() > 4);
            let raw_limit = named_get("limit").or_else(|| {
                if args.len() > 5 {
                    Some(args[5].clone())
                } else if args.len() > 3 && raw_pct.is_none() {
                    Some(args[3].clone())
                } else {
                    None
                }
            });
            let raw_stop = named_get("stop").or_else(|| {
                if args.len() > 7 {
                    Some(args[7].clone())
                } else if args.len() > 4 && raw_pct.is_none() && !full_positional {
                    Some(args[4].clone())
                } else {
                    None
                }
            });
            let raw_profit = named_get("profit").or_else(|| {
                if full_positional && args.len() > 4 {
                    Some(args[4].clone())
                } else {
                    None
                }
            });
            let raw_loss = named_get("loss").or_else(|| {
                if args.len() > 6 {
                    Some(args[6].clone())
                } else {
                    None
                }
            });
            let raw_qty = named_get("qty").or_else(|| args.get(2).cloned());
            // Full Pine positional tail: trail_price, trail_points,
            // trail_offset at indices 8–10 (PYNE `_resolve_trail_params`).
            let raw_trail_price = named_get("trail_price").or_else(|| args.get(8).cloned());
            let raw_trail_points = named_get("trail_points").or_else(|| args.get(9).cloned());
            let raw_trail_offset = named_get("trail_offset").or_else(|| args.get(10).cloned());

            // Target size: the `from_entry` legs, or the whole position.
            let mut entry_avg = if st.legs.is_empty() {
                0.0
            } else {
                st.entry_price_vwap
            };
            let target = match &from_entry {
                Some(fe) => {
                    let mut size = 0.0;
                    let mut val = 0.0;
                    for leg in &st.legs {
                        if &leg.entry_id == fe {
                            size += leg.size;
                            val += leg.entry_price * leg.size;
                        }
                    }
                    if size > 0.0 {
                        entry_avg = val / size;
                    }
                    size
                }
                None => st.position_size(),
            };
            // Validate qty even when flat (PYNE resolves qty first, then
            // drops the order when flat / sized to zero).
            let Some(qty) = resolve_exit_qty(&raw_qty, raw_pct.as_ref(), target.max(0.0), span)?
            else {
                return Ok(Value::Na); // qty_percent <= 0 — soft no-op
            };
            if qty <= 0.0 || target <= 0.0 {
                // Flat, or `from_entry` matched nothing — PYNE soft no-op.
                return Ok(Value::Na);
            }
            // Tick levels are taken from the relevant entry average; absolute
            // prices win over tick-derived ones (PYNE `_merge_exit_bracket_prices`).
            let is_long = st.direction == Direction::Long;
            let abs_limit = raw_limit.as_ref().and_then(opt_price_value);
            let abs_stop = raw_stop.as_ref().and_then(opt_price_value);
            let profit_ticks = raw_profit
                .as_ref()
                .and_then(opt_price_value)
                .filter(|t| *t > 0.0);
            let loss_ticks = raw_loss
                .as_ref()
                .and_then(opt_price_value)
                .filter(|t| *t > 0.0);
            let limit_px = abs_limit.or_else(|| {
                profit_ticks.map(|t| {
                    if is_long {
                        entry_avg + t * MINTICK
                    } else {
                        entry_avg - t * MINTICK
                    }
                })
            });
            let stop_px = abs_stop.or_else(|| {
                loss_ticks.map(|t| {
                    if is_long {
                        entry_avg - t * MINTICK
                    } else {
                        entry_avg + t * MINTICK
                    }
                })
            });
            // Trailing stop: `trail_points` wins over `trail_offset` when both
            // are positive; `trail_price` is the optional activation level.
            let (trail_activation, trail_offset_px) = resolve_trail_params(
                raw_trail_price.as_ref().and_then(opt_price_value),
                raw_trail_points.as_ref().and_then(opt_price_value),
                raw_trail_offset.as_ref().and_then(opt_price_value),
            );
            let has_trail = trail_offset_px.is_some();
            // PYNE quotes resting bracket prices on the tick grid, rounded
            // outward from the mark.
            let limit_px = limit_px.map(|p| round_order_price(p, mark));
            let stop_px = stop_px.map(|p| round_order_price(p, mark));
            let comment = opt_string(&named, "comment", span)?;
            // Per-leg comments: the limit leg is the profit order, the
            // stop/trail leg the loss order; `comment` is the fallback.
            let comment_profit = opt_string_or(&named, "comment_profit", &comment, span)?;
            let comment_loss = opt_string_or(&named, "comment_loss", &comment, span)?;
            // Alert messages are validated like comments but not delivered:
            // this engine has no order-fill alert channel (documented).
            for key in ["alert_profit", "alert_loss", "alert_message"] {
                let _ = opt_string(&named, key, span)?;
            }
            // `oca_name` lets an exit bracket join a group shared with raw
            // `strategy.order` calls. Without it the bracket keeps PYNE's
            // default group (the exit id).
            let oca_name = opt_name_arg(
                named_get("oca_name")
                    .or_else(|| args.get(11).cloned())
                    .as_ref(),
            );
            let bracket_group = oca_name.clone().unwrap_or_else(|| base.clone());
            let single_group = oca_name.clone();
            let side = st.direction.opposite();
            // One exit order per id: drop any resting legs of this exit.
            st.pending
                .retain(|o| o.exit_id.as_deref() != Some(base.as_ref()));
            let mk = |id: Rc<str>,
                      kind: OrderKind,
                      limit_price: Option<f64>,
                      stop_price: Option<f64>,
                      oca: Option<Rc<str>>,
                      trail: Option<(f64, Option<f64>)>,
                      comment: Rc<str>| PendingOrder {
                id,
                exit_id: Some(base.clone()),
                direction: side,
                is_entry: false,
                is_raw: false,
                oca_reduce: false,
                kind,
                limit_price,
                stop_price,
                oca,
                from_entry: from_entry.clone(),
                trail_offset: trail.map(|(o, _)| o),
                trail_activation: trail.and_then(|(_, a)| a),
                trail_active: trail.is_none_or(|(_, a)| a.is_none()),
                qty,
                comment,
                placed_bar: bar_index,
            };
            let trail = trail_offset_px.map(|o| (o, trail_activation));
            if let Some(l) = limit_px {
                if stop_px.is_some() || has_trail {
                    // Two-leg bracket: limit first (it wins same-bar ties),
                    // both legs share the OCA-cancel group (the explicit
                    // `oca_name`, else `base`). A trail replaces the fixed
                    // stop when no `stop` is set.
                    let stop_id = if stop_px.is_some() {
                        Rc::from(format!("{base}:stop"))
                    } else {
                        Rc::from(format!("{base}:trail"))
                    };
                    st.pending.push(mk(
                        Rc::from(format!("{base}:limit")),
                        OrderKind::Limit,
                        Some(l),
                        None,
                        Some(bracket_group.clone()),
                        None,
                        comment_profit.clone(),
                    ));
                    st.pending.push(mk(
                        stop_id,
                        OrderKind::Stop,
                        None,
                        stop_px,
                        Some(bracket_group.clone()),
                        trail,
                        comment_loss.clone(),
                    ));
                } else {
                    st.pending.push(mk(
                        base.clone(),
                        OrderKind::Limit,
                        Some(l),
                        None,
                        single_group.clone(),
                        None,
                        comment_profit.clone(),
                    ));
                }
            } else if has_trail {
                // Trail-only (optionally with a fixed stop as initial floor).
                st.pending.push(mk(
                    base.clone(),
                    OrderKind::Stop,
                    None,
                    stop_px,
                    single_group.clone(),
                    trail,
                    comment_loss.clone(),
                ));
            } else if let Some(s) = stop_px {
                st.pending.push(mk(
                    base.clone(),
                    OrderKind::Stop,
                    None,
                    Some(s),
                    single_group.clone(),
                    None,
                    comment_loss.clone(),
                ));
            } else {
                st.pending.push(mk(
                    base.clone(),
                    OrderKind::Market,
                    None,
                    None,
                    single_group,
                    None,
                    comment.clone(),
                ));
            }
            Ok(Value::Na)
        }
        tag if tag.starts_with("strategy.closedtrades.") => {
            let attr = &tag["strategy.closedtrades.".len()..];
            check_named(&named, &[], span)?;
            Ok(closed_trade_read(&st.trades, attr, args))
        }
        tag if tag.starts_with("strategy.opentrades.") => {
            let attr = &tag["strategy.opentrades.".len()..];
            check_named(&named, &[], span)?;
            Ok(open_trade_read(&st.legs, attr, args, mark))
        }
        // ── unit conversion / default sizing ──
        "strategy.convert_to_account" | "strategy.convert_to_symbol" => {
            check_named(&named, &["value", "symbol", "timeframe"], span)?;
            // Documented conversion needs symbol/FX metadata this engine does
            // not model; PYNE's handlers are identity mocks too. Return the
            // numeric value unchanged (missing → PYNE's 1.0 default).
            let value = match arg_or_named(args, &named, 0, "value") {
                None => 1.0,
                Some(v) => match parse_number(v) {
                    Some(n) => n,
                    None => return Ok(Value::Na),
                },
            };
            Ok(Value::Float(value))
        }
        "strategy.default_entry_qty" => {
            check_named(&named, &["percent_equity"], span)?;
            let percent = match arg_or_named(args, &named, 0, "percent_equity") {
                None => 100.0,
                Some(v) => match parse_number(v) {
                    Some(n) => n,
                    None => return Ok(Value::Na),
                },
            };
            if !percent.is_finite() {
                return Ok(Value::Na);
            }
            let price = if mark.is_finite() && mark > 0.0 {
                mark
            } else {
                1.0
            };
            let lev = if st.leverage > 0.0 { st.leverage } else { 1.0 };
            // Documented behavior: the quantity for `percent_equity` of the
            // current equity at the current mark. `default_qty_type` /
            // `default_qty_value` do not apply (PYNE's mock ignores them too;
            // its fixed price ≈100 is the divergence).
            let equity = st.initial_capital + st.net_profit + st.open_profit(price);
            let qty = equity * (percent / 100.0) * lev / price;
            Ok(Value::Float(qty.max(0.0)))
        }
        "strategy.risk.allow_entry_in" => {
            check_named(&named, &["value"], span)?;
            let raw = arg_or_named(args, &named, 0, "value")
                .map(value_to_string)
                .unwrap_or_else(|| "all".to_string());
            let norm = raw.trim().trim_start_matches("strategy.").to_lowercase();
            st.risk_allow_entry_in = match norm.as_str() {
                "long" => AllowEntry::Long,
                "short" => AllowEntry::Short,
                _ => AllowEntry::All,
            };
            Ok(Value::Na)
        }
        "strategy.risk.max_position_size" => {
            check_named(&named, &["percent", "value"], span)?;
            let v = arg_or_named(args, &named, 0, "percent")
                .or_else(|| arg_or_named(args, &named, 0, "value"));
            if let Some(n) = v.and_then(parse_number) {
                if n.is_finite() && n > 0.0 {
                    st.risk_max_position_size_pct = Some(n);
                }
            }
            Ok(Value::Na)
        }
        "strategy.risk.max_drawdown" => {
            check_named(&named, &["value", "type"], span)?;
            let Some(value) = arg_or_named(args, &named, 0, "value").and_then(parse_number) else {
                return Ok(Value::Na);
            };
            if !value.is_finite() {
                return Ok(Value::Na);
            }
            let ty = arg_or_named(args, &named, 1, "type")
                .map(value_to_string)
                .unwrap_or_else(|| "absolute".to_string());
            let ty = ty.trim().trim_start_matches("strategy.").to_lowercase();
            if matches!(
                ty.as_str(),
                "percent" | "percentage" | "percent_of_equity" | "%"
            ) {
                st.risk_max_drawdown_pct = Some(value);
            } else {
                st.risk_max_drawdown = Some(value);
            }
            Ok(Value::Na)
        }
        "strategy.risk.max_intraday_loss" => {
            check_named(&named, &["value", "type"], span)?;
            let Some(value) = arg_or_named(args, &named, 0, "value").and_then(parse_number) else {
                return Ok(Value::Na);
            };
            if !value.is_finite() || value < 0.0 {
                return Ok(Value::Na);
            }
            let ty = arg_or_named(args, &named, 1, "type")
                .map(value_to_string)
                .unwrap_or_else(|| "percent".to_string());
            let ty = ty.trim().trim_start_matches("strategy.").to_lowercase();
            if ty == "cash" {
                st.risk_max_intraday_loss_cash = Some(value);
                st.risk_max_intraday_loss_pct = None;
            } else {
                st.risk_max_intraday_loss_pct = Some(value);
                st.risk_max_intraday_loss_cash = None;
            }
            Ok(Value::Na)
        }
        "strategy.risk.max_intraday_filled_orders" => {
            check_named(&named, &["max_orders", "value", "max"], span)?;
            let v = arg_or_named(args, &named, 0, "max_orders")
                .or_else(|| arg_or_named(args, &named, 0, "value"))
                .or_else(|| arg_or_named(args, &named, 0, "max"));
            if let Some(n) = v.and_then(parse_number) {
                let n = n as i64;
                if n >= 0 {
                    st.risk_max_intraday_filled_orders = Some(n);
                }
            }
            Ok(Value::Na)
        }
        "strategy.risk.max_cons_loss_days" => {
            check_named(&named, &["days"], span)?;
            if let Some(n) = arg_or_named(args, &named, 0, "days").and_then(parse_number) {
                let n = n as i64;
                if n >= 0 {
                    st.risk_max_cons_loss_days = Some(n);
                }
            }
            Ok(Value::Na)
        }
        other => Err(EvalError::at(
            span,
            format!("`{other}` is not implemented (supported: {SUPPORTED_CALLS})"),
        )),
    }
}

// ─────────────────────────────────────────────────────── trade detail reads

/// Trade index argument. `na` / non-numeric / negative → `None` (PYNE answers
/// the type's zero for an out-of-range index rather than erroring).
fn trade_index(args: &[Value]) -> Option<usize> {
    let n = parse_number(args.first()?)?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some(n as usize)
}

/// PYNE's out-of-range / missing answer for a closed-trade attribute: `0` for
/// bar indices and times, `""` for ids and comments, `0.0` for numbers.
fn trade_default(attr: &str) -> Value {
    match attr {
        "entry_bar_index" | "exit_bar_index" | "entry_time" | "exit_time" => Value::Int(0),
        "entry_id" | "exit_id" | "entry_comment" | "exit_comment" => Value::Str(empty_rc_str()),
        _ => Value::Float(0.0),
    }
}

fn closed_trade_read(trades: &[StrategyTrade], attr: &str, args: &[Value]) -> Value {
    let Some(t) = trade_index(args).and_then(|i| trades.get(i)) else {
        return trade_default(attr);
    };
    match attr {
        "entry_bar_index" => Value::Int(t.entry_bar as i64),
        "entry_time" => Value::Int(t.entry_time),
        "entry_price" => Value::Float(t.entry_price),
        "entry_id" => Value::Str(Rc::clone(&t.entry_id)),
        "entry_comment" => Value::Str(Rc::clone(&t.entry_comment)),
        "exit_bar_index" => Value::Int(t.exit_bar as i64),
        "exit_time" => Value::Int(t.exit_time),
        "exit_price" => Value::Float(t.exit_price),
        "exit_id" => Value::Str(Rc::clone(&t.exit_id)),
        "exit_comment" => Value::Str(Rc::clone(&t.exit_comment)),
        "profit" => Value::Float(t.profit),
        "size" => Value::Float(t.size),
        "commission" => Value::Float(t.commission),
        "max_drawdown" => Value::Float(t.max_drawdown),
        "max_runup" => Value::Float(t.max_runup),
        _ => Value::Float(0.0),
    }
}

fn open_trade_read(legs: &[OpenLeg], attr: &str, args: &[Value], mark: f64) -> Value {
    let Some(l) = trade_index(args).and_then(|i| legs.get(i)) else {
        return trade_default(attr);
    };
    match attr {
        "entry_bar_index" => Value::Int(l.entry_bar as i64),
        "entry_time" => Value::Int(l.entry_time),
        "entry_price" => Value::Float(l.entry_price),
        "entry_id" => Value::Str(Rc::clone(&l.entry_id)),
        "entry_comment" => Value::Str(Rc::clone(&l.entry_comment)),
        "profit" => {
            Value::Float((mark - l.entry_price) * l.size * l.direction.sign() - l.commission)
        }
        "size" => Value::Float(l.size),
        "commission" => Value::Float(l.commission),
        "max_drawdown" => Value::Float(l.max_drawdown),
        "max_runup" => Value::Float(l.max_runup),
        _ => Value::Float(0.0),
    }
}

/// Current mark price: the bar's close (PYNE `_mark_price`). Falls back to/// the open-leg VWAP, then 100.0, when close is unavailable/na.
fn current_mark(env: &Env) -> f64 {
    let close = env
        .get("close")
        .and_then(|v| match v {
            Value::Series(s) => {
                let c = s.current();
                if c.is_nan() {
                    None
                } else {
                    Some(c)
                }
            }
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        })
        .filter(|c| c.is_finite() && *c > 0.0);
    close.unwrap_or(100.0)
}

/// Positional/named string argument with a default. Non-string scalars are
/// stringified (PYNE `str()`); missing or `na` → `default`.
fn string_arg(
    args: &[Value],
    named: &[(String, Value)],
    pos: usize,
    key: &str,
    default: &'static str,
) -> Rc<str> {
    let named_v = named.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match named_v.or_else(|| args.get(pos)) {
        None | Some(Value::Na) => Rc::from(default),
        Some(Value::Str(s)) | Some(Value::Color(s)) => s.clone(),
        Some(other) => Rc::from(value_to_string(other)),
    }
}

fn empty_rc_str() -> Rc<str> {
    thread_local! {
        static EMPTY: Rc<str> = Rc::from("");
    }
    EMPTY.with(Rc::clone)
}

fn opt_string(named: &[(String, Value)], key: &str, span: Span) -> Result<Rc<str>, EvalError> {
    match named.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
        None | Some(Value::Na) => Ok(empty_rc_str()),
        Some(Value::Str(s)) | Some(Value::Color(s)) => Ok(s.clone()),
        Some(other) => Err(EvalError::at(
            span,
            format!("`{key}` must be a string, got {}", super::type_name(other)),
        )),
    }
}

/// Like [`opt_string`], but `na` / missing falls back to `fallback` instead
/// of the empty string (`comment_profit`/`comment_loss` inherit `comment`).
fn opt_string_or(
    named: &[(String, Value)],
    key: &str,
    fallback: &Rc<str>,
    span: Span,
) -> Result<Rc<str>, EvalError> {
    match named.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
        None | Some(Value::Na) => Ok(Rc::clone(fallback)),
        Some(Value::Str(s)) | Some(Value::Color(s)) => Ok(s.clone()),
        Some(other) => Err(EvalError::at(
            span,
            format!("`{key}` must be a string, got {}", super::type_name(other)),
        )),
    }
}

/// Named argument wins over the positional slot (PYNE call binding).
fn arg_or_named<'a>(
    args: &'a [Value],
    named: &'a [(String, Value)],
    pos: usize,
    key: &str,
) -> Option<&'a Value> {
    named
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .or_else(|| args.get(pos))
}

/// String-valued name (`id`, `oca_name`): `na` / empty → `None`, other
/// scalars stringify (PYNE `str()`).
fn opt_name_arg(v: Option<&Value>) -> Option<Rc<str>> {
    let raw = match v? {
        Value::Na => return None,
        Value::Str(s) | Value::Color(s) => s.clone(),
        other => Rc::from(value_to_string(other)),
    };
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") {
        None
    } else {
        Some(Rc::from(t))
    }
}

/// Normalize `oca_type`: `Some(true)` = reduce, `Some(false)` = cancel,
/// `None` = none/unknown (inert, PYNE).
fn oca_type_arg(v: Option<&Value>) -> Option<bool> {
    let s = value_to_string(v?);
    let t = s.trim().to_ascii_lowercase();
    let t = t.strip_prefix("strategy.").unwrap_or(&t);
    match t {
        "reduce" => Some(true),
        "cancel" => Some(false),
        _ => None,
    }
}

/// Free-form comment: missing / `na` → empty string, scalars stringify.
fn opt_comment(v: Option<&Value>) -> Rc<str> {
    match v {
        None | Some(Value::Na) => empty_rc_str(),
        Some(Value::Str(s)) | Some(Value::Color(s)) => s.clone(),
        Some(other) => Rc::from(value_to_string(other)),
    }
}

/// `strategy.order` qty: missing / `na` / `""`/`"nan"`/`"none"` resolves the
/// declaration default; a non-numeric, non-finite, or non-positive value is
/// `None` (PYNE `invalid_qty`, order dropped).
fn order_qty(st: &StrategyState, raw: Option<&Value>, mark: f64) -> Option<f64> {
    let Some(v) = raw else {
        return default_qty(st, mark);
    };
    match v {
        Value::Na => return default_qty(st, mark),
        Value::Str(s) => {
            let t = s.trim().to_ascii_lowercase();
            if matches!(t.as_str(), "" | "na" | "nan" | "none") {
                return default_qty(st, mark);
            }
        }
        _ => {}
    }
    match parse_number(v) {
        Some(q) if q.is_finite() && q > 0.0 => Some(q.abs()),
        _ => None,
    }
}

/// `strategy.order` direction: same normalization as `strategy.entry`, but
/// an unrecognized value is `None` (PYNE `invalid_direction`, order dropped).
fn order_direction(args: &[Value], named: &[(String, Value)]) -> Option<Direction> {
    parse_direction(arg_or_named(args, named, 1, "direction")?)
}

fn parse_direction(raw: &Value) -> Option<Direction> {
    match raw {
        Value::Series(s) => parse_direction(&s.current_value()),
        Value::Str(s) => {
            let t = s.trim();
            let t = match t.get(..9) {
                Some(p) if p.eq_ignore_ascii_case("strategy.") => &t[9..],
                _ => t,
            };
            if t.eq_ignore_ascii_case("long") || t.eq_ignore_ascii_case("buy") || t == "1" {
                Some(Direction::Long)
            } else if t.eq_ignore_ascii_case("short") || t.eq_ignore_ascii_case("sell") || t == "-1"
            {
                Some(Direction::Short)
            } else {
                None
            }
        }
        Value::Int(1) => Some(Direction::Long),
        Value::Int(-1) => Some(Direction::Short),
        Value::Float(f) if *f == 1.0 => Some(Direction::Long),
        Value::Float(f) if *f == -1.0 => Some(Direction::Short),
        _ => None,
    }
}

/// `when=` gate (Pine v5 order functions; PYNE v6 accepts and ignores it).
/// Missing → allowed. `na` / `false` / `0` / `""` → no-op.
fn when_allows(named: &[(String, Value)]) -> bool {
    match named.iter().find(|(k, _)| k == "when").map(|(_, v)| v) {
        None => true,
        Some(v) => v.truthy(),
    }
}

fn check_named(named: &[(String, Value)], allowed: &[&str], span: Span) -> Result<(), EvalError> {
    for (k, _) in named {
        if !allowed.contains(&k.as_str()) && !matches!(k.as_str(), "when" | "alert_message") {
            return Err(EvalError::at(
                span,
                format!(
                    "unknown named argument `{k}` (supported: {}; `when`/`alert_message` are accepted and ignored)",
                    allowed.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

/// PYNE `_coerce_optional_price`: `na` / garbage / non-finite → `None`.
/// Series unwrap to their current-bar value (PYNE reads args per bar).
fn opt_price_value(v: &Value) -> Option<f64> {
    match v {
        Value::Na => None,
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        Value::Float(_) => None,
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => {
            let t = s.trim();
            if t.is_empty() {
                return None;
            }
            if matches!(t.to_ascii_lowercase().as_str(), "na" | "nan" | "none") {
                return None;
            }
            t.parse::<f64>().ok().filter(|f| f.is_finite())
        }
        Value::Series(s) => opt_price_value(&s.current_value()),
        _ => None,
    }
}

/// Resolve `strategy.exit` trail parameters (PYNE `_resolve_trail_params`):
/// `trail_points` wins over `trail_offset` when both are positive; the chosen
/// distance is in **ticks** and converted to price units with [`MINTICK`].
/// `trail_price` is the optional activation level. `na` / `<= 0` is ignored
/// so a valid sibling can still apply.
fn resolve_trail_params(
    price: Option<f64>,
    points: Option<f64>,
    offset: Option<f64>,
) -> (Option<f64>, Option<f64>) {
    let ticks = match (points, offset) {
        (Some(p), _) if p > 0.0 => p,
        (_, Some(o)) if o > 0.0 => o,
        _ => return (None, None),
    };
    let offset_price = ticks * MINTICK;
    if !offset_price.is_finite() || offset_price <= 0.0 {
        return (None, None);
    }
    (price, Some(offset_price))
}

/// Resolve `strategy.exit` size. PYNE: `qty_percent` (percent of the open
/// target — whole position, or `from_entry` legs) wins over `qty`; it is
/// capped at 100 and `<= 0` is a soft no-op. Absolute `qty` is capped at the
/// target. `Ok(None)` signals the soft no-op. A non-finite/negative explicit
/// `qty` is a hard error (8a style).
fn resolve_exit_qty(
    raw_qty: &Option<Value>,
    raw_pct: Option<&Value>,
    target: f64,
    span: Span,
) -> Result<Option<f64>, EvalError> {
    if let Some(p) = raw_pct {
        if let Some(p) = opt_price_value(p) {
            if p <= 0.0 {
                return Ok(None);
            }
            return Ok(Some(target * p.min(100.0) / 100.0));
        }
        // pct present but na/non-finite: PYNE falls through to qty/target.
    }
    match raw_qty {
        None | Some(Value::Na) => Ok(Some(target)),
        Some(v) => {
            let q = parse_number(v).ok_or_else(|| {
                EvalError::at(
                    span,
                    format!(
                        "strategy.exit: `qty` must be a positive finite number, got {}",
                        super::type_name(v)
                    ),
                )
            })?;
            if q <= 0.0 {
                return Err(EvalError::at(span, "strategy.exit: `qty` must be > 0"));
            }
            Ok(Some(q.min(target)))
        }
    }
}

/// `strategy.entry` `qty_percent` (project extension — PYNE has no entry
/// percent): size as a percent of current equity, capped at 100, using the
/// declaration leverage. `<= 0` / non-finite / a bad price is a soft no-op.
fn entry_qty_percent(st: &StrategyState, pct: f64, mark: f64) -> Option<f64> {
    if !pct.is_finite() || pct <= 0.0 || !mark.is_finite() || mark <= 0.0 {
        return None;
    }
    let lev = if st.leverage > 0.0 { st.leverage } else { 1.0 };
    let equity = st.initial_capital + st.net_profit + st.open_profit(mark);
    let qty = equity * (pct.min(100.0) / 100.0) * lev / mark;
    if qty.is_finite() && qty > 0.0 {
        Some(qty)
    } else {
        None
    }
}

fn entry_direction(
    args: &[Value],
    named: &[(String, Value)],
    span: Span,
) -> Result<Direction, EvalError> {
    let raw = named
        .iter()
        .find(|(k, _)| k == "direction")
        .map(|(_, v)| v.clone())
        .or_else(|| args.get(1).cloned());
    let raw = raw.ok_or_else(|| {
        EvalError::at(
            span,
            "strategy.entry: missing `direction` (strategy.long or strategy.short)",
        )
    })?;
    match parse_direction(&raw) {
        Some(d) => Ok(d),
        None => Err(EvalError::at(
            span,
            format!(
                "strategy.entry: direction must be strategy.long or strategy.short, got `{}`",
                value_to_string(&raw)
            ),
        )),
    }
}

/// Resolve entry qty: explicit `qty` wins (validated); otherwise the
/// declaration's `default_qty_type`/`default_qty_value`, sized off the
/// current mark (like PYNE, which sizes off `ctx.close` at placement time).
/// Returns `Ok(None)` when a default-qty resolution yields a non-positive
/// size (PYNE drops the order silently).
fn entry_qty(
    st: &StrategyState,
    args: &[Value],
    named: &[(String, Value)],
    span: Span,
    mark: f64,
) -> Result<Option<f64>, EvalError> {
    let raw = named
        .iter()
        .find(|(k, _)| k == "qty")
        .map(|(_, v)| v.clone())
        .or_else(|| args.get(2).cloned());
    match raw {
        None | Some(Value::Na) => Ok(default_qty(st, mark)),
        Some(v) => {
            let q = parse_number(&v).ok_or_else(|| {
                EvalError::at(
                    span,
                    format!(
                        "strategy.entry: `qty` must be a positive finite number, got {}",
                        super::type_name(&v)
                    ),
                )
            })?;
            if q <= 0.0 {
                return Err(EvalError::at(span, "strategy.entry: `qty` must be > 0"));
            }
            Ok(Some(q))
        }
    }
}

fn default_qty(st: &StrategyState, mark: f64) -> Option<f64> {
    match st.default_qty_type.as_str() {
        "fixed" => {
            if st.default_qty_value > 0.0 {
                Some(st.default_qty_value)
            } else {
                Some(1.0)
            }
        }
        "percent_of_equity" => {
            if !mark.is_finite() || mark <= 0.0 {
                return None;
            }
            let equity = st.initial_capital + st.net_profit + st.open_profit(mark);
            let lev = if st.leverage > 0.0 { st.leverage } else { 1.0 };
            let qty = (equity * (st.default_qty_value / 100.0) * lev) / mark;
            if qty > 0.0 && qty.is_finite() {
                Some(qty)
            } else {
                None
            }
        }
        "cash" => {
            if !mark.is_finite() || mark <= 0.0 {
                return None;
            }
            let lev = if st.leverage > 0.0 { st.leverage } else { 1.0 };
            let qty = (st.default_qty_value * lev) / mark;
            if qty > 0.0 && qty.is_finite() {
                Some(qty)
            } else {
                None
            }
        }
        _ => Some(1.0),
    }
}

/// Close-market qty: explicit `qty` wins; otherwise the full position.
fn close_qty(
    args: &[Value],
    named: &[(String, Value)],
    span: Span,
) -> Result<Option<f64>, EvalError> {
    let raw = named
        .iter()
        .find(|(k, _)| k == "qty")
        .map(|(_, v)| v.clone())
        .or_else(|| args.get(1).cloned());
    match raw {
        None | Some(Value::Na) => Ok(None), // full position
        Some(v) => {
            let q = parse_number(&v).ok_or_else(|| {
                EvalError::at(
                    span,
                    format!(
                        "strategy.close: `qty` must be a positive finite number, got {}",
                        super::type_name(&v)
                    ),
                )
            })?;
            if q <= 0.0 {
                return Err(EvalError::at(span, "strategy.close: `qty` must be > 0"));
            }
            Ok(Some(q))
        }
    }
}
