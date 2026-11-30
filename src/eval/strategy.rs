// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 8a+8b: strategy core — market entries plus resting bracket/stop/limit
//! exit orders, and position/equity state reads for backtests.
//!
//! Scope (deliberately narrow):
//! - `strategy.entry` / `strategy.close` / `strategy.close_all` — **market**
//!   orders only.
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
//!   `qty` (absolute, capped at the open size) or `qty_percent` (percent of
//!   the open size, or of the `from_entry` legs when `from_entry` is given;
//!   `qty_percent` wins over `qty` when both are set; values > 100 are capped;
//!   `<= 0` is a soft no-op). `from_entry` restricts which legs are reduced.
//!   `trail_price`/`trail_points`/`trail_offset` are **not** implemented
//!   (slice 8c) and hard-error with "not implemented (slice 8b)".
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
//! `strategy.close`/`close_all`. Orders placed on the last bar never fill.
//! Resting stop/limit exits fill when the bar's range crosses the level —
//! at the level, or at the **open** when the bar gaps through it:
//! - sell stop (exit long): fills when `low <= stop`, at `stop`, or at the
//!   open when `open < stop`;
//! - buy stop (exit short): fills when `high >= stop`, at `stop`, or at the
//!   open when `open > stop`;
//! - sell limit (exit long): fills when `high >= limit`, at `limit`, or at
//!   the open when `open > limit`;
//! - buy limit (exit short): fills when `low <= limit`, at `limit`, or at the
//!   open when `open < limit`.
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
//! - `openprofit = Σ (mark − leg_entry) × leg_qty × sign` over open legs
//!   (VWAP entry; commission is **not** modelled in this slice).
//! - `netprofit` is the sum of realized trade profits; a trade's profit is
//!   `(exit − entry) × qty × sign`.
//! - `wintrades`/`losstrades` count closed trades with profit > 0 / < 0
//!   (scratch trades count in neither, like PYNE's `eventrades`).
//!
//! Out of scope (documented divergences from PYNE): commission (all fills are
//! commission-free; the declaration kwargs `commission_type`/`commission_value`
//! are recorded but not applied), slippage, margin, trailing stops,
//! `qty_percent` on entries, OCA groups spanning `strategy.exit` and raw
//! orders, and pyramiding beyond PYNE's `pyramiding = 0` default
//! (same-direction re-entry while in position is dropped at placement;
//! same-bar entries placed while flat merge VWAP like PYNE's single-leg
//! merge). `pyramiding > 0` appends legs up to the declared cap. Pine's
//! `when=` kwarg is accepted and ignored (PYNE v6 parity — `when` was removed
//! in v6 and is ignored there too); `comment_profit`/`comment_loss`/
//! `alert_profit`/`alert_loss` are accepted and ignored the same way;
//! any other unknown kwarg is an error naming the supported set.
//!
//! [`strategy.position_avg_price`] reads `na` while flat. `position_size` is
//! signed (+long / −short) and `0` while flat.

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
/// `exit_id` empty — we record the closer's id). `commission` is `0.0` in
/// this slice (commission is out of scope).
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
    entry_comment: Rc<str>,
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
    qty: f64,
    comment: Rc<str>,
    placed_bar: usize,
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
            .map(|l| (mark - l.entry_price) * l.size * sign)
            .sum()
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
        let mut orders = std::mem::take(&mut self.pending);
        let mut unfilled = std::mem::take(&mut self.pending_scratch);
        unfilled.clear();
        while !orders.is_empty() {
            let order = orders.remove(0);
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
            match self.trigger_fill(&order, open, high, low) {
                Some(fill_price) => {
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
        // Mark to market at this bar's close and push the per-bar series.
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        self.equity_curve.push(equity);

        if self.series_live {
            let signed = self.signed_size();
            push_slot(&self.buf_position_size, Slot::Float(signed));
            push_slot(
                &self.buf_avg_price,
                match self.avg_price() {
                    Some(p) => Slot::Float(p),
                    None => Slot::Na,
                },
            );
            push_slot(&self.buf_equity, Slot::Float(equity));
            push_slot(&self.buf_netprofit, Slot::Float(self.net_profit));
            push_slot(&self.buf_openprofit, Slot::Float(open_profit));
            push_slot(&self.buf_closedtrades, Slot::Int(self.trades.len() as i64));
            push_slot(&self.buf_opentrades, Slot::Int(self.legs.len() as i64));
            push_slot(&self.buf_wintrades, Slot::Int(self.win_trades as i64));
            push_slot(&self.buf_losstrades, Slot::Int(self.loss_trades as i64));
        }
    }

    /// Settle the per-bar snapshot after the script body ran. Only the
    /// equity figures can move mid-bar (a `strategy(...)` declaration may
    /// raise `initial_capital` after `begin_bar` already snapshotted bar 0);
    /// positions and net profit cannot change here (fills happen only in
    /// `begin_bar`). Overwrites this bar's equity/openprofit slots in place.
    pub(crate) fn end_bar(&mut self, close: f64) {
        if !self.decl_capital_dirty {
            // Nothing that feeds the equity mark changed since `begin_bar`
            // snapshotted it this bar (fills happen only in `begin_bar`,
            // and no declaration changed `initial_capital` this bar).
            return;
        }
        self.decl_capital_dirty = false;
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        if let Some(last) = self.equity_curve.last_mut() {
            *last = equity;
        }
        if self.series_live {
            if let Some(slot) = self.buf_equity.borrow_mut().last_mut() {
                *slot = Slot::Float(equity);
            }
            if let Some(slot) = self.buf_openprofit.borrow_mut().last_mut() {
                *slot = Slot::Float(open_profit);
            }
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
    fn fill_entry(&mut self, order: PendingOrder, ctx: FillCtx) {
        let want = order.direction;
        let price = ctx.price;
        if self.direction != Direction::Flat && self.direction != want {
            let qty = self.position_size();
            self.close_position(qty, ctx, &order.id, &order.comment, None);
        }
        if self.direction == want && !self.legs.is_empty() {
            if self.pyramiding > 0 {
                if (self.legs.len() as i64) < self.pyramiding + 1 {
                    self.push_leg(order, price, ctx.bar_index, ctx.bar_time);
                }
                // at the pyramiding cap: the extra leg is dropped
                self.refresh_vwap();
                return;
            }
            // VWAP merge into the single leg (PYNE F2).
            let old_size: f64 = self.legs.iter().map(|l| l.size).sum();
            let old_val: f64 = self.legs.iter().map(|l| l.entry_price * l.size).sum();
            let new_size = old_size + order.qty;
            self.entry_price_vwap = (old_val + price * order.qty) / new_size;
            if let Some(leg) = self.legs.first_mut() {
                leg.size = new_size;
                leg.entry_price = self.entry_price_vwap;
            }
            return;
        }
        // Flat (or fresh after a reversal): open the leg.
        debug_assert!(self.legs.is_empty());
        self.direction = want;
        self.entry_price_vwap = price;
        self.push_leg(order, price, ctx.bar_index, ctx.bar_time);
    }

    fn push_leg(&mut self, order: PendingOrder, price: f64, bar_index: usize, bar_time: i64) {
        self.legs.push(OpenLeg {
            entry_id: order.id,
            entry_bar: bar_index,
            entry_time: bar_time,
            entry_price: price,
            direction: order.direction,
            size: order.qty,
            entry_comment: order.comment,
        });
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
        let mut new_legs = std::mem::take(&mut self.leg_scratch);
        new_legs.clear();
        let mut old_legs = std::mem::take(&mut self.legs);
        for leg in old_legs.drain(..) {
            if remaining <= 0.0 || from_entry.is_some_and(|fe| leg.entry_id.as_ref() != fe) {
                new_legs.push(leg);
                continue;
            }
            let take = leg.size.min(remaining);
            let profit = (price - leg.entry_price) * take * sign;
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
                commission: 0.0,
            });
            self.net_profit += profit;
            if profit > 0.0 {
                self.gross_profit += profit;
                self.win_trades += 1;
            } else if profit < 0.0 {
                self.gross_loss += -profit;
                self.loss_trades += 1;
            }
            remaining -= take;
            let left = leg.size - take;
            if left > 1e-12 {
                new_legs.push(OpenLeg { size: left, ..leg });
            }
        }
        self.leg_scratch = std::mem::take(&mut old_legs);
        self.legs = new_legs;
        if self.legs.is_empty() {
            self.direction = Direction::Flat;
            self.entry_price_vwap = 0.0;
        } else {
            self.refresh_vwap();
        }
        closed
    }

    fn series_read(buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>) -> Value {
        Value::Series(Series::from_buf(std::rc::Rc::clone(buf)))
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
        }
    }
}

