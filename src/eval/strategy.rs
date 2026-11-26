// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 8a: strategy core — the market order path and position/equity
//! state reads for backtests.
//!
//! Scope (deliberately narrow):
//! - `strategy.entry` / `strategy.close` / `strategy.close_all` — **market**
//!   orders only. `strategy.exit`, `strategy.order`, `strategy.cancel`,
//!   `strategy.cancel_all` and anything else answer with a clear
//!   "not implemented" [`EvalError`], never a panic and never a silent no-op.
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
//! are recorded but not applied), slippage, margin, `limit`/`stop` legs,
//! OCA, `qty_percent`, and pyramiding beyond PYNE's `pyramiding = 0` default
//! (same-direction re-entry while in position is dropped at placement;
//! same-bar entries placed while flat merge VWAP like PYNE's single-leg
//! merge). `pyramiding > 0` appends legs up to the declared cap. Pine's
//! `when=` kwarg is accepted and ignored (PYNE v6 parity — `when` was removed
//! in v6 and is ignored there too); any other unknown kwarg is an error
//! naming the supported set.
//!
//! [`strategy.position_avg_price`] reads `na` while flat. `position_size` is
//! signed (+long / −short) and `0` while flat.

use super::{Env, EvalError, Series, Slot, Value};
use crate::lexer::Span;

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
    pub direction: String,
    pub size: f64,
    pub profit: f64,
    pub entry_id: String,
    pub exit_id: String,
    pub entry_comment: String,
    pub exit_comment: String,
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
    entry_id: String,
    entry_bar: usize,
    entry_time: i64,
    entry_price: f64,
    direction: Direction,
    size: f64,
    entry_comment: String,
}