#[inline(always)]
fn push_slot(buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>, slot: Slot) {
    buf.borrow_mut().push(slot);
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
/// `initial_capital` fails closed (PYNE raises); `default_qty_value` and
/// `pyramiding` soft-default on garbage (PYNE behaviour). `commission_*`,
/// `slippage`, `margin_*` and `leverage` are accepted and recorded nowhere —
/// they are out of scope for this slice (documented divergence).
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
    Ok(())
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

const SUPPORTED_MEMBERS: &str = "position_size, position_avg_price, equity, netprofit, openprofit, closedtrades, opentrades, wintrades, losstrades, initial_capital, account_currency";
const SUPPORTED_CALLS: &str = "entry, close, close_all, exit, order, cancel, cancel_all";

/// Member probe for the PYNE qualified-path rule (`strategy.<attr>` known to
/// the built-in namespace, regardless of any local shadowing). Must stay in
/// sync with [`member`].
pub(crate) fn member_known(attr: &str) -> bool {
    const KNOWN: &[&str] = &[
        "entry",
        "close",
        "close_all",
        "exit",
        "order",
        "cancel",
        "cancel_all",
        "position_size",
        "position_avg_price",
        "equity",
        "netprofit",
        "openprofit",
        "closedtrades",
        "opentrades",
        "wintrades",
        "losstrades",
        "initial_capital",
        "account_currency",
    ];
    if KNOWN.contains(&attr) {
        return true;
    }
    // Declaration-time constants and nested namespaces (strategy.oca, .direction, .commission).
    super::builtins::namespace_member(
        "strategy",
        attr,
        crate::lexer::Span {
            start: 0,
            end: 0,
            line: 0,
            column: 0,
        },
    )
    .is_ok()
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
        "closedtrades" => Ok(StrategyState::series_read(&st.buf_closedtrades)),
        "opentrades" => Ok(StrategyState::series_read(&st.buf_opentrades)),
        "wintrades" => Ok(StrategyState::series_read(&st.buf_wintrades)),
        "losstrades" => Ok(StrategyState::series_read(&st.buf_losstrades)),
        "initial_capital" => Ok(Value::Float(st.initial_capital)),
        "account_currency" => Ok(Value::Str(std::rc::Rc::from(st.account_currency.clone()))),
        _ => declaration_constant(attr, span),
    }
}

fn scalar_default(attr: &str, span: Span) -> Result<Value, EvalError> {
    match attr {
        "position_size" | "netprofit" | "openprofit" | "equity" => Ok(Value::Float(0.0)),
        "position_avg_price" => Ok(Value::Na),
        "closedtrades" | "opentrades" | "wintrades" | "losstrades" => Ok(Value::Int(0)),
        "initial_capital" => Ok(Value::Float(1_000_000.0)),
        "account_currency" => Ok(Value::Str(super::builtins::intern_const("USD"))),
        _ => declaration_constant(attr, span),
    }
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
            reject_unsupported(&named, span)?;
            let id = string_arg(args, &named, 0, "id", "entry");
            let direction = entry_direction(args, &named, span)?;
            // Placement-time position check (PYNE): while positioned in the
            // same direction, further same-direction entries are dropped
            // unless pyramiding allows more legs.
            let in_same = st.direction == direction && !st.legs.is_empty();
            if in_same && !(st.pyramiding > 0 && (st.legs.len() as i64) < st.pyramiding + 1) {
                return Ok(Value::Na);
            }
            let qty = match entry_qty(st, args, &named, span, mark)? {
                Some(q) => q,
                None => return Ok(Value::Na), // unresolvable default (e.g. no equity) — no order
            };
            let comment = opt_string(&named, "comment", span)?;
            st.pending.push(PendingOrder {
                id,
                exit_id: None,
                direction,
                is_entry: true,
                is_raw: false,
                oca_reduce: false,
                kind: OrderKind::Market,
                limit_price: None,
                stop_price: None,
                oca: None,
                from_entry: None,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.close" => {
            check_named(&named, &["id", "qty", "comment"], span)?;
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
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.close_all" => {
            check_named(&named, &["comment"], span)?;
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
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.cancel" => {
            check_named(&named, &["id"], span)?;
            let id = string_arg(args, &named, 0, "id", "");
            // Exact-id cancel (PYNE keyed book): unknown ids are a no-op.
            st.pending.retain(|o| o.id.as_ref() != id.as_ref());
            Ok(Value::Na)
        }
        "strategy.cancel_all" => {
            check_named(&named, &[], span)?;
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
                ],
                span,
            )?;
            reject_trail(&named, span)?;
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
            let comment = opt_string(&named, "comment", span)?;
            let side = st.direction.opposite();
            // One exit order per id: drop any resting legs of this exit.
            st.pending
                .retain(|o| o.exit_id.as_deref() != Some(base.as_ref()));
            let mk = |id: Rc<str>,
                      kind: OrderKind,
                      limit_price: Option<f64>,
                      stop_price: Option<f64>,
                      oca: Option<Rc<str>>| PendingOrder {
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
                qty,
                comment: comment.clone(),
                placed_bar: bar_index,
            };
            match (limit_px, stop_px) {
                (None, None) => {
                    st.pending
                        .push(mk(base.clone(), OrderKind::Market, None, None, None));
                }
                (Some(l), None) => {
                    st.pending
                        .push(mk(base.clone(), OrderKind::Limit, Some(l), None, None));
                }
                (None, Some(s)) => {
                    st.pending
                        .push(mk(base.clone(), OrderKind::Stop, None, Some(s), None));
                }
                (Some(l), Some(s)) => {
                    // Bracket: limit first (it wins same-bar ties), both legs
                    // share the OCA-cancel group `base`.
                    st.pending.push(mk(
                        Rc::from(format!("{base}:limit")),
                        OrderKind::Limit,
                        Some(l),
                        None,
                        Some(base.clone()),
                    ));
                    st.pending.push(mk(
                        Rc::from(format!("{base}:stop")),
                        OrderKind::Stop,
                        None,
                        Some(s),
                        Some(base.clone()),
                    ));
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

/// Current mark price: the bar's close (PYNE `_mark_price`). Falls back to
/// the open-leg VWAP, then 100.0, when close is unavailable/na.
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

/// `trail_*` is recognised (it is valid Pine) but not implemented in this
/// slice — a clear error beats a silently wrong trailing exit.
fn reject_trail(named: &[(String, Value)], span: Span) -> Result<(), EvalError> {
    for (k, v) in named {
        if matches!(k.as_str(), "trail_price" | "trail_points" | "trail_offset")
            && !matches!(v, Value::Na)
        {
            return Err(EvalError::at(
                span,
                format!("strategy.exit: `{k}` is not implemented (slice 8b)"),
            ));
        }
    }
    Ok(())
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

/// PYNE's `when=` is a v6-removed no-op; `alert_message` is accepted here for
/// corpus compatibility and ignored. `limit`/`stop`/`qty_percent` are known
/// but out of scope for this slice — a clear error beats a silent wrong fill.
fn reject_unsupported(named: &[(String, Value)], span: Span) -> Result<(), EvalError> {
    for (k, v) in named {
        match k.as_str() {
            "limit" | "stop" if !matches!(v, Value::Na) => {
                return Err(EvalError::at(
                    span,
                    format!(
                        "strategy.entry: `{k}` is not implemented (market orders only in slice 8a)"
                    ),
                ));
            }
            "qty_percent" if !matches!(v, Value::Na) => {
                return Err(EvalError::at(
                    span,
                    "strategy.entry: `qty_percent` is not implemented (slice 8a)",
                ));
            }
            _ => {}
        }
    }
    Ok(())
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
            let qty = (equity * (st.default_qty_value / 100.0)) / mark;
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
            let qty = st.default_qty_value / mark;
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