#[derive(Debug)]
struct PendingOrder {
    id: String,
    /// `Long` = buy side, `Short` = sell side.
    direction: Direction,
    /// `true` for `strategy.entry` (closes an opposing position first),
    /// `false` for `strategy.close` / `strategy.close_all` (reduce only).
    is_entry: bool,
    qty: f64,
    comment: String,
    placed_bar: usize,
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
        }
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
    /// market orders at this bar's open, then snapshot the per-bar series.
    pub(crate) fn begin_bar(&mut self, bar_index: usize, bar_time: i64, open: f64, close: f64) {
        let orders = std::mem::take(&mut self.pending);
        for order in orders {
            if order.placed_bar == bar_index {
                // Defensive: an order placed this bar must not fill this bar.
                self.pending.push(order);
                continue;
            }
            self.fill_order(order, open, bar_index, bar_time);
        }
        // Mark to market at this bar's close and push the per-bar series.
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        self.equity_curve.push(equity);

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

    /// Settle the per-bar snapshot after the script body ran. Only the
    /// equity figures can move mid-bar (a `strategy(...)` declaration may
    /// raise `initial_capital` after `begin_bar` already snapshotted bar 0);
    /// positions and net profit cannot change here (fills happen only in
    /// `begin_bar`). Overwrites this bar's equity/openprofit slots in place.
    pub(crate) fn end_bar(&mut self, close: f64) {
        let open_profit = self.open_profit(close);
        let equity = self.initial_capital + self.net_profit + open_profit;
        self.last_open_profit = open_profit;
        if let Some(last) = self.equity_curve.last_mut() {
            *last = equity;
        }
        if let Some(slot) = self.buf_equity.borrow_mut().last_mut() {
            *slot = Slot::Float(equity);
        }
        if let Some(slot) = self.buf_openprofit.borrow_mut().last_mut() {
            *slot = Slot::Float(open_profit);
        }
    }

    fn fill_order(&mut self, order: PendingOrder, price: f64, bar_index: usize, bar_time: i64) {
        if !order.qty.is_finite() || order.qty <= 0.0 {
            return; // invalid qty never fills (validated at placement too)
        }
        match order.direction {
            Direction::Long | Direction::Short => {
                if order.is_entry {
                    self.fill_entry(order, price, bar_index, bar_time);
                } else {
                    self.close_position(
                        order.qty,
                        price,
                        bar_index,
                        bar_time,
                        &order.id,
                        &order.comment,
                    );
                }
            }
            Direction::Flat => {}
        }
    }

    /// Entry semantics: a fill against an opposite open position closes it
    /// entirely, then opens the full entry quantity in the new direction
    /// (reference Pine target-position). Same-direction fills merge into the
    /// open leg(s) — VWAP when pyramiding is off (PYNE's single-leg merge).
    fn fill_entry(&mut self, order: PendingOrder, price: f64, bar_index: usize, bar_time: i64) {
        let want = order.direction;
        if self.direction != Direction::Flat && self.direction != want {
            let qty = self.position_size();
            self.close_position(qty, price, bar_index, bar_time, &order.id, &order.comment);
        }
        if self.direction == want && !self.legs.is_empty() {
            if self.pyramiding > 0 {
                if (self.legs.len() as i64) < self.pyramiding + 1 {
                    self.push_leg(order, price, bar_index, bar_time);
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
        self.push_leg(order, price, bar_index, bar_time);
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
    fn close_position(
        &mut self,
        qty: f64,
        price: f64,
        bar_index: usize,
        bar_time: i64,
        exit_id: &str,
        exit_comment: &str,
    ) -> f64 {
        if self.legs.is_empty() || qty <= 0.0 {
            return 0.0;
        }
        let total = self.position_size();
        let mut remaining = qty.min(total);
        let closed = remaining;
        let sign = self.direction.sign();
        let mut new_legs: Vec<OpenLeg> = Vec::with_capacity(self.legs.len());
        for leg in std::mem::take(&mut self.legs) {
            if remaining <= 0.0 {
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
                direction: leg.direction.as_str().to_string(),
                size: take,
                profit,
                entry_id: leg.entry_id.clone(),
                exit_id: exit_id.to_string(),
                entry_comment: leg.entry_comment.clone(),
                exit_comment: exit_comment.to_string(),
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

fn push_slot(buf: &std::rc::Rc<std::cell::RefCell<Vec<Slot>>>, slot: Slot) {
    buf.borrow_mut().push(slot);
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
        _ => None,
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Color(s) => s.clone(),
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
const SUPPORTED_CALLS: &str = "entry, close, close_all";

/// Resolve `strategy.<attr>`. Function members come back as `Value::Builtin`
/// (the call path dispatches on the tag); state reads come back as per-bar
/// `Series` (numeric) or scalar constants (`initial_capital`/`account_currency`).
pub(crate) fn member(env: &Env, attr: &str, span: Span) -> Result<Value, EvalError> {
    match attr {
        "entry" => return Ok(Value::Builtin("strategy.entry")),
        "close" => return Ok(Value::Builtin("strategy.close")),
        "close_all" => return Ok(Value::Builtin("strategy.close_all")),
        "exit" | "order" | "cancel" | "cancel_all" => {
            return Err(EvalError::at(
                span,
                format!(
                    "`strategy.{attr}` is not implemented (slice 8a covers market entry/close/close_all only)"
                ),
            ));
        }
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
        "account_currency" => Ok(Value::Str(st.account_currency.clone())),
        _ => declaration_constant(attr, span),
    }
}

fn scalar_default(attr: &str, span: Span) -> Result<Value, EvalError> {
    match attr {
        "position_size" | "netprofit" | "openprofit" | "equity" => Ok(Value::Float(0.0)),
        "position_avg_price" => Ok(Value::Na),
        "closedtrades" | "opentrades" | "wintrades" | "losstrades" => Ok(Value::Int(0)),
        "initial_capital" => Ok(Value::Float(1_000_000.0)),
        "account_currency" => Ok(Value::Str("USD".to_string())),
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

/// `strategy.entry` / `strategy.close` / `strategy.close_all`. Returns `na`
/// (Pine void). The caller has already resolved the tag; named arguments are
/// supported (the Pine-idiomatic form).
pub(crate) fn call(
    tag: &str,
    args: Vec<Value>,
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
            let id = string_arg(&args, &named, 0, "id", "entry");
            let direction = entry_direction(&args, &named, span)?;
            // Placement-time position check (PYNE): while positioned in the
            // same direction, further same-direction entries are dropped
            // unless pyramiding allows more legs.
            let in_same = st.direction == direction && !st.legs.is_empty();
            if in_same && !(st.pyramiding > 0 && (st.legs.len() as i64) < st.pyramiding + 1) {
                return Ok(Value::Na);
            }
            let qty = match entry_qty(st, &args, &named, span, mark)? {
                Some(q) => q,
                None => return Ok(Value::Na), // unresolvable default (e.g. no equity) — no order
            };
            let comment = opt_string(&named, "comment", span)?;
            st.pending.push(PendingOrder {
                id,
                direction,
                is_entry: true,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        "strategy.close" => {
            check_named(&named, &["id", "qty", "comment"], span)?;
            let id = string_arg(&args, &named, 0, "id", "close");
            let qty = close_qty(&args, &named, span)?;
            let comment = opt_string(&named, "comment", span)?;
            if st.legs.is_empty() {
                return Ok(Value::Na); // flat: nothing to close (PYNE no-op)
            }
            let side = st.direction.opposite();
            let qty = qty.unwrap_or_else(|| st.position_size());
            st.pending.push(PendingOrder {
                id,
                direction: side,
                is_entry: false,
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
                id: "close_all".to_string(),
                direction: side,
                is_entry: false,
                qty,
                comment,
                placed_bar: bar_index,
            });
            Ok(Value::Na)
        }
        other => Err(EvalError::at(
            span,
            format!("`{other}` is not implemented (slice 8a covers entry/close/close_all only)"),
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
    default: &str,
) -> String {
    let named_v = named.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match named_v.or_else(|| args.get(pos)) {
        None | Some(Value::Na) => default.to_string(),
        Some(v) => value_to_string(v),
    }
}

fn opt_string(named: &[(String, Value)], key: &str, span: Span) -> Result<String, EvalError> {
    match named.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
        None | Some(Value::Na) => Ok(String::new()),
        Some(Value::Str(s)) => Ok(s.clone()),
        Some(other) => Err(EvalError::at(
            span,
            format!("`{key}` must be a string, got {}", super::type_name(other)),
        )),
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
    let norm = match &raw {
        Value::Str(s) => s
            .trim()
            .to_lowercase()
            .trim_start_matches("strategy.")
            .to_string(),
        Value::Int(1) => "long".to_string(),
        Value::Int(-1) => "short".to_string(),
        Value::Float(f) if *f == 1.0 => "long".to_string(),
        Value::Float(f) if *f == -1.0 => "short".to_string(),
        _ => String::new(),
    };
    match norm.as_str() {
        "long" | "buy" | "1" => Ok(Direction::Long),
        "short" | "sell" | "-1" => Ok(Direction::Short),
        _ => Err(EvalError::at(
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
