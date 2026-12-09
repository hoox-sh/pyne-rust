// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `ta.*` — technical analysis builtins with per-call-site state.
//!
//! State lives in the bar session (`BarSession::ta`), keyed by the call
//! expression's span start, so every call site evolves independently and state
//! resets on each `eval_bars` run. A site evaluated twice in one bar (e.g.
//! inside an `if`) is memoized — the second call returns the cached value
//! without advancing state (Pine: call `ta.*` unconditionally).
//!
//! Window semantics (`na` is NaN internally): `sma`/`ema`/`rma`/`stdev` go
//! `na` while any window sample is na; `highest`/`lowest` skip `na` and go
//! `na` only when the window is entirely na. `ema`/`rma` seed from an SMA of
//! the first `length` non-na samples; `rsi` seeds from the SMA of the first
//! `length` gains/losses. `ta.tr` is stateless (prev close comes from the
//! OHLCV series history; bar 0 uses `high - low`). `ta.sar` holds the
//! Wilder acceleration state per call site (seed on the first bar, emit the
//! seed on the second, flip against the unclamped sar thereafter).
//! `ta.pivotlow`/`ta.pivothigh` hold a `left + right + 1` sample window;
//! na samples count towards the warm-up, na neighbours are skipped in the
//! confirmation scan, na center yields na.

use super::args::check_arity;
use super::{Env, EvalError, Value};
use crate::lexer::Span;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub(crate) enum TaState {
    Sma {
        buf: VecDeque<f64>,
        sum: f64,
        nan: usize,
    },
    Smoothed {
        prev: Option<f64>,
        seed: Vec<f64>,
    },
    Stdev {
        buf: VecDeque<f64>,
    },
    Extreme {
        buf: VecDeque<f64>,
    },
    Prev {
        prev: Option<f64>,
    },
    Ago {
        buf: VecDeque<f64>,
    },
    Cross {
        prev_a: Option<f64>,
        prev_b: Option<f64>,
    },
    BarsSince {
        last_true: Option<u64>,
    },
    ValueWhen {
        hits: Vec<f64>,
    },
    Monotonic {
        buf: VecDeque<f64>,
    },
    Atr {
        prev_atr: Option<f64>,
        seed: Vec<f64>,
    },
    Rsi {
        prev: Option<f64>,
        avg_gain: Option<f64>,
        avg_loss: Option<f64>,
        seed_gain: Vec<f64>,
        seed_loss: Vec<f64>,
    },
    /// Windowed argmax/argmin offset (0 = current bar, negative = past).
    ExtremeIdx {
        buf: VecDeque<f64>,
    },
    Wma {
        buf: VecDeque<f64>,
    },
    Bb {
        buf: VecDeque<f64>,
    },
    /// EMA state reused for fast/slow/signal lines of ta.macd.
    Macd {
        fast: EmaSeed,
        slow: EmaSeed,
        signal: EmaSeed,
    },
    /// `ta.stoch` window of highs/lows (current bar's source is used as-is).
    Stoch {
        h: VecDeque<f64>,
        l: VecDeque<f64>,
    },
    /// `ta.dmi`: split DI leg (+DI/-DI) and ADX leg, each with its own
    /// previous-bar and RMA seed state (PYNE `_dmi_inc_update` keeps two
    /// independent legs; bar 0 uses 0.0 DM in the DI leg, na in the ADX leg).
    Dmi {
        di: Box<DmiLeg>,
        adx: Box<AdxLeg>,
    },
    /// `ta.supertrend`: ATR (Wilder RMA of TR) plus previous close.
    Supertrend {
        seen: bool,
        prev_c: Option<f64>,
        atr: RmaSeed,
    },
    /// `ta.kc` / `ta.kcw` Keltner state; middle = EMA(source) (hold-on-na),
    /// band width from TR via Wilder RMA. `kcw` uses its own call-site state.
    Kc {
        ema: RmaSeed,
        atr: RmaSeed,
        seen: bool,
        prev_c: Option<f64>,
    },
    /// `ta.linreg` raw window (skip-na OLS on read).
    Linreg {
        buf: VecDeque<f64>,
    },
    /// `ta.alma` raw window (weights rebuilt per bar, O(length)).
    Alma {
        buf: VecDeque<f64>,
    },
    /// `ta.vwma` window with running sums (na-tainted pairs excluded).
    Vwma {
        src: VecDeque<f64>,
        vol: VecDeque<f64>,
        sum_pv: f64,
        sum_vol: f64,
        na_count: usize,
    },
    /// `ta.swma` fixed 4-bar window.
    Swma {
        buf: VecDeque<f64>,
    },
    /// `ta.sar` — Parabolic SAR, PYNE `_sar_inc_update` bar role: first
    /// valid bar seeds (`sar = low`, `ep = high`, trend long) and returns
    /// na; the second bar emits the seed value; from bar 3, Wilder's step
    /// with EP/AF updated before the reversal check, the reversal against
    /// the unclamped sar, clamp to the previous two bars on non-reversal.
    /// na high/low on/after seeding holds the previous sar.
    Sar {
        started: bool,
        emitted: bool,
        sar: f64,
        ep: f64,
        trend: i8,
        af: f64,
        l1: f64,
        l2: f64,
        h1: f64,
        h2: f64,
    },
    /// `ta.pivotlow` / `ta.pivothigh` — left+right confirmation window,
    /// PYNE `_pivotlow_inc_update` / `_pivothigh_inc_update`. `n` counts
    /// every bar (na samples included) for the warm-up gate; `window` holds
    /// the last `left + right + 1` samples; the center is `window[left]`.
    /// Left neighbours may tie (left-side reject is strict `<`/`>`), right
    /// neighbours may not (right-side reject is `<=`/`>=`); na neighbours
    /// are skipped; a na center yields na.
    Pivot {
        window: VecDeque<f64>,
        n: u64,
        left: i64,
        right: i64,
    },
    /// `ta.cum` running sum; `na` samples contribute 0 (PYNE parity).
    Cum {
        sum: f64,
    },
    /// `ta.dema` — two cascaded EMAs; output `2*e1 - e2`.
    Dema {
        e1: EmaSeed,
        e2: EmaSeed,
    },
    /// `ta.tema` — three cascaded EMAs; output `3*e1 - 3*e2 + e3`.
    Tema {
        e1: EmaSeed,
        e2: EmaSeed,
        e3: EmaSeed,
    },
    /// `ta.hma` — half/full WMAs plus an outer WMA over `sqrt(length)`.
    Hma {
        half: VecDeque<f64>,
        full: VecDeque<f64>,
        outer: VecDeque<f64>,
    },
    /// `ta.cci` — typical-price window; needs `length` valid samples.
    Cci {
        buf: VecDeque<f64>,
    },
    /// `ta.wpr` / `ta.willr` — highest-high / lowest-low windows over `length`.
    Willr {
        hh: VecDeque<f64>,
        ll: VecDeque<f64>,
    },
    /// Generic rolling window shared by the statistic family
    /// (`dev`, `variance`, `median`, `mode`, `percentrank`, `cmo`, `cog`,
    /// `rci`, `percentile_*`). Each arm owns its own na policy.
    Window {
        buf: VecDeque<f64>,
    },
    /// `ta.correlation` — two aligned source windows.
    TwoWindow {
        a: VecDeque<f64>,
        b: VecDeque<f64>,
    },
    /// `ta.mfi` — typical-price and money-flow rings (`length + 1` deep).
    Mfi {
        tps: VecDeque<f64>,
        mfs: VecDeque<f64>,
    },
    /// `ta.kama` — Kaufman adaptive MA: price ring, |Δ| ring, volatility sum,
    /// recursive value seeded at bar `length`.
    Kama {
        prices: VecDeque<f64>,
        diffs: VecDeque<f64>,
        vol: f64,
        kama: Option<f64>,
        seeded: bool,
        bars: u64,
    },
    /// `ta.tsi` — double EMA of momentum and of |momentum|.
    Tsi {
        prev: Option<f64>,
        n: u64,
        e1: EmaSeed,
        e2: EmaSeed,
        a1: EmaSeed,
        a2: EmaSeed,
        value: Option<f64>,
    },
    /// `ta.accdist` / `ad` — running accumulation/distribution line.
    AccDist {
        ad: f64,
    },
    /// `ta.obv` — running on-balance volume (0 until the third bar).
    Obv {
        obv: f64,
        prev: Option<f64>,
        bars: u64,
    },
    /// `ta.wad` — Williams accumulation/distribution.
    Wad {
        wad: f64,
        prev_c: Option<f64>,
        started: bool,
    },
    /// `ta.wvad` — Williams A/D normalized by a rolling volume sum.
    Wvad {
        wad: f64,
        prev_c: Option<f64>,
        started: bool,
        vols: VecDeque<f64>,
        vol_sum: f64,
    },
    /// `ta.nvi` / `ta.pvi` — cumulative volume index seeded at 1000.
    CumIndex {
        value: f64,
        prev_c: Option<f64>,
        prev_v: Option<f64>,
        started: bool,
    },
    /// `ta.pvt` / `ta.vpt` — cumulative price-volume trend.
    Pvt {
        value: f64,
        prev_c: Option<f64>,
        started: bool,
    },
    /// `ta.vwap` — cumulative volume-weighted price (plus squared term for
    /// the optional volume-weighted stdev bands).
    Vwap {
        cum_pv: f64,
        cum_v: f64,
        cum_p2v: f64,
        day: Option<f64>,
    },
    /// `ta.adx` — the standalone ADX leg of `ta.dmi`: nan-first DM, three
    /// Wilder RMAs for TR/+DM/-DM, a fourth on DX. Reports `0.0` until the
    /// bar counter and the TR RMA have both warmed up.
    Adx(Box<AdxLeg>),
    /// `ta.uo` — Ultimate Oscillator: previous close plus a ring of
    /// (buying pressure, true range) pairs `max(n1, n2, n3)` deep.
    Uo {
        prev: Option<f64>,
        pairs: VecDeque<(f64, f64)>,
    },
    /// `ta.apo` — fast/slow SMA-seeded EMAs over one source.
    Apo {
        fast: EmaSeed,
        slow: EmaSeed,
    },
    /// `ta.emv` — previous high/low plus a ring of the last `length` valid
    /// per-bar samples (na samples are skipped, PYNE-style).
    Emv {
        prev_h: Option<f64>,
        prev_l: Option<f64>,
        window: VecDeque<f64>,
    },
    /// `ta.stochrsi` — Wilder RSI state plus a ring of the last
    /// `stoch_length` valid RSI values.
    StochRsi {
        rsi: Box<TaState>,
        ring: VecDeque<f64>,
    },
    /// `ta.klinger` — `hlc3` trend/CM recurrence plus the fast/slow EMA legs
    /// over the volume force.
    Klinger {
        prev_hlc: Option<f64>,
        prev_trend: f64,
        prev_dm: f64,
        cm: f64,
        fast: EmaSeed,
        slow: EmaSeed,
    },
    /// `ta.zigzag` — percentage-deviation swing staircase; `dir` is 0 before
    /// the first close, then `1` (up leg) or `-1` (down leg), `extreme` is the
    /// running leg extreme, `last` the last confirmed swing price.
    Zigzag {
        dir: i8,
        extreme: f64,
        last: f64,
    },
    /// `ta.fractal` — `(high, low)` ring for the `2*period + 1` window.
    Fractal {
        ring: VecDeque<(f64, f64)>,
    },
    /// `ta.engulfing` — previous bar's open/close.
    Engulfing {
        prev_open: Option<f64>,
        prev_close: Option<f64>,
    },
    /// `ta.inside_bar_pattern` / `ta.gap_detector` — previous bar's high/low.
    PrevHighLow {
        prev_high: Option<f64>,
        prev_low: Option<f64>,
    },
    /// `ta.double_top_bottom` — pivot ring plus the last confirmed pivot
    /// high/low prices.
    DoubleTopBottom {
        ring: VecDeque<(f64, f64)>,
        last_high: Option<f64>,
        last_low: Option<f64>,
    },
    /// `ta.cumulative_delta` — running signed volume (OHLCV proxy).
    CumulativeDelta {
        cum: f64,
    },
    /// `ta.stoch_smooth` — `%K`/`%D` SMA legs over the raw stochastic.
    StochSmooth {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
        k: Box<TaState>,
        d: Box<TaState>,
    },
    // ── Slice 37a: PYNE extension batch 1 ─────────────────────────────────
    /// `ta.liquidity_score` — aligned volume / volatility / spread rings.
    ThreeWindow {
        a: VecDeque<f64>,
        b: VecDeque<f64>,
        c: VecDeque<f64>,
    },
    /// `ta.order_flow_imbalance` — aligned high / low / close / volume rings.
    FourWindow {
        a: VecDeque<f64>,
        b: VecDeque<f64>,
        c: VecDeque<f64>,
        d: VecDeque<f64>,
    },
    /// `ta.market_condition` — chronological close ring plus the last ATR.
    MarketCondition {
        closes: VecDeque<f64>,
        atr: f64,
    },
    /// `ta.mean_reversion_score` — close/sma warm-up counters (the period is a
    /// gate, not a window).
    MeanReversionScore {
        count_c: u64,
        count_s: u64,
    },
    /// `ta.rsi_divergence` — last `period + 1` samples plus the call counter
    /// for the `i < period` warm-up gate.
    RsiDivergence {
        window: VecDeque<f64>,
        count: u64,
    },
    // ── Slice 38a: PYNE extension batch 2 ─────────────────────────────────
    /// `ta.ema_cross_signal` — previous fast/slow EMA samples plus the bar
    /// counter for the two-sample warm-up gate.
    EmaCrossSignal {
        prev_fast: Option<f64>,
        prev_slow: Option<f64>,
        count: u64,
    },
}

/// PYNE `_rma_state_step` kernel: SMA-seeded RMA where an `na` sample before
/// seeding is skipped (seed never progresses on `na`), and an `na` sample
/// after seeding returns the previous value (holds, does not advance).
/// Distinct from [`rma_seed`], which returns `na` on `na` input at any stage.
#[derive(Clone, Debug, Default)]
pub(crate) struct RmaSeed {
    prev: Option<f64>,
    seed: Vec<f64>,
}

impl RmaSeed {
    fn seeded(&self) -> bool {
        self.prev.is_some()
    }

    /// Step, but a NaN sample yields `None` without touching state — the
    /// `_atr_inc_update` behavior (the whole bar returns na, the RMA does
    /// not advance). Used for the TR input of kc/supertrend.
    fn step_skip_nan(&mut self, x: f64, len: usize, alpha: f64) -> Option<f64> {
        if x.is_nan() {
            return None;
        }
        self.step(x, len, alpha)
    }

    /// Step the kernel; `None` means "not seeded yet" (na out).
    fn step(&mut self, x: f64, len: usize, alpha: f64) -> Option<f64> {
        if x.is_nan() {
            return self.prev;
        }
        match self.prev {
            Some(p) => {
                let v = x * alpha + p * (1.0 - alpha);
                self.prev = Some(v);
                Some(v)
            }
            None => {
                self.seed.push(x);
                if self.seed.len() < len {
                    return None;
                }
                let m = self.seed.iter().sum::<f64>() / len as f64;
                self.prev = Some(m);
                Some(m)
            }
        }
    }
}

/// One DI leg of `ta.dmi`: previous bar + three SMA-seeded RMAs.
#[derive(Clone, Debug, Default)]
pub(crate) struct DmiLeg {
    prev: Option<(f64, f64, f64)>,
    atr: RmaSeed,
    plus_dm: RmaSeed,
    minus_dm: RmaSeed,
}

/// The ADX leg of `ta.dmi`: same previous-bar and RMA shape, plus a bar
/// counter for the ADX warm-up gate and a fourth RMA for DX.
#[derive(Clone, Debug, Default)]
pub(crate) struct AdxLeg {
    prev: Option<(f64, f64, f64)>,
    /// Bar counter (1-based) for the ADX leg warm-up gate.
    n: u64,
    atr: RmaSeed,
    plus_dm: RmaSeed,
    minus_dm: RmaSeed,
    dx: RmaSeed,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EmaSeed {
    prev: Option<f64>,
    seed: Vec<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrossKind {
    Over,
    Under,
    Either,
}

pub(crate) const TA_MEMBERS: &[&str] = &[
    "sma",
    "ema",
    "rma",
    "stdev",
    "stdev.p",
    "highest",
    "lowest",
    "change",
    "mom",
    "crossover",
    "crossunder",
    "cross",
    "barssince",
    "valuewhen",
    "rising",
    "falling",
    "atr",
    "tr",
    "rsi",
    "highestbars",
    "lowestbars",
    "wma",
    "bb",
    "bbw",
    "macd",
    "stoch",
    "dmi",
    "supertrend",
    "kc",
    "kcw",
    "linreg",
    "vwma",
    "alma",
    "swma",
    "sar",
    "pivotlow",
    "pivothigh",
    "cum",
    "roc",
    "dema",
    "tema",
    "hma",
    "cci",
    "willr",
    "wpr",
    "accdist",
    "cmo",
    "cog",
    "correlation",
    "dev",
    "iii",
    "kama",
    "median",
    "mfi",
    "mode",
    "nvi",
    "obv",
    "percentile_linear_interpolation",
    "percentile_nearest_rank",
    "percentrank",
    "pivot_point_levels",
    "pvi",
    "pvt",
    "rci",
    "tsi",
    "variance",
    "vwap",
    "wad",
    "wvad",
    // slice 32a — rolling aggregates, ADX, and oscillators
    "sum",
    "range",
    "max",
    "min",
    "adx",
    "ao",
    "aroon",
    "uo",
    "vpt",
    "cmf",
    "dpo",
    "kst",
    // slice 33a — Pyne indicator remainder exposed under `ta.*`
    "apo",
    "bb_pct",
    "donchian",
    "emv",
    "ichimoku",
    "stochrsi",
    "klinger",
    "garman_klass",
    "parkinson",
    "atr_normalized",
    "sma_weighted",
    "beta",
    "r_squared",
    "kurtosis",
    "skewness",
    // slice 34b — PYNE extension TA remainder (patterns, volume, levels)
    "ad",
    "zigzag",
    "fractal",
    "engulfing",
    "hammer",
    "stoch_smooth",
    "atr_stop",
    "double_top_bottom",
    "inside_bar_pattern",
    "gap_detector",
    "cumulative_delta",
    "expected_value",
    "macd_signal",
    "volume_momentum",
    "volume_thrust",
    // slice 37a — PYNE extension batch 1 (risk, regime, microstructure)
    "acceleration_factor",
    "comovement",
    "crowd_sentiment",
    "fear_greed_index",
    "gamma_levels",
    "kelly_criterion",
    "liquidity_score",
    "market_condition",
    "max_loss_level",
    "mean_reversion_score",
    "momentum_filter",
    "order_flow_imbalance",
    "position_sizing",
    "profit_lock_level",
    "risk_reward_ratio",
    "rsi_divergence",
    "smart_money_flow",
    "trend_strength",
    "voi",
    "volatility_regime",
    // slice 38a — PYNE extension batch 2 (risk, signals, market structure)
    "breakeven_level",
    "drawdown_recovery_level",
    "risk_reward_asymmetry",
    "market_timing_index",
    "regime_adaptive_signal",
    "position_sizing_score",
    "optimal_entry_zone",
    "trailing_exit_level",
    "mean_reversion_entry",
    "ema_cross_signal",
    "rsi_oversold_overbought",
    "trend_confirmation_score",
    "strategy_score",
    "probability_of_movement",
    "market_structure_pivot",
    "volatility_regime_score",
    "advanced_breakout_detector",
    "pullback_bounce_level",
    // slice 39a — PYNE extension batch 3 (the final 17 `ta.*` names)
    "bid_ask_imbalance",
    "breakout_detection",
    "contrarian_signal",
    "correlation_filter",
    "divergence_detector",
    "economic_impact_score",
    "employment_cycle_indicator",
    "gdp_growth_proxy",
    "inflation_proxy_indicator",
    "intelligent_strategy_synthesizer",
    "momentum_divergence",
    "multi_timeframe_signal",
    "signal_confluence",
    "spread_analysis",
    "volume_profile_high",
    "volume_profile_low",
    "volume_weighted_momentum",
];

/// Entry point. `tag` is the member name without the `ta.` prefix.
pub(crate) fn call(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    call_site(tag, args, span, env, None, None)
}

/// IR entry point with pre-assigned flat state-site slots for this call
/// (`ta_site` for the ta-state slot, `series_site` for the result series).
pub(crate) fn call_site(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    ta_site: Option<u32>,
    series_site: Option<u32>,
) -> Result<Value, EvalError> {
    let bar = env.bar_index() as u64;
    let key = ta_site.map_or_else(
        || crate::eval::SiteKey::Span(span.start, span.end),
        crate::eval::SiteKey::Slot,
    );
    let series_key = series_site.map_or_else(
        || crate::eval::SiteKey::Span(span.start, span.end),
        crate::eval::SiteKey::Slot,
    );

    if let Some((memo_bar, memo_val)) = env.ta_memo_get(key) {
        if memo_bar == bar {
            return Ok(memo_val);
        }
    }

    let result = dispatch(tag, args, span, env, key, series_key)?;
    env.ta_memo_set(key, bar, deep_clone_value(&result));
    Ok(result)
}

/// Spanned error for a `ta.*` call whose per-call-site state slot holds a
/// different [`TaState`] variant than the arm expects. Only reachable via a
/// key collision between two `ta.*` call sites; surfacing it as an ordinary
/// error lets the embedder report and continue instead of aborting.
fn state_mismatch(span: Span, tag: &str, expected: &str) -> EvalError {
    EvalError::at(
        span,
        format!("internal: `ta.{tag}` expected state `{expected}`, found a different variant"),
    )
}

fn dispatch(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: crate::eval::SiteKey,
    series_key: crate::eval::SiteKey,
) -> Result<Value, EvalError> {
    match tag {
        "sma" => {
            let (src, len) = source_and_length(args, "ta.sma", span)?;
            let mut st = env.ta_state(key, || TaState::Sma {
                buf: VecDeque::new(),
                sum: 0.0,
                nan: 0,
            });
            Ok(sma_step(&mut st, src, len))
        }
        "ema" => smoothed(env, key, args, true, "ta.ema", span),
        "rma" => smoothed(env, key, args, false, "ta.rma", span),
        "stdev" | "stdev.p" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!("ta.stdev takes 2 or 3 arguments, got {}", args.len()),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_value(&args[1]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "ta.stdev: length must be a positive integer",
                    ))
                }
            };
            let biased = if tag == "stdev.p" {
                true
            } else {
                match args.get(2) {
                    None => true, // PYNE parity: population by default
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Na) => true,
                    Some(Value::Int(i)) => *i != 0,
                    Some(Value::Float(f)) => *f != 0.0,
                    Some(Value::Series(s)) => {
                        let f = s.current();
                        !f.is_nan() && f != 0.0
                    }
                    Some(_) => return Err(EvalError::at(span, "ta.stdev: biased must be a bool")),
                }
            };
            let mut st = env.ta_state(key, || TaState::Stdev {
                buf: VecDeque::new(),
            });
            if let TaState::Stdev { buf, .. } = &mut *st {
                push_window(buf, src, len);
                return Ok(stddev_of(buf, len, biased));
            }
            Err(state_mismatch(span, tag, "Stdev"))
        }
        "highest" | "lowest" => {
            let name = if tag == "highest" {
                "ta.highest"
            } else {
                "ta.lowest"
            };
            let (src, len) = source_and_length(args, name, span)?;
            let want_max = tag == "highest";
            let mut st = env.ta_state(key, || TaState::Extreme {
                buf: VecDeque::new(),
            });
            if let TaState::Extreme { buf, .. } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len {
                    return Ok(Value::Na);
                }
                let vals: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                if vals.is_empty() {
                    return Ok(Value::Na);
                }
                let best = if want_max {
                    vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                } else {
                    vals.iter().copied().fold(f64::INFINITY, f64::min)
                };
                return Ok(Value::Float(best));
            }
            Err(state_mismatch(span, tag, "Extreme"))
        }
        "change" => {
            let (src,) = one_source(args, "ta.change", span)?;
            let mut st = env.ta_state(key, || TaState::Prev { prev: None });
            if let TaState::Prev { prev } = &mut *st {
                let out = match *prev {
                    Some(p) if !p.is_nan() && !src.is_nan() => Value::Float(src - p),
                    Some(_) => Value::Na,
                    None => Value::Na,
                };
                *prev = Some(src);
                return Ok(out);
            }
            Err(state_mismatch(span, tag, "Prev"))
        }
        "mom" => {
            let (src, len) = source_and_length(args, "ta.mom", span)?;
            let mut st = env.ta_state(key, || TaState::Ago {
                buf: VecDeque::new(),
            });
            if let TaState::Ago { buf } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Na);
                }
                let back = buf[0];
                return Ok(if src.is_nan() || back.is_nan() {
                    Value::Na
                } else {
                    Value::Float(src - back)
                });
            }
            Err(state_mismatch(span, tag, "Ago"))
        }
        // PYNE `_roc_inc_update`: 100 * (src - src[len]) / src[len];
        // na when history is short, the back value is 0/na, or src is na.
        "roc" => {
            let (src, len) = source_and_length(args, "ta.roc", span)?;
            let mut st = env.ta_state(key, || TaState::Ago {
                buf: VecDeque::new(),
            });
            if let TaState::Ago { buf } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Na);
                }
                let back = buf[0];
                return Ok(if src.is_nan() || back.is_nan() || back == 0.0 {
                    Value::Na
                } else {
                    Value::Float(100.0 * (src - back) / back)
                });
            }
            Err(state_mismatch(span, tag, "Ago"))
        }
        // PYNE `_cum_inc_update`: running sum; `na` contributes 0;
        // never na (all-na still yields 0.0).
        "cum" => {
            let (src,) = one_source(args, "ta.cum", span)?;
            let mut st = env.ta_state(key, || TaState::Cum { sum: 0.0 });
            if let TaState::Cum { sum } = &mut *st {
                if !src.is_nan() {
                    *sum += src;
                }
                return Ok(Value::Float(*sum));
            }
            Err(state_mismatch(span, tag, "Cum"))
        }
        "crossover" | "crossunder" | "cross" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!("ta.{tag} takes 2 arguments, got {}", args.len()),
                ));
            }
            let (a, b) = (src_val(&args[0]), src_val(&args[1]));
            let kind = match tag {
                "crossover" => CrossKind::Over,
                "crossunder" => CrossKind::Under,
                _ => CrossKind::Either,
            };
            let mut st = env.ta_state(key, || TaState::Cross {
                prev_a: None,
                prev_b: None,
            });
            Ok(Value::Bool(cross_step(&mut st, a, b, kind)))
        }
        "barssince" => {
            let (cond,) = one_source(args, "ta.barssince", span)?;
            let truthy = !cond.is_nan() && cond != 0.0;
            let bar = env.bar_index() as u64;
            let mut st = env.ta_state(key, || TaState::BarsSince { last_true: None });
            if let TaState::BarsSince { last_true } = &mut *st {
                if truthy {
                    *last_true = Some(bar);
                    return Ok(Value::Int(0));
                }
                return Ok(match *last_true {
                    Some(t) => Value::Int((bar - t) as i64),
                    None => Value::Na,
                });
            }
            Err(state_mismatch(span, tag, "BarsSince"))
        }
        "valuewhen" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!("ta.valuewhen takes 2 or 3 arguments, got {}", args.len()),
                ));
            }
            let occurrence = match args.get(2) {
                None => 0usize,
                Some(Value::Na) => 0,
                Some(v) => match period_value(v) {
                    Some(i) if i >= 0 => i as usize,
                    _ => {
                        return Err(EvalError::at(
                            span,
                            "ta.valuewhen: occurrence must be a non-negative integer",
                        ))
                    }
                },
            };
            let cond = src_val(&args[0]);
            let truthy = !cond.is_nan() && cond != 0.0;
            let src = src_val(&args[1]);
            let mut st = env.ta_state(key, || TaState::ValueWhen { hits: Vec::new() });
            if let TaState::ValueWhen { hits } = &mut *st {
                if truthy {
                    hits.push(src);
                }
                if hits.len() > occurrence {
                    let v = hits[hits.len() - 1 - occurrence];
                    return Ok(if v.is_nan() {
                        Value::Na
                    } else {
                        Value::Float(v)
                    });
                }
                return Ok(Value::Na);
            }
            Err(state_mismatch(span, tag, "ValueWhen"))
        }
        "rising" | "falling" => {
            let name = if tag == "rising" {
                "ta.rising"
            } else {
                "ta.falling"
            };
            let (src, len) = source_and_length(args, name, span)?;
            let rising = tag == "rising";
            let mut st = env.ta_state(key, || TaState::Monotonic {
                buf: VecDeque::new(),
            });
            if let TaState::Monotonic { buf, .. } = &mut *st {
                push_window(buf, src, len + 1);
                if buf.len() <= len {
                    return Ok(Value::Bool(false));
                }
                let ok = buf.iter().zip(buf.iter().skip(1)).all(
                    |(a, b)| {
                        if rising {
                            a < b
                        } else {
                            a > b
                        }
                    },
                );
                return Ok(Value::Bool(ok));
            }
            Err(state_mismatch(span, tag, "Monotonic"))
        }
        "highestbars" | "lowestbars" => {
            let want_max = tag == "highestbars";
            let name = if want_max {
                "ta.highestbars"
            } else {
                "ta.lowestbars"
            };
            let (src, len) = bars_args(args, name, want_max, span, env)?;
            let mut st = env.ta_state(key, || TaState::ExtremeIdx {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::ExtremeIdx { buf, .. } = &mut *st else {
                    return Err(state_mismatch(span, tag, "ExtremeIdx"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    // rightmost occurrence wins on ties (matches PYNE/Pine)
                    let mut best: Option<usize> = None;
                    for (i, v) in buf.iter().enumerate() {
                        if v.is_nan() {
                            continue;
                        }
                        let better = match best {
                            None => true,
                            Some(b) => {
                                if want_max {
                                    *v >= buf[b]
                                } else {
                                    *v <= buf[b]
                                }
                            }
                        };
                        if better {
                            best = Some(i);
                        }
                    }
                    match best {
                        None => f64::NAN,
                        Some(i) => {
                            let back = buf.len() - 1 - i;
                            if back == 0 {
                                0.0
                            } else {
                                -(back as f64)
                            }
                        }
                    }
                }
            };
            drop(st);
            Ok(super::make_series(env, series_key, out))
        }
        "wma" => {
            let (src, len) = source_and_length(args, "ta.wma", span)?;
            let mut st = env.ta_state(key, || TaState::Wma {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Wma { buf } = &mut *st {
                push_window(buf, src, len);
                return Ok(to_value(wma_of(buf, len)));
            }
            Err(state_mismatch(span, tag, "Wma"))
        }
        "bb" | "bbw" => {
            let name = if tag == "bb" { "ta.bb" } else { "ta.bbw" };
            if args.len() != 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "`{name}` takes exactly 3 arguments (source, length, mult), got {}",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = int_arg(args, 1, name, span)?;
            let mult = num_arg_at(args, 2, name, span)?;
            let mut st = env.ta_state(key, || TaState::Bb {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Bb { buf } = &mut *st {
                push_window(buf, src, len);
                let bad = buf.len() < len || buf.iter().any(|v| v.is_nan());
                let (mid, up, lo) = if bad {
                    (f64::NAN, f64::NAN, f64::NAN)
                } else {
                    let n = len as f64;
                    let mean = buf.iter().sum::<f64>() / n;
                    let var = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
                    let sd = var.sqrt();
                    (mean, mean + mult * sd, mean - mult * sd)
                };
                if tag == "bb" {
                    let mk = |v: f64| {
                        if v.is_nan() {
                            Value::Na
                        } else {
                            Value::Float(v)
                        }
                    };
                    return Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                        vec![mk(mid), mk(up), mk(lo)],
                    ))));
                }
                if bad || mid == 0.0 {
                    return Ok(Value::Na);
                }
                return Ok(to_value((up - lo) / mid));
            }
            Err(state_mismatch(span, tag, "Bb"))
        }
        "macd" => {
            let name = "ta.macd";
            if args.len() != 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "`{name}` takes exactly 4 arguments (source, fast, slow, signal), got {}",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let fast = int_arg(args, 1, name, span)?;
            let slow = int_arg(args, 2, name, span)?;
            let signal = int_arg(args, 3, name, span)?;
            let mut st = env.ta_state(key, || TaState::Macd {
                fast: EmaSeed::default(),
                slow: EmaSeed::default(),
                signal: EmaSeed::default(),
            });
            if let TaState::Macd {
                fast: fe,
                slow: se,
                signal: ge,
            } = &mut *st
            {
                let f = ema_seed_update(fe, src, fast, 2.0 / (fast as f64 + 1.0));
                let s = ema_seed_update(se, src, slow, 2.0 / (slow as f64 + 1.0));
                let macd = if f.is_nan() || s.is_nan() {
                    f64::NAN
                } else {
                    f - s
                };
                let sig = ema_seed_update(ge, macd, signal, 2.0 / (signal as f64 + 1.0));
                let hist = if macd.is_nan() || sig.is_nan() {
                    f64::NAN
                } else {
                    macd - sig
                };
                let mk = |v: f64| {
                    if v.is_nan() {
                        Value::Na
                    } else {
                        Value::Float(v)
                    }
                };
                return Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                    vec![mk(macd), mk(sig), mk(hist)],
                ))));
            }
            Err(state_mismatch(span, tag, "Macd"))
        }
        "stoch" => {
            // ta.stoch(length) | ta.stoch(kLength, dPeriod) | ta.stoch(source, high, low, length)
            let (src, high, low, len) = match args.len() {
                1 | 2 => {
                    let len = match args.len() {
                        1 => period_value(&args[0]),
                        2 => {
                            // PYNE: both args must be period-like; dPeriod is
                            // accepted and ignored (returns %K only).
                            if is_period_like(&args[0]) && is_period_like(&args[1]) {
                                period_value(&args[0])
                            } else {
                                return Err(EvalError::at(
                                    span,
                                    "ta.stoch expects (length), (kLength, dPeriod) or (source, high, low, length)",
                                ));
                            }
                        }
                        _ => {
                            return Err(EvalError::at(
                                span,
                                format!(
                                    "internal: `ta.{tag}` unexpected argument-count sub-branch"
                                ),
                            ))
                        }
                    };
                    let len = match len {
                        Some(l) => l,
                        None => {
                            return Err(EvalError::at(span, "ta.stoch length must be an integer"))
                        }
                    };
                    let c = context_series_value(env, "close", "ta.stoch", span)?;
                    let h = context_series_value(env, "high", "ta.stoch", span)?;
                    let l = context_series_value(env, "low", "ta.stoch", span)?;
                    (c, h, l, len)
                }
                4 => {
                    let len = match period_value(&args[3]) {
                        Some(l) => l,
                        None => {
                            return Err(EvalError::at(span, "ta.stoch length must be an integer"))
                        }
                    };
                    (src_val(&args[0]), src_val(&args[1]), src_val(&args[2]), len)
                }
                _ => return Err(EvalError::at(
                    span,
                    "ta.stoch expects (length), (kLength, dPeriod) or (source, high, low, length)",
                )),
            };
            if len < 1 {
                // PYNE: non-positive length yields na, not an error.
                return Ok(Value::Na);
            }
            let len = len as usize;
            let mut st = env.ta_state(key, || TaState::Stoch {
                h: VecDeque::with_capacity(len),
                l: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Stoch { h, l } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Stoch"));
                };
                push_window(h, high, len);
                push_window(l, low, len);
                if h.len() < len
                    || l.len() < len
                    || h.iter().any(|v| v.is_nan())
                    || l.iter().any(|v| v.is_nan())
                    || src.is_nan()
                {
                    f64::NAN
                } else {
                    let hh = h.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let ll = l.iter().copied().fold(f64::INFINITY, f64::min);
                    if hh == ll {
                        50.0
                    } else {
                        100.0 * (src - ll) / (hh - ll)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "dmi" => {
            // ta.dmi(diLength, adxSmoothing) — legacy 4-arg (high, low, close, length)
            let (h, l, c, di_len, adx_len) = match args.len() {
                2 => {
                    // PYNE soft-na: any non-integral / < 1 period → [na, na, na]
                    let soft = |v: &Value| period_value(v).filter(|&i| i >= 1).map(|i| i as usize);
                    match (soft(&args[0]), soft(&args[1])) {
                        (Some(di), Some(adx)) => {
                            let h = context_series_value(env, "high", "ta.dmi", span)?;
                            let l = context_series_value(env, "low", "ta.dmi", span)?;
                            let c = context_series_value(env, "close", "ta.dmi", span)?;
                            (h, l, c, di, adx)
                        }
                        _ => {
                            return Ok(triple(f64::NAN, f64::NAN, f64::NAN));
                        }
                    }
                }
                4 => {
                    let di_len = match period_value(&args[3]) {
                        Some(i) if i >= 1 => i as usize,
                        _ => return Ok(triple(f64::NAN, f64::NAN, f64::NAN)),
                    };
                    // na legs are handled inside the DMI legs (PYNE semantics):
                    // DI leg coerces na OHLC to 0.0 for the current bar;
                    // ADX leg keeps na. Only a fully-unusable bar (prev na) skips.
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    (h, l, c, di_len, di_len)
                }
                _ => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "ta.dmi takes (diLength, adxSmoothing) or (high, low, close, length), got {} arguments",
                            args.len()
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Dmi {
                di: Box::new(DmiLeg::default()),
                adx: Box::new(AdxLeg::default()),
            });
            let TaState::Dmi { di, adx } = &mut *st else {
                return Err(state_mismatch(span, tag, "Dmi"));
            };
            let di_alpha = 1.0 / di_len as f64;
            // DI leg: bar 0 / na bars contribute 0.0 DM, na TR.
            let prev_di = di.prev;
            let (tr_di, pdm, mdm) = dm_step(h, l, prev_di, true);
            di.prev = Some((h, l, c));
            let atr = di.atr.step(tr_di, di_len, di_alpha);
            let psd = di.plus_dm.step(pdm, di_len, di_alpha);
            let msd = di.minus_dm.step(mdm, di_len, di_alpha);
            let (plus_di, minus_di) = match atr {
                None => (f64::NAN, f64::NAN),
                Some(0.0) => (0.0, 0.0),
                Some(a) => (
                    100.0 * psd.unwrap_or(0.0) / a,
                    100.0 * msd.unwrap_or(0.0) / a,
                ),
            };
            // ADX leg: bar 0 / na bars contribute na DM, na TR; ADX reports
            // 0.0 until the leg is warm (n >= adx len and its TR RMA seeded).
            let adx_val = adx_leg_step(adx, h, l, c, adx_len);
            drop(st);
            Ok(triple(plus_di, minus_di, adx_val))
        }
        "supertrend" => {
            let (h, l, c, factor, atr_len) = supertrend_args(args, env, span)?;
            let mut st = env.ta_state(key, || TaState::Supertrend {
                seen: false,
                prev_c: None,
                atr: RmaSeed::default(),
            });
            let out = {
                let TaState::Supertrend { seen, prev_c, atr } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Supertrend"));
                };
                let tr = tr_step(h, l, c, seen, prev_c);
                let atr_v = atr.step_skip_nan(tr, atr_len, 1.0 / atr_len as f64);
                // PYNE: na ATR collapses the band onto the mid line.
                let atr_f = atr_v.unwrap_or(0.0);
                let h2 = if h.is_finite() { h } else { 0.0 };
                let l2 = if l.is_finite() { l } else { 0.0 };
                let c2 = if c.is_finite() { c } else { h2 };
                let mid = (h2 + l2) / 2.0;
                let direction: i64 = if c2 >= mid { -1 } else { 1 };
                let value = if direction < 0 {
                    mid - factor * atr_f
                } else {
                    mid + factor * atr_f
                };
                (value, direction)
            };
            drop(st);
            Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                vec![mk_num(out.0), Value::Int(out.1)],
            ))))
        }
        "kc" | "kcw" => {
            let name = if tag == "kc" { "ta.kc" } else { "ta.kcw" };
            let (src, h, l, c, len, mult) = kc_args(args, env, span, name)?;
            let mut st = env.ta_state(key, || TaState::Kc {
                ema: RmaSeed::default(),
                atr: RmaSeed::default(),
                seen: false,
                prev_c: None,
            });
            let (middle, upper, lower) = kc_core(&mut st, src, h, l, c, len, mult, span, tag)?;
            drop(st);
            if tag == "kcw" {
                if middle.is_nan() || upper.is_nan() || lower.is_nan() {
                    return Ok(Value::Na);
                }
                return Ok(Value::Float(upper - lower));
            }
            Ok(triple(middle, upper, lower))
        }
        "linreg" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.linreg takes (source, length) or (source, length, offset), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let length = match period_value(&args[1]) {
                Some(i) => i,
                None => return Err(EvalError::at(span, "ta.linreg length must be an integer")),
            };
            let offset = match args.get(2) {
                None => 0.0,
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => f.trunc(),
                Some(Value::Bool(b)) => *b as i64 as f64,
                Some(Value::Na) => 0.0,
                Some(Value::Series(v)) => v.current().trunc(),
                Some(_) => return Err(EvalError::at(span, "ta.linreg offset must be an integer")),
            };
            if length < 2 {
                // PYNE: length < 2 → na (not an error).
                return Ok(Value::Na);
            }
            let length = length as usize;
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Linreg {
                buf: VecDeque::with_capacity(length),
            });
            let out = {
                let TaState::Linreg { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Linreg"));
                };
                push_window(buf, src, length);
                if buf.len() < length {
                    f64::NAN
                } else {
                    // Skip-na OLS over the valid samples, x = 0..n-1 (PYNE).
                    let valid: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                    let n = valid.len();
                    if n < 2 {
                        f64::NAN
                    } else {
                        let nf = n as f64;
                        let mean_x = (nf - 1.0) / 2.0;
                        let mean_y = valid.iter().sum::<f64>() / nf;
                        let mut sxx = 0.0;
                        let mut sxy = 0.0;
                        for (i, y) in valid.iter().enumerate() {
                            let dx = i as f64 - mean_x;
                            sxx += dx * dx;
                            sxy += dx * (y - mean_y);
                        }
                        let slope = if sxx == 0.0 { 0.0 } else { sxy / sxx };
                        mean_y + slope * ((nf - 1.0 - offset) - mean_x)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "vwma" => {
            let (src, vol, len) = match args.len() {
                1 => {
                    if !is_period_like(&args[0]) {
                        return Err(EvalError::at(
                            span,
                            "ta.vwma takes (source, length), (length) or (source, volume, length)",
                        ));
                    }
                    let len = match period_value(&args[0]) {
                        Some(i) if i >= 1 => i as usize,
                        _ => {
                            return Err(EvalError::at(
                                span,
                                "ta.vwma length must be a positive integer",
                            ))
                        }
                    };
                    let src = context_series_value(env, "close", "ta.vwma", span)?;
                    let vol = context_series_value(env, "volume", "ta.vwma", span)?;
                    (src, vol, len)
                }
                2 => {
                    let len = required_positive(args, 1, "ta.vwma", span)?;
                    let src = src_val(&args[0]);
                    let vol = context_series_value(env, "volume", "ta.vwma", span)?;
                    (src, vol, len)
                }
                3 => {
                    let src = src_val(&args[0]);
                    // A period-like 2nd argument means "use context volume".
                    let vol = if is_period_like(&args[1]) {
                        context_series_value(env, "volume", "ta.vwma", span)?
                    } else {
                        src_val(&args[1])
                    };
                    let len = required_positive(args, 2, "ta.vwma", span)?;
                    (src, vol, len)
                }
                _ => {
                    return Err(EvalError::at(
                        span,
                        "ta.vwma takes (source, length), (length) or (source, volume, length)",
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Vwma {
                src: VecDeque::with_capacity(len),
                vol: VecDeque::with_capacity(len),
                sum_pv: 0.0,
                sum_vol: 0.0,
                na_count: 0,
            });
            let out = {
                let TaState::Vwma {
                    src: sbuf,
                    vol: vbuf,
                    sum_pv,
                    sum_vol,
                    na_count,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Vwma"));
                };
                let pair_na = src.is_nan() || vol.is_nan();
                sbuf.push_back(src);
                vbuf.push_back(vol);
                if !pair_na {
                    *sum_pv += src * vol;
                    *sum_vol += vol;
                } else {
                    *na_count += 1;
                }
                if sbuf.len() > len {
                    let so = sbuf.pop_front().expect("non-empty");
                    let vo = vbuf.pop_front().expect("non-empty");
                    if so.is_nan() || vo.is_nan() {
                        *na_count -= 1;
                    } else {
                        *sum_pv -= so * vo;
                        *sum_vol -= vo;
                    }
                }
                if sbuf.len() < len || *na_count > 0 || *sum_vol == 0.0 {
                    f64::NAN
                } else {
                    *sum_pv / *sum_vol
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "alma" => {
            if args.len() < 2 || args.len() > 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.alma takes (source, length) optionally with offset and sigma, got {} arguments",
                        args.len()
                    ),
                ));
            }
            let length = match period_value(&args[1]) {
                Some(i) => i,
                None => return Err(EvalError::at(span, "ta.alma length must be an integer")),
            };
            if length < 1 {
                // PYNE: non-positive length → na, not an error.
                return Ok(Value::Na);
            }
            let length = length as usize;
            let offset = alma_param(args.get(2), 0.85);
            let sigma = alma_param(args.get(3), 6.0);
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Alma {
                buf: VecDeque::with_capacity(length),
            });
            let out = {
                let TaState::Alma { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Alma"));
                };
                push_window(buf, src, length);
                if buf.len() < length || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    let m = offset * (length as f64 - 1.0);
                    let weights: Vec<f64> = if sigma == 0.0 {
                        // PYNE incremental path: sigma == 0 → equal weights.
                        vec![1.0; length]
                    } else {
                        let s = length as f64 / sigma;
                        (0..length)
                            .map(|i| {
                                let d = i as f64 - m;
                                (-(d * d) / (2.0 * s * s)).exp()
                            })
                            .collect()
                    };
                    let wsum: f64 = weights.iter().sum();
                    if wsum == 0.0 {
                        f64::NAN
                    } else {
                        buf.iter()
                            .zip(weights.iter())
                            .map(|(v, w)| v * w)
                            .sum::<f64>()
                            / wsum
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "swma" => {
            if args.len() != 1 {
                return Err(EvalError::at(
                    span,
                    format!("ta.swma takes 1 argument, got {}", args.len()),
                ));
            }
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Swma {
                buf: VecDeque::with_capacity(4),
            });
            let out = {
                let TaState::Swma { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Swma"));
                };
                push_window(buf, src, 4);
                if buf.len() < 4 || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    (buf[0] + 2.0 * buf[1] + 2.0 * buf[2] + buf[3]) / 6.0
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "dema" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.dema takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.dema", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let alpha = 2.0 / (len as f64 + 1.0);
            let mut st = env.ta_state(key, || TaState::Dema {
                e1: EmaSeed::default(),
                e2: EmaSeed::default(),
            });
            let out = {
                let TaState::Dema { e1, e2 } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Dema"));
                };
                let e1v = ema_seed_update(e1, src, len, alpha);
                let e2v = ema_seed_update(e2, e1v, len, alpha);
                if e1v.is_nan() || e2v.is_nan() {
                    f64::NAN
                } else {
                    2.0 * e1v - e2v
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "tema" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.tema takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.tema", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let alpha = 2.0 / (len as f64 + 1.0);
            let mut st = env.ta_state(key, || TaState::Tema {
                e1: EmaSeed::default(),
                e2: EmaSeed::default(),
                e3: EmaSeed::default(),
            });
            let out = {
                let TaState::Tema { e1, e2, e3 } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Tema"));
                };
                let e1v = ema_seed_update(e1, src, len, alpha);
                let e2v = ema_seed_update(e2, e1v, len, alpha);
                let e3v = ema_seed_update(e3, e2v, len, alpha);
                if e1v.is_nan() || e2v.is_nan() || e3v.is_nan() {
                    f64::NAN
                } else {
                    3.0 * e1v - 3.0 * e2v + e3v
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "hma" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.hma takes (source, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], "ta.hma", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            // PYNE: half = max(1, floor(len / 2)), sqrt_n = max(1, int(sqrt(len))).
            let half = (len / 2).max(1);
            let sqrt_n = ((len as f64).sqrt() as usize).max(1);
            let mut st = env.ta_state(key, || TaState::Hma {
                half: VecDeque::with_capacity(half),
                full: VecDeque::with_capacity(len),
                outer: VecDeque::with_capacity(sqrt_n),
            });
            let out = {
                let TaState::Hma {
                    half: hwin,
                    full,
                    outer,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Hma"));
                };
                push_window(hwin, src, half);
                push_window(full, src, len);
                let wh = wma_of(hwin, half);
                let wf = wma_of(full, len);
                let raw = if wh.is_nan() || wf.is_nan() {
                    f64::NAN
                } else {
                    2.0 * wh - wf
                };
                push_window(outer, raw, sqrt_n);
                wma_of(outer, sqrt_n)
            };
            drop(st);
            Ok(to_value(out))
        }
        "cci" => {
            let name = "ta.cci";
            let (tp, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let h = context_series_value(env, "high", name, span)?;
                    let l = context_series_value(env, "low", name, span)?;
                    let c = context_series_value(env, "close", name, span)?;
                    ((h + l + c) / 3.0, len)
                }
                2 => {
                    let len = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (src_val(&args[0]), len)
                }
                4 => {
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    let len = match period_len(&args[3], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    ((h + l + c) / 3.0, len)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "ta.cci takes (length), (source, length) or (high, low, close, length), got {n} arguments"
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Cci {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Cci { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Cci"));
                };
                push_window(buf, tp, len);
                let count = buf.iter().filter(|v| !v.is_nan()).count();
                if buf.len() < len || count != len {
                    f64::NAN
                } else {
                    let sma = buf.iter().sum::<f64>() / len as f64;
                    let mean_dev = buf.iter().map(|v| (v - sma).abs()).sum::<f64>() / len as f64;
                    if mean_dev == 0.0 {
                        0.0
                    } else {
                        (tp - sma) / (0.015 * mean_dev)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "willr" | "wpr" => {
            let name = if tag == "wpr" { "ta.wpr" } else { "ta.willr" };
            let (h, l, c, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let h = context_series_value(env, "high", name, span)?;
                    let l = context_series_value(env, "low", name, span)?;
                    let c = context_series_value(env, "close", name, span)?;
                    (h, l, c, len)
                }
                4 => {
                    let h = src_val(&args[0]);
                    let l = src_val(&args[1]);
                    let c = src_val(&args[2]);
                    let len = match period_len(&args[3], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (h, l, c, len)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                        "{name} takes (length) or (high, low, close, length), got {n} arguments"
                    ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Willr {
                hh: VecDeque::with_capacity(len),
                ll: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Willr { hh, ll } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Willr"));
                };
                push_window(hh, h, len);
                push_window(ll, l, len);
                let poisoned = hh.iter().chain(ll.iter()).any(|v| v.is_nan());
                if hh.len() < len || poisoned {
                    f64::NAN
                } else {
                    let hh_v = hh.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let ll_v = ll.iter().copied().fold(f64::INFINITY, f64::min);
                    if hh_v == ll_v {
                        0.0
                    } else if c.is_nan() {
                        f64::NAN
                    } else {
                        -100.0 * (hh_v - c) / (hh_v - ll_v)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "sar" => {
            let (high, low, start, increment, maximum) = sar_args(args, env, span)?;
            let mut st = env.ta_state(key, || TaState::Sar {
                started: false,
                emitted: false,
                sar: 0.0,
                ep: 0.0,
                trend: 1,
                af: start,
                l1: 0.0,
                l2: 0.0,
                h1: 0.0,
                h2: 0.0,
            });
            sar_step(&mut st, high, low, start, increment, maximum, span, tag)
        }
        "pivotlow" | "pivothigh" => {
            let is_high = tag == "pivothigh";
            let name = if is_high {
                "ta.pivothigh"
            } else {
                "ta.pivotlow"
            };
            let (src, left, right) = pivot_args(args, is_high, name, span, env)?;
            if left < 0 || right < 0 {
                // PYNE: negative offsets yield na (no error, no state).
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Pivot {
                window: VecDeque::new(),
                n: 0,
                left,
                right,
            });
            pivot_step(&mut st, src, is_high, span, tag)
        }
        "tr" => {
            if !args.is_empty() {
                return Err(EvalError::at(span, "ta.tr takes no arguments"));
            }
            Ok(tr_of_bar(env))
        }
        "atr" => {
            let len = length_arg(args, "ta.atr", span)?;
            let tr = match tr_of_bar(env) {
                Value::Float(f) => f,
                Value::Na => f64::NAN,
                _ => {
                    return Err(EvalError::at(
                        span,
                        format!("internal: `ta.{tag}` expected `tr_of_bar` to return Float or Na"),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Atr {
                prev_atr: None,
                seed: Vec::new(),
            });
            if let TaState::Atr { prev_atr, seed, .. } = &mut *st {
                // TR comes from the OHLCV series history, not from stored state
                return Ok(to_value(rma_seed(
                    seed,
                    prev_atr,
                    tr,
                    len,
                    1.0 / len as f64,
                )));
            }
            Err(state_mismatch(span, tag, "Atr"))
        }
        "rsi" => {
            let (x, len) = source_and_length(args, "ta.rsi", span)?;
            let mut st = env.ta_state(key, || TaState::Rsi {
                prev: None,
                avg_gain: None,
                avg_loss: None,
                seed_gain: Vec::new(),
                seed_loss: Vec::new(),
            });
            Ok(rsi_step(&mut st, x, len))
        }
        // ── slice 31c: remaining bare-alias targets ──────────────────────
        "iii" => {
            let name = "ta.iii";
            let (h, l, c) = match args.len() {
                0 => (
                    context_series_value(env, "high", name, span)?,
                    context_series_value(env, "low", name, span)?,
                    context_series_value(env, "close", name, span)?,
                ),
                n if n >= 3 => (src_val(&args[0]), src_val(&args[1]), src_val(&args[2])),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "{name} takes no arguments or (high, low, close), got {n} arguments"
                        ),
                    ))
                }
            };
            if h.is_nan() || l.is_nan() || c.is_nan() {
                return Ok(Value::Na);
            }
            let tr = h - l;
            Ok(to_value(if tr == 0.0 {
                0.0
            } else {
                (2.0 * c - h - l) / tr
            }))
        }
        "pivot_point_levels" => {
            let name = "ta.pivot_point_levels";
            if args.is_empty() {
                return Err(EvalError::at(
                    span,
                    format!("{name} takes (type, anchor[, developing]) or (high, low, close[, is_traditional])"),
                ));
            }
            if let Value::Str(ptype) = &args[0] {
                let h = context_series_value(env, "high", name, span)?;
                let l = context_series_value(env, "low", name, span)?;
                let c = context_series_value(env, "close", name, span)?;
                if h.is_nan() || l.is_nan() || c.is_nan() {
                    return Ok(num_array(&[]));
                }
                return Ok(num_array(&pivot_levels_for_type(ptype, h, l, c)));
            }
            if args.len() < 3 {
                return Err(EvalError::at(
                    span,
                    format!("{name} takes (type, anchor[, developing]) or (high, low, close[, is_traditional])"),
                ));
            }
            let h = num_arg_at(args, 0, name, span)?;
            let l = num_arg_at(args, 1, name, span)?;
            let c = num_arg_at(args, 2, name, span)?;
            if h.is_nan() || l.is_nan() || c.is_nan() {
                return Ok(Value::Na);
            }
            let traditional = match args.get(3) {
                None => true,
                Some(v) => value_truthy(v),
            };
            let ptype = if traditional {
                "Traditional"
            } else {
                "Fibonacci"
            };
            Ok(num_array(&pivot_levels_for_type(ptype, h, l, c)))
        }
        // `dev`/`cmo` inherit the engine's established bare semantics from
        // slice 31b: `(source[, length])` with Kaufman-style defaults (dev 20,
        // cmo 14), a non-positive integral length is `na`, a non-integral one
        // is an error, and the window is strict on `na`. The bare names now
        // route here through `bare_alias`.
        "dev" => {
            let (src, len) = legacy_style_source_length(args, "dev", 20, span)?;
            let Some(len) = len else {
                return Ok(Value::Na);
            };
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    let mean = buf.iter().sum::<f64>() / len as f64;
                    buf.iter().map(|v| (v - mean).abs()).sum::<f64>() / len as f64
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "variance" => {
            let (src, len) = source_and_length(args, "ta.variance", span)?;
            if len <= 1 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    let n = len as f64;
                    let s: f64 = buf.iter().sum();
                    let ss: f64 = buf.iter().map(|v| v * v).sum();
                    ((ss - s * s / n) / n).max(0.0)
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "median" => {
            let (src, len) = source_and_length(args, "ta.median", span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    let valid: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                    median_of(&valid).unwrap_or(f64::NAN)
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "mode" => {
            let (src, len) = source_and_length(args, "ta.mode", span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    let valid: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                    mode_of(&valid).unwrap_or(f64::NAN)
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "cog" => {
            let (src, len) = source_and_length(args, "ta.cog", span)?;
            if len < 1 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    let den: f64 = buf.iter().copied().filter(|v| !v.is_nan()).sum();
                    if den == 0.0 {
                        f64::NAN
                    } else {
                        let num: f64 = buf
                            .iter()
                            .rev()
                            .enumerate()
                            .filter(|(_, v)| !v.is_nan())
                            .map(|(i, v)| (i + 1) as f64 * v)
                            .sum();
                        -num / den
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "rci" => {
            let (src, len) = source_and_length(args, "ta.rci", span)?;
            if len < 2 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    let window: Vec<f64> = buf.iter().copied().collect();
                    spearman_rho(&window).unwrap_or(f64::NAN)
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "cmo" => {
            let (src, len) = legacy_style_source_length(args, "cmo", 14, span)?;
            let Some(len) = len else {
                return Ok(Value::Na);
            };
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len + 1),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len + 1);
                if buf.len() < len + 1 || buf.iter().any(|v| v.is_nan()) {
                    f64::NAN
                } else {
                    let mut up = 0.0;
                    let mut down = 0.0;
                    let mut prev: Option<f64> = None;
                    for &v in buf.iter() {
                        if let Some(p) = prev {
                            let diff = v - p;
                            if diff > 0.0 {
                                up += diff;
                            } else {
                                down += -diff;
                            }
                        }
                        prev = Some(v);
                    }
                    let denom = up + down;
                    if denom == 0.0 {
                        0.0
                    } else {
                        100.0 * (up - down) / denom
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "percentrank" => {
            let (src, len) = source_and_length(args, "ta.percentrank", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                if buf.len() < len || src.is_nan() || buf.iter().any(|v| v.is_nan()) {
                    buf.push_back(src);
                    if buf.len() > len {
                        buf.pop_front();
                    }
                    f64::NAN
                } else {
                    let count = buf.iter().filter(|v| **v <= src).count();
                    buf.push_back(src);
                    if buf.len() > len {
                        buf.pop_front();
                    }
                    100.0 * count as f64 / len as f64
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "percentile_linear_interpolation" | "percentile_nearest_rank" => {
            let name = if tag == "percentile_linear_interpolation" {
                "ta.percentile_linear_interpolation"
            } else {
                "ta.percentile_nearest_rank"
            };
            if args.len() != 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "{name} takes (source, length, percentage), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = int_arg(args, 1, name, span)?;
            let pct = num_arg_at(args, 2, name, span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::Window { buf } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Window"));
                };
                push_window(buf, src, len);
                if buf.len() < len {
                    f64::NAN
                } else {
                    let mut valid: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                    valid.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    if valid.is_empty() {
                        f64::NAN
                    } else if tag == "percentile_linear_interpolation" {
                        pct_linear(&valid, pct).unwrap_or(f64::NAN)
                    } else {
                        pct_nearest(&valid, pct).unwrap_or(f64::NAN)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "correlation" => {
            let name = "ta.correlation";
            if args.len() != 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "{name} takes (source1, source2, length), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let a = src_val(&args[0]);
            let b = src_val(&args[1]);
            let len = int_arg(args, 2, name, span)?;
            if len < 2 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            let out = {
                let TaState::TwoWindow { a: wa, b: wb } = &mut *st else {
                    return Err(state_mismatch(span, tag, "TwoWindow"));
                };
                push_window(wa, a, len);
                push_window(wb, b, len);
                if wa.len() < len {
                    f64::NAN
                } else {
                    let pairs: Vec<(f64, f64)> = wa
                        .iter()
                        .zip(wb.iter())
                        .filter(|(x, y)| !x.is_nan() && !y.is_nan())
                        .map(|(x, y)| (*x, *y))
                        .collect();
                    if pairs.len() < 2 {
                        f64::NAN
                    } else {
                        let xs: Vec<f64> = pairs.iter().map(|p| p.0).collect();
                        let ys: Vec<f64> = pairs.iter().map(|p| p.1).collect();
                        pearson(&xs, &ys).unwrap_or(f64::NAN)
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "mfi" => {
            let name = "ta.mfi";
            let (h, l, c, v, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (
                        context_series_value(env, "high", name, span)?,
                        context_series_value(env, "low", name, span)?,
                        context_series_value(env, "close", name, span)?,
                        context_series_value(env, "volume", name, span)?,
                        len,
                    )
                }
                2 => {
                    let len = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let s = src_val(&args[0]);
                    (
                        s,
                        s,
                        s,
                        context_series_value(env, "volume", name, span)?,
                        len,
                    )
                }
                5 => {
                    let len = match period_len(&args[4], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (
                        src_val(&args[0]),
                        src_val(&args[1]),
                        src_val(&args[2]),
                        src_val(&args[3]),
                        len,
                    )
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "{name} takes (length), (source, length) or (high, low, close, volume, length), got {n} arguments"
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Mfi {
                tps: VecDeque::with_capacity(len + 1),
                mfs: VecDeque::with_capacity(len + 1),
            });
            let out = {
                let TaState::Mfi { tps, mfs } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Mfi"));
                };
                mfi_step(tps, mfs, h, l, c, v, len)
            };
            drop(st);
            Ok(to_value(out))
        }
        "kama" => {
            let name = "ta.kama";
            if args.len() < 2 || args.len() > 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "{name} takes (source, length[, fast, slow]), got {} arguments",
                        args.len()
                    ),
                ));
            }
            let src = src_val(&args[0]);
            let len = match period_len(&args[1], name, span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let fast = if args.len() >= 3 {
                int_arg(args, 2, name, span)?
            } else {
                2
            };
            let slow = if args.len() >= 4 {
                int_arg(args, 3, name, span)?
            } else {
                30
            };
            let mut st = env.ta_state(key, || TaState::Kama {
                prices: VecDeque::with_capacity(len + 1),
                diffs: VecDeque::with_capacity(len),
                vol: 0.0,
                kama: None,
                seeded: false,
                bars: 0,
            });
            let out = {
                let TaState::Kama {
                    prices,
                    diffs,
                    vol,
                    kama,
                    seeded,
                    bars,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Kama"));
                };
                kama_step(prices, diffs, vol, kama, seeded, bars, src, len, fast, slow)
            };
            drop(st);
            Ok(to_value(out))
        }
        "tsi" => {
            let name = "ta.tsi";
            let (src, short, long) = match args.len() {
                2 if is_period_like(&args[0]) && is_period_like(&args[1]) => {
                    let short = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let long = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (context_series_value(env, "close", name, span)?, short, long)
                }
                3 => {
                    let short = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let long = match period_len(&args[2], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (src_val(&args[0]), short, long)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "{name} takes (short, long) or (source, short, long), got {n} arguments"
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Tsi {
                prev: None,
                n: 0,
                e1: EmaSeed::default(),
                e2: EmaSeed::default(),
                a1: EmaSeed::default(),
                a2: EmaSeed::default(),
                value: None,
            });
            let out = {
                let TaState::Tsi {
                    prev,
                    n,
                    e1,
                    e2,
                    a1,
                    a2,
                    value,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Tsi"));
                };
                tsi_step(prev, n, e1, e2, a1, a2, value, src, long, short)
            };
            drop(st);
            Ok(to_value(out))
        }
        "accdist" | "ad" => {
            let name = if tag == "ad" { "ta.ad" } else { "ta.accdist" };
            let (h, l, c, v) = match args.len() {
                0 => (
                    context_series_value(env, "high", name, span)?,
                    context_series_value(env, "low", name, span)?,
                    context_series_value(env, "close", name, span)?,
                    context_series_value(env, "volume", name, span)?,
                ),
                n if n >= 4 => (
                    src_val(&args[0]),
                    src_val(&args[1]),
                    src_val(&args[2]),
                    src_val(&args[3]),
                ),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("{name} takes no arguments or (high, low, close, volume), got {n} arguments"),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::AccDist { ad: 0.0 });
            let out = {
                let TaState::AccDist { ad } = &mut *st else {
                    return Err(state_mismatch(span, tag, "AccDist"));
                };
                if h.is_nan() || l.is_nan() || c.is_nan() {
                    *ad
                } else {
                    let vol = if v.is_nan() { 0.0 } else { v };
                    let rng = h - l;
                    let clv = if rng == 0.0 {
                        0.0
                    } else {
                        ((c - l) - (h - c)) / rng
                    };
                    *ad += clv * vol;
                    *ad
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "obv" => {
            let name = "ta.obv";
            let (c, v) = match args.len() {
                0 => (
                    context_series_value(env, "close", name, span)?,
                    context_series_value(env, "volume", name, span)?,
                ),
                2 => (src_val(&args[0]), src_val(&args[1])),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("{name} takes no arguments or (close, volume), got {n} arguments"),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Obv {
                obv: 0.0,
                prev: None,
                bars: 0,
            });
            let out = {
                let TaState::Obv { obv, prev, bars } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Obv"));
                };
                *bars += 1;
                if *bars < 3 {
                    *prev = finite_opt(c);
                    *obv = 0.0;
                    0.0
                } else {
                    let cf = finite_opt(c);
                    let vf = finite_opt(v);
                    if let (Some(cur), Some(p), Some(vol)) = (cf, *prev, vf) {
                        if cur > p {
                            *obv += vol;
                        } else if cur < p {
                            *obv -= vol;
                        }
                    }
                    if cf.is_some() {
                        *prev = cf;
                    }
                    *obv
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "wad" => {
            let name = "ta.wad";
            let (h, l, c, v) = match args.len() {
                0 => (
                    context_series_value(env, "high", name, span)?,
                    context_series_value(env, "low", name, span)?,
                    context_series_value(env, "close", name, span)?,
                    context_series_value(env, "volume", name, span)?,
                ),
                n if n >= 4 => (
                    src_val(&args[0]),
                    src_val(&args[1]),
                    src_val(&args[2]),
                    src_val(&args[3]),
                ),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("{name} takes no arguments or (high, low, close, volume), got {n} arguments"),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Wad {
                wad: 0.0,
                prev_c: None,
                started: false,
            });
            let out = {
                let TaState::Wad {
                    wad,
                    prev_c,
                    started,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Wad"));
                };
                wad_step(wad, prev_c, started, h, l, c, v)
            };
            drop(st);
            Ok(to_value(out))
        }
        "wvad" => {
            let name = "ta.wvad";
            let (h, l, c, v, len) = match args.len() {
                0 => (
                    context_series_value(env, "high", name, span)?,
                    context_series_value(env, "low", name, span)?,
                    context_series_value(env, "close", name, span)?,
                    context_series_value(env, "volume", name, span)?,
                    20usize,
                ),
                1 if is_period_like(&args[0]) => {
                    let len = match period_len(&args[0], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    (
                        context_series_value(env, "high", name, span)?,
                        context_series_value(env, "low", name, span)?,
                        context_series_value(env, "close", name, span)?,
                        context_series_value(env, "volume", name, span)?,
                        len,
                    )
                }
                n if n >= 4 => {
                    let len = if n > 4 {
                        match period_len(&args[4], name, span)? {
                            Some(l) => l,
                            None => return Ok(Value::Na),
                        }
                    } else {
                        20
                    };
                    (
                        src_val(&args[0]),
                        src_val(&args[1]),
                        src_val(&args[2]),
                        src_val(&args[3]),
                        len,
                    )
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "{name} takes [high, low, close, volume,] period, got {n} arguments"
                        ),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::Wvad {
                wad: 0.0,
                prev_c: None,
                started: false,
                vols: VecDeque::with_capacity(len),
                vol_sum: 0.0,
            });
            let out = {
                let TaState::Wvad {
                    wad,
                    prev_c,
                    started,
                    vols,
                    vol_sum,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Wvad"));
                };
                let w = wad_step(wad, prev_c, started, h, l, c, v);
                if len == 0 {
                    0.0
                } else {
                    let vv = if v.is_nan() { 0.0 } else { v };
                    push_window(vols, vv, len);
                    *vol_sum = vols.iter().sum();
                    if *vol_sum > 0.0 {
                        w / *vol_sum
                    } else {
                        0.0
                    }
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        "nvi" | "pvi" => {
            let name = if tag == "nvi" { "ta.nvi" } else { "ta.pvi" };
            let (c, v) = match args.len() {
                0 => (
                    context_series_value(env, "close", name, span)?,
                    context_series_value(env, "volume", name, span)?,
                ),
                n if n >= 2 => (src_val(&args[0]), src_val(&args[1])),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("{name} takes no arguments or (close, volume), got {n} arguments"),
                    ))
                }
            };
            let up = tag == "pvi";
            let mut st = env.ta_state(key, || TaState::CumIndex {
                value: 1000.0,
                prev_c: None,
                prev_v: None,
                started: false,
            });
            let out = {
                let TaState::CumIndex {
                    value,
                    prev_c,
                    prev_v,
                    started,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "CumIndex"));
                };
                cum_index_step(value, prev_c, prev_v, started, c, v, up)
            };
            drop(st);
            Ok(to_value(out))
        }
        "pvt" | "vpt" => {
            let name = if tag == "vpt" { "ta.vpt" } else { "ta.pvt" };
            if args.len() > 1 {
                return Err(EvalError::at(
                    span,
                    format!("{name} takes at most 1 argument, got {}", args.len()),
                ));
            }
            let c = context_series_value(env, "close", name, span)?;
            let v = context_series_value(env, "volume", name, span)?;
            let mut st = env.ta_state(key, || TaState::Pvt {
                value: 0.0,
                prev_c: None,
                started: false,
            });
            let out = {
                let TaState::Pvt {
                    value,
                    prev_c,
                    started,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Pvt"));
                };
                pvt_step(value, prev_c, started, c, v)
            };
            drop(st);
            Ok(to_value(out))
        }
        "vwap" => {
            let name = "ta.vwap";
            let (src, anchor, mult) = match args.len() {
                0 => {
                    let src = match env.get("hlc3") {
                        Some(Value::Series(s)) => s.current(),
                        Some(Value::Int(i)) => *i as f64,
                        Some(Value::Float(f)) => *f,
                        _ => context_series_value(env, "close", name, span)?,
                    };
                    (src, None, None)
                }
                1 => (src_val(&args[0]), None, None),
                2 => (src_val(&args[0]), Some(&args[1]), None),
                3 => (src_val(&args[0]), Some(&args[1]), Some(&args[2])),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("{name} takes [source[, anchor[, stdev_mult]]], got {n} arguments"),
                    ))
                }
            };
            let vol = context_series_value(env, "volume", name, span)?;
            // Default anchor is the UTC day; read the clock before borrowing
            // the call-site state (the state borrow keeps `env` busy).
            let time_day = match env.get("time") {
                Some(Value::Series(s)) => {
                    let t = s.current();
                    if t.is_nan() {
                        None
                    } else {
                        Some((t / 86_400_000.0).floor())
                    }
                }
                _ => None,
            };
            let mut st = env.ta_state(key, || TaState::Vwap {
                cum_pv: 0.0,
                cum_v: 0.0,
                cum_p2v: 0.0,
                day: None,
            });
            let out = {
                let TaState::Vwap {
                    cum_pv,
                    cum_v,
                    cum_p2v,
                    day,
                } = &mut *st
                else {
                    return Err(state_mismatch(span, tag, "Vwap"));
                };
                vwap_step(
                    cum_pv, cum_v, cum_p2v, day, src, vol, anchor, mult, time_day,
                )
            };
            drop(st);
            Ok(match out {
                VwapOut::Value(v) => to_value(v),
                VwapOut::Bands(a, b, c) => triple(a, b, c),
            })
        }
        // ── slice 32a: rolling aggregates ───────────────────────────────
        // `ta.sum(source, length)` — strict rolling sum (PYNE
        // `_sum_inc_update`): full window required, any na poisons it.
        "sum" => {
            if args.len() != 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.sum takes 2 arguments (source, length), got {}",
                        args.len()
                    ),
                ));
            }
            let len = match period_len(&args[1], "ta.sum", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let src = src_val(&args[0]);
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, src, len);
                return Ok(to_value(strict_window_sum(buf, len)));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.range(n)` — highest(high, n) - lowest(low, n) from the chart;
        // `ta.range(source, n)` — highest(source, n) - lowest(source, n).
        // Both legs use the na-skipping highest/lowest window rule.
        "range" => {
            let (hi_src, lo_src, len) = match args.len() {
                1 => {
                    let len = match period_len(&args[0], "ta.range", span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let hi = context_series_value(env, "high", "ta.range", span)?;
                    let lo = context_series_value(env, "low", "ta.range", span)?;
                    (hi, lo, len)
                }
                2 => {
                    let len = match period_len(&args[1], "ta.range", span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let src = src_val(&args[0]);
                    (src, src, len)
                }
                n => {
                    return Err(EvalError::at(
                        span,
                        format!("ta.range takes a length, or (source, length), got {n} arguments"),
                    ))
                }
            };
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            if let TaState::TwoWindow { a, b } = &mut *st {
                push_window(a, hi_src, len);
                push_window(b, lo_src, len);
                return Ok(to_value(
                    window_extreme(a, len, true) - window_extreme(b, len, false),
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.max` / `ta.min` — aliases of highest/lowest. The 1-argument
        // form is PYNE's full-history extension (`ta.max(series)`): it takes
        // the extreme of every sample seen at this call site, skipping na.
        "max" | "min" => {
            let want_max = tag == "max";
            let name = if want_max { "ta.max" } else { "ta.min" };
            match args.len() {
                1 => {
                    let src = src_val(&args[0]);
                    let mut st = env.ta_state(key, || TaState::Window {
                        buf: VecDeque::new(),
                    });
                    if let TaState::Window { buf } = &mut *st {
                        buf.push_back(src);
                        return Ok(to_value(history_extreme(buf, want_max)));
                    }
                    Err(state_mismatch(span, tag, "Window"))
                }
                2 => {
                    let len = match period_len(&args[1], name, span)? {
                        Some(l) => l,
                        None => return Ok(Value::Na),
                    };
                    let src = src_val(&args[0]);
                    let mut st = env.ta_state(key, || TaState::Extreme {
                        buf: VecDeque::with_capacity(len),
                    });
                    if let TaState::Extreme { buf } = &mut *st {
                        push_window(buf, src, len);
                        return Ok(to_value(window_extreme(buf, len, want_max)));
                    }
                    Err(state_mismatch(span, tag, "Extreme"))
                }
                n => Err(EvalError::at(
                    span,
                    format!("{name} takes (source) or (source, length), got {n} arguments"),
                )),
            }
        }
        // `ta.adx` — standalone ADX (same leg as `ta.dmi`'s third output).
        "adx" => {
            let (h, l, c, len) = adx_args(args, env, span)?;
            let Some(len) = len else {
                return Ok(Value::Float(0.0));
            };
            let mut st = env.ta_state(key, || TaState::Adx(Box::default()));
            let out = match &mut *st {
                TaState::Adx(leg) => adx_leg_step(leg, h, l, c, len),
                _ => return Err(state_mismatch(span, tag, "Adx")),
            };
            drop(st);
            Ok(Value::Float(out))
        }
        // `ta.ao([fast[, slow]])` — Awesome Oscillator:
        // sma(hl2, fast) - sma(hl2, slow), defaults 5 / 34.
        "ao" => {
            if args.len() > 2 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.ao takes at most 2 arguments (fast, slow), got {}",
                        args.len()
                    ),
                ));
            }
            // PYNE ignores non-period-like args and keeps the default.
            let period_or = |v: Option<&Value>, default: usize| -> usize {
                v.and_then(period_value)
                    .filter(|i| *i >= 1)
                    .map_or(default, |i| i as usize)
            };
            let fast = period_or(args.first(), 5);
            let slow = period_or(args.get(1), 34);
            let hl2 = context_series_value(env, "hl2", "ta.ao", span)?;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(fast),
                b: VecDeque::with_capacity(slow),
            });
            if let TaState::TwoWindow { a, b } = &mut *st {
                push_window(a, hl2, fast);
                push_window(b, hl2, slow);
                return Ok(to_value(
                    strict_window_mean(a, fast) - strict_window_mean(b, slow),
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.aroon([length])` — classic Aroon pair `[aroonDown, aroonUp]`
        // over a `length + 1` high/low window. Ties pick the oldest sample
        // (PYNE `max(range(n), key=...)` first-occurrence rule). A Pine
        // tuple is an array here, so warm-up is `[na, na]`.
        "aroon" => {
            if args.len() > 1 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.aroon takes at most 1 argument (length), got {}",
                        args.len()
                    ),
                ));
            }
            let length = args.first().and_then(period_value).unwrap_or(14);
            if length <= 0 {
                return Ok(pair(f64::NAN, f64::NAN));
            }
            let length = length as usize;
            let window_n = length + 1;
            let h = context_series_value(env, "high", "ta.aroon", span)?;
            let l = context_series_value(env, "low", "ta.aroon", span)?;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(window_n),
                b: VecDeque::with_capacity(window_n),
            });
            if let TaState::TwoWindow { a, b } = &mut *st {
                push_window(a, h, window_n);
                push_window(b, l, window_n);
                if a.len() < window_n || b.len() < window_n {
                    return Ok(pair(f64::NAN, f64::NAN));
                }
                let hh_i = arg_extreme_first(a, true);
                let ll_i = arg_extreme_first(b, false);
                let bars_since_hh = (window_n - 1) - hh_i;
                let bars_since_ll = (window_n - 1) - ll_i;
                let n = length as f64;
                let up = 100.0 * (n - bars_since_hh as f64) / n;
                let down = 100.0 * (n - bars_since_ll as f64) / n;
                return Ok(pair(down, up));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.uo(length1, length2, length3)` — Ultimate Oscillator
        // (PYNE `_uo_inc_update`): weighted 4/2/1 averages of buying
        // pressure over true range.
        "uo" => {
            if args.len() != 3 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.uo takes 3 arguments (length1, length2, length3), got {}",
                        args.len()
                    ),
                ));
            }
            let mut lens = [0usize; 3];
            for (i, slot) in lens.iter_mut().enumerate() {
                match period_len(&args[i], "ta.uo", span)? {
                    Some(l) => *slot = l,
                    None => return Ok(Value::Na),
                }
            }
            let need = lens[0].max(lens[1]).max(lens[2]);
            let h = context_series_value(env, "high", "ta.uo", span)?;
            let l = context_series_value(env, "low", "ta.uo", span)?;
            let c = context_series_value(env, "close", "ta.uo", span)?;
            let mut st = env.ta_state(key, || TaState::Uo {
                prev: None,
                pairs: VecDeque::with_capacity(need),
            });
            let out = {
                let TaState::Uo { prev, pairs } = &mut *st else {
                    return Err(state_mismatch(span, tag, "Uo"));
                };
                let p = *prev;
                *prev = Some(c);
                let (bp, tr) = match p {
                    Some(pf) if !pf.is_nan() && !h.is_nan() && !l.is_nan() && !c.is_nan() => {
                        let low_ref = if l < pf { l } else { pf };
                        let high_ref = if h > pf { h } else { pf };
                        (c - low_ref, high_ref - low_ref)
                    }
                    _ => (f64::NAN, f64::NAN),
                };
                pairs.push_back((bp, tr));
                if pairs.len() > need {
                    pairs.pop_front();
                }
                if pairs.len() < need {
                    f64::NAN
                } else {
                    let a1 = uo_avg(pairs, lens[0]);
                    let a2 = uo_avg(pairs, lens[1]);
                    let a3 = uo_avg(pairs, lens[2]);
                    100.0 * (4.0 * a1 + 2.0 * a2 + a3) / 7.0
                }
            };
            drop(st);
            Ok(to_value(out))
        }
        // `ta.cmf(period)` / `ta.cmf(close, high, low, volume, period)` —
        // Chaikin Money Flow. Partial windows are allowed (PYNE); a zero
        // volume sum yields 0.0.
        "cmf" => {
            let (len, explicit) = match args.len() {
                1 => (period_len(&args[0], "ta.cmf", span)?, None),
                5 => (
                    period_len(&args[4], "ta.cmf", span)?,
                    Some((
                        src_val(&args[0]),
                        src_val(&args[1]),
                        src_val(&args[2]),
                        src_val(&args[3]),
                    )),
                ),
                n => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "ta.cmf takes a period, or (close, high, low, volume, period), got {n} arguments"
                        ),
                    ))
                }
            };
            let Some(len) = len else {
                return Ok(Value::Na);
            };
            let (c, h, l, v) = match explicit {
                Some(ohlcv) => ohlcv,
                None => (
                    context_series_value(env, "close", "ta.cmf", span)?,
                    context_series_value(env, "high", "ta.cmf", span)?,
                    context_series_value(env, "low", "ta.cmf", span)?,
                    context_series_value(env, "volume", "ta.cmf", span)?,
                ),
            };
            let clv = if h.is_nan() || l.is_nan() || c.is_nan() {
                0.0
            } else {
                let rng = h - l;
                if rng == 0.0 {
                    0.0
                } else {
                    ((c - l) - (h - c)) / rng
                }
            };
            let vv = if v.is_nan() { 0.0 } else { v };
            let mf = clv * vv;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            if let TaState::TwoWindow { a, b } = &mut *st {
                push_window(a, mf, len);
                push_window(b, vv, len);
                let vol_sum: f64 = b.iter().sum();
                let mf_sum: f64 = a.iter().sum();
                return Ok(to_value(if vol_sum > 0.0 { mf_sum / vol_sum } else { 0.0 }));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.dpo(length)` — Detrended Price Oscillator:
        // close[length/2 + 1] - sma(close, length), strict window.
        "dpo" => {
            if args.len() != 1 {
                return Err(EvalError::at(
                    span,
                    format!("ta.dpo takes 1 argument (length), got {}", args.len()),
                ));
            }
            let len = match period_len(&args[0], "ta.dpo", span)? {
                Some(l) => l,
                None => return Ok(Value::Na),
            };
            let close = context_series_value(env, "close", "ta.dpo", span)?;
            let disp = len / 2 + 1;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, close, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let window: Vec<f64> = buf.iter().copied().collect();
                let sma = window.iter().sum::<f64>() / len as f64;
                let displaced = window[window.len() - disp];
                return Ok(to_value(displaced - sma));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.kst(length1..length4)` — Know Sure Thing: weighted sum of
        // ROC(length) over close, weights 1..4, divided by 10.
        "kst" => {
            if args.len() != 4 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "ta.kst takes 4 arguments (length1, length2, length3, length4), got {}",
                        args.len()
                    ),
                ));
            }
            let mut lens = [0usize; 4];
            for (i, slot) in lens.iter_mut().enumerate() {
                match period_len(&args[i], "ta.kst", span)? {
                    Some(l) => *slot = l,
                    None => return Ok(Value::Na),
                }
            }
            let keep = *lens.iter().max().unwrap_or(&1);
            let close = context_series_value(env, "close", "ta.kst", span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(keep),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, close, keep);
                if buf.len() < keep || close.is_nan() {
                    return Ok(Value::Na);
                }
                let window: Vec<f64> = buf.iter().copied().collect();
                let mut total = 0.0;
                for (i, &l) in lens.iter().enumerate() {
                    let base = window[window.len() - l];
                    if base.is_nan() {
                        return Ok(Value::Na);
                    }
                    let roc = if base == 0.0 {
                        0.0
                    } else {
                        (close - base) / base * 100.0
                    };
                    total += roc * (i as f64 + 1.0);
                }
                return Ok(to_value(total / 10.0));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // ── slice 33a: Pyne indicator remainder under `ta.*` ──────────
        // `ta.bb_pct(length=20, mult=2.0)` — Bollinger %B:
        // 100*(close-lower)/(upper-lower), clamped to [0, 100]; flat → 50.
        "bb_pct" => {
            check_arity(args, 0, 2, "ta.bb_pct", span)?;
            let len = period_or(args, 0, 20, "ta.bb_pct", span)?;
            let mult = number_or(args, 1, 2.0, "ta.bb_pct", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let close = context_series_value(env, "close", "ta.bb_pct", span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, close, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let mean = buf.iter().sum::<f64>() / len as f64;
                let var = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / len as f64;
                let sd = var.sqrt();
                let upper = mean + mult * sd;
                let lower = mean - mult * sd;
                if upper == lower {
                    return Ok(Value::Float(50.0));
                }
                let pct = 100.0 * (close - lower) / (upper - lower);
                return Ok(to_value(pct.clamp(0.0, 100.0)));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.apo(source, fast=12, slow=26)` — Absolute Price Oscillator:
        // ema(source, fast) - ema(source, slow), SMA-seeded.
        "apo" => {
            check_arity(args, 1, 3, "ta.apo", span)?;
            let src = src_val(&args[0]);
            let fast = period_or(args, 1, 12, "ta.apo", span)?;
            let slow = period_or(args, 2, 26, "ta.apo", span)?;
            if fast == 0 || slow == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Apo {
                fast: EmaSeed::default(),
                slow: EmaSeed::default(),
            });
            if let TaState::Apo { fast: f, slow: s } = &mut *st {
                let fv = ema_seed_update(f, src, fast, 2.0 / (fast as f64 + 1.0));
                let sv = ema_seed_update(s, src, slow, 2.0 / (slow as f64 + 1.0));
                return Ok(to_value(fv - sv));
            }
            Err(state_mismatch(span, tag, "Apo"))
        }
        // `ta.emv(length=14)` — ease of movement, SMA-smoothed over the last
        // `length` valid samples; na/zero-volume/zero-height bars are skipped.
        "emv" => {
            check_arity(args, 0, 1, "ta.emv", span)?;
            let len = period_or(args, 0, 14, "ta.emv", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", "ta.emv", span)?;
            let low = context_series_value(env, "low", "ta.emv", span)?;
            let volume = context_series_value(env, "volume", "ta.emv", span)?;
            let mut st = env.ta_state(key, || TaState::Emv {
                prev_h: None,
                prev_l: None,
                window: VecDeque::with_capacity(len),
            });
            if let TaState::Emv {
                prev_h,
                prev_l,
                window,
            } = &mut *st
            {
                let box_height = high - low;
                let sample = match (*prev_h, *prev_l) {
                    (Some(ph), Some(pl))
                        if !high.is_nan()
                            && !low.is_nan()
                            && !volume.is_nan()
                            && !ph.is_nan()
                            && !pl.is_nan()
                            && volume != 0.0
                            && box_height != 0.0 =>
                    {
                        let distance = (high + low) * 0.5 - (ph + pl) * 0.5;
                        Some(distance * box_height / volume)
                    }
                    _ => None,
                };
                if !high.is_nan() {
                    *prev_h = Some(high);
                }
                if !low.is_nan() {
                    *prev_l = Some(low);
                }
                if let Some(s) = sample {
                    push_window(window, s, len);
                }
                if window.len() < len {
                    return Ok(Value::Na);
                }
                return Ok(to_value(window.iter().sum::<f64>() / len as f64));
            }
            Err(state_mismatch(span, tag, "Emv"))
        }
        // `ta.stochrsi(rsi_length=14, stoch_length=14)` — Wilder RSI, then
        // %K over the last `stoch_length` valid RSI values; flat range → 50.
        "stochrsi" => {
            check_arity(args, 0, 2, "ta.stochrsi", span)?;
            let rsi_len = period_or(args, 0, 14, "ta.stochrsi", span)?;
            let stoch_len = period_or(args, 1, 14, "ta.stochrsi", span)?;
            if rsi_len == 0 || stoch_len == 0 {
                return Ok(Value::Na);
            }
            let close = context_series_value(env, "close", "ta.stochrsi", span)?;
            let mut st = env.ta_state(key, || TaState::StochRsi {
                rsi: Box::new(TaState::Rsi {
                    prev: None,
                    avg_gain: None,
                    avg_loss: None,
                    seed_gain: Vec::new(),
                    seed_loss: Vec::new(),
                }),
                ring: VecDeque::with_capacity(stoch_len),
            });
            if let TaState::StochRsi { rsi, ring } = &mut *st {
                let rsi_f = match rsi_step(rsi.as_mut(), close, rsi_len) {
                    Value::Float(f) => f,
                    _ => return Ok(Value::Na),
                };
                push_window(ring, rsi_f, stoch_len);
                if ring.len() < stoch_len {
                    return Ok(Value::Na);
                }
                let hi = ring.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let lo = ring.iter().copied().fold(f64::INFINITY, f64::min);
                let range = hi - lo;
                if range == 0.0 {
                    return Ok(Value::Float(50.0));
                }
                return Ok(to_value(100.0 * (rsi_f - lo) / range));
            }
            Err(state_mismatch(span, tag, "StochRsi"))
        }
        // `ta.klinger(fast=34, slow=55)` — classic Klinger oscillator:
        // ema(vf, fast) - ema(vf, slow) over the CM/DM volume force.
        "klinger" => {
            check_arity(args, 0, 2, "ta.klinger", span)?;
            let fast_len = period_or(args, 0, 34, "ta.klinger", span)?;
            let slow_len = period_or(args, 1, 55, "ta.klinger", span)?;
            if fast_len == 0 || slow_len == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", "ta.klinger", span)?;
            let low = context_series_value(env, "low", "ta.klinger", span)?;
            let close = context_series_value(env, "close", "ta.klinger", span)?;
            let volume = context_series_value(env, "volume", "ta.klinger", span)?;
            if high.is_nan() || low.is_nan() || close.is_nan() || volume.is_nan() {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Klinger {
                prev_hlc: None,
                prev_trend: 0.0,
                prev_dm: 0.0,
                cm: 0.0,
                fast: EmaSeed::default(),
                slow: EmaSeed::default(),
            });
            if let TaState::Klinger {
                prev_hlc,
                prev_trend,
                prev_dm,
                cm,
                fast,
                slow,
            } = &mut *st
            {
                let hlc = (high + low + close) / 3.0;
                let dm = high - low;
                let trend = match *prev_hlc {
                    Some(prev) if hlc > prev => 1.0,
                    Some(prev) if hlc < prev => -1.0,
                    Some(_) => 0.0,
                    None => 0.0,
                };
                let next_cm = match *prev_hlc {
                    None => dm,
                    Some(_) if trend == *prev_trend => *cm + dm,
                    Some(_) => *prev_dm + dm,
                };
                // Canonical Klinger force:
                // VF = volume * |2*(DM/CM - 1)| * trend * 100.
                let vf = if dm == 0.0 {
                    0.0
                } else {
                    volume * (2.0 * (dm / next_cm - 1.0)).abs() * trend * 100.0
                };
                *prev_hlc = Some(hlc);
                *prev_trend = trend;
                *prev_dm = dm;
                *cm = next_cm;
                let fv = ema_seed_update(fast, vf, fast_len, 2.0 / (fast_len as f64 + 1.0));
                let sv = ema_seed_update(slow, vf, slow_len, 2.0 / (slow_len as f64 + 1.0));
                return Ok(to_value(fv - sv));
            }
            Err(state_mismatch(span, tag, "Klinger"))
        }
        // `ta.donchian(length=20)` — [mid, upper, lower] over high/low;
        // na inside a full window is skipped.
        "donchian" => {
            check_arity(args, 0, 1, "ta.donchian", span)?;
            let len = period_or(args, 0, 20, "ta.donchian", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", "ta.donchian", span)?;
            let low = context_series_value(env, "low", "ta.donchian", span)?;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            if let TaState::TwoWindow { a: highs, b: lows } = &mut *st {
                push_window(highs, high, len);
                push_window(lows, low, len);
                if highs.len() < len || lows.len() < len {
                    return Ok(Value::Na);
                }
                let upper = window_extreme(highs, len, true);
                let lower = window_extreme(lows, len, false);
                if upper.is_nan() || lower.is_nan() {
                    return Ok(Value::Na);
                }
                let mid = (upper + lower) * 0.5;
                return Ok(num_array(&[mid, upper, lower]));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.ichimoku(fast=9, slow=26, senkou_b=52)` — [tenkan, kijun,
        // senkou_a, senkou_b]; each component warms up independently.
        "ichimoku" => {
            check_arity(args, 0, 3, "ta.ichimoku", span)?;
            let fast = period_or(args, 0, 9, "ta.ichimoku", span)?;
            let slow = period_or(args, 1, 26, "ta.ichimoku", span)?;
            let span_b = period_or(args, 2, 52, "ta.ichimoku", span)?;
            if fast == 0 || slow == 0 || span_b == 0 {
                return Ok(Value::Na);
            }
            let keep = fast.max(slow).max(span_b);
            let high = context_series_value(env, "high", "ta.ichimoku", span)?;
            let low = context_series_value(env, "low", "ta.ichimoku", span)?;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(keep),
                b: VecDeque::with_capacity(keep),
            });
            if let TaState::TwoWindow { a: highs, b: lows } = &mut *st {
                push_window(highs, high, keep);
                push_window(lows, low, keep);
                let tenkan = mid_of(highs, lows, fast);
                let kijun = mid_of(highs, lows, slow);
                let senkou_a = match (tenkan, kijun) {
                    (Some(t), Some(k)) => Some((t + k) * 0.5),
                    _ => None,
                };
                let senkou_b = mid_of(highs, lows, span_b);
                let nan = f64::NAN;
                return Ok(num_array(&[
                    tenkan.unwrap_or(nan),
                    kijun.unwrap_or(nan),
                    senkou_a.unwrap_or(nan),
                    senkou_b.unwrap_or(nan),
                ]));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.garman_klass(period=20)` — sqrt(mean(per-bar GK variance)).
        "garman_klass" => {
            check_arity(args, 0, 1, "ta.garman_klass", span)?;
            let len = period_or(args, 0, 20, "ta.garman_klass", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", "ta.garman_klass", span)?;
            let low = context_series_value(env, "low", "ta.garman_klass", span)?;
            let close = context_series_value(env, "close", "ta.garman_klass", span)?;
            let open = context_series_value(env, "open", "ta.garman_klass", span)?;
            let sample = if high.is_nan()
                || low.is_nan()
                || close.is_nan()
                || open.is_nan()
                || high <= low
                || high <= 0.0
                || open <= 0.0
                || close <= 0.0
            {
                None
            } else {
                let hl = (high / low).ln();
                let co = (close / open).ln();
                Some(0.5 * hl * hl - (2.0 * std::f64::consts::LN_2 - 1.0) * co * co)
            };
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                if let Some(x) = sample {
                    push_window(buf, x, len);
                }
                if buf.len() < len {
                    return Ok(Value::Na);
                }
                return Ok(to_value((buf.iter().sum::<f64>() / len as f64).sqrt()));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.parkinson(period=20)` — sqrt(mean(ln(H/L)^2 / (4 ln 2))).
        "parkinson" => {
            check_arity(args, 0, 1, "ta.parkinson", span)?;
            let len = period_or(args, 0, 20, "ta.parkinson", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", "ta.parkinson", span)?;
            let low = context_series_value(env, "low", "ta.parkinson", span)?;
            let sample =
                if high.is_nan() || low.is_nan() || high <= low || high <= 0.0 || low <= 0.0 {
                    None
                } else {
                    let hl = (high / low).ln();
                    Some(hl * hl / (4.0 * std::f64::consts::LN_2))
                };
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                if let Some(x) = sample {
                    push_window(buf, x, len);
                }
                if buf.len() < len {
                    return Ok(Value::Na);
                }
                return Ok(to_value((buf.iter().sum::<f64>() / len as f64).sqrt()));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.atr_normalized(period=14)` — 100 * ta.atr(period) / close.
        "atr_normalized" => {
            check_arity(args, 0, 1, "ta.atr_normalized", span)?;
            let len = period_or(args, 0, 14, "ta.atr_normalized", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let close = context_series_value(env, "close", "ta.atr_normalized", span)?;
            let tr = match tr_of_bar(env) {
                Value::Float(f) => f,
                _ => f64::NAN,
            };
            let mut st = env.ta_state(key, || TaState::Smoothed {
                prev: None,
                seed: Vec::new(),
            });
            let atr = smoothed_step(&mut st, tr, len, false);
            if close.is_nan() || close == 0.0 {
                return Ok(Value::Na);
            }
            match atr {
                Value::Float(f) => Ok(to_value(100.0 * f / close)),
                _ => Ok(Value::Na),
            }
        }
        // `ta.sma_weighted(source, period=20, weight="linear")` — weighted MA
        // with linear / quadratic / sqrt weights (oldest → newest).
        "sma_weighted" => {
            check_arity(args, 1, 3, "ta.sma_weighted", span)?;
            let src = src_val(&args[0]);
            let len = period_or(args, 1, 20, "ta.sma_weighted", span)?;
            let weight = string_or(args, 2, "linear", "ta.sma_weighted", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let mut total = 0.0;
                let mut wsum = 0.0;
                for (i, &v) in buf.iter().enumerate() {
                    let w = match weight.as_str() {
                        "quadratic" => ((i + 1) as f64).powi(2),
                        "sqrt" => ((i + 1) as f64).sqrt(),
                        _ => (i + 1) as f64,
                    };
                    total += v * w;
                    wsum += w;
                }
                return Ok(to_value(total / wsum));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.beta(series1, series2, length=20)` = cov(s1, s2) / var(s2).
        "beta" => {
            check_arity(args, 2, 3, "ta.beta", span)?;
            let a = src_val(&args[0]);
            let b = src_val(&args[1]);
            let len = period_or(args, 2, 20, "ta.beta", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            if let TaState::TwoWindow { a: wa, b: wb } = &mut *st {
                push_window(wa, a, len);
                push_window(wb, b, len);
                if wa.len() < len
                    || wb.len() < len
                    || wa.iter().chain(wb.iter()).any(|v| v.is_nan())
                {
                    return Ok(Value::Na);
                }
                let mean_a = wa.iter().sum::<f64>() / len as f64;
                let mean_b = wb.iter().sum::<f64>() / len as f64;
                let cov = wa
                    .iter()
                    .zip(wb.iter())
                    .map(|(&x, &y)| (x - mean_a) * (y - mean_b))
                    .sum::<f64>()
                    / len as f64;
                let var_b =
                    wb.iter().map(|&y| (y - mean_b) * (y - mean_b)).sum::<f64>() / len as f64;
                if var_b == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                return Ok(to_value(cov / var_b));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.r_squared(series1, series2, length=20)` = corr(s1, s2)^2 in
        // [0, 1]; zero variance → 0.
        "r_squared" => {
            check_arity(args, 2, 3, "ta.r_squared", span)?;
            let a = src_val(&args[0]);
            let b = src_val(&args[1]);
            let len = period_or(args, 2, 20, "ta.r_squared", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(len),
                b: VecDeque::with_capacity(len),
            });
            if let TaState::TwoWindow { a: wa, b: wb } = &mut *st {
                push_window(wa, a, len);
                push_window(wb, b, len);
                if wa.len() < len
                    || wb.len() < len
                    || wa.iter().chain(wb.iter()).any(|v| v.is_nan())
                {
                    return Ok(Value::Na);
                }
                let mean_a = wa.iter().sum::<f64>() / len as f64;
                let mean_b = wb.iter().sum::<f64>() / len as f64;
                let cov = wa
                    .iter()
                    .zip(wb.iter())
                    .map(|(&x, &y)| (x - mean_a) * (y - mean_b))
                    .sum::<f64>()
                    / len as f64;
                let var_a =
                    wa.iter().map(|&x| (x - mean_a) * (x - mean_a)).sum::<f64>() / len as f64;
                let var_b =
                    wb.iter().map(|&y| (y - mean_b) * (y - mean_b)).sum::<f64>() / len as f64;
                if var_a == 0.0 || var_b == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                let corr = cov / (var_a * var_b).sqrt();
                return Ok(to_value((corr * corr).clamp(0.0, 1.0)));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.kurtosis(source, period=20)` — population excess kurtosis.
        "kurtosis" => {
            check_arity(args, 1, 2, "ta.kurtosis", span)?;
            let src = src_val(&args[0]);
            let len = period_or(args, 1, 20, "ta.kurtosis", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let m = buf.iter().sum::<f64>() / len as f64;
                let var = buf.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / len as f64;
                let sd = var.sqrt();
                if sd == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                let fourth = buf.iter().map(|&v| (v - m).powi(4)).sum::<f64>() / len as f64;
                return Ok(to_value(fourth / sd.powi(4) - 3.0));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.skewness(source, period=20)` — population skewness.
        "skewness" => {
            check_arity(args, 1, 2, "ta.skewness", span)?;
            let src = src_val(&args[0]);
            let len = period_or(args, 1, 20, "ta.skewness", span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, src, len);
                if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let m = buf.iter().sum::<f64>() / len as f64;
                let var = buf.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / len as f64;
                let sd = var.sqrt();
                if sd == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                let third = buf.iter().map(|&v| (v - m).powi(3)).sum::<f64>() / len as f64;
                return Ok(to_value(third / sd.powi(3)));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // ── slice 34b: PYNE extension TA remainder ────────────────────
        // `ta.zigzag(deviation=5.0)` — percentage-deviation swing staircase.
        "zigzag" => {
            let name = "ta.zigzag";
            check_arity(args, 0, 1, name, span)?;
            let deviation = number_or(args, 0, 5.0, name, span)?;
            if !deviation.is_finite() || deviation <= 0.0 {
                return Err(EvalError::at(
                    span,
                    "`ta.zigzag` deviation must be a positive number".to_string(),
                ));
            }
            let close = context_series_value(env, "close", name, span)?;
            let mut st = env.ta_state(key, || TaState::Zigzag {
                dir: 0,
                extreme: f64::NAN,
                last: f64::NAN,
            });
            if let TaState::Zigzag { dir, extreme, last } = &mut *st {
                if close.is_nan() {
                    return Ok(Value::Na);
                }
                if *dir == 0 {
                    *dir = 1;
                    *extreme = close;
                } else if *dir == 1 {
                    if close > *extreme {
                        *extreme = close;
                    } else if close <= *extreme * (1.0 - deviation / 100.0) {
                        *last = *extreme;
                        *dir = -1;
                        *extreme = close;
                    }
                } else if close < *extreme {
                    *extreme = close;
                } else if close >= *extreme * (1.0 + deviation / 100.0) {
                    *last = *extreme;
                    *dir = 1;
                    *extreme = close;
                }
                return Ok(to_value(*last));
            }
            Err(state_mismatch(span, tag, "Zigzag"))
        }
        // `ta.fractal(period=2)` — Bill Williams fractal flags `[up, down]`.
        "fractal" => {
            let name = "ta.fractal";
            check_arity(args, 0, 1, name, span)?;
            let period = period_or(args, 0, 2, name, span)?;
            if period == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let need = 2 * period + 1;
            let mut st = env.ta_state(key, || TaState::Fractal {
                ring: VecDeque::new(),
            });
            if let TaState::Fractal { ring } = &mut *st {
                push_hl(ring, high, low, need);
                if ring.len() < need {
                    return Ok(Value::Na);
                }
                let Some((_, is_high, is_low)) = pivot_hl_center(ring, period) else {
                    return Ok(Value::Na);
                };
                return Ok(num_array(&[
                    if is_high { 1.0 } else { 0.0 },
                    if is_low { 1.0 } else { 0.0 },
                ]));
            }
            Err(state_mismatch(span, tag, "Fractal"))
        }
        // `ta.engulfing()` — bullish `1` / bearish `-1` engulfing, else `0`.
        "engulfing" => {
            let name = "ta.engulfing";
            check_arity(args, 0, 0, name, span)?;
            let open = context_series_value(env, "open", name, span)?;
            let close = context_series_value(env, "close", name, span)?;
            let mut st = env.ta_state(key, || TaState::Engulfing {
                prev_open: None,
                prev_close: None,
            });
            if let TaState::Engulfing {
                prev_open,
                prev_close,
            } = &mut *st
            {
                if open.is_nan() || close.is_nan() {
                    return Ok(Value::Na);
                }
                let result = match (*prev_open, *prev_close) {
                    (Some(po), Some(pc)) => {
                        let bullish = pc < po && close > open && open <= pc && close >= po;
                        let bearish = pc > po && close < open && open >= pc && close <= po;
                        if bullish {
                            1.0
                        } else if bearish {
                            -1.0
                        } else {
                            0.0
                        }
                    }
                    _ => f64::NAN,
                };
                *prev_open = Some(open);
                *prev_close = Some(close);
                return Ok(to_value(result));
            }
            Err(state_mismatch(span, tag, "Engulfing"))
        }
        // `ta.hammer()` — shape-only hammer `1.0` / `0.0`.
        "hammer" => {
            let name = "ta.hammer";
            check_arity(args, 0, 0, name, span)?;
            let open = context_series_value(env, "open", name, span)?;
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let close = context_series_value(env, "close", name, span)?;
            if open.is_nan() || high.is_nan() || low.is_nan() || close.is_nan() {
                return Ok(Value::Na);
            }
            let body = (close - open).abs();
            let range = high - low;
            if range <= 0.0 || body <= 0.0 {
                return Ok(Value::Float(0.0));
            }
            let lower = open.min(close) - low;
            let upper = high - open.max(close);
            let is_hammer =
                lower >= 2.0 * body && upper <= body.max(0.1 * range) && body <= 0.34 * range;
            Ok(Value::Float(if is_hammer { 1.0 } else { 0.0 }))
        }
        // `ta.stoch_smooth(period=14, smooth_k=3, smooth_d=3)` — slow
        // stochastic `[%K, %D]`; flat high/low window yields raw %K = 50.
        "stoch_smooth" => {
            let name = "ta.stoch_smooth";
            check_arity(args, 0, 3, name, span)?;
            let period = period_or(args, 0, 14, name, span)?;
            let smooth_k = period_or(args, 1, 3, name, span)?;
            let smooth_d = period_or(args, 2, 3, name, span)?;
            if period == 0 || smooth_k == 0 || smooth_d == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let close = context_series_value(env, "close", name, span)?;
            let mut st = env.ta_state(key, || TaState::StochSmooth {
                highs: VecDeque::new(),
                lows: VecDeque::new(),
                k: Box::new(new_sma_state()),
                d: Box::new(new_sma_state()),
            });
            if let TaState::StochSmooth { highs, lows, k, d } = &mut *st {
                push_window(highs, high, period);
                push_window(lows, low, period);
                if highs.len() < period || lows.len() < period {
                    return Ok(Value::Na);
                }
                let hh = highs
                    .iter()
                    .copied()
                    .filter(|v| !v.is_nan())
                    .fold(f64::NEG_INFINITY, f64::max);
                let ll = lows
                    .iter()
                    .copied()
                    .filter(|v| !v.is_nan())
                    .fold(f64::INFINITY, f64::min);
                if !hh.is_finite() || !ll.is_finite() || close.is_nan() {
                    return Ok(Value::Na);
                }
                let raw = if hh == ll {
                    50.0
                } else {
                    100.0 * (close - ll) / (hh - ll)
                };
                let k_v = sma_step(k.as_mut(), raw, smooth_k);
                let d_v = match &k_v {
                    Value::Float(f) => sma_step(d.as_mut(), *f, smooth_d),
                    _ => Value::Na,
                };
                return Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                    vec![k_v, d_v],
                ))));
            }
            Err(state_mismatch(span, tag, "StochSmooth"))
        }
        // `ta.atr_stop(multiplier=2.0, period=14)` — `[long, short]` stops.
        "atr_stop" => {
            let name = "ta.atr_stop";
            check_arity(args, 0, 2, name, span)?;
            let multiplier = number_or(args, 0, 2.0, name, span)?;
            let period = period_or(args, 1, 14, name, span)?;
            if !multiplier.is_finite() {
                return Err(EvalError::at(
                    span,
                    "`ta.atr_stop` multiplier must be a finite number".to_string(),
                ));
            }
            if period == 0 {
                return Ok(Value::Na);
            }
            let close = context_series_value(env, "close", name, span)?;
            let tr = match tr_of_bar(env) {
                Value::Float(f) => f,
                Value::Int(i) => i as f64,
                _ => f64::NAN,
            };
            let mut st = env.ta_state(key, || TaState::Smoothed {
                prev: None,
                seed: Vec::new(),
            });
            let atr_v = smoothed_step(&mut st, tr, period, false);
            match atr_v {
                Value::Float(f) if !close.is_nan() => {
                    Ok(num_array(&[close - multiplier * f, close + multiplier * f]))
                }
                _ => Ok(Value::Na),
            }
        }
        // `ta.double_top_bottom(tolerance=0.02, pivot_length=3)` — double top
        // (`-1`) / double bottom (`1`) / none (`0`).
        "double_top_bottom" => {
            let name = "ta.double_top_bottom";
            check_arity(args, 0, 2, name, span)?;
            let tolerance = number_or(args, 0, 0.02, name, span)?;
            let pivot = period_or(args, 1, 3, name, span)?;
            if !tolerance.is_finite() || tolerance < 0.0 {
                return Err(EvalError::at(
                    span,
                    "`ta.double_top_bottom` tolerance must be a non-negative number".to_string(),
                ));
            }
            if pivot == 0 {
                return Ok(Value::Na);
            }
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let need = 2 * pivot + 1;
            let mut st = env.ta_state(key, || TaState::DoubleTopBottom {
                ring: VecDeque::new(),
                last_high: None,
                last_low: None,
            });
            if let TaState::DoubleTopBottom {
                ring,
                last_high,
                last_low,
            } = &mut *st
            {
                push_hl(ring, high, low, need);
                if ring.len() < need {
                    return Ok(Value::Na);
                }
                let Some((center, is_high, is_low)) = pivot_hl_center(ring, pivot) else {
                    return Ok(Value::Na);
                };
                let (ch, cl) = ring[center];
                let mut signal = 0.0;
                if is_high {
                    if let Some(ph) = *last_high {
                        if (ch - ph).abs() <= tolerance * ch.abs() {
                            signal = -1.0;
                        }
                    }
                    *last_high = Some(ch);
                }
                if is_low {
                    if let Some(pl) = *last_low {
                        if (cl - pl).abs() <= tolerance * cl.abs() {
                            signal = 1.0;
                        }
                    }
                    *last_low = Some(cl);
                }
                return Ok(Value::Float(signal));
            }
            Err(state_mismatch(span, tag, "DoubleTopBottom"))
        }
        // `ta.inside_bar_pattern()` — inside bar `1.0` / `0.0`.
        "inside_bar_pattern" => {
            let name = "ta.inside_bar_pattern";
            check_arity(args, 0, 0, name, span)?;
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let mut st = env.ta_state(key, || TaState::PrevHighLow {
                prev_high: None,
                prev_low: None,
            });
            if let TaState::PrevHighLow {
                prev_high,
                prev_low,
            } = &mut *st
            {
                if high.is_nan() || low.is_nan() {
                    return Ok(Value::Na);
                }
                let result = match (*prev_high, *prev_low) {
                    (Some(ph), Some(pl)) => {
                        if high < ph && low > pl {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    _ => f64::NAN,
                };
                *prev_high = Some(high);
                *prev_low = Some(low);
                return Ok(to_value(result));
            }
            Err(state_mismatch(span, tag, "PrevHighLow"))
        }
        // `ta.gap_detector()` — gap up `1` / gap down `-1` / none `0`.
        "gap_detector" => {
            let name = "ta.gap_detector";
            check_arity(args, 0, 0, name, span)?;
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let mut st = env.ta_state(key, || TaState::PrevHighLow {
                prev_high: None,
                prev_low: None,
            });
            if let TaState::PrevHighLow {
                prev_high,
                prev_low,
            } = &mut *st
            {
                if high.is_nan() || low.is_nan() {
                    return Ok(Value::Na);
                }
                let result = match (*prev_high, *prev_low) {
                    (Some(ph), Some(pl)) => {
                        if low > ph {
                            1.0
                        } else if high < pl {
                            -1.0
                        } else {
                            0.0
                        }
                    }
                    _ => f64::NAN,
                };
                *prev_high = Some(high);
                *prev_low = Some(low);
                return Ok(to_value(result));
            }
            Err(state_mismatch(span, tag, "PrevHighLow"))
        }
        // `ta.cumulative_delta()` — running signed volume (close vs midpoint).
        "cumulative_delta" => {
            let name = "ta.cumulative_delta";
            check_arity(args, 0, 0, name, span)?;
            let high = context_series_value(env, "high", name, span)?;
            let low = context_series_value(env, "low", name, span)?;
            let close = context_series_value(env, "close", name, span)?;
            let volume = context_series_value(env, "volume", name, span)?;
            let mut st = env.ta_state(key, || TaState::CumulativeDelta { cum: 0.0 });
            if let TaState::CumulativeDelta { cum } = &mut *st {
                if high.is_nan() || low.is_nan() || close.is_nan() || volume.is_nan() {
                    return Ok(Value::Na);
                }
                let mid = (high + low) * 0.5;
                if close > mid {
                    *cum += volume;
                } else if close < mid {
                    *cum -= volume;
                }
                return Ok(Value::Float(*cum));
            }
            Err(state_mismatch(span, tag, "CumulativeDelta"))
        }
        // `ta.expected_value(returns, probabilities)` — sum(r_i*p_i)/sum(p_i).
        "expected_value" => {
            let name = "ta.expected_value";
            check_arity(args, 2, 2, name, span)?;
            let returns = numeric_vec(&args[0]);
            let probs = numeric_vec(&args[1]);
            if returns.len() != probs.len() {
                return Err(EvalError::at(
                    span,
                    format!(
                        "`{name}` returns and probabilities must have the same length ({} vs {})",
                        returns.len(),
                        probs.len()
                    ),
                ));
            }
            let total_prob: f64 = probs.iter().filter(|p| !p.is_nan()).sum();
            if total_prob == 0.0 {
                return Ok(Value::Float(0.0));
            }
            let ev = returns
                .iter()
                .zip(probs.iter())
                .map(|(&r, &p)| {
                    let r = if r.is_nan() { 0.0 } else { r };
                    let p = if p.is_nan() { 0.0 } else { p };
                    r * p
                })
                .sum::<f64>();
            Ok(to_value(ev / total_prob))
        }
        // `ta.macd_signal(source, fast=12, slow=26, signal=9)` — the MACD
        // signal line (EMA of the fast/slow EMA difference).
        "macd_signal" => {
            let name = "ta.macd_signal";
            check_arity(args, 1, 4, name, span)?;
            let src = src_val(&args[0]);
            let fast = period_or(args, 1, 12, name, span)?;
            let slow = period_or(args, 2, 26, name, span)?;
            let signal = period_or(args, 3, 9, name, span)?;
            if fast == 0 || slow == 0 || signal == 0 {
                return Ok(Value::Na);
            }
            let mut st = env.ta_state(key, || TaState::Macd {
                fast: EmaSeed::default(),
                slow: EmaSeed::default(),
                signal: EmaSeed::default(),
            });
            if let TaState::Macd {
                fast: fe,
                slow: se,
                signal: ge,
            } = &mut *st
            {
                let f = ema_seed_update(fe, src, fast, 2.0 / (fast as f64 + 1.0));
                let s = ema_seed_update(se, src, slow, 2.0 / (slow as f64 + 1.0));
                let macd = if f.is_nan() || s.is_nan() {
                    f64::NAN
                } else {
                    f - s
                };
                let sig = ema_seed_update(ge, macd, signal, 2.0 / (signal as f64 + 1.0));
                return Ok(to_value(sig));
            }
            Err(state_mismatch(span, tag, "Macd"))
        }
        // `ta.volume_momentum(length=14)` — volume ROC in percent.
        "volume_momentum" => {
            let name = "ta.volume_momentum";
            check_arity(args, 0, 1, name, span)?;
            let len = period_or(args, 0, 14, name, span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let volume = context_series_value(env, "volume", name, span)?;
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(len + 1),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, volume, len + 1);
                if buf.len() < len + 1 || buf.iter().any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                let base = buf[0];
                let out = if base == 0.0 {
                    0.0
                } else {
                    100.0 * (volume - base) / base
                };
                return Ok(to_value(out));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.volume_thrust(length=20)` — volume / SMA(volume, length); a
        // value above 1 means above-average volume.
        "volume_thrust" => {
            let name = "ta.volume_thrust";
            check_arity(args, 0, 1, name, span)?;
            let len = period_or(args, 0, 20, name, span)?;
            if len == 0 {
                return Ok(Value::Na);
            }
            let volume = context_series_value(env, "volume", name, span)?;
            let mut st = env.ta_state(key, new_sma_state);
            let avg = sma_step(&mut st, volume, len);
            match avg {
                Value::Float(a) if a != 0.0 && !volume.is_nan() => Ok(to_value(volume / a)),
                Value::Float(_) => Ok(Value::Float(0.0)),
                _ => Ok(Value::Na),
            }
        }
        // ════════════════════════════════════════════════════════════════════
        // Slice 37a — PYNE extension batch 1 (20 of the 55 missing `ta.*`
        // names in `parity/gaps.json`). Every formula is a direct port of the
        // PYNE 0.7.6 handler's bar-mode `_*_inc_update` path (or its scalar
        // path when the handler is stateless). The heuristic / experimental
        // formulas are reproduced verbatim and tagged "PYNE-parity" rather
        // than "corrected": the requirement is the 942-name surface, not a
        // re-derived TA library.
        // ════════════════════════════════════════════════════════════════════
        // `ta.acceleration_factor(momentum, period)` — PYNE-parity momentum
        // acceleration: `(new - mean(old)) / mean(old)`, clamped to [-2, 2].
        // State is the last `period + 1` samples; na samples are dropped from
        // the clean window (`_acceleration_factor_inc_update`).
        "acceleration_factor" => {
            let name = "ta.acceleration_factor";
            check_arity(args, 2, 2, name, span)?;
            let period = int_any(args, 1, name, span)?;
            if period <= 0 {
                return Ok(Value::Float(0.0));
            }
            let n = period as usize;
            let x = last_sample(&args[0]);
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(n + 1),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, x, n + 1);
                if buf.len() < n + 1 {
                    return Ok(Value::Float(0.0));
                }
                let clean: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                if clean.len() < 2 {
                    return Ok(Value::Float(0.0));
                }
                let old = clean[..clean.len() - 1].iter().sum::<f64>() / (clean.len() - 1) as f64;
                let new = clean[clean.len() - 1];
                if old.abs() < 1e-10 {
                    return Ok(Value::Float(0.0));
                }
                let accel = (new - old) / old;
                return Ok(to_value(accel.clamp(-2.0, 2.0)));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // `ta.comovement(series1, series2, length)` — PYNE-parity percent of
        // bars where the two series move in the same direction; na if any
        // window sample is na (`_comovement_inc_update`).
        "comovement" => {
            let name = "ta.comovement";
            check_arity(args, 3, 3, name, span)?;
            let period = int_any(args, 2, name, span)?;
            if period < 1 {
                return Ok(Value::Na);
            }
            let n = period as usize;
            let a = last_sample(&args[0]);
            let b = last_sample(&args[1]);
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow { a: wa, b: wb } = &mut *st {
                push_window(wa, a, n);
                push_window(wb, b, n);
                if wa.len() < n {
                    return Ok(Value::Na);
                }
                if wa.iter().chain(wb.iter()).any(|v| v.is_nan()) {
                    return Ok(Value::Na);
                }
                if n <= 1 {
                    return Ok(Value::Float(0.0));
                }
                let same = (1..n)
                    .filter(|&i| (wa[i] - wa[i - 1]) * (wb[i] - wb[i - 1]) > 0.0)
                    .count();
                return Ok(to_value(same as f64 / (n - 1) as f64 * 100.0));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.crowd_sentiment(price, volume, time agreement)` — PYNE-parity
        // heuristic consensus score in [0, 100]; na agreement → 0.5.
        "crowd_sentiment" => {
            let name = "ta.crowd_sentiment";
            check_arity(args, 3, 3, name, span)?;
            let p = last_sample_or(&args[0], 0.5);
            let v = last_sample_or(&args[1], 0.5);
            let t = last_sample_or(&args[2], 0.5);
            Ok(to_value((((p + v + t) / 3.0) * 100.0).clamp(0.0, 100.0)))
        }
        // `ta.fear_greed_index(rsi, vix, put_call, breadth)` — PYNE-parity
        // heuristic psychology score in [-100, 100]; na → 50 / 2 / 1 / 0.5.
        "fear_greed_index" => {
            let name = "ta.fear_greed_index";
            check_arity(args, 4, 4, name, span)?;
            let rsi = last_sample_or(&args[0], 50.0);
            let vix = last_sample_or(&args[1], 2.0);
            let pc = last_sample_or(&args[2], 1.0);
            let breadth = last_sample_or(&args[3], 0.5);
            let rsi_fear = (rsi - 50.0) * 1.0;
            let vix_fear = (vix - 2.0) * 10.0;
            let pc_fear = (1.0 - pc) * 50.0;
            let b_fear = (breadth - 0.5) * 100.0;
            let index = (rsi_fear + vix_fear + pc_fear + b_fear) / 4.0;
            Ok(to_value(index.clamp(-100.0, 100.0)))
        }
        // `ta.gamma_levels(volatility, current_price, period)` — PYNE-parity
        // `[price + price*vol*sqrt(period), price - price*vol*sqrt(period)]`.
        "gamma_levels" => {
            let name = "ta.gamma_levels";
            check_arity(args, 3, 3, name, span)?;
            let vol = scalar_or(&args[0], 0.02);
            let price = scalar_or(&args[1], 100.0);
            let period = int_any(args, 2, name, span)?;
            let distance = price * vol * (period as f64).sqrt();
            Ok(pair(price + distance, price - distance))
        }
        // `ta.kelly_criterion(win_rate, avg_win, avg_loss)` — PYNE-parity Kelly
        // fraction `(p*b - (1-p)*a) / b`, floored at 0.
        "kelly_criterion" => {
            let name = "ta.kelly_criterion";
            check_arity(args, 3, 3, name, span)?;
            let win_rate = scalar_or(&args[0], 0.5).clamp(0.0, 1.0);
            let avg_win = scalar_or(&args[1], 1.0);
            let avg_loss = scalar_or(&args[2], 1.0);
            if avg_win.abs() < 1e-10 {
                return Ok(Value::Float(0.0));
            }
            let kelly = (win_rate * avg_win - (1.0 - win_rate) * avg_loss) / avg_win;
            Ok(to_value(kelly.max(0.0)))
        }
        // `ta.liquidity_score(volume, volatility, spread, period)` — PYNE-parity
        // heuristic 0.4/0.3/0.3 mix; averages divide by `period` even when some
        // samples are na (`_liquidity_score_inc_update`).
        "liquidity_score" => {
            let name = "ta.liquidity_score";
            check_arity(args, 4, 4, name, span)?;
            let period = int_any(args, 3, name, span)?;
            if period <= 0 {
                return Ok(Value::Float(50.0));
            }
            let n = period as usize;
            let volume = last_sample(&args[0]);
            let volatility = last_sample(&args[1]);
            let spread = last_sample(&args[2]);
            let mut st = env.ta_state(key, || TaState::ThreeWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
                c: VecDeque::with_capacity(n),
            });
            if let TaState::ThreeWindow {
                a: wv,
                b: wvol,
                c: wsp,
            } = &mut *st
            {
                push_window(wv, volume, n);
                push_window(wvol, volatility, n);
                push_window(wsp, spread, n);
                if wv.len() < n || wvol.len() < n || wsp.len() < n {
                    return Ok(Value::Float(50.0));
                }
                let denom = n as f64;
                let vol_avg = wv.iter().copied().filter(|v| !v.is_nan()).sum::<f64>() / denom;
                let vol_score = (vol_avg / 100.0).min(100.0);
                let volatility_avg =
                    wvol.iter().copied().filter(|v| !v.is_nan()).sum::<f64>() / denom;
                let volatility_score = (100.0 - volatility_avg * 50.0).max(0.0);
                let spread_avg = wsp.iter().copied().filter(|v| !v.is_nan()).sum::<f64>() / denom;
                let spread_score = (100.0 - spread_avg * 100.0).max(0.0);
                let liquidity = vol_score * 0.4 + volatility_score * 0.3 + spread_score * 0.3;
                return Ok(to_value(liquidity.clamp(0.0, 100.0)));
            }
            Err(state_mismatch(span, tag, "ThreeWindow"))
        }
        // `ta.market_condition(close, atr, sma_period, stdev_period)` —
        // PYNE-parity regime classifier (`_market_condition_inc_update`):
        // volatile when stdev > atr*1.5, else trend up/down vs the SMA when
        // atr > 0.5, else ranging.
        "market_condition" => {
            let name = "ta.market_condition";
            check_arity(args, 4, 4, name, span)?;
            let sma_period = int_any(args, 2, name, span)?;
            let stdev_period = int_any(args, 3, name, span)?;
            if sma_period <= 0 || stdev_period <= 0 {
                return Ok(str_value("ranging"));
            }
            let win = sma_period.max(stdev_period) as usize;
            let close = last_sample(&args[0]);
            let atr = last_sample(&args[1]);
            let mut st = env.ta_state(key, || TaState::MarketCondition {
                closes: VecDeque::with_capacity(win),
                atr: f64::NAN,
            });
            if let TaState::MarketCondition {
                closes,
                atr: last_atr,
            } = &mut *st
            {
                push_window(closes, close, win);
                *last_atr = atr;
                if closes.len() < win {
                    return Ok(str_value("ranging"));
                }
                let c_last = closes[closes.len() - 1];
                let current_close = if c_last.is_nan() { 0.0 } else { c_last };
                let current_atr = if atr.is_nan() { 1.0 } else { atr };
                let current_sma =
                    pyne_sma_last(closes, sma_period as usize).unwrap_or(current_close);
                let stdev_val = pyne_stdev_last(closes, stdev_period as usize);
                let mut out = if current_close > current_sma && current_atr > 0.5 {
                    "trending_up"
                } else if current_close < current_sma && current_atr > 0.5 {
                    "trending_down"
                } else {
                    "ranging"
                };
                if let Some(sd) = stdev_val {
                    if sd != 0.0 && sd > current_atr * 1.5 {
                        out = "volatile";
                    }
                }
                return Ok(str_value(out));
            }
            Err(state_mismatch(span, tag, "MarketCondition"))
        }
        // `ta.max_loss_level(entry, account, max_loss_pct)` — PYNE-parity
        // stop price for a fixed account-percent loss.
        "max_loss_level" => {
            let name = "ta.max_loss_level";
            check_arity(args, 3, 3, name, span)?;
            let entry = scalar_or(&args[0], 100.0);
            let account = scalar_or(&args[1], 10000.0);
            let max_loss_pct = scalar_or(&args[2], 1.0);
            let max_loss_amount = account * (max_loss_pct / 100.0);
            if entry > 0.0 {
                let shares = account / entry;
                let stop = if shares > 0.0 {
                    entry - max_loss_amount / shares
                } else {
                    0.0
                };
                Ok(to_value(stop.max(0.0)))
            } else {
                Ok(Value::Float(0.0))
            }
        }
        // `ta.mean_reversion_score(close, sma, stdev, period)` — PYNE-parity
        // `min(100, |close - sma| / stdev * 20)`; the period is a warm-up gate
        // on the close/sma call counters, not a window.
        "mean_reversion_score" => {
            let name = "ta.mean_reversion_score";
            check_arity(args, 4, 4, name, span)?;
            let period = int_any(args, 3, name, span)?;
            if period <= 0 {
                return Ok(Value::Float(50.0));
            }
            let n = period as u64;
            let c_last = last_sample(&args[0]);
            let s_last = last_sample(&args[1]);
            let sd_last = last_sample(&args[2]);
            let mut st = env.ta_state(key, || TaState::MeanReversionScore {
                count_c: 0,
                count_s: 0,
            });
            if let TaState::MeanReversionScore { count_c, count_s } = &mut *st {
                *count_c += 1;
                *count_s += 1;
                if *count_c < n || *count_s < n {
                    return Ok(Value::Float(50.0));
                }
                let c = if c_last.is_nan() { 100.0 } else { c_last };
                let s = if s_last.is_nan() { 100.0 } else { s_last };
                let sd = if sd_last.is_nan() { 1.0 } else { sd_last };
                if sd == 0.0 {
                    return Ok(Value::Float(50.0));
                }
                let distance = (c - s).abs() / sd;
                // PYNE `max(0, min(100, score))`: Python's `min` keeps 100 on a
                // NaN score, while Rust `f64::clamp` would return NaN. Keep the
                // PYNE result explicitly.
                let score = distance * 20.0;
                let score = if score.is_nan() {
                    100.0
                } else {
                    score.clamp(0.0, 100.0)
                };
                return Ok(to_value(score));
            }
            Err(state_mismatch(span, tag, "MeanReversionScore"))
        }
        // `ta.momentum_filter(momentum, volume, period)` — PYNE-parity
        // volume-weighted momentum; `vol_sum` includes numeric volumes even
        // when the paired momentum is na (`_momentum_filter_inc_update`).
        "momentum_filter" => {
            let name = "ta.momentum_filter";
            check_arity(args, 3, 3, name, span)?;
            let period = int_any(args, 2, name, span)?;
            if period <= 0 {
                return Ok(Value::Float(0.0));
            }
            let n = period as usize;
            let m = last_sample(&args[0]);
            let v = last_sample(&args[1]);
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow { a: wm, b: wv } = &mut *st {
                push_window(wm, m, n);
                push_window(wv, v, n);
                if wm.len() < n || wv.len() < n {
                    return Ok(Value::Float(0.0));
                }
                let vol_sum: f64 = wv.iter().copied().filter(|x| !x.is_nan()).sum();
                let mut num = 0.0;
                let mut pairs = 0usize;
                for (&m, &v) in wm.iter().zip(wv.iter()) {
                    if !m.is_nan() && !v.is_nan() {
                        num += m * v;
                        pairs += 1;
                    }
                }
                if pairs == 0 || vol_sum == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                return Ok(to_value(num / vol_sum));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.order_flow_imbalance(high, low, close, volume, period)` —
        // PYNE-parity signed volume: close above the bar midpoint is buy
        // volume, otherwise sell; zero-range bars are skipped.
        "order_flow_imbalance" => {
            let name = "ta.order_flow_imbalance";
            check_arity(args, 5, 5, name, span)?;
            let period = int_any(args, 4, name, span)?;
            if period <= 0 {
                return Ok(Value::Float(0.0));
            }
            let n = period as usize;
            let h = last_sample(&args[0]);
            let l = last_sample(&args[1]);
            let c = last_sample(&args[2]);
            let v = last_sample(&args[3]);
            let mut st = env.ta_state(key, || TaState::FourWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
                c: VecDeque::with_capacity(n),
                d: VecDeque::with_capacity(n),
            });
            if let TaState::FourWindow {
                a: wh,
                b: wl,
                c: wc,
                d: wv,
            } = &mut *st
            {
                push_window(wh, h, n);
                push_window(wl, l, n);
                push_window(wc, c, n);
                push_window(wv, v, n);
                if wh.len() < n || wl.len() < n {
                    return Ok(Value::Float(0.0));
                }
                let mut buy = 0.0;
                let mut sell = 0.0;
                for ((&h, &l), (&c, &v)) in wh.iter().zip(wl.iter()).zip(wc.iter().zip(wv.iter())) {
                    let h = if h.is_nan() { 0.0 } else { h };
                    let l = if l.is_nan() { 0.0 } else { l };
                    let c = if c.is_nan() { 0.0 } else { c };
                    let v = if v.is_nan() { 0.0 } else { v };
                    if h > l {
                        let mid = (h + l) / 2.0;
                        if c > mid {
                            buy += v;
                        } else {
                            sell += v;
                        }
                    }
                }
                let total = buy + sell;
                if total == 0.0 {
                    return Ok(Value::Float(0.0));
                }
                return Ok(to_value((buy - sell) / total));
            }
            Err(state_mismatch(span, tag, "FourWindow"))
        }
        // `ta.position_sizing(account, risk_pct, entry, stop)` — PYNE-parity
        // units = account * risk% / |entry - stop|, floored at 0.
        "position_sizing" => {
            let name = "ta.position_sizing";
            check_arity(args, 4, 4, name, span)?;
            let account = scalar_or(&args[0], 10000.0);
            let risk_pct = scalar_or(&args[1], 0.01);
            let entry = scalar_or(&args[2], 100.0);
            let stop = scalar_or(&args[3], 95.0);
            let risk_amount = account * (risk_pct / 100.0);
            let stop_distance = entry - stop;
            if stop_distance.abs() < 1e-10 {
                return Ok(Value::Float(0.0));
            }
            Ok(to_value((risk_amount / stop_distance.abs()).max(0.0)))
        }
        // `ta.profit_lock_level(entry, current, trail_pct, direction)` —
        // PYNE-parity dynamic trailing stop; long floors at `entry*0.9`, short
        // caps at `entry*1.1`.
        "profit_lock_level" => {
            let name = "ta.profit_lock_level";
            check_arity(args, 4, 4, name, span)?;
            let entry = scalar_or(&args[0], 100.0);
            let current = scalar_or(&args[1], 100.0);
            let trail_pct = scalar_or(&args[2], 0.05).clamp(0.0, 1.0);
            let direction = scalar_or(&args[3], 1.0);
            let stop = if direction > 0.0 {
                (current - current * trail_pct).max(entry * 0.9)
            } else {
                (current + current * trail_pct).min(entry * 1.1)
            };
            Ok(to_value(stop))
        }
        // `ta.risk_reward_ratio(entry, stop, target)` — PYNE-parity
        // `(target - entry) / (entry - stop)`; na when risk is ~0.
        "risk_reward_ratio" => {
            let name = "ta.risk_reward_ratio";
            check_arity(args, 3, 3, name, span)?;
            let entry = scalar_or(&args[0], 0.0);
            let stop = scalar_or(&args[1], 0.0);
            let target = scalar_or(&args[2], 0.0);
            let risk = entry - stop;
            if risk.abs() < 1e-10 {
                return Ok(Value::Na);
            }
            Ok(to_value((target - entry) / risk))
        }
        // `ta.rsi_divergence(rsi_series, period)` — PYNE-parity last-(period+1)
        // min/max scaled to [-1, 1]; 0.0 during warm-up / on na / on a flat
        // range (`_rsi_divergence_inc_update`).
        "rsi_divergence" => {
            let name = "ta.rsi_divergence";
            check_arity(args, 2, 2, name, span)?;
            let period = int_any(args, 1, name, span)?;
            if period < 1 {
                return Ok(Value::Float(0.0));
            }
            let n = period as usize;
            let x = last_sample(&args[0]);
            let mut st = env.ta_state(key, || TaState::RsiDivergence {
                window: VecDeque::with_capacity(n + 1),
                count: 0,
            });
            if let TaState::RsiDivergence { window, count } = &mut *st {
                push_window(window, x, n + 1);
                *count += 1;
                if *count <= period as u64 {
                    return Ok(Value::Float(0.0));
                }
                let vals: Vec<f64> = window.iter().copied().filter(|v| !v.is_nan()).collect();
                if vals.len() < 2 || x.is_nan() {
                    return Ok(Value::Float(0.0));
                }
                let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let range = hi - lo;
                let div = if range > 0.0 {
                    (x - lo) / range * 2.0 - 1.0
                } else {
                    0.0
                };
                return Ok(to_value(div));
            }
            Err(state_mismatch(span, tag, "RsiDivergence"))
        }
        // `ta.smart_money_flow(price_change, volume, time_high, time_low)` —
        // PYNE-parity heuristic signed flow scaled by volume/5000.
        "smart_money_flow" => {
            let name = "ta.smart_money_flow";
            check_arity(args, 4, 4, name, span)?;
            let price_change = last_sample_or(&args[0], 0.0);
            let volume = last_sample_or(&args[1], 1000.0);
            let time_high = last_sample_or(&args[2], 10.0);
            let time_low = last_sample_or(&args[3], 10.0);
            let vol_factor = (volume / 5000.0).min(1.0);
            let flow = if price_change > 0.0 && time_high < time_low {
                vol_factor * 0.8
            } else if price_change < 0.0 && time_low < time_high {
                -vol_factor * 0.8
            } else {
                0.0
            };
            Ok(to_value(flow.clamp(-1.0, 1.0)))
        }
        // `ta.trend_strength(unused, adx, rsi)` — PYNE-parity blend of ADX and
        // RSI extremeness; the first argument is ignored by the source handler.
        "trend_strength" => {
            let name = "ta.trend_strength";
            check_arity(args, 3, 3, name, span)?;
            let adx = scalar_or(&args[1], 20.0);
            let rsi = scalar_or(&args[2], 50.0);
            let adx_normalized = adx.clamp(0.0, 100.0);
            let rsi_extremeness = (rsi - 50.0).abs() / 50.0;
            let strength = adx_normalized * 0.6 + rsi_extremeness * 40.0;
            Ok(to_value(strength.clamp(0.0, 100.0)))
        }
        // `ta.voi(buy_volume, sell_volume)` — PYNE-parity volume imbalance in
        // [-1, 1]; zero total → 0.
        "voi" => {
            let name = "ta.voi";
            check_arity(args, 2, 2, name, span)?;
            let buy = scalar_or(&args[0], 0.0);
            let sell = scalar_or(&args[1], 0.0);
            let total = buy + sell;
            if total == 0.0 {
                return Ok(Value::Float(0.0));
            }
            Ok(to_value((buy - sell) / total))
        }
        // `ta.volatility_regime(atr_series, period)` — PYNE-parity classifier
        // over the last `period` ATR samples (`_volatility_regime_inc_update`).
        "volatility_regime" => {
            let name = "ta.volatility_regime";
            check_arity(args, 2, 2, name, span)?;
            let period = int_any(args, 1, name, span)?;
            if period < 1 {
                return Ok(str_value("medium"));
            }
            let n = period as usize;
            let atr = last_sample(&args[0]);
            let mut st = env.ta_state(key, || TaState::Window {
                buf: VecDeque::with_capacity(n),
            });
            if let TaState::Window { buf } = &mut *st {
                push_window(buf, atr, n);
                if buf.len() < n {
                    return Ok(str_value("medium"));
                }
                let recent: Vec<f64> = buf.iter().copied().filter(|v| !v.is_nan()).collect();
                if recent.is_empty() {
                    return Ok(str_value("medium"));
                }
                let current = recent[recent.len() - 1];
                let avg = recent.iter().sum::<f64>() / recent.len() as f64;
                let out = if current < avg * 0.5 {
                    "low"
                } else if current > avg * 2.0 {
                    "extreme"
                } else if current > avg * 1.3 {
                    "high"
                } else {
                    "medium"
                };
                return Ok(str_value(out));
            }
            Err(state_mismatch(span, tag, "Window"))
        }
        // ════════════════════════════════════════════════════════════════════
        // Slice 38a — PYNE extension batch 2 (18 of the 35 remaining `ta.*`
        // names in `parity/gaps.json`). Each arm is a direct port of the
        // PYNE 0.7.6 handler selected by the mixin MRO: `AdvancedIndicators`
        // wins over `StrategiesIndicators`/`EconomicsIndicators` for the
        // duplicated names, so the advanced formulas are used where both
        // exist. The heuristic / mock formulas are reproduced verbatim and
        // tagged "PYNE-parity" rather than "corrected": the requirement is
        // the 942-name surface, not a re-derived TA library.
        //
        // Multi-field PYNE dict results are Pine maps (`Value::Map`) so the
        // key names survive; batch 1's tuple results stayed arrays.
        // ════════════════════════════════════════════════════════════════════
        // `ta.breakeven_level(entry, qty, commission, slippage, direction)` —
        // PYNE-parity round-trip cost divided across the position, added for
        // longs and subtracted for shorts.
        "breakeven_level" => {
            let name = "ta.breakeven_level";
            check_arity(args, 5, 5, name, span)?;
            let entry = scalar_or(&args[0], 100.0);
            let qty = scalar_or(&args[1], 1.0);
            let comm = scalar_or(&args[2], 0.0);
            let slip = scalar_or(&args[3], 0.0);
            let direction = int_any(args, 4, name, span)?;
            let cost = comm + slip * qty;
            let price_impact = if qty > 0.0 { cost / qty } else { 0.0 };
            let breakeven = if direction >= 0 {
                entry + price_impact
            } else {
                entry - price_impact
            };
            let move_req = if entry > 0.0 {
                (breakeven - entry).abs() / entry * 100.0
            } else {
                0.0
            };
            Ok(dict(
                span,
                &[
                    ("breakeven_price", to_value(breakeven)),
                    ("total_cost", to_value(cost)),
                    ("move_required_percent", to_value(move_req)),
                ],
            ))
        }
        // `ta.drawdown_recovery_level(peak, current, factor, period)` —
        // PYNE-parity drawdown / recovery arithmetic plus the fixed 80%
        // confidence and `period * factor` time estimate.
        "drawdown_recovery_level" => {
            let name = "ta.drawdown_recovery_level";
            check_arity(args, 4, 4, name, span)?;
            let peak = scalar_or(&args[0], 100.0);
            let current = scalar_or(&args[1], 100.0);
            let factor = scalar_or(&args[2], 1.0);
            let period = int_any(args, 3, name, span)?;
            let drawdown = if peak > 0.0 {
                (peak - current) / peak
            } else {
                0.0
            };
            let recovery_needed = if drawdown < 1.0 {
                drawdown / (1.0 - drawdown)
            } else {
                0.0
            };
            let estimated_time = period as f64 * factor;
            Ok(dict(
                span,
                &[
                    ("recovery_level", to_value(peak)),
                    ("percent_needed", to_value(recovery_needed * 100.0)),
                    ("estimated_time", to_value(estimated_time)),
                    ("confidence", Value::Float(80.0)),
                    ("drawdown_percent", to_value(drawdown * 100.0)),
                    ("recovery_timeframe", to_value(estimated_time)),
                    ("recovery_confidence", Value::Float(0.8)),
                ],
            ))
        }
        // `ta.risk_reward_asymmetry(entry, stop, target, win_rate)` —
        // PYNE-parity R:R, expected value and Kelly fraction; `is_favorable`
        // is strictly `expected_value > 0`.
        "risk_reward_asymmetry" => {
            let name = "ta.risk_reward_asymmetry";
            check_arity(args, 4, 4, name, span)?;
            let entry = scalar_or(&args[0], 100.0);
            let stop = scalar_or(&args[1], 95.0);
            let target = scalar_or(&args[2], 110.0);
            let win_rate = scalar_or(&args[3], 0.5);
            let risk = (entry - stop).abs();
            let reward = (target - entry).abs();
            let rr_ratio = if risk > 0.0 { reward / risk } else { 0.0 };
            let ev = win_rate * reward - (1.0 - win_rate) * risk;
            let kelly = if rr_ratio > 0.0 {
                win_rate - (1.0 - win_rate) / rr_ratio
            } else {
                0.0
            };
            Ok(dict(
                span,
                &[
                    ("ratio", to_value(rr_ratio)),
                    ("expected_value", to_value(ev)),
                    ("kelly_percent", to_value(kelly * 100.0)),
                    ("is_favorable", Value::Bool(ev > 0.0)),
                    ("risk_reward_ratio", to_value(rr_ratio)),
                    ("kelly_percentage", to_value(kelly * 100.0)),
                ],
            ))
        }
        // `ta.market_timing_index(trend, momentum, volatility, sentiment)` —
        // PYNE-parity weighted timing score with its fixed recommendation
        // bands and 0.85 confidence.
        "market_timing_index" => {
            let name = "ta.market_timing_index";
            check_arity(args, 4, 4, name, span)?;
            let trend = scalar_or(&args[0], 50.0);
            let mom = scalar_or(&args[1], 50.0);
            let vol = scalar_or(&args[2], 50.0);
            let sent = scalar_or(&args[3], 50.0);
            let score = trend * 0.3 + mom * 0.3 + vol * 0.2 + sent * 0.2;
            let recommendation = if score > 80.0 {
                "strong_buy"
            } else if score > 60.0 {
                "buy"
            } else if score < 20.0 {
                "strong_sell"
            } else if score < 40.0 {
                "sell"
            } else {
                "hold"
            };
            let regime = if trend.abs() > 50.0 {
                "trending"
            } else {
                "ranging"
            };
            let market_condition = if score > 80.0 {
                "optimal_long"
            } else {
                "neutral"
            };
            Ok(dict(
                span,
                &[
                    ("score", to_value(score)),
                    ("recommendation", str_value(recommendation)),
                    ("regime", str_value(regime)),
                    ("timing_index", to_value(score)),
                    ("market_condition", str_value(market_condition)),
                    ("confidence", Value::Float(0.85)),
                ],
            ))
        }
        // `ta.regime_adaptive_signal(strength, volatility_regime,
        // trend_regime, period)` — PYNE-parity 0.8/0.5 dampers; the period is
        // validated but unused. `"sell"` is emitted whenever the adapted
        // strength is not strictly above 0.5.
        "regime_adaptive_signal" => {
            let name = "ta.regime_adaptive_signal";
            check_arity(args, 4, 4, name, span)?;
            let strength = scalar_or(&args[0], 0.5);
            let vol_regime = string_or(args, 1, "normal", name, span)?;
            let trend_regime = string_or(args, 2, "trending", name, span)?;
            let _period = int_any(args, 3, name, span)?;
            let mut adapted = strength;
            let mut regime_fit = 1.0;
            if vol_regime == "high" {
                adapted *= 0.8;
                regime_fit *= 0.8;
            }
            if trend_regime == "ranging" {
                adapted *= 0.5;
                regime_fit *= 0.5;
            }
            let signal = if adapted > 0.5 { "buy" } else { "sell" };
            let recommendation = if trend_regime == "trending" {
                "trend_following"
            } else {
                "mean_reversion"
            };
            Ok(dict(
                span,
                &[
                    ("signal", str_value(signal)),
                    ("strength", to_value(adapted)),
                    ("confidence", to_value(adapted * 100.0)),
                    ("adapted_signal", to_value(adapted)),
                    ("regime_fit", to_value(regime_fit)),
                    ("strategy_recommendation", str_value(recommendation)),
                    ("signal_confidence", to_value(adapted)),
                ],
            ))
        }
        // `ta.position_sizing_score(account_risk, volatility, conviction,
        // correlation)` — PYNE-parity heuristic; the raw score is scaled by
        // 0.1 and clamped to [0, 1].
        "position_sizing_score" => {
            let name = "ta.position_sizing_score";
            check_arity(args, 4, 4, name, span)?;
            let risk = scalar_or(&args[0], 1.0);
            let vol = scalar_or(&args[1], 0.2);
            let conviction = scalar_or(&args[2], 0.5);
            let corr = scalar_or(&args[3], 0.0);
            let raw = (risk / (vol + 0.1)) * conviction * (1.0 - corr);
            let score = (raw * 0.1).clamp(0.0, 1.0);
            Ok(dict(
                span,
                &[
                    ("score", to_value(score * 100.0)),
                    ("position_size_ratio", to_value(score)),
                    ("kelly_fraction", to_value(score * 0.5)),
                    ("correlation_adjustment", to_value(1.0 - corr)),
                ],
            ))
        }
        // `ta.optimal_entry_zone(high, low, close, period)` — PYNE-parity
        // fixed ±1% band around the latest close; high/low and period do not
        // influence the returned levels (only the period's integrality is
        // checked).
        "optimal_entry_zone" => {
            let name = "ta.optimal_entry_zone";
            check_arity(args, 4, 4, name, span)?;
            let _period = int_any(args, 3, name, span)?;
            let c = last_sample_or(&args[2], 0.0);
            Ok(dict(
                span,
                &[
                    ("min", to_value(c * 0.99)),
                    ("max", to_value(c * 1.01)),
                    ("optimal", to_value(c)),
                    ("entry_zone_low", to_value(c * 0.99)),
                    ("entry_zone_high", to_value(c * 1.01)),
                    ("best_entry", to_value(c)),
                    ("zone_strength", Value::Float(85.0)),
                ],
            ))
        }
        // `ta.trailing_exit_level(entry, current, atr, multiplier, step)` —
        // PYNE-parity trailing stop; `step` is validated but unused. The long
        // stop is floored at `entry * 1.001`, which is the source handler's
        // profit-lock quirk.
        "trailing_exit_level" => {
            let name = "ta.trailing_exit_level";
            check_arity(args, 5, 5, name, span)?;
            let entry = scalar_or(&args[0], 100.0);
            let current = scalar_or(&args[1], 100.0);
            let atr = scalar_or(&args[2], 1.0);
            let mult = scalar_or(&args[3], 1.0);
            let _step = scalar_or(&args[4], 1.0);
            let (trail_stop, protected_profit) = if current > entry {
                ((entry * 1.001).max(current - atr * mult), current - entry)
            } else {
                (current + atr * mult, 0.0)
            };
            let risk_reward_current = if atr > 0.0 {
                (current - entry).abs() / atr
            } else {
                0.0
            };
            Ok(dict(
                span,
                &[
                    ("trail_stop", to_value(trail_stop)),
                    ("protected_profit", to_value(protected_profit)),
                    ("risk_reward_current", to_value(risk_reward_current)),
                ],
            ))
        }
        // `ta.mean_reversion_entry(price, sma, stdev, period, threshold)` —
        // PYNE-parity z-score plus fixed entry/stop/target mock levels; the
        // period is validated but unused.
        "mean_reversion_entry" => {
            let name = "ta.mean_reversion_entry";
            check_arity(args, 5, 5, name, span)?;
            let p = last_sample_or(&args[0], 0.0);
            let s = last_sample_or(&args[1], 0.0);
            let sd = last_sample_or(&args[2], 1.0);
            let _period = int_any(args, 3, name, span)?;
            let threshold = scalar_or(&args[4], 2.0);
            let z_score = if sd != 0.0 { (p - s) / sd } else { 0.0 };
            Ok(dict(
                span,
                &[
                    ("entry_price", Value::Float(100.0)),
                    ("stop_loss", Value::Float(95.0)),
                    ("take_profit", Value::Float(105.0)),
                    ("probability", Value::Float(0.7)),
                    ("reversion_probability", Value::Float(0.75)),
                    ("target_price", Value::Float(105.0)),
                    ("z_score", to_value(z_score)),
                    (
                        "is_mean_reversion_setup",
                        Value::Bool(z_score.abs() > threshold),
                    ),
                ],
            ))
        }
        // `ta.ema_cross_signal(fast, slow, threshold)` — PYNE-parity
        // `_ema_cross_signal_inc_update`: previous fast/slow diff, strict
        // crossover/crossunder, neutral while warming up.
        "ema_cross_signal" => {
            let name = "ta.ema_cross_signal";
            check_arity(args, 3, 3, name, span)?;
            let f = last_sample(&args[0]);
            let s = last_sample(&args[1]);
            let threshold = scalar_or(&args[2], 0.0);
            let curr_fast = if f.is_nan() { 0.0 } else { f };
            let curr_slow = if s.is_nan() { 0.0 } else { s };
            let mut st = env.ta_state(key, || TaState::EmaCrossSignal {
                prev_fast: None,
                prev_slow: None,
                count: 0,
            });
            if let TaState::EmaCrossSignal {
                prev_fast,
                prev_slow,
                count,
            } = &mut *st
            {
                *count += 1;
                let (signal, strength, trend_direction) =
                    if *count < 2 || prev_fast.is_none() || prev_slow.is_none() {
                        ("neutral", 0.0, 0)
                    } else {
                        let diff = curr_fast - curr_slow;
                        let prev_diff = prev_fast.unwrap() - prev_slow.unwrap();
                        let crossover = prev_diff <= 0.0 && diff > 0.0;
                        let crossunder = prev_diff >= 0.0 && diff < 0.0;
                        let strength = diff.abs();
                        let trend_direction = if diff > 0.0 { 1 } else { -1 };
                        let signal = if crossover && strength > threshold {
                            "buy"
                        } else if crossunder && strength > threshold {
                            "sell"
                        } else {
                            "neutral"
                        };
                        (signal, strength, trend_direction)
                    };
                *prev_fast = Some(curr_fast);
                *prev_slow = Some(curr_slow);
                return Ok(dict(
                    span,
                    &[
                        ("signal", str_value(signal)),
                        ("strength", to_value(strength)),
                        ("trend_direction", Value::Int(trend_direction)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "EmaCrossSignal"))
        }
        // `ta.rsi_oversold_overbought(rsi, oversold, overbought)` — PYNE-parity
        // strict thresholds (`<` oversold, `>` overbought; equality is
        // neither). An na RSI yields `rsi: na` and both flags false.
        "rsi_oversold_overbought" => {
            let name = "ta.rsi_oversold_overbought";
            check_arity(args, 3, 3, name, span)?;
            let oversold = int_any(args, 1, name, span)? as f64;
            let overbought = int_any(args, 2, name, span)? as f64;
            let r = last_sample(&args[0]);
            let (is_oversold, is_overbought, rsi_value) = if r.is_nan() {
                (false, false, Value::Na)
            } else {
                (r < oversold, r > overbought, to_value(r))
            };
            Ok(dict(
                span,
                &[
                    ("is_oversold", Value::Bool(is_oversold)),
                    ("is_overbought", Value::Bool(is_overbought)),
                    ("rsi", rsi_value),
                ],
            ))
        }
        // `ta.trend_confirmation_score(momentum, trend_alignment, strength,
        // rsi, rsi_alignment, support_distance)` — PYNE-parity
        // `_trend_confirmation_score_inc_update`; the sixth argument is
        // required but unused.
        "trend_confirmation_score" => {
            let name = "ta.trend_confirmation_score";
            check_arity(args, 6, 6, name, span)?;
            let m = last_sample_or(&args[0], 0.0);
            let t = last_sample_or(&args[1], 0.0);
            let s = last_sample_or(&args[2], 1.0);
            let r = last_sample_or(&args[3], 50.0);
            let a = last_sample_or(&args[4], 0.0);
            let momentum_score = (m.abs() * 20.0).min(100.0);
            let trend_score = ((t + 1.0) / 2.0 * 100.0).max(0.0);
            let strength_score = (s * 50.0).min(100.0);
            let rsi_score = if (r - 50.0).abs() > 10.0 {
                ((r - 50.0).abs() * 2.0).min(100.0)
            } else {
                40.0
            };
            let alignment_bonus = if a.abs() > 0.5 { 20.0 } else { 0.0 };
            let total = momentum_score * 0.25
                + trend_score * 0.3
                + strength_score * 0.25
                + rsi_score * 0.15
                + alignment_bonus;
            Ok(to_value(total.clamp(0.0, 100.0)))
        }
        // `ta.strategy_score(rsi, macd, ema_cross, trend)` — PYNE-parity
        // four-factor score in [-100, 100]; `ema_cross` is a Pine bool.
        "strategy_score" => {
            let name = "ta.strategy_score";
            check_arity(args, 4, 4, name, span)?;
            let rsi = scalar_or(&args[0], 50.0);
            let macd = scalar_or(&args[1], 0.0);
            let ema_cross = matches!(args.get(2), Some(Value::Bool(true)));
            let trend = scalar_or(&args[3], 50.0);
            let rsi_normalized = (rsi - 50.0) / 50.0 * 25.0;
            let macd_normalized = (macd * 50.0).clamp(-25.0, 25.0);
            let ema_bonus = if ema_cross { 25.0 } else { -25.0 };
            let trend_normalized = (trend - 50.0) / 50.0 * 25.0;
            let score = rsi_normalized + macd_normalized + ema_bonus + trend_normalized;
            Ok(to_value(score.clamp(-100.0, 100.0)))
        }
        // `ta.probability_of_movement(current, target, atr, period)` —
        // PYNE-parity distance / (atr * sqrt(period)) mapped to [0.1, 0.9];
        // zero current/atr or zero expected move returns the 0.5 prior.
        "probability_of_movement" => {
            let name = "ta.probability_of_movement";
            check_arity(args, 4, 4, name, span)?;
            let current = scalar_or(&args[0], 100.0);
            let target = scalar_or(&args[1], 100.0);
            let atr = scalar_or(&args[2], 1.0);
            let period = int_any(args, 3, name, span)?;
            if current.abs() < 1e-10 || atr.abs() < 1e-10 {
                return Ok(Value::Float(0.5));
            }
            let distance = (target - current).abs();
            let expected_move = atr * (period as f64).sqrt();
            if expected_move == 0.0 {
                return Ok(Value::Float(0.5));
            }
            let probability = (distance / expected_move).min(1.0) * 0.8 + 0.1;
            Ok(to_value(probability.clamp(0.0, 1.0)))
        }
        // `ta.market_structure_pivot(high, low, close, period, mode)` —
        // PYNE-parity last-`period` high/low midpoint; mode 0/1/else scales
        // the range by 2/1.5/0.5. `close` is required but unused.
        "market_structure_pivot" => {
            let name = "ta.market_structure_pivot";
            check_arity(args, 5, 5, name, span)?;
            let period = int_any(args, 3, name, span)?;
            let mode = int_any(args, 4, name, span)?;
            if period <= 0 {
                return Ok(dict(
                    span,
                    &[
                        ("pivot_price", Value::Float(100.0)),
                        ("strength", Value::Float(50.0)),
                        ("structure", str_value("neutral")),
                    ],
                ));
            }
            let n = period as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow { a: wh, b: wl } = &mut *st {
                push_window(wh, last_sample(&args[0]), n);
                push_window(wl, last_sample(&args[1]), n);
                if wh.len() < n || wl.len() < n {
                    return Ok(dict(
                        span,
                        &[
                            ("pivot_price", Value::Float(100.0)),
                            ("strength", Value::Float(50.0)),
                            ("structure", str_value("neutral")),
                        ],
                    ));
                }
                let h_vals: Vec<f64> = wh.iter().copied().filter(|v| !v.is_nan()).collect();
                let l_vals: Vec<f64> = wl.iter().copied().filter(|v| !v.is_nan()).collect();
                if h_vals.is_empty() || l_vals.is_empty() {
                    return Ok(dict(
                        span,
                        &[
                            ("pivot_price", Value::Float(100.0)),
                            ("strength", Value::Float(50.0)),
                            ("structure", str_value("neutral")),
                        ],
                    ));
                }
                let pivot_high = h_vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let pivot_low = l_vals.iter().copied().fold(f64::INFINITY, f64::min);
                let pivot_price = (pivot_high + pivot_low) / 2.0;
                let pivot_range = pivot_high - pivot_low;
                let (structure, strength) = if mode == 0 {
                    ("fractal", (pivot_range * 2.0).min(100.0))
                } else if mode == 1 {
                    ("swing", (pivot_range * 1.5).min(100.0))
                } else {
                    ("block", (pivot_range * 0.5).min(100.0))
                };
                return Ok(dict(
                    span,
                    &[
                        ("pivot_price", to_value(pivot_price)),
                        ("structure", str_value(structure)),
                        ("strength", to_value(strength)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.volatility_regime_score(atr, volatility, vix, threshold)` —
        // PYNE-parity weighted volatility score and regime bands; momentum
        // compares the current ATR with the previous bar's.
        "volatility_regime_score" => {
            let name = "ta.volatility_regime_score";
            check_arity(args, 4, 4, name, span)?;
            let atr = last_sample(&args[0]);
            let vol = last_sample(&args[1]);
            let vix = last_sample(&args[2]);
            let threshold = scalar_or(&args[3], 50.0);
            let atr_val = if atr.is_nan() { 2.0 } else { atr };
            let vol_val = if vol.is_nan() { 0.02 } else { vol };
            let vix_val = if vix.is_nan() { 15.0 } else { vix };
            let atr_score = (atr_val * 20.0).min(100.0);
            let vol_score = (vol_val * 100.0).min(100.0);
            let vix_score = (vix_val * 2.0).min(100.0);
            let volatility_score = atr_score * 0.4 + vol_score * 0.3 + vix_score * 0.3;
            let regime = if volatility_score < threshold * 0.5 {
                "low"
            } else if volatility_score < threshold {
                "normal"
            } else if volatility_score < threshold * 1.5 {
                "high"
            } else {
                "extreme"
            };
            let mut st = env.ta_state(key, || TaState::Prev { prev: None });
            if let TaState::Prev { prev } = &mut *st {
                let momentum = match *prev {
                    Some(p) if !p.is_nan() => {
                        if atr_val > p * 1.05 {
                            "accelerating"
                        } else if atr_val < p * 0.95 {
                            "decelerating"
                        } else {
                            "stable"
                        }
                    }
                    _ => "stable",
                };
                *prev = Some(atr);
                return Ok(dict(
                    span,
                    &[
                        ("regime", str_value(regime)),
                        ("volatility_score", to_value(volatility_score)),
                        ("momentum", str_value(momentum)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "Prev"))
        }
        // `ta.advanced_breakout_detector(price, volume, level, lookback,
        // volume_multiplier)` — PYNE-parity gap / close / volume breakout
        // classifier and pullback probability.
        "advanced_breakout_detector" => {
            let name = "ta.advanced_breakout_detector";
            check_arity(args, 5, 5, name, span)?;
            let level = scalar_or(&args[2], 100.0);
            let lookback = int_any(args, 3, name, span)?;
            let vol_mult = scalar_or(&args[4], 0.5);
            if lookback <= 0 {
                return Ok(dict(
                    span,
                    &[
                        ("breakout_detected", Value::Bool(false)),
                        ("breakout_type", str_value("none")),
                        ("pullback_probability", Value::Float(0.5)),
                    ],
                ));
            }
            let n = lookback as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(2),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow { a: wp, b: wv } = &mut *st {
                push_window(wp, last_sample(&args[0]), 2);
                push_window(wv, last_sample(&args[1]), n);
                if wp.len() < 2 {
                    return Ok(dict(
                        span,
                        &[
                            ("breakout_detected", Value::Bool(false)),
                            ("breakout_type", str_value("none")),
                            ("pullback_probability", Value::Float(0.5)),
                        ],
                    ));
                }
                let current_price = {
                    let v = wp[wp.len() - 1];
                    if v.is_nan() {
                        100.0
                    } else {
                        v
                    }
                };
                let prev_price = {
                    let v = wp[wp.len() - 2];
                    if v.is_nan() {
                        100.0
                    } else {
                        v
                    }
                };
                let current_vol = {
                    let v = wv.back().copied().unwrap_or(f64::NAN);
                    if v.is_nan() {
                        1000.0
                    } else {
                        v
                    }
                };
                let recent_vol: Vec<f64> = wv.iter().copied().filter(|v| !v.is_nan()).collect();
                let avg_vol = if recent_vol.is_empty() {
                    1000.0
                } else {
                    recent_vol.iter().sum::<f64>() / recent_vol.len() as f64
                };
                let gap_breakout = current_price > level && prev_price <= level;
                let close_breakout = current_price > level && (current_price - level).abs() < 0.5;
                let volume_break = current_vol > avg_vol * (1.0 + vol_mult);
                let breakout_detected = gap_breakout || close_breakout || volume_break;
                let breakout_type = if gap_breakout {
                    "gap"
                } else if close_breakout && volume_break {
                    "volume_break"
                } else if close_breakout {
                    "close_above"
                } else {
                    "none"
                };
                let pullback_prob = (0.8 - (current_vol / avg_vol - 1.0) * 0.3).max(0.1);
                return Ok(dict(
                    span,
                    &[
                        ("breakout_detected", Value::Bool(breakout_detected)),
                        ("breakout_type", str_value(breakout_type)),
                        ("pullback_probability", to_value(pullback_prob)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.pullback_bounce_level(high, low, close, trend_direction,
        // lookback)` — PYNE-parity 38.2% Fibonacci retracement of the last
        // `lookback` swing; `close` is required but unused.
        "pullback_bounce_level" => {
            let name = "ta.pullback_bounce_level";
            check_arity(args, 5, 5, name, span)?;
            let trend_dir = int_any(args, 3, name, span)?;
            let lookback = int_any(args, 4, name, span)?;
            if lookback <= 0 {
                return Ok(dict(
                    span,
                    &[
                        ("primary_level", Value::Float(100.0)),
                        ("bounce_probability", Value::Float(0.5)),
                        ("support_strength", Value::Float(50.0)),
                    ],
                ));
            }
            let n = lookback as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow { a: wh, b: wl } = &mut *st {
                push_window(wh, last_sample(&args[0]), n);
                push_window(wl, last_sample(&args[1]), n);
                let h_vals: Vec<f64> = wh.iter().copied().filter(|v| !v.is_nan()).collect();
                let l_vals: Vec<f64> = wl.iter().copied().filter(|v| !v.is_nan()).collect();
                if h_vals.is_empty() || l_vals.is_empty() {
                    return Ok(dict(
                        span,
                        &[
                            ("primary_level", Value::Float(100.0)),
                            ("bounce_probability", Value::Float(0.5)),
                            ("support_strength", Value::Float(50.0)),
                        ],
                    ));
                }
                let swing_high = h_vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let swing_low = l_vals.iter().copied().fold(f64::INFINITY, f64::min);
                let swing_range = swing_high - swing_low;
                let fib_level = if trend_dir > 0 {
                    swing_low + swing_range * 0.382
                } else {
                    swing_high - swing_range * 0.382
                };
                let bounce_prob = (0.5 + (swing_range / swing_high) * 1.0).min(0.95);
                let support_strength = ((swing_range / swing_high) * 100.0).min(100.0);
                return Ok(dict(
                    span,
                    &[
                        ("primary_level", to_value(fib_level)),
                        ("bounce_probability", to_value(bounce_prob)),
                        ("support_strength", to_value(support_strength)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // ════════════════════════════════════════════════════════════════════
        // Slice 39a — PYNE extension batch 3 (the final 17 `ta.*` names in
        // `parity/gaps.json`). Each arm is a direct port of the PYNE 0.7.6
        // handler selected by the mixin MRO: `AdvancedIndicators` wins over
        // `EconomicsIndicators`/`StrategiesIndicators`/`SynthesizerIndicators`
        // for the duplicated names, so the advanced formulas are used where
        // both exist. The heuristic / mock formulas are reproduced verbatim
        // and tagged "PYNE-parity" rather than "corrected": the requirement
        // is the 942-name surface, not a re-derived TA library.
        //
        // Multi-field PYNE dict results are Pine maps (`Value::Map`) so the
        // key names survive. List-taking handlers accumulate a chronological
        // per-call-site history (PYNE `_SERIES_MAX` = 256) and use an array
        // argument as-is, matching the existing bare legacy ports.
        // ════════════════════════════════════════════════════════════════════
        // `ta.bid_ask_imbalance(bid_size, ask_size, bid_price, ask_price)` —
        // PYNE-parity microstructure dict; zero size -> zero ratio and spread,
        // spread is `ask - bid` only when `bid > 0`.
        "bid_ask_imbalance" => {
            let name = "ta.bid_ask_imbalance";
            check_arity(args, 4, 4, name, span)?;
            let bid_size = scalar_or(&args[0], 0.0);
            let ask_size = scalar_or(&args[1], 0.0);
            let bid_price = scalar_or(&args[2], 0.0);
            let ask_price = scalar_or(&args[3], 0.0);
            let total = bid_size + ask_size;
            let (imbalance, spread) = if total == 0.0 {
                (0.0, 0.0)
            } else {
                let imbalance = (bid_size - ask_size) / total;
                let spread = if bid_price > 0.0 {
                    ask_price - bid_price
                } else {
                    0.0
                };
                (imbalance, spread)
            };
            Ok(dict(
                span,
                &[
                    ("imbalance_ratio", to_value(imbalance)),
                    ("spread", to_value(spread)),
                ],
            ))
        }
        // `ta.breakout_detection(close, resistance, support)` — PYNE-parity
        // resistance/support breakout classifier; strength is percent beyond
        // the level, `0.0` for a non-positive level.
        "breakout_detection" => {
            let name = "ta.breakout_detection";
            check_arity(args, 3, 3, name, span)?;
            let close = scalar_or(&args[0], 0.0);
            let resistance = scalar_or(&args[1], 0.0);
            let support = scalar_or(&args[2], 0.0);
            if close > resistance {
                let strength = if resistance > 0.0 {
                    (close - resistance) / resistance * 100.0
                } else {
                    0.0
                };
                return Ok(dict(
                    span,
                    &[
                        ("is_breakout", Value::Bool(true)),
                        ("breakout_type", str_value("resistance")),
                        ("breakout_strength", to_value(strength)),
                    ],
                ));
            }
            if close < support {
                let strength = if support > 0.0 {
                    (support - close) / support * 100.0
                } else {
                    0.0
                };
                return Ok(dict(
                    span,
                    &[
                        ("is_breakout", Value::Bool(true)),
                        ("breakout_type", str_value("support")),
                        ("breakout_strength", to_value(strength)),
                    ],
                ));
            }
            Ok(dict(
                span,
                &[
                    ("is_breakout", Value::Bool(false)),
                    ("breakout_type", str_value("none")),
                    ("breakout_strength", Value::Float(0.0)),
                ],
            ))
        }
        // `ta.contrarian_signal(sentiment, volatility, time_since_extreme)` —
        // PYNE-parity five-band contrarian classifier with fixed confidences.
        "contrarian_signal" => {
            let name = "ta.contrarian_signal";
            check_arity(args, 3, 3, name, span)?;
            let sentiment = scalar_or(&args[0], 50.0);
            let volatility = scalar_or(&args[1], 1.0);
            let time_extreme = scalar_or(&args[2], 10.0);
            let strong_extreme =
                !(20.0..=80.0).contains(&sentiment) && time_extreme < 5.0 && volatility > 2.0;
            let (signal, strength, confidence) = if strong_extreme {
                ("strong_contrarian", 0.9, 0.8)
            } else if !(35.0..=65.0).contains(&sentiment) {
                ("mild_contrarian", 0.6, 0.6)
            } else if sentiment > 45.0 && sentiment < 55.0 {
                ("follow_crowd", 0.3, 0.4)
            } else {
                ("neutral", 0.5, 0.5)
            };
            Ok(dict(
                span,
                &[
                    ("signal", str_value(signal)),
                    ("strength", Value::Float(strength)),
                    ("confidence", Value::Float(confidence)),
                ],
            ))
        }
        // `ta.correlation_filter(sig1, sig2, sig3, num_signals, threshold)` —
        // PYNE-parity pairwise sign agreement of the three signals' latest
        // samples; `num_signals` is validated but unused (PYNE discards it).
        "correlation_filter" => {
            let name = "ta.correlation_filter";
            check_arity(args, 5, 5, name, span)?;
            let _num_signals = int_any(args, 3, name, span)?;
            let threshold = scalar_or(&args[4], 0.7);
            let mut last_vals = Vec::with_capacity(3);
            for arg in args.iter().take(3) {
                let v = last_sample(arg);
                if !v.is_nan() {
                    last_vals.push(v);
                }
            }
            if last_vals.len() < 2 {
                return Ok(dict(
                    span,
                    &[
                        ("is_correlated", Value::Bool(false)),
                        ("signal_agreement", Value::Float(0.0)),
                        ("divergence_count", Value::Int(0)),
                    ],
                ));
            }
            let mut agreement = 0usize;
            let mut divergence = 0usize;
            for i in 0..last_vals.len() {
                for j in (i + 1)..last_vals.len() {
                    if last_vals[i] * last_vals[j] > 0.0 {
                        agreement += 1;
                    } else {
                        divergence += 1;
                    }
                }
            }
            let total_pairs = last_vals.len() * (last_vals.len() - 1) / 2;
            let signal_agreement = if total_pairs > 0 {
                agreement as f64 / total_pairs as f64 * 100.0
            } else {
                0.0
            };
            let is_correlated = signal_agreement / 100.0 >= threshold;
            Ok(dict(
                span,
                &[
                    ("is_correlated", Value::Bool(is_correlated)),
                    ("signal_agreement", to_value(signal_agreement)),
                    ("divergence_count", Value::Int(divergence as i64)),
                ],
            ))
        }
        // `ta.divergence_detector(price, indicator, lookback)` — PYNE-parity
        // first/last comparison of the last `lookback` numeric samples.
        "divergence_detector" => {
            let name = "ta.divergence_detector";
            check_arity(args, 3, 3, name, span)?;
            let lookback = int_any(args, 2, name, span)?;
            let neutral = || {
                dict(
                    span,
                    &[
                        ("is_bullish", Value::Bool(false)),
                        ("is_bearish", Value::Bool(false)),
                        ("strength", Value::Float(0.0)),
                    ],
                )
            };
            if lookback < 1 || lookback as usize > SERIES_MAX {
                return Ok(neutral());
            }
            let n = lookback as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow {
                a: price_ring,
                b: ind_ring,
            } = &mut *st
            {
                let price_hist = hist_or_array(&args[0], price_ring);
                let ind_hist = hist_or_array(&args[1], ind_ring);
                if price_hist.len() < n || ind_hist.len() < n {
                    return Ok(neutral());
                }
                let prices = numeric_only(&last_n(&price_hist, n));
                let indicators = numeric_only(&last_n(&ind_hist, n));
                if prices.len() < 2 || indicators.len() < 2 {
                    return Ok(neutral());
                }
                let price_last = prices[prices.len() - 1];
                let ind_last = indicators[indicators.len() - 1];
                let bullish = price_last < prices[0] && ind_last > indicators[0];
                let bearish = price_last > prices[0] && ind_last < indicators[0];
                let strength = ((ind_last - indicators[0]).abs() / 100.0).min(1.0);
                return Ok(dict(
                    span,
                    &[
                        ("is_bullish", Value::Bool(bullish)),
                        ("is_bearish", Value::Bool(bearish)),
                        ("strength", to_value(strength)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.economic_impact_score(price_change, volatility, volume_change)`
        // — PYNE-parity weighted impact score in [0, 100].
        "economic_impact_score" => {
            let name = "ta.economic_impact_score";
            check_arity(args, 3, 3, name, span)?;
            let price_change = scalar_or(&args[0], 0.0);
            let volatility = scalar_or(&args[1], 0.0);
            let volume_change = scalar_or(&args[2], 0.0);
            let pc_score = (price_change.abs() * 20.0).min(100.0);
            let vol_score = (volatility * 30.0).min(100.0);
            let vc_score = (volume_change * 25.0).min(100.0);
            let impact = ((pc_score + vol_score + vc_score) / 3.0).clamp(0.0, 100.0);
            Ok(to_value(impact))
        }
        // `ta.employment_cycle_indicator(cyclical, defensive, unemployment)` —
        // PYNE-parity cycle classifier from the first/last sample of each
        // history; empty history -> "mid_cycle", na unemployment -> 0.05.
        "employment_cycle_indicator" => {
            let name = "ta.employment_cycle_indicator";
            check_arity(args, 3, 3, name, span)?;
            let mut st = env.ta_state(key, || TaState::ThreeWindow {
                a: VecDeque::with_capacity(SERIES_MAX),
                b: VecDeque::with_capacity(SERIES_MAX),
                c: VecDeque::with_capacity(SERIES_MAX),
            });
            if let TaState::ThreeWindow { a, b, c } = &mut *st {
                let cyclical = hist_or_array(&args[0], a);
                let defensive = hist_or_array(&args[1], b);
                let unemployment = hist_or_array(&args[2], c);
                if cyclical.is_empty() || defensive.is_empty() || unemployment.is_empty() {
                    return Ok(str_value("mid_cycle"));
                }
                let cyc_first = cyclical[0];
                let cyc_last = cyclical[cyclical.len() - 1];
                let cyc_perf = if !cyc_first.is_nan() && !cyc_last.is_nan() && cyc_first != 0.0 {
                    (cyc_last - cyc_first) / cyc_first
                } else {
                    0.0
                };
                let def_first = defensive[0];
                let def_last = defensive[defensive.len() - 1];
                let def_perf = if !def_first.is_nan() && !def_last.is_nan() && def_first != 0.0 {
                    (def_last - def_first) / def_first
                } else {
                    0.0
                };
                let unemp = unemployment[unemployment.len() - 1];
                let unemp = if unemp.is_nan() { 0.05 } else { unemp };
                let out = if cyc_perf > def_perf && unemp < 0.04 {
                    "early_cycle"
                } else if cyc_perf > def_perf && unemp < 0.06 {
                    "mid_cycle"
                } else if cyc_perf < def_perf && unemp > 0.05 {
                    "late_cycle"
                } else {
                    "recession"
                };
                return Ok(str_value(out));
            }
            Err(state_mismatch(span, tag, "ThreeWindow"))
        }
        // `ta.gdp_growth_proxy(breadth, volume, momentum)` — PYNE-parity
        // growth estimate in [-2, 4] from breadth, volume change and momentum.
        "gdp_growth_proxy" => {
            let name = "ta.gdp_growth_proxy";
            check_arity(args, 3, 3, name, span)?;
            let mut st = env.ta_state(key, || TaState::ThreeWindow {
                a: VecDeque::with_capacity(SERIES_MAX),
                b: VecDeque::with_capacity(SERIES_MAX),
                c: VecDeque::with_capacity(SERIES_MAX),
            });
            if let TaState::ThreeWindow { a, b, c } = &mut *st {
                let breadth = hist_or_array(&args[0], a);
                let volume = hist_or_array(&args[1], b);
                let momentum = hist_or_array(&args[2], c);
                if breadth.is_empty() || volume.is_empty() || momentum.is_empty() {
                    return Ok(Value::Float(0.0));
                }
                let b_last = breadth[breadth.len() - 1];
                let b_score = (if b_last.is_nan() { 0.5 } else { b_last }) * 2.0 - 1.0;
                let v_first = volume[0];
                let v_last = volume[volume.len() - 1];
                let v_change = if !v_first.is_nan() && !v_last.is_nan() && v_first != 0.0 {
                    (v_last - v_first) / v_first * 100.0
                } else {
                    0.0
                };
                let m_last = momentum[momentum.len() - 1];
                let m_score = (if m_last.is_nan() { 0.0 } else { m_last }) / 100.0;
                let gdp = (b_score * 1.5 + v_change / 100.0 + m_score).clamp(-2.0, 4.0);
                return Ok(to_value(gdp));
            }
            Err(state_mismatch(span, tag, "ThreeWindow"))
        }
        // `ta.inflation_proxy_indicator(usd, commodities, yields)` — PYNE-
        // parity pressure estimate in [-100, 100] from first/last changes.
        "inflation_proxy_indicator" => {
            let name = "ta.inflation_proxy_indicator";
            check_arity(args, 3, 3, name, span)?;
            let mut st = env.ta_state(key, || TaState::ThreeWindow {
                a: VecDeque::with_capacity(SERIES_MAX),
                b: VecDeque::with_capacity(SERIES_MAX),
                c: VecDeque::with_capacity(SERIES_MAX),
            });
            if let TaState::ThreeWindow { a, b, c } = &mut *st {
                let usd = hist_or_array(&args[0], a);
                let commodities = hist_or_array(&args[1], b);
                let yields = hist_or_array(&args[2], c);
                if usd.is_empty() || commodities.is_empty() || yields.is_empty() {
                    return Ok(Value::Float(0.0));
                }
                let usd_first = usd[0];
                let usd_last = usd[usd.len() - 1];
                let usd_change = if !usd_first.is_nan() && !usd_last.is_nan() && usd_first != 0.0 {
                    -((usd_last - usd_first) / usd_first * 100.0)
                } else {
                    0.0
                };
                let comm_first = commodities[0];
                let comm_last = commodities[commodities.len() - 1];
                let comm_change =
                    if !comm_first.is_nan() && !comm_last.is_nan() && comm_first != 0.0 {
                        (comm_last - comm_first) / comm_first * 100.0
                    } else {
                        0.0
                    };
                let y_first = yields[0];
                let y_last = yields[yields.len() - 1];
                let yields_change = if !y_first.is_nan() && !y_last.is_nan() {
                    y_last - y_first
                } else {
                    0.0
                };
                let pressure = usd_change * 0.3 + comm_change * 0.4 + yields_change * 0.3;
                return Ok(to_value((pressure * 10.0).clamp(-100.0, 100.0)));
            }
            Err(state_mismatch(span, tag, "ThreeWindow"))
        }
        // `ta.intelligent_strategy_synthesizer(trend, momentum, volatility,
        // volume, market_condition, risk_profile)` — PYNE-parity meta-signal
        // with its fixed recommendation/confidence/priority bands.
        "intelligent_strategy_synthesizer" => {
            let name = "ta.intelligent_strategy_synthesizer";
            check_arity(args, 6, 6, name, span)?;
            let market_condition = match &args[4] {
                Value::Str(s) => s.as_ref(),
                _ => "ranging",
            };
            let risk_profile = match &args[5] {
                Value::Str(s) => s.as_ref(),
                _ => "balanced",
            };
            let mut st = env.ta_state(key, || TaState::FourWindow {
                a: VecDeque::with_capacity(SERIES_MAX),
                b: VecDeque::with_capacity(SERIES_MAX),
                c: VecDeque::with_capacity(SERIES_MAX),
                d: VecDeque::with_capacity(SERIES_MAX),
            });
            if let TaState::FourWindow { a, b, c, d } = &mut *st {
                let trend = hist_or_array(&args[0], a);
                let momentum = hist_or_array(&args[1], b);
                let volatility = hist_or_array(&args[2], c);
                let volume = hist_or_array(&args[3], d);
                let trend_avg = mean_or(&numeric_only(&trend), 0.0);
                let momentum_avg = mean_or(&numeric_only(&momentum), 0.0);
                let volatility_avg = mean_or(&numeric_only(&volatility), 0.5);
                let volume_avg = mean_or(&numeric_only(&volume), 0.0);
                let volatility_normalized = volatility_avg.clamp(0.0, 1.0);
                let composite =
                    (trend_avg * 0.4 + momentum_avg * 0.35 + volume_avg * 0.25).clamp(-1.0, 1.0);
                let mut agreement_count = 0u32;
                if trend_avg.abs() > 0.3 {
                    agreement_count += 1;
                }
                if momentum_avg.abs() > 0.3 {
                    agreement_count += 1;
                }
                if volume_avg.abs() > 0.3 {
                    agreement_count += 1;
                }
                let base_confidence = agreement_count as f64 / 3.0;
                let confidence_level =
                    (base_confidence - volatility_normalized * 0.3).clamp(0.1, 0.99);
                let recommendation = if composite > 0.6 {
                    if risk_profile == "aggressive" {
                        "aggressive_long"
                    } else {
                        "conservative_long"
                    }
                } else if composite > 0.2 {
                    "conservative_long"
                } else if composite < -0.6 {
                    if risk_profile == "aggressive" {
                        "aggressive_short"
                    } else {
                        "conservative_short"
                    }
                } else if composite < -0.2 {
                    "conservative_short"
                } else {
                    "hold"
                };
                let risk_mult = if risk_profile == "conservative" {
                    0.5
                } else if risk_profile == "aggressive" {
                    1.5
                } else {
                    1.0
                };
                let risk_level = volatility_normalized * 50.0 * risk_mult;
                let abs_signal = composite.abs();
                let expected_return = abs_signal * 3.0;
                let holding_period = if volatility_normalized > 0.7 {
                    "scalp"
                } else if volatility_normalized > 0.5 {
                    "day_trade"
                } else if abs_signal > 0.5 {
                    "swing"
                } else {
                    "position"
                };
                let stop_loss_priority = if recommendation == "aggressive_short"
                    || recommendation == "conservative_short"
                {
                    -0.7
                } else if recommendation == "aggressive_long"
                    || recommendation == "conservative_long"
                {
                    -0.2
                } else {
                    -0.15
                };
                let take_profit_priority = if recommendation == "aggressive_long"
                    || recommendation == "aggressive_short"
                {
                    1.5
                } else if recommendation == "conservative_long"
                    || recommendation == "conservative_short"
                {
                    1.0
                } else {
                    0.5
                };
                let regime_alignment = match market_condition {
                    "trending_up" => {
                        if composite > 0.0 {
                            90.0
                        } else if composite > -0.3 {
                            60.0
                        } else {
                            30.0
                        }
                    }
                    "trending_down" => {
                        if composite < 0.0 {
                            90.0
                        } else if composite < 0.3 {
                            60.0
                        } else {
                            30.0
                        }
                    }
                    "ranging" => 50.0 + (1.0 - abs_signal) * 30.0,
                    "volatile" => 30.0 + abs_signal * 40.0,
                    _ => 40.0,
                };
                return Ok(dict(
                    span,
                    &[
                        ("composite_signal", to_value(composite)),
                        ("confidence_level", to_value(confidence_level)),
                        ("strategy_recommendation", str_value(recommendation)),
                        ("risk_level", to_value(risk_level.clamp(0.0, 100.0))),
                        ("expected_return", to_value(expected_return)),
                        ("holding_period", str_value(holding_period)),
                        ("stop_loss_priority", Value::Float(stop_loss_priority)),
                        ("take_profit_priority", Value::Float(take_profit_priority)),
                        (
                            "regime_alignment",
                            to_value(regime_alignment.clamp(0.0, 100.0)),
                        ),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "FourWindow"))
        }
        // `ta.momentum_divergence(price, momentum_fast, momentum_slow)` —
        // PYNE-parity last-two-sample divergence across two momentum legs.
        "momentum_divergence" => {
            let name = "ta.momentum_divergence";
            check_arity(args, 3, 3, name, span)?;
            let neutral = || {
                dict(
                    span,
                    &[
                        ("divergence_type", str_value("none")),
                        ("strength", Value::Float(0.0)),
                        ("bars_since", Value::Int(0)),
                    ],
                )
            };
            let mut st = env.ta_state(key, || TaState::ThreeWindow {
                a: VecDeque::with_capacity(2),
                b: VecDeque::with_capacity(2),
                c: VecDeque::with_capacity(2),
            });
            if let TaState::ThreeWindow { a, b, c } = &mut *st {
                let price = hist_or_array(&args[0], a);
                let mom_fast = hist_or_array(&args[1], b);
                let mom_slow = hist_or_array(&args[2], c);
                if price.len() < 2 || mom_fast.len() < 2 || mom_slow.len() < 2 {
                    return Ok(neutral());
                }
                let price_vals = numeric_only(&last_n(&price, 2));
                let mf_vals = numeric_only(&last_n(&mom_fast, 2));
                let ms_vals = numeric_only(&last_n(&mom_slow, 2));
                if price_vals.len() < 2 || mf_vals.len() < 2 || ms_vals.len() < 2 {
                    return Ok(neutral());
                }
                let price_lower = price_vals[1] < price_vals[0];
                let mf_higher = mf_vals[1] > mf_vals[0];
                let ms_higher = ms_vals[1] > ms_vals[0];
                let bullish = price_lower && mf_higher && ms_higher;
                let bearish = !price_lower && !mf_higher && !ms_higher;
                let div_type = if bullish {
                    "bullish"
                } else if bearish {
                    "bearish"
                } else {
                    "none"
                };
                let strength = ((mf_vals[1] - mf_vals[0]).abs() / 100.0).min(1.0);
                return Ok(dict(
                    span,
                    &[
                        ("divergence_type", str_value(div_type)),
                        ("strength", to_value(strength)),
                        ("bars_since", Value::Int(1)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "ThreeWindow"))
        }
        // `ta.multi_timeframe_signal(sig_short, sig_mid, sig_long, w_short,
        // w_mid, w_long)` — PYNE-parity weighted alignment across timeframes.
        "multi_timeframe_signal" => {
            let name = "ta.multi_timeframe_signal";
            check_arity(args, 6, 6, name, span)?;
            let sig_short = scalar_or(&args[0], 0.0);
            let sig_mid = scalar_or(&args[1], 0.0);
            let sig_long = scalar_or(&args[2], 0.0);
            let w_short = scalar_or(&args[3], 0.33);
            let w_mid = scalar_or(&args[4], 0.33);
            let w_long = scalar_or(&args[5], 0.34);
            let combined =
                (sig_short * w_short + sig_mid * w_mid + sig_long * w_long).clamp(-1.0, 1.0);
            // PYNE's nested branch table collapses to: all three the same
            // sign -> 3, any same-sign pair -> 2, otherwise 0. A value cannot
            // be both positive and negative, so the counts are exclusive.
            let positive = [sig_short > 0.0, sig_mid > 0.0, sig_long > 0.0]
                .iter()
                .filter(|b| **b)
                .count();
            let negative = [sig_short < 0.0, sig_mid < 0.0, sig_long < 0.0]
                .iter()
                .filter(|b| **b)
                .count();
            let agreement = if positive == 3 || negative == 3 {
                3
            } else if positive == 2 || negative == 2 {
                2
            } else {
                0
            };
            let alignment_quality = agreement as f64 / 3.0 * 100.0;
            Ok(dict(
                span,
                &[
                    ("combined_signal", to_value(combined)),
                    ("signal_agreement", Value::Int(agreement)),
                    ("alignment_quality", to_value(alignment_quality)),
                ],
            ))
        }
        // `ta.signal_confluence(signals)` — PYNE-parity count of non-zero
        // numeric map values and their bullish/bearish majority.
        "signal_confluence" => {
            let name = "ta.signal_confluence";
            check_arity(args, 1, 1, name, span)?;
            let (signal_count, bullish, bearish, total) = match &args[0] {
                Value::Map(m) => {
                    let map = m.borrow();
                    let values = map.values();
                    let total = values.len();
                    let mut signal_count = 0usize;
                    let mut bullish = 0usize;
                    let mut bearish = 0usize;
                    for value in &values {
                        let x = src_val(value);
                        if x.is_nan() {
                            continue;
                        }
                        if x > 0.0 {
                            bullish += 1;
                            signal_count += 1;
                        } else if x < 0.0 {
                            bearish += 1;
                            signal_count += 1;
                        }
                    }
                    (signal_count, bullish, bearish, total)
                }
                _ => (0, 0, 0, 0),
            };
            let total = if total > 0 { total } else { 1 };
            let confluence_level = signal_count as f64 / total as f64;
            let primary = if bullish > bearish {
                "buy"
            } else if bearish > bullish {
                "sell"
            } else {
                "neutral"
            };
            Ok(dict(
                span,
                &[
                    ("signal_count", Value::Int(signal_count as i64)),
                    ("confluence_level", to_value(confluence_level)),
                    ("primary_signal", str_value(primary)),
                ],
            ))
        }
        // `ta.spread_analysis(bid, ask, period)` — PYNE-parity bid/ask spread
        // average, percent of the current mid and increasing/decreasing trend.
        "spread_analysis" => {
            let name = "ta.spread_analysis";
            check_arity(args, 3, 3, name, span)?;
            let period = int_any(args, 2, name, span)?;
            let default = || {
                dict(
                    span,
                    &[
                        ("avg_spread", Value::Float(0.0)),
                        ("spread_percent", Value::Float(0.0)),
                        ("spread_trend", str_value("stable")),
                    ],
                )
            };
            if period < 1 || period as usize > SERIES_MAX {
                return Ok(default());
            }
            let n = period as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow {
                a: bid_ring,
                b: ask_ring,
            } = &mut *st
            {
                let bid_hist = hist_or_array(&args[0], bid_ring);
                let ask_hist = hist_or_array(&args[1], ask_ring);
                if bid_hist.len() < n || ask_hist.len() < n {
                    return Ok(default());
                }
                let bid_window = last_n(&bid_hist, n);
                let ask_window = last_n(&ask_hist, n);
                let mut spreads = Vec::new();
                for (b, a) in bid_window.iter().zip(ask_window.iter()) {
                    if !b.is_nan() && !a.is_nan() && *a > *b && *b > 0.0 {
                        spreads.push(*a - *b);
                    }
                }
                if spreads.is_empty() {
                    return Ok(default());
                }
                let avg_spread = spreads.iter().sum::<f64>() / spreads.len() as f64;
                let last_bid = bid_window[n - 1];
                let last_ask = ask_window[n - 1];
                let mid = if last_bid.is_nan() || last_ask.is_nan() {
                    100.0
                } else {
                    (last_ask + last_bid) / 2.0
                };
                let spread_percent = if mid > 0.0 {
                    avg_spread / mid * 100.0
                } else {
                    0.0
                };
                let trend = if spreads.len() >= 2 {
                    let first = spreads[0];
                    let last = spreads[spreads.len() - 1];
                    if last > first * 1.1 {
                        "increasing"
                    } else if last < first * 0.9 {
                        "decreasing"
                    } else {
                        "stable"
                    }
                } else {
                    "stable"
                };
                return Ok(dict(
                    span,
                    &[
                        ("avg_spread", to_value(avg_spread)),
                        ("spread_percent", to_value(spread_percent)),
                        ("spread_trend", str_value(trend)),
                    ],
                ));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.volume_profile_high(price, volume)` — PYNE-parity POC price: the
        // price at the first strictly-highest numeric volume in the history.
        "volume_profile_high" => {
            let name = "ta.volume_profile_high";
            check_arity(args, 2, 2, name, span)?;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(SERIES_MAX),
                b: VecDeque::with_capacity(SERIES_MAX),
            });
            if let TaState::TwoWindow {
                a: price_ring,
                b: volume_ring,
            } = &mut *st
            {
                let prices = hist_or_array(&args[0], price_ring);
                let volumes = hist_or_array(&args[1], volume_ring);
                if prices.is_empty() || volumes.is_empty() || prices.len() != volumes.len() {
                    return Ok(Value::Float(0.0));
                }
                let mut max_volume = 0.0;
                let mut max_price = 0.0;
                for (p, v) in prices.iter().zip(volumes.iter()) {
                    if !v.is_nan() && *v > max_volume {
                        max_volume = *v;
                        max_price = if p.is_nan() { 0.0 } else { *p };
                    }
                }
                return Ok(to_value(max_price));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.volume_profile_low(close, volume, period, levels)` — PYNE-parity
        // LVN price: lower edge of the lowest-volume bucket over `period`.
        "volume_profile_low" => {
            let name = "ta.volume_profile_low";
            check_arity(args, 4, 4, name, span)?;
            let period = int_any(args, 2, name, span)?;
            let levels = int_any(args, 3, name, span)?;
            let cap = if period >= 1 {
                (period as usize).min(SERIES_MAX)
            } else {
                SERIES_MAX
            };
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(cap),
                b: VecDeque::with_capacity(cap),
            });
            if let TaState::TwoWindow {
                a: close_ring,
                b: volume_ring,
            } = &mut *st
            {
                let closes = hist_or_array(&args[0], close_ring);
                let volumes = hist_or_array(&args[1], volume_ring);
                let default = || {
                    if closes.is_empty() {
                        Value::Float(100.0)
                    } else {
                        to_value(closes[closes.len() - 1])
                    }
                };
                if period < 1
                    || levels < 1
                    || period as usize > SERIES_MAX
                    || closes.len() < period as usize
                {
                    return Ok(default());
                }
                let n = period as usize;
                let levels = levels as usize;
                let closes = last_n(&closes, n);
                let volumes = last_n(&volumes, n);
                if volumes.len() < n {
                    return Ok(default());
                }
                let data: Vec<(f64, f64)> = closes
                    .iter()
                    .zip(volumes.iter())
                    .filter(|(p, v)| !p.is_nan() && !v.is_nan())
                    .map(|(p, v)| (*p, *v))
                    .collect();
                if data.is_empty() {
                    return Ok(default());
                }
                let min_price = data.iter().map(|(p, _)| *p).fold(f64::INFINITY, f64::min);
                let max_price = data
                    .iter()
                    .map(|(p, _)| *p)
                    .fold(f64::NEG_INFINITY, f64::max);
                if min_price == max_price {
                    return Ok(to_value(min_price));
                }
                let bucket_size = (max_price - min_price) / levels as f64;
                let mut buckets = vec![0.0; levels];
                for (price, volume) in &data {
                    let idx = (((price - min_price) / bucket_size) as usize).min(levels - 1);
                    buckets[idx] += volume;
                }
                let mut min_idx = 0;
                for (i, v) in buckets.iter().enumerate().skip(1) {
                    if *v < buckets[min_idx] {
                        min_idx = i;
                    }
                }
                return Ok(to_value(min_price + min_idx as f64 * bucket_size));
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        // `ta.volume_weighted_momentum(series, volume, length)` — PYNE-parity
        // `sum(Δprice * volume) / sum(volume)`; short window or na price -> na,
        // na volume counts as 0, zero volume sum -> 0.0.
        "volume_weighted_momentum" => {
            let name = "ta.volume_weighted_momentum";
            check_arity(args, 3, 3, name, span)?;
            let length = int_any(args, 2, name, span)?;
            if length < 1 || length as usize > SERIES_MAX {
                return Ok(Value::Na);
            }
            let n = length as usize;
            let mut st = env.ta_state(key, || TaState::TwoWindow {
                a: VecDeque::with_capacity(n + 1),
                b: VecDeque::with_capacity(n),
            });
            if let TaState::TwoWindow {
                a: price_ring,
                b: volume_ring,
            } = &mut *st
            {
                push_window(price_ring, last_sample(&args[0]), n + 1);
                push_window(volume_ring, last_sample(&args[1]), n);
                if volume_ring.len() < n {
                    return Ok(Value::Na);
                }
                let prices: Vec<f64> = price_ring.iter().copied().collect();
                let volumes: Vec<f64> = volume_ring.iter().copied().collect();
                let mut momentum_sum = 0.0;
                let mut volume_sum = 0.0;
                for i in 0..n {
                    let end = prices.len() - 1 - i;
                    if end == 0 {
                        break;
                    }
                    let current = prices[end];
                    let previous = prices[end - 1];
                    if current.is_nan() || previous.is_nan() {
                        return Ok(Value::Na);
                    }
                    let vol = volumes[volumes.len() - 1 - i];
                    let vol = if vol.is_nan() { 0.0 } else { vol };
                    momentum_sum += (current - previous) * vol;
                    volume_sum += vol;
                }
                return Ok(if volume_sum > 0.0 {
                    to_value(momentum_sum / volume_sum)
                } else {
                    Value::Float(0.0)
                });
            }
            Err(state_mismatch(span, tag, "TwoWindow"))
        }
        other => Err(EvalError::at(
            span,
            format!(
                "unknown ta function `ta.{other}` (supported: {})",
                TA_MEMBERS.join(", ")
            ),
        )),
    }
}

fn push_window(buf: &mut VecDeque<f64>, v: f64, cap: usize) -> Option<f64> {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front()
    } else {
        None
    }
}

/// Fresh SMA state for `ta.stoch_smooth` / `ta.volume_thrust` legs.
fn new_sma_state() -> TaState {
    TaState::Sma {
        buf: VecDeque::new(),
        sum: 0.0,
        nan: 0,
    }
}

/// Push a `(high, low)` sample into a fixed-depth pivot ring.
fn push_hl(ring: &mut VecDeque<(f64, f64)>, high: f64, low: f64, cap: usize) {
    ring.push_back((high, low));
    if ring.len() > cap {
        ring.pop_front();
    }
}

/// If `ring` holds a full `2*period + 1` window, return
/// `(center_index, is_high_pivot, is_low_pivot)`. The centre is strictly the
/// highest high and/or lowest low of the window (ties break the pivot); any
/// `na` high/low in the window returns `None`.
fn pivot_hl_center(ring: &VecDeque<(f64, f64)>, period: usize) -> Option<(usize, bool, bool)> {
    if ring.len() < 2 * period + 1 {
        return None;
    }
    let center = ring.len() - 1 - period;
    let (ch, cl) = ring[center];
    let mut is_high = true;
    let mut is_low = true;
    for (i, &(h, l)) in ring.iter().enumerate() {
        if h.is_nan() || l.is_nan() {
            return None;
        }
        if i == center {
            continue;
        }
        if ch <= h {
            is_high = false;
        }
        if cl >= l {
            is_low = false;
        }
    }
    Some((center, is_high, is_low))
}

/// Flatten an array argument to `f64` (`na`/non-numeric → `NaN`); a scalar is
/// a one-element vector (PYNE wraps non-list arguments).
fn numeric_vec(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(items) => items.borrow().iter().map(src_val).collect(),
        other => vec![src_val(other)],
    }
}

/// PYNE `_SERIES_MAX`: handler helpers cap a materialized history at 256
/// samples, so a list-taking extension handler's per-call-site ring is capped
/// the same way.
const SERIES_MAX: usize = 256;

/// Effective history for a list-taking extension handler: an array argument is
/// used as-is (capped at [`SERIES_MAX`]), a series/scalar is appended to the
/// call site's ring and the ring is returned. Mirrors the bare legacy
/// `hist_or_array` helper so `ta.*` and the bare aliases agree.
fn hist_or_array(arg: &Value, ring: &mut VecDeque<f64>) -> Vec<f64> {
    match arg {
        Value::Array(items) => {
            let all: Vec<f64> = items.borrow().iter().map(src_val).collect();
            let start = all.len().saturating_sub(SERIES_MAX);
            all[start..].to_vec()
        }
        other => {
            push_window(ring, src_val(other), SERIES_MAX);
            ring.iter().copied().collect()
        }
    }
}

/// The last `n` samples of a history (`n` larger than the history → all).
fn last_n(values: &[f64], n: usize) -> Vec<f64> {
    let start = values.len().saturating_sub(n);
    values[start..].to_vec()
}

/// The numeric samples of a history (`na` slots dropped), PYNE's
/// `[x for x in xs if isinstance(x, (int, float))]`.
fn numeric_only(values: &[f64]) -> Vec<f64> {
    values.iter().copied().filter(|v| !v.is_nan()).collect()
}

/// Mean of `values`, or `default` for an empty slice (PYNE
/// `sum(xs) / len(xs) if xs else default`).
fn mean_or(values: &[f64], default: f64) -> f64 {
    if values.is_empty() {
        default
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Last sample of a series-like argument (PYNE `_series_last`): the current
/// value of a `Series`, the last element of a Pine array, or the scalar.
fn last_sample(v: &Value) -> f64 {
    match v {
        Value::Array(items) => items.borrow().last().map(src_val).unwrap_or(f64::NAN),
        other => src_val(other),
    }
}

/// `last_sample`, with `default` for na (PYNE's `isinstance(..., (int, float))`
/// fallback when a bar sample is missing).
fn last_sample_or(v: &Value, default: f64) -> f64 {
    let f = last_sample(v);
    if f.is_nan() {
        default
    } else {
        f
    }
}

/// Scalar argument, with `default` for na / non-numeric (PYNE's direct
/// `isinstance(args[i], (int, float))` fallback).
fn scalar_or(v: &Value, default: f64) -> f64 {
    let f = src_val(v);
    if f.is_nan() {
        default
    } else {
        f
    }
}

/// Integral argument at `idx` (any sign), or a spanned error when the value is
/// not integral. PYNE `_expect_int` accepts negative periods; the handlers then
/// treat `<= 0` as their documented default.
fn int_any(args: &[Value], idx: usize, name: &str, span: Span) -> Result<i64, EvalError> {
    match args.get(idx).and_then(period_value) {
        Some(i) => Ok(i),
        None => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be an integer", idx + 1),
        )),
    }
}

/// PYNE `_sma` last value over a chronological window: `None` while the window
/// is short; a NaN sample propagates (PYNE's `any(value is None)` check does not
/// catch NaN).
fn pyne_sma_last(window: &VecDeque<f64>, period: usize) -> Option<f64> {
    if period == 0 || window.len() < period {
        return None;
    }
    Some(window.iter().skip(window.len() - period).sum::<f64>() / period as f64)
}

/// PYNE `_stdev` (population, ddof=0) over the last `period` samples: `None`
/// when the window is short, `period <= 1`, or any sample is na.
fn pyne_stdev_last(window: &VecDeque<f64>, period: usize) -> Option<f64> {
    if period <= 1 || window.len() < period {
        return None;
    }
    let vals: Vec<f64> = window.iter().skip(window.len() - period).copied().collect();
    if vals.iter().any(|v| v.is_nan()) {
        return None;
    }
    let mean = vals.iter().sum::<f64>() / period as f64;
    let var = vals.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / period as f64;
    Some(var.sqrt())
}

/// Static-string result for the regime classifiers.
fn str_value(s: &'static str) -> Value {
    Value::Str(crate::eval::builtins::intern_const(s))
}

/// Build a Pine map from static string keys and values, preserving the
/// insertion order of the PYNE handler's dict literal. Used by the batch-2
/// extension handlers whose PYNE source returns a `dict`.
fn dict(span: Span, entries: &[(&'static str, Value)]) -> Value {
    let out = super::map::call("new", &[], span).expect("map.new");
    for (key, value) in entries {
        super::map::call("put", &[out.clone(), str_value(key), value.clone()], span)
            .expect("map.put");
    }
    out
}

/// Strict rolling sum: NaN while the window is short or holds any na.
fn strict_window_sum(buf: &VecDeque<f64>, len: usize) -> f64 {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    buf.iter().sum()
}

/// Strict rolling mean: NaN while the window is short or holds any na.
fn strict_window_mean(buf: &VecDeque<f64>, len: usize) -> f64 {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    buf.iter().sum::<f64>() / len as f64
}

/// na-skipping extreme over a complete window (highest/lowest rule): NaN
/// while the window is short, and NaN when every sample is na.
fn window_extreme(buf: &VecDeque<f64>, len: usize, want_max: bool) -> f64 {
    if buf.len() < len {
        return f64::NAN;
    }
    let mut best = f64::NAN;
    let mut seen = false;
    for v in buf {
        if v.is_nan() {
            continue;
        }
        if !seen || (if want_max { *v > best } else { *v < best }) {
            best = *v;
            seen = true;
        }
    }
    if seen {
        best
    } else {
        f64::NAN
    }
}

/// na-skipping extreme over every sample seen so far (PYNE `ta.max(series)` /
/// `ta.min(series)` full-history form). NaN when nothing finite was seen.
fn history_extreme(buf: &VecDeque<f64>, want_max: bool) -> f64 {
    window_extreme(buf, buf.len(), want_max)
}

/// Index of the window extreme using PYNE's `max(range(n), key=...)` /
/// `min(...)` rule: the first sample wins ties, and a NaN is never "better"
/// (so a NaN at index 0 freezes the choice there, exactly like Python's
/// `max`/`min` with a NaN first key). The caller guarantees a non-empty
/// window.
fn arg_extreme_first(buf: &VecDeque<f64>, want_max: bool) -> usize {
    let mut best = 0usize;
    let mut best_val = buf[0];
    for (i, v) in buf.iter().enumerate().skip(1) {
        let better = if want_max {
            *v > best_val
        } else {
            *v < best_val
        };
        if better {
            best = i;
            best_val = *v;
        }
    }
    best
}

/// One Ultimate Oscillator average: sum(bp) / sum(tr) over the last `n`
/// pairs; NaN when the sub-window holds an na or the TR sum is zero.
fn uo_avg(pairs: &VecDeque<(f64, f64)>, n: usize) -> f64 {
    let mut bp_sum = 0.0;
    let mut tr_sum = 0.0;
    for (bp, tr) in pairs.iter().skip(pairs.len() - n) {
        if bp.is_nan() || tr.is_nan() {
            return f64::NAN;
        }
        bp_sum += bp;
        tr_sum += tr;
    }
    if tr_sum == 0.0 {
        f64::NAN
    } else {
        bp_sum / tr_sum
    }
}

/// Strict WMA over a complete window: NaN when short or when any sample is
/// na. Weights run 1..=len from oldest to newest.
fn wma_of(buf: &VecDeque<f64>, len: usize) -> f64 {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let denom = (len * (len + 1) / 2) as f64;
    buf.iter()
        .enumerate()
        .map(|(i, v)| v * (i + 1) as f64)
        .sum::<f64>()
        / denom
}

/// Parse a `ta.*` length argument: integral and >= 1 → `Some(len)`; integral
/// but < 1 → `None` (callers return `Value::Na`, per PYNE); na or
/// non-integral → spanned `EvalError`.
fn period_len(v: &Value, name: &str, span: Span) -> Result<Option<usize>, EvalError> {
    match period_value(v) {
        Some(i) if i >= 1 => Ok(Some(i as usize)),
        Some(_) => Ok(None),
        None => Err(EvalError::at(
            span,
            format!("{name}: length must be an integer"),
        )),
    }
}

/// Period argument at `idx`, or `default` when absent. Integral `< 1` is
/// reported as `0` (the caller returns `na`); non-integral is a spanned error.
fn period_or(
    args: &[Value],
    idx: usize,
    default: usize,
    name: &str,
    span: Span,
) -> Result<usize, EvalError> {
    match args.get(idx) {
        None => Ok(default),
        Some(v) => match period_value(v) {
            Some(i) if i >= 1 => Ok(i as usize),
            Some(_) => Ok(0),
            None => Err(EvalError::at(
                span,
                format!("`{name}` argument #{} must be a positive integer", idx + 1),
            )),
        },
    }
}

/// Numeric argument at `idx`, or `default` when absent/`na`; bool/string is a
/// spanned error.
fn number_or(
    args: &[Value],
    idx: usize,
    default: f64,
    name: &str,
    span: Span,
) -> Result<f64, EvalError> {
    match args.get(idx) {
        None | Some(Value::Na) => Ok(default),
        Some(Value::Int(i)) => Ok(*i as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(Value::Series(s)) => Ok(s.current()),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a number", idx + 1),
        )),
    }
}

/// String argument at `idx`, or `default` when absent/`na`; a non-string is a
/// spanned error.
fn string_or(
    args: &[Value],
    idx: usize,
    default: &str,
    name: &str,
    span: Span,
) -> Result<String, EvalError> {
    match args.get(idx) {
        None | Some(Value::Na) => Ok(default.to_string()),
        Some(Value::Str(s)) => Ok(s.as_ref().to_string()),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a string", idx + 1),
        )),
    }
}

/// `(highest(high, n) + lowest(low, n)) / 2` over the tail `n` samples, or
/// `None` while the window is short or entirely na. The buffer may be deeper
/// than `n` (ichimoku keeps `max(fast, slow, senkou_b)`), so scan the tail.
fn mid_of(highs: &VecDeque<f64>, lows: &VecDeque<f64>, n: usize) -> Option<f64> {
    if highs.len() < n || lows.len() < n {
        return None;
    }
    let hi = tail_extreme(highs, n, true)?;
    let lo = tail_extreme(lows, n, false)?;
    Some((hi + lo) * 0.5)
}

/// Extreme of the last `n` samples, skipping na; `None` when all are na.
fn tail_extreme(buf: &VecDeque<f64>, n: usize, want_max: bool) -> Option<f64> {
    let mut best: Option<f64> = None;
    for &v in buf.iter().skip(buf.len().saturating_sub(n)) {
        if v.is_nan() {
            continue;
        }
        best = Some(match best {
            Some(b) => {
                if want_max {
                    b.max(v)
                } else {
                    b.min(v)
                }
            }
            None => v,
        });
    }
    best
}

fn stddev_of(buf: &VecDeque<f64>, len: usize, biased: bool) -> Value {
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Value::Na;
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let denom = if biased { len as f64 } else { (len - 1) as f64 };
    let var = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / denom;
    Value::Float(var.sqrt())
}

/// SMA-seeded Wilder/EMA recursion shared by ema/rma/atr/macd.
/// `alpha` is the smoothing factor; returns NaN until `len` samples are seeded.
fn rma_seed(seed: &mut Vec<f64>, prev: &mut Option<f64>, x: f64, len: usize, alpha: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN; // na in → na out; state unchanged
    }
    match prev {
        Some(p) => {
            let next = x * alpha + *p * (1.0 - alpha);
            *prev = Some(next);
            next
        }
        None => {
            seed.push(x);
            if seed.len() < len {
                return f64::NAN;
            }
            let seed_mean = seed.iter().sum::<f64>() / len as f64;
            *prev = Some(seed_mean);
            seed_mean
        }
    }
}

fn ema_seed_update(state: &mut EmaSeed, x: f64, len: usize, alpha: f64) -> f64 {
    rma_seed(&mut state.seed, &mut state.prev, x, len, alpha)
}

/// `ema_like`: true → EMA (alpha = 2/(n+1)); false → RMA/Wilder (alpha = 1/n).
/// Both seed from an SMA of the first `length` non-na samples (Pine v6).
fn smoothed(
    env: &mut Env,
    key: crate::eval::SiteKey,
    args: &[Value],
    ema_like: bool,
    name: &str,
    span: Span,
) -> Result<Value, EvalError> {
    let (src, len) = source_and_length(args, name, span)?;
    let mut st = env.ta_state(key, || TaState::Smoothed {
        prev: None,
        seed: Vec::new(),
    });
    Ok(smoothed_step(&mut st, src, len, ema_like))
}

/// Shared ta math step for SMA — used by both the generic dispatch and the
/// fused IR op. Keep the NaN bookkeeping exact: `sum` stays NaN-free, the
/// `nan` counter gates the output window.
pub(crate) fn sma_step(st: &mut TaState, src: f64, len: usize) -> Value {
    // NOTE: shared with the fused IR path and legacy.rs, which have no span
    // in scope here; only reachable on a call-site key collision, so fail
    // soft with na instead of aborting the host.
    let TaState::Sma { buf, sum, nan } = st else {
        debug_assert!(
            false,
            "internal: `sma_step` expected state `Sma`, found a different variant"
        );
        // release fallback: no span channel available here (legacy.rs / fused IR callers)
        return Value::Na;
    };
    let evicted = push_window(buf, src, len);
    // Keep `sum` NaN-free: add/subtract only non-na samples; the `nan`
    // counter gates output until the window is clean again.
    if src.is_nan() {
        *nan += 1;
    } else {
        *sum += src;
    }
    if let Some(old) = evicted {
        if old.is_nan() {
            *nan -= 1;
        } else {
            *sum -= old;
        }
    }
    if buf.len() < len || *nan > 0 {
        return Value::Na;
    }
    to_value(*sum / len as f64)
}

/// Shared ta math step for EMA/RMA — used by both the generic dispatch and
/// the fused IR op. `ema_like` selects alpha = 2/(len+1); otherwise alpha = 1/len.
pub(crate) fn smoothed_step(st: &mut TaState, src: f64, len: usize, ema_like: bool) -> Value {
    // No span in scope (shared with the fused IR path and legacy.rs); fail
    // soft with na instead of aborting. See `sma_step`.
    let TaState::Smoothed { prev, seed } = st else {
        debug_assert!(
            false,
            "internal: `smoothed_step` expected state `Smoothed`, found a different variant"
        );
        // release fallback: no span channel available here (legacy.rs / fused IR callers)
        return Value::Na;
    };
    let alpha = if ema_like {
        2.0 / (len as f64 + 1.0)
    } else {
        1.0 / len as f64
    };
    to_value(rma_seed(seed, prev, src, len, alpha))
}

/// Shared ta math step for RSI (Wilder). Mirrors the generic rsi arm exactly.
pub(crate) fn rsi_step(st: &mut TaState, src: f64, len: usize) -> Value {
    let TaState::Rsi {
        prev,
        avg_gain,
        avg_loss,
        seed_gain,
        seed_loss,
    } = st
    // No span in scope (shared with the fused IR path and legacy.rs); fail
    // soft with na instead of aborting. See `sma_step`.
    else {
        debug_assert!(
            false,
            "internal: `rsi_step` expected state `Rsi`, found a different variant"
        );
        // release fallback: no span channel available here (legacy.rs / fused IR callers)
        return Value::Na;
    };
    let Some(p) = *prev else {
        *prev = Some(src);
        return Value::Na;
    };
    let d = src - p;
    *prev = Some(src);
    if d.is_nan() {
        return Value::Na;
    }
    let gain = d.max(0.0);
    let loss = (-d).max(0.0);
    match (*avg_gain, *avg_loss) {
        (Some(ag), Some(al)) => {
            let ag = (ag * (len - 1) as f64 + gain) / len as f64;
            let al = (al * (len - 1) as f64 + loss) / len as f64;
            *avg_gain = Some(ag);
            *avg_loss = Some(al);
            rsi_value(ag, al)
        }
        _ => {
            seed_gain.push(gain);
            seed_loss.push(loss);
            if seed_gain.len() < len {
                return Value::Na;
            }
            let ag = seed_gain.iter().sum::<f64>() / len as f64;
            let al = seed_loss.iter().sum::<f64>() / len as f64;
            *avg_gain = Some(ag);
            *avg_loss = Some(al);
            rsi_value(ag, al)
        }
    }
}

/// Shared ta math step for crossover/crossunder/cross. Returns the boolean
/// result; same semantics as the generic dispatch arm.
pub(crate) fn cross_step(st: &mut TaState, a: f64, b: f64, kind: CrossKind) -> bool {
    // No span in scope (shared with the fused IR path and legacy.rs); soft
    // `false` instead of aborting. See `sma_step`.
    let TaState::Cross { prev_a, prev_b } = st else {
        debug_assert!(
            false,
            "internal: `cross_step` expected state `Cross`, found a different variant"
        );
        // release fallback: no span channel available here (legacy.rs / fused IR callers)
        return false;
    };
    let over = |pa: f64, pb: f64, a: f64, b: f64| pa <= pb && a > b;
    let under = |pa: f64, pb: f64, a: f64, b: f64| pa >= pb && a < b;
    let out = match (*prev_a, *prev_b) {
        (Some(pa), Some(pb)) if !a.is_nan() && !b.is_nan() && !pa.is_nan() && !pb.is_nan() => {
            match kind {
                CrossKind::Over => over(pa, pb, a, b),
                CrossKind::Under => under(pa, pb, a, b),
                CrossKind::Either => over(pa, pb, a, b) || under(pa, pb, a, b),
            }
        }
        _ => false,
    };
    *prev_a = Some(a);
    *prev_b = Some(b);
    out
}

fn to_value(f: f64) -> Value {
    if f.is_nan() {
        Value::Na
    } else {
        Value::Float(f)
    }
}

/// Deep clone for the per-bar memo: arrays would otherwise share the inner
/// `Rc<RefCell<Vec<Value>>>` between the memo and callers.
fn deep_clone_value(v: &Value) -> Value {
    match v {
        Value::Array(a) => {
            let inner = a.borrow();
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                inner.iter().map(deep_clone_value).collect(),
            )))
        }
        // Batch-2 handlers return Pine maps; the per-bar memo must not alias
        // the caller's map or a same-bar mutation would be visible to the
        // second call (PYNE rebuilds the dict on every handler call).
        Value::Map(m) => {
            let span = Span::zero_width_at(0, 0, 0);
            let out = super::map::call("new", &[], span).expect("map.new");
            for key in m.borrow().keys() {
                let value = m.borrow().get(&key).cloned().unwrap_or(Value::Na);
                super::map::call("put", &[out.clone(), key, deep_clone_value(&value)], span)
                    .expect("map.put");
            }
            out
        }
        other => other.clone(),
    }
}

/// TR from the current bar: max(h - l, |h - prev_c|, |l - prev_c|).
/// First bar (no previous close) yields h - l.
fn tr_of_bar(env: &Env) -> Value {
    let get = |name: &str| -> Option<f64> {
        match env.get(name) {
            Some(Value::Series(s)) => Some(s.current()),
            Some(Value::Int(i)) => Some(*i as f64),
            Some(Value::Float(f)) => Some(*f),
            Some(Value::Na) => Some(f64::NAN),
            _ => None,
        }
    };
    let prev_close = match env.get("close") {
        Some(Value::Series(s)) => {
            let v = s.at(1);
            if v.is_nan() {
                None
            } else {
                Some(v)
            }
        }
        _ => None,
    };
    let (h, l) = match (get("high"), get("low")) {
        (Some(h), Some(l)) => (h, l),
        _ => return Value::Na,
    };
    let out = match prev_close {
        Some(pc) => (h - l).max((h - pc).abs()).max((l - pc).abs()),
        None => h - l,
    };
    Value::Float(out)
}

fn source_and_length(args: &[Value], name: &str, span: Span) -> Result<(f64, usize), EvalError> {
    if args.len() < 2 {
        return Err(EvalError::at(
            span,
            format!("{name} takes a source and a length"),
        ));
    }
    if args.len() > 3 {
        return Err(EvalError::at(
            span,
            format!("{name} takes at most 3 arguments"),
        ));
    }
    let len = length_arg(args, name, span)?;
    Ok((src_val(&args[0]), len))
}

fn one_source(args: &[Value], name: &str, span: Span) -> Result<(f64,), EvalError> {
    if args.len() != 1 {
        return Err(EvalError::at(
            span,
            format!("{name} takes 1 argument, got {}", args.len()),
        ));
    }
    Ok((src_val(&args[0]),))
}

/// Positive-integer argument at position `idx` (a series counts via its
/// current value, mirroring the rest of the engine's scalar contexts).
fn int_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<usize, EvalError> {
    match args.get(idx) {
        Some(v) => match period_value(v) {
            Some(i) if i >= 1 => Ok(i as usize),
            _ => Err(EvalError::at(
                span,
                format!("`{name}` argument #{} must be a positive integer", idx + 1),
            )),
        },
        None => Err(EvalError::at(
            span,
            format!("`{name}` is missing required argument #{}", idx + 1),
        )),
    }
}

/// Numeric argument (int/float/series/na) at position `idx` → f64.
fn num_arg_at(args: &[Value], idx: usize, name: &str, span: Span) -> Result<f64, EvalError> {
    match args.get(idx) {
        Some(Value::Bool(_)) | Some(Value::Str(_)) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a number", idx + 1),
        )),
        Some(v) => Ok(src_val(v)),
        None => Err(EvalError::at(
            span,
            format!("`{name}` is missing required argument #{}", idx + 1),
        )),
    }
}

pub(crate) fn src_val(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => *b as i64 as f64,
        Value::Series(s) => s.current(),
        _ => f64::NAN,
    }
}

fn length_arg(args: &[Value], name: &str, span: Span) -> Result<usize, EvalError> {
    let as_len = |f: f64| (f.fract() == 0.0 && f >= 1.0).then_some(f as usize);
    match args.last() {
        None => Err(EvalError::at(
            span,
            format!("{name}: expected a length argument"),
        )),
        Some(Value::Int(i)) if *i >= 1 => Ok(*i as usize),
        Some(Value::Float(f)) => as_len(*f).ok_or_else(|| {
            EvalError::at(span, format!("{name}: length must be a positive integer"))
        }),
        Some(Value::Series(sr)) => as_len(sr.current()).ok_or_else(|| {
            EvalError::at(span, format!("{name}: length must be a positive integer"))
        }),
        Some(_) => Err(EvalError::at(
            span,
            format!("{name}: length must be a positive integer"),
        )),
    }
}

fn rsi_value(avg_gain: f64, avg_loss: f64) -> Value {
    if avg_loss == 0.0 {
        return Value::Float(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    let rs = avg_gain / avg_loss;
    Value::Float(100.0 - 100.0 / (1.0 + rs))
}

/// Args for highestbars/lowestbars: either `(length)` (source defaults to
/// high/low) or `(source, length)`.
fn bars_args(
    args: &[Value],
    name: &str,
    want_high: bool,
    span: Span,
    env: &Env,
) -> Result<(f64, usize), EvalError> {
    match args.len() {
        0 => Err(EvalError::at(
            span,
            format!("`{name}` takes a length argument, or (source, length)"),
        )),
        1 => {
            let len = int_arg(args, 0, name, span)?;
            let src_name = if want_high { "high" } else { "low" };
            let src = match env.get(src_name) {
                Some(Value::Series(s)) => s.current(),
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                _ => {
                    return Err(EvalError::at(
                        span,
                        format!("`{name}` with a single argument requires the `{src_name}` series (only available under eval_bars)"),
                    ))
                }
            };
            Ok((src, len))
        }
        2 => {
            let len = int_arg(args, 1, name, span)?;
            Ok((src_val(&args[0]), len))
        }
        _ => Err(EvalError::at(
            span,
            format!(
                "`{name}` takes (source, length) or (length), got {} arguments",
                args.len()
            ),
        )),
    }
}

// ────────────── slice 7e helpers (ta.sar / ta.pivotlow / ta.pivothigh) ──────────────

/// Python-semantics min: keeps `a` when `b < a` is false (a NaN `a` wins).
/// PYNE clamps SAR with `min(sar, l1, l2)` / `max(...)` over possibly-NaN f64.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python-semantics max: keeps `a` when `b > a` is false (a NaN `a` wins).
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `ta.sar` arguments. PYNE accepts `ta.sar(start, increment, maximum)` when
/// all three are numbers (an na literal counts as a number there, so it is
/// accepted here too; a bool poisons the form, as in PYNE), reading the
/// context `high`/`low`; otherwise the legacy
/// `ta.sar(high, low, start, increment, maximum)` form.
fn sar_args(args: &[Value], env: &Env, span: Span) -> Result<(f64, f64, f64, f64, f64), EvalError> {
    let name = "ta.sar";
    let numeric = |v: &Value| {
        matches!(
            v,
            Value::Int(_) | Value::Float(_) | Value::Na | Value::Series(_)
        )
    };
    if args.len() == 3 && args.iter().all(numeric) {
        let high = context_series_value(env, "high", name, span)?;
        let low = context_series_value(env, "low", name, span)?;
        return Ok((
            high,
            low,
            src_val(&args[0]),
            src_val(&args[1]),
            src_val(&args[2]),
        ));
    }
    if args.len() == 5 {
        let high = src_val(&args[0]);
        let low = src_val(&args[1]);
        let start = num_arg_at(args, 2, name, span)?;
        let increment = num_arg_at(args, 3, name, span)?;
        let maximum = num_arg_at(args, 4, name, span)?;
        return Ok((high, low, start, increment, maximum));
    }
    Err(EvalError::at(
        span,
        format!(
            "ta.sar expects start, increment, max (or high, low, start, increment, max), got {} arguments",
            args.len()
        ),
    ))
}

/// `ta.pivotlow` / `ta.pivothigh` arguments.
///
/// 2-arg: both operands integral → source is the context `low`/`high`.
/// 3-arg: `(source, leftbars, rightbars)`; the bars must be integral;
/// na → error, mirroring PYNE `pine_expect_int`. Integral *series* (a
/// tracked int scalar such as `lbL = input.int(2)`) are accepted and read
/// at the current bar, mirroring PYNE's last-sample rule; scalar bools and
/// non-integral values stay rejected. Negative bars are accepted here and
/// mapped to na by the caller (PYNE returns na, not an error).
fn pivot_args(
    args: &[Value],
    is_high: bool,
    name: &str,
    span: Span,
    env: &Env,
) -> Result<(f64, i64, i64), EvalError> {
    let arity_err = || {
        EvalError::at(
            span,
            format!(
                "{name} requires 2 or 3 arguments: [source,] leftbars, rightbars, got {}",
                args.len()
            ),
        )
    };
    match args.len() {
        2 => match (period_value(&args[0]), period_value(&args[1])) {
            (Some(l), Some(r)) => {
                let ctx = if is_high { "high" } else { "low" };
                let src = context_series_value(env, ctx, name, span)?;
                Ok((src, l, r))
            }
            // PYNE: non-period-like 2-arg falls through to the arity error.
            _ => Err(arity_err()),
        },
        3 => {
            let src = src_val(&args[0]);
            let l = pivot_bars_arg(&args[1], name, span, "leftbars")?;
            let r = pivot_bars_arg(&args[2], name, span, "rightbars")?;
            Ok((src, l, r))
        }
        _ => Err(arity_err()),
    }
}

fn pivot_bars_arg(v: &Value, name: &str, span: Span, which: &str) -> Result<i64, EvalError> {
    // Length gates accept an integral series (tracked int scalars), reading
    // the current bar's value — PYNE reads the last sample of a series.
    match period_value(v) {
        Some(i) => Ok(i),
        None => Err(EvalError::at(
            span,
            format!("{name}: {which} must be an integer"),
        )),
    }
}

/// `ta.sar` kernel — mirrors PYNE `_sar_inc_update` bar for bar. `h`/`l`
/// NaN is a na bar. See the `Sar` variant docs for the state machine.
#[allow(clippy::too_many_arguments)]
fn sar_step(
    st: &mut TaState,
    h: f64,
    l: f64,
    start: f64,
    increment: f64,
    maximum: f64,
    span: Span,
    tag: &str,
) -> Result<Value, EvalError> {
    let TaState::Sar {
        started,
        emitted,
        sar,
        ep,
        trend,
        af,
        l1,
        l2,
        h1,
        h2,
    } = st
    else {
        return Err(state_mismatch(span, tag, "Sar"));
    };
    if !*started {
        if h.is_nan() || l.is_nan() {
            return Ok(Value::Na);
        }
        *sar = l;
        *ep = h;
        *trend = 1;
        *af = start;
        *l1 = l;
        *l2 = l;
        *h1 = h;
        *h2 = h;
        *started = true;
        return Ok(Value::Na);
    }
    if !*emitted {
        // PYNE quirk: an na sample on the second bar still emits the seed
        // value, and the clamp window records 0.0 for BOTH extremes —
        // PYNE wraps `float(h), float(l)` in one try, so an na on either
        // side lands both in the except branch.
        let (emit_h, emit_l) = if h.is_nan() || l.is_nan() {
            (0.0, 0.0)
        } else {
            (h, l)
        };
        *l2 = *l1;
        *l1 = emit_l;
        *h2 = *h1;
        *h1 = emit_h;
        *emitted = true;
        return Ok(to_value(*sar));
    }
    if h.is_nan() || l.is_nan() {
        // na bar: hold the previous sar; the clamp window is not rolled.
        return Ok(to_value(*sar));
    }
    let prev = *sar;
    let mut s = prev + *af * (*ep - prev);
    let mut new_ep = *ep;
    let mut new_af = *af;
    let mut new_trend = *trend;
    if *trend == 1 {
        if h > new_ep {
            new_ep = h;
            new_af = py_min(new_af + increment, maximum);
        }
        if l < s {
            new_trend = -1;
            s = new_ep;
            new_ep = l;
            new_af = start;
        } else {
            s = py_min(py_min(s, *l1), *l2);
        }
    } else {
        if l < new_ep {
            new_ep = l;
            new_af = py_min(new_af + increment, maximum);
        }
        if h > s {
            new_trend = 1;
            s = new_ep;
            new_ep = h;
            new_af = start;
        } else {
            s = py_max(py_max(s, *h1), *h2);
        }
    }
    *l2 = *l1;
    *l1 = l;
    *h2 = *h1;
    *h1 = h;
    *sar = s;
    *ep = new_ep;
    *trend = new_trend;
    *af = new_af;
    Ok(to_value(s))
}

/// `ta.pivotlow` / `ta.pivothigh` confirmation kernel (PYNE
/// `_pivot_confirm_window`): once more than `left + right` bars have been
/// fed, the center of the `left + right + 1` window is a pivot when the
/// left neighbours strictly exceed/are-below it (ties allowed on the left)
/// and the right neighbours strictly clear it (ties rejected on the right).
/// na neighbours are skipped; a na center yields na.
fn pivot_step(
    st: &mut TaState,
    sample: f64,
    is_high: bool,
    span: Span,
    tag: &str,
) -> Result<Value, EvalError> {
    let TaState::Pivot {
        window,
        n,
        left,
        right,
    } = st
    else {
        return Err(state_mismatch(span, tag, "Pivot"));
    };
    window.push_back(sample);
    let (l, r) = (*left as i128, *right as i128);
    while (window.len() as i128) > l + r + 1 {
        window.pop_front();
    }
    *n += 1;
    if (*n as i128) <= l + r {
        return Ok(Value::Na);
    }
    let center = *left as usize;
    let val = window[center];
    if val.is_nan() {
        return Ok(Value::Na);
    }
    for (j, &other) in window.iter().enumerate() {
        if j == center || other.is_nan() {
            continue;
        }
        let reject = if j < center {
            if is_high {
                other > val
            } else {
                other < val
            }
        } else if is_high {
            other >= val
        } else {
            other <= val
        };
        if reject {
            return Ok(Value::Na);
        }
    }
    Ok(to_value(val))
}

// ──────────────────────────── slice 4l helpers ────────────────────────────

/// Integral argument as `i64` (no range policy); bool counts as non-integral.
fn integral_arg(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.fract() == 0.0 && f.abs() <= i64::MAX as f64 => Some(*f as i64),
        _ => None,
    }
}

/// Integer value of a period/length argument: integral ints/floats, or a
/// series whose *current* value is integral (tracked scalar bindings such as
/// `len = input.float(14.0)`). Scalar slots read the current bar, mirroring
/// PYNE `_expect_int` / `pine_expect_int`, which unwrap a series' `.current`
/// before coercing. Used for both length gates and (via [`is_period_like`])
/// form selection, matching PYNE's `_is_period_like`.
fn period_value(v: &Value) -> Option<i64> {
    match v {
        Value::Series(s) => {
            let f = s.current();
            if f.fract() == 0.0 && f.abs() <= i64::MAX as f64 {
                Some(f as i64)
            } else {
                None
            }
        }
        other => integral_arg(other),
    }
}

/// PYNE `_is_period_like`: integral number (bool excluded), any sign, or a
/// series whose current value is integral. Used both for length gates and for
/// form selection, mirroring PYNE (a tracked scalar binding such as
/// `len = input.float(14.0)` selects the length-flavored form there too).
fn is_period_like(v: &Value) -> bool {
    period_value(v).is_some()
}

/// Integral argument that must be >= 1; span error otherwise.
fn required_positive(
    args: &[Value],
    idx: usize,
    name: &str,
    span: Span,
) -> Result<usize, EvalError> {
    // Integral series slots read the current bar (PYNE `_expect_int`).
    match period_value(&args[idx]) {
        Some(i) if i >= 1 => Ok(i as usize),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be a positive integer", idx + 1),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{name}` argument #{} must be an integer", idx + 1),
        )),
    }
}

/// Context series current value (e.g. `high`/`low`/`close`/`volume`).
/// Missing context (no `eval_bars`) is a span error, like `highestbars(3)`.
fn context_series_value(
    env: &Env,
    name: &str,
    fn_name: &str,
    span: Span,
) -> Result<f64, EvalError> {
    match env.get(name) {
        Some(Value::Series(s)) => Ok(s.current()),
        Some(Value::Int(i)) => Ok(*i as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(Value::Na) => Ok(f64::NAN),
        Some(_) => Err(EvalError::at(
            span,
            format!("`{fn_name}`: `{name}` must be a series"),
        )),
        None => Err(EvalError::at(
            span,
            format!("`{fn_name}` requires the `{name}` series (only available under eval_bars)"),
        )),
    }
}

/// Wilder TR for one bar (bar 0 uses `h - l`; later bars need the previous
/// close). `None` prev means "first bar or previous bar was na".
/// Returns NaN when this bar's OHLC is na or the previous close is unknown.
fn tr_of(h: f64, l: f64, c: f64, prev_c: Option<f64>, seen: bool) -> f64 {
    let finite = h.is_finite() && l.is_finite() && c.is_finite();
    if !finite {
        return f64::NAN;
    }
    match prev_c {
        Some(pc) if pc.is_finite() => (h - l).max((h - pc).abs()).max((l - pc).abs()),
        Some(_) => f64::NAN,
        None if !seen => h - l,
        None => f64::NAN,
    }
}

/// Advance `prev_c` bookkeeping for TR consumers; returns the TR for this bar.
fn tr_step(h: f64, l: f64, c: f64, seen: &mut bool, prev_c: &mut Option<f64>) -> f64 {
    let c_ok = c.is_finite();
    let tr = tr_of(h, l, c, *prev_c, *seen);
    *seen = true;
    *prev_c = if c_ok { Some(c) } else { None };
    tr
}

/// Wilder DM step for one bar. `zero_dm` selects the DI leg (`true`) vs the
/// ADX leg (`false`) — they differ on bars with na OHLC, exactly as PYNE does:
///
/// - If the *previous* bar is na (bar 0 or after an na bar): `tr` is na and
///   `+DM`/`-DM` are `0.0` (DI leg) or `na` (ADX leg). The bar contributes
///   nothing to the RMAs.
/// - If the *current* bar's high/low is na but the previous bar is finite:
///   the DI leg coerces na → 0.0 and computes a real TR/DM; the ADX leg
///   keeps na (TR/DM are na; the RMAs hold their previous values).
/// - The current bar's close is stored (PYNE stores raw values) and only
///   affects the *next* bar's TR.
///
/// `tr` is NaN whenever this bar feeds nothing to the RMA.
fn dm_step(h: f64, l: f64, prev: Option<(f64, f64, f64)>, zero_dm: bool) -> (f64, f64, f64) {
    let dm = if zero_dm { 0.0 } else { f64::NAN };
    let (ph, pl, pc) = match prev {
        Some(p) if p.0.is_finite() && p.1.is_finite() && p.2.is_finite() => p,
        _ => return (f64::NAN, dm, dm),
    };
    // A na current-bar high/low poisons the ADX leg but is coerced to 0.0 by
    // the DI leg (PYNE `_dmi_inc_update` vs `_adx_inc_update`).
    let (hf, lf) = if zero_dm {
        (
            if h.is_nan() { 0.0 } else { h },
            if l.is_nan() { 0.0 } else { l },
        )
    } else if h.is_nan() || l.is_nan() {
        return (f64::NAN, f64::NAN, f64::NAN);
    } else {
        (h, l)
    };
    let tr = (hf - lf).max((hf - pc).abs()).max((lf - pc).abs());
    let hd = hf - ph;
    let ld = pl - lf;
    let pdm = if hd > ld && hd > 0.0 { hd } else { 0.0 };
    let mdm = if ld > hd && ld > 0.0 { ld } else { 0.0 };
    (tr, pdm, mdm)
}

fn mk_num(v: f64) -> Value {
    if v.is_nan() {
        Value::Na
    } else {
        Value::Float(v)
    }
}

fn triple(a: f64, b: f64, c: f64) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
        mk_num(a),
        mk_num(b),
        mk_num(c),
    ])))
}

/// Pine two-value tuple (rendered as an array, like `triple`).
fn pair(a: f64, b: f64) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
        mk_num(a),
        mk_num(b),
    ])))
}

/// One bar of the ADX leg shared by `ta.dmi` and `ta.adx` (PYNE
/// `_adx_inc_update`): nan-first DM, four Wilder RMAs, `0.0` while the bar
/// counter or the TR RMA is still warming up.
fn adx_leg_step(adx: &mut AdxLeg, h: f64, l: f64, c: f64, len: usize) -> f64 {
    let alpha = 1.0 / len as f64;
    adx.n += 1;
    let prev = adx.prev;
    let (tr, pdm, mdm) = dm_step(h, l, prev, false);
    adx.prev = Some((h, l, c));
    let atr = adx.atr.step(tr, len, alpha);
    let psd = adx.plus_dm.step(pdm, len, alpha);
    let msd = adx.minus_dm.step(mdm, len, alpha);
    if adx.n < len as u64 || !adx.atr.seeded() {
        return 0.0;
    }
    let dx = match (atr, psd, msd) {
        (Some(a), Some(p), Some(m)) if a != 0.0 => {
            let dp = 100.0 * p / a;
            let dn = 100.0 * m / a;
            let denom = dp + dn;
            if denom == 0.0 {
                0.0
            } else {
                100.0 * (dp - dn).abs() / denom
            }
        }
        (Some(0.0), _, _) => 0.0,
        _ => f64::NAN,
    };
    adx.dx.step(dx, len, alpha).unwrap_or(0.0)
}

/// `ta.adx` arguments: `(length)`, `(diLength, adxSmoothing)` — both read the
/// chart OHLC and the *second* period drives the ADX, as in PYNE — or the
/// legacy `(high, low, close, length)`. `None` length means "period < 1",
/// which PYNE reports as `0.0`.
fn adx_args(
    args: &[Value],
    env: &Env,
    span: Span,
) -> Result<(f64, f64, f64, Option<usize>), EvalError> {
    let name = "ta.adx";
    let all_periods = |vs: &[Value]| vs.iter().all(is_period_like);
    let ctx = |env: &Env| -> Result<(f64, f64, f64), EvalError> {
        Ok((
            context_series_value(env, "high", name, span)?,
            context_series_value(env, "low", name, span)?,
            context_series_value(env, "close", name, span)?,
        ))
    };
    match args.len() {
        1 if all_periods(args) => {
            let len = period_len(&args[0], name, span)?;
            let (h, l, c) = ctx(env)?;
            Ok((h, l, c, len))
        }
        2 if all_periods(args) => {
            let len = period_len(&args[1], name, span)?;
            let (h, l, c) = ctx(env)?;
            Ok((h, l, c, len))
        }
        4 => {
            let len = period_len(&args[3], name, span)?;
            Ok((
                src_val(&args[0]),
                src_val(&args[1]),
                src_val(&args[2]),
                len,
            ))
        }
        n => Err(EvalError::at(
            span,
            format!(
                "{name} takes (length), (diLength, adxSmoothing), or (high, low, close, length), got {n} arguments"
            ),
        )),
    }
}

/// KC core shared by `ta.kc` and `ta.kcw`. `ema_src` is the EMA source (the
/// `source` argument); `(h, l, c)` feed the ATR (context OHLC for the
/// reference 3-arg form, the passed series for the legacy 4-arg form).
/// Returns `(middle, upper, lower)`; all three are NaN until the EMA seeds.
#[allow(clippy::too_many_arguments)]
fn kc_core(
    st: &mut TaState,
    ema_src: f64,
    h: f64,
    l: f64,
    c: f64,
    len: usize,
    mult: f64,
    span: Span,
    tag: &str,
) -> Result<(f64, f64, f64), EvalError> {
    let TaState::Kc {
        ema,
        atr: atr_state,
        seen,
        prev_c,
    } = st
    else {
        return Err(state_mismatch(span, tag, "Kc"));
    };
    let middle = ema.step(ema_src, len, 2.0 / (len as f64 + 1.0));
    let tr = tr_step(h, l, c, seen, prev_c);
    let atr = atr_state.step_skip_nan(tr, len, 1.0 / len as f64);
    Ok(match middle {
        None => (f64::NAN, f64::NAN, f64::NAN),
        Some(m) => {
            // PYNE: atr still warming up (None) → zero-width channel around
            // the mid line; a finite ATR widens it; NaN ATR poisons the bands.
            let width = match atr {
                None => 0.0,
                Some(a) => a * mult,
            };
            (m, m + width, m - width)
        }
    })
}

/// Parse the KC argument list. Returns `(ema_src, atr_h, atr_l, atr_c, len, mult)`.
fn kc_args(
    args: &[Value],
    env: &Env,
    span: Span,
    name: &str,
) -> Result<(f64, f64, f64, f64, usize, f64), EvalError> {
    let err = || {
        EvalError::at(
            span,
            format!("`{name}` takes (source, length, mult) or (high, low, close, length[, mult])"),
        )
    };
    let parse_mult = |v: Option<&Value>| -> Result<f64, EvalError> {
        match v {
            None => Ok(1.0),
            Some(Value::Int(i)) => Ok(*i as f64),
            Some(Value::Float(f)) => Ok(*f),
            Some(Value::Na) => Ok(f64::NAN),
            Some(Value::Series(sr)) => Ok(sr.current()),
            Some(_) => Err(EvalError::at(
                span,
                format!("`{name}` mult must be a number"),
            )),
        }
    };
    match args.len() {
        3 => {
            if !is_period_like(&args[1]) {
                return Err(err());
            }
            let len = required_positive(args, 1, name, span)?;
            let src = src_val(&args[0]);
            let mult = parse_mult(Some(&args[2]))?;
            let h = context_series_value(env, "high", name, span)?;
            let l = context_series_value(env, "low", name, span)?;
            // PYNE `_kc_inc_update` feeds the ATR the *source* as its close
            // leg (context high/low only), not the context close.
            Ok((src, h, l, src, len, mult))
        }
        4 | 5 => {
            let h = src_val(&args[0]);
            let l = src_val(&args[1]);
            let c = src_val(&args[2]);
            let len = required_positive(args, 3, name, span)?;
            let mult = parse_mult(args.get(4))?;
            Ok((c, h, l, c, len, mult))
        }
        _ => Err(err()),
    }
}

/// Parse `supertrend` arguments → `(high, low, close, factor, atr_period)`.
///
/// `factor` and `atrPeriod` accept a series (tracked scalar binding such as
/// `f = input.float(3.0)`), read at the current bar — PYNE `_expect_int` /
/// numeric coercion unwrap the series' `.current` the same way. `atrPeriod`
/// must be integral per bar; `factor` may be any number. Scalar behavior is
/// unchanged (bool/na factor stays an error; na atrPeriod stays an error).
fn supertrend_args(
    args: &[Value],
    env: &Env,
    span: Span,
) -> Result<(f64, f64, f64, f64, usize), EvalError> {
    let name = "ta.supertrend";
    match args.len() {
        2 => {
            let factor = match &args[0] {
                Value::Int(i) => *i as f64,
                Value::Float(f) => *f,
                Value::Series(s) => s.current(),
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` takes (factor, atrPeriod); factor must be a number",
                    ))
                }
            };
            let atr_len = match period_value(&args[1]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` atrPeriod must be a positive integer",
                    ))
                }
            };
            let h = context_series_value(env, "high", name, span)?;
            let l = context_series_value(env, "low", name, span)?;
            let c = context_series_value(env, "close", name, span)?;
            Ok((h, l, c, factor, atr_len))
        }
        n if n >= 4 => {
            let h = src_val(&args[0]);
            let l = src_val(&args[1]);
            let atr_len = match period_value(&args[2]) {
                Some(i) if i >= 1 => i as usize,
                _ => {
                    return Err(EvalError::at(
                        span,
                        "`ta.supertrend` length must be a positive integer",
                    ))
                }
            };
            let factor = match args.get(3) {
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                Some(Value::Series(s)) => s.current(),
                _ => 3.0,
            };
            // Legacy form closes on the context close when available.
            let c = match env.get("close") {
                Some(Value::Series(s)) => s.current(),
                Some(Value::Int(i)) => *i as f64,
                Some(Value::Float(f)) => *f,
                _ => h,
            };
            Ok((h, l, c, factor, atr_len))
        }
        _ => Err(EvalError::at(
            span,
            "`ta.supertrend` takes (factor, atrPeriod) or (high, low, length, multiplier)",
        )),
    }
}

/// Parse alma's offset/sigma: int/float/bool honored; a series reads its
/// current-bar value; na or anything else falls back to the PYNE default
/// (0.85 / 6.0). (PYNE's `isinstance(…, (int, float))` check falls back to
/// the default for series; the card for this slice widens series args to the
/// current-bar value instead, consistent with linreg's offset handling.)
fn alma_param(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Int(i)) => *i as f64,
        Some(Value::Float(f)) => *f,
        Some(Value::Bool(b)) => *b as i64 as f64,
        Some(Value::Series(s)) => s.current(),
        _ => default,
    }
}

// ─────────────────── slice 31c helpers (remaining bare aliases) ───────────────────

/// Parse `(source[, length])` for the two legacy-style bare names (`cmo`,
/// `dev`): 1..=2 args, default length, integral `<= 0` → `None` (na),
/// non-integral → spanned error. Mirrors `legacy::period_arg`.
fn legacy_style_source_length(
    args: &[Value],
    name: &str,
    default_len: usize,
    span: Span,
) -> Result<(f64, Option<usize>), EvalError> {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::at(
            span,
            format!("{name} takes 1..=2 arguments, got {}", args.len()),
        ));
    }
    let src = src_val(&args[0]);
    let len = match args.get(1) {
        None => Some(default_len),
        Some(v) => match period_value(v) {
            Some(i) if i >= 1 => Some(i as usize),
            Some(_) => None,
            None => {
                return Err(EvalError::at(
                    span,
                    format!("{name}: length must be a positive integer"),
                ))
            }
        },
    };
    Ok((src, len))
}

/// A finite sample, or `None` for na/NaN (`_last_finite`).
fn finite_opt(x: f64) -> Option<f64> {
    if x.is_nan() {
        None
    } else {
        Some(x)
    }
}

/// Build a numeric Pine array from a slice (`Value::Array` of floats/na).
fn num_array(vals: &[f64]) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        vals.iter().map(|v| mk_num(*v)).collect(),
    )))
}

/// Python `statistics.median` over the valid (non-na) samples.
fn median_of(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    Some(if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    })
}

/// Python 3.8+ `statistics.mode`: the first value reaching the highest
/// frequency (ties go to the earliest encountered value).
fn mode_of(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    let mut best: Option<(f64, usize)> = None;
    for (i, &v) in vals.iter().enumerate() {
        let count = vals[i..].iter().filter(|&&x| x == v).count()
            + vals[..i].iter().filter(|&&x| x == v).count();
        match best {
            None => best = Some((v, count)),
            Some((_, bc)) if count > bc => best = Some((v, count)),
            _ => {}
        }
    }
    best.map(|(v, _)| v)
}

/// Pearson correlation over already-aligned samples; `None` when either
/// variance is zero or there are fewer than two pairs.
fn pearson(xs: &[f64], ys: &[f64]) -> Option<f64> {
    let n = xs.len().min(ys.len());
    if n < 2 {
        return None;
    }
    let nf = n as f64;
    let mx = xs[..n].iter().sum::<f64>() / nf;
    let my = ys[..n].iter().sum::<f64>() / nf;
    let mut num = 0.0;
    let mut dx = 0.0;
    let mut dy = 0.0;
    for i in 0..n {
        let a = xs[i] - mx;
        let b = ys[i] - my;
        num += a * b;
        dx += a * a;
        dy += b * b;
    }
    let den = dx.sqrt() * dy.sqrt();
    if den == 0.0 {
        None
    } else {
        Some(num / den)
    }
}

/// Spearman rank correlation of time vs value ranks (`_rci_spearman`).
/// Any na sample yields `None`.
fn spearman_rho(window: &[f64]) -> Option<f64> {
    let n = window.len();
    if n < 2 || window.iter().any(|v| v.is_nan()) {
        return None;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        window[a]
            .partial_cmp(&window[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut d2 = 0.0;
    for (pos, &idx) in order.iter().enumerate() {
        let d = idx as f64 - pos as f64;
        d2 += d * d;
    }
    let denom = n as f64 * (n as f64 * n as f64 - 1.0);
    if denom == 0.0 {
        None
    } else {
        Some(1.0 - 6.0 * d2 / denom)
    }
}

/// `percentile_linear_interpolation` over a sorted, non-empty window.
fn pct_linear(sorted: &[f64], percentage: f64) -> Option<f64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n == 1 {
        return Some(sorted[0]);
    }
    let rank = (percentage / 100.0) * (n as f64 - 1.0);
    let lo = rank.floor() as usize;
    let lo = lo.min(n - 1);
    let hi = (lo + 1).min(n - 1);
    let frac = rank - lo as f64;
    Some(sorted[lo] * (1.0 - frac) + sorted[hi] * frac)
}

/// `percentile_nearest_rank` over a sorted, non-empty window.
fn pct_nearest(sorted: &[f64], percentage: f64) -> Option<f64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    let rank = ((percentage / 100.0) * n as f64 + 0.999_999).floor() as i64;
    let rank = rank.max(1).min(n as i64);
    Some(sorted[(rank - 1) as usize])
}

/// PYNE `_pivot_levels_for_type`: flat list `[P, R1, S1, R2, S2, R3, S3]`
/// (Camarilla returns 9, DeMark 3).
fn pivot_levels_for_type(ptype: &str, high: f64, low: f64, close: f64) -> Vec<f64> {
    let pivot = (high + low + close) / 3.0;
    let diff = high - low;
    let kind = ptype.trim().to_lowercase();
    match kind.as_str() {
        "fibonacci" | "fib" => {
            let r1 = pivot + 0.382 * diff;
            let s1 = pivot - 0.382 * diff;
            let r2 = pivot + 0.618 * diff;
            let s2 = pivot - 0.618 * diff;
            let r3 = pivot + diff;
            let s3 = pivot - diff;
            vec![pivot, r1, s1, r2, s2, r3, s3]
        }
        "woodie" | "woodies" => {
            let p = (high + low + 2.0 * close) / 4.0;
            let r1 = 2.0 * p - low;
            let s1 = 2.0 * p - high;
            let r2 = p + diff;
            let s2 = p - diff;
            let r3 = high + 2.0 * (p - low);
            let s3 = low - 2.0 * (high - p);
            vec![p, r1, s1, r2, s2, r3, s3]
        }
        "classic" => {
            let r1 = 2.0 * pivot - low;
            let s1 = 2.0 * pivot - high;
            let r2 = pivot + diff;
            let s2 = pivot - diff;
            let r3 = high + 2.0 * (pivot - low);
            let s3 = low - 2.0 * (high - pivot);
            vec![pivot, r1, s1, r2, s2, r3, s3]
        }
        "dm" => {
            let x = high + low + 2.0 * close;
            let p = x / 4.0;
            let r1 = x / 2.0 - low;
            let s1 = x / 2.0 - high;
            vec![p, r1, s1]
        }
        "camarilla" => {
            let r1 = close + diff * 1.1 / 12.0;
            let s1 = close - diff * 1.1 / 12.0;
            let r2 = close + diff * 1.1 / 6.0;
            let s2 = close - diff * 1.1 / 6.0;
            let r3 = close + diff * 1.1 / 4.0;
            let s3 = close - diff * 1.1 / 4.0;
            let r4 = close + diff * 1.1 / 2.0;
            let s4 = close - diff * 1.1 / 2.0;
            vec![pivot, r1, s1, r2, s2, r3, s3, r4, s4]
        }
        _ => {
            let r1 = 2.0 * pivot - low;
            let s1 = 2.0 * pivot - high;
            let r2 = pivot + diff;
            let s2 = pivot - diff;
            let r3 = high + 2.0 * (pivot - low);
            let s3 = low - 2.0 * (high - pivot);
            vec![pivot, r1, s1, r2, s2, r3, s3]
        }
    }
}

/// `ta.mfi` kernel (`_mfi_inc_update`).
#[allow(clippy::too_many_arguments)]
fn mfi_step(
    tps: &mut VecDeque<f64>,
    mfs: &mut VecDeque<f64>,
    h: f64,
    l: f64,
    c: f64,
    v: f64,
    len: usize,
) -> f64 {
    if len < 1 {
        return f64::NAN;
    }
    if h.is_nan() || l.is_nan() || c.is_nan() {
        push_window(tps, f64::NAN, len + 1);
        push_window(mfs, f64::NAN, len + 1);
        return f64::NAN;
    }
    let vol = if v.is_nan() { 0.0 } else { v };
    let tp = (h + l + c) / 3.0;
    push_window(tps, tp, len + 1);
    push_window(mfs, tp * vol, len + 1);
    if tps.len() < len {
        return f64::NAN;
    }
    let pairs = len.min(tps.len() - 1);
    let start = tps.len() - pairs;
    let mut pos = 0.0;
    let mut neg = 0.0;
    for k in start..tps.len() {
        let cur = tps[k];
        let prev = tps[k - 1];
        let mf = mfs[k];
        if cur.is_nan() || prev.is_nan() || mf.is_nan() {
            return f64::NAN;
        }
        if cur > prev {
            pos += mf;
        } else if cur < prev {
            neg += mf;
        }
    }
    if neg == 0.0 {
        if pos == 0.0 {
            50.0
        } else {
            100.0
        }
    } else {
        100.0 - 100.0 / (1.0 + pos / neg)
    }
}

/// `ta.kama` kernel (`_kama_inc_update`).
#[allow(clippy::too_many_arguments)]
fn kama_step(
    prices: &mut VecDeque<f64>,
    diffs: &mut VecDeque<f64>,
    vol: &mut f64,
    kama: &mut Option<f64>,
    seeded: &mut bool,
    bars: &mut u64,
    x: f64,
    len: usize,
    fast: usize,
    slow: usize,
) -> f64 {
    if len < 1 || x.is_nan() {
        return f64::NAN;
    }
    let prev = prices.back().copied();
    prices.push_back(x);
    if prices.len() > len + 1 {
        prices.pop_front();
    }
    *bars += 1;
    if let Some(p) = prev {
        let d = (x - p).abs();
        if diffs.len() == len {
            if let Some(old) = diffs.pop_front() {
                *vol -= old;
            }
        }
        diffs.push_back(d);
        *vol += d;
    }
    if !*seeded {
        if *bars < len as u64 {
            return f64::NAN;
        }
        *kama = Some(x);
        *seeded = true;
        return f64::NAN;
    }
    let oldest = prices[0];
    let change = (x - oldest).abs();
    let sc = if *vol != 0.0 {
        let eff = change / *vol;
        let fastest = 2.0 / (fast as f64 + 1.0);
        let slowest = 2.0 / (slow as f64 + 1.0);
        let smoothing = eff * (fastest - slowest) + slowest;
        smoothing * smoothing
    } else {
        (2.0 / (slow as f64 + 1.0)).powi(2)
    };
    let k = kama.unwrap_or(x) + sc * (x - kama.unwrap_or(x));
    *kama = Some(k);
    k
}

/// `ta.tsi` kernel (`_tsi_inc_update`).
#[allow(clippy::too_many_arguments)]
fn tsi_step(
    prev: &mut Option<f64>,
    n: &mut u64,
    e1: &mut EmaSeed,
    e2: &mut EmaSeed,
    a1: &mut EmaSeed,
    a2: &mut EmaSeed,
    value: &mut Option<f64>,
    x: f64,
    long: usize,
    short: usize,
) -> f64 {
    if long == 0 || short == 0 {
        return f64::NAN;
    }
    *n += 1;
    let gate = (long + short) as u64;
    let p = *prev;
    *prev = finite_opt(x);
    let Some(p) = p else {
        if *n < gate {
            *value = None;
            return f64::NAN;
        }
        return value.unwrap_or(f64::NAN);
    };
    let mom = x - p;
    let abs_mom = mom.abs();
    let e1v = ema_seed_update(e1, mom, long, 2.0 / (long as f64 + 1.0));
    let e2v = ema_seed_update(e2, e1v, short, 2.0 / (short as f64 + 1.0));
    let a1v = ema_seed_update(a1, abs_mom, long, 2.0 / (long as f64 + 1.0));
    let a2v = ema_seed_update(a2, a1v, short, 2.0 / (short as f64 + 1.0));
    if *n < gate {
        *value = None;
        return f64::NAN;
    }
    if a2v.is_nan() {
        *value = None;
        return f64::NAN;
    }
    if a2v == 0.0 {
        *value = Some(0.0);
        return 0.0;
    }
    if e2v.is_nan() {
        *value = None;
        return f64::NAN;
    }
    let out = e2v / a2v;
    *value = Some(out);
    out
}

/// `ta.wad` kernel (`_wad_inc_update`); shared by `ta.wad` and `ta.wvad`.
fn wad_step(
    wad: &mut f64,
    prev_c: &mut Option<f64>,
    started: &mut bool,
    h: f64,
    l: f64,
    c: f64,
    v: f64,
) -> f64 {
    let cf = finite_opt(c);
    let vv = if v.is_nan() { 0.0 } else { v };
    if !*started {
        *started = true;
        *prev_c = cf;
        *wad = 0.0;
        return 0.0;
    }
    if let (Some(cur), Some(prev)) = (cf, *prev_c) {
        let hi = finite_opt(h).unwrap_or(cur);
        let lo = finite_opt(l).unwrap_or(cur);
        if cur > prev {
            *wad += vv * (cur - lo);
        } else if cur < prev {
            *wad -= vv * (hi - cur);
        }
    }
    if cf.is_some() {
        *prev_c = cf;
    }
    *wad
}

/// `ta.nvi` / `ta.pvi` kernel (`_nvi_inc_update` / `_pvi_inc_update`).
#[allow(clippy::too_many_arguments)]
fn cum_index_step(
    value: &mut f64,
    prev_c: &mut Option<f64>,
    prev_v: &mut Option<f64>,
    started: &mut bool,
    c: f64,
    v: f64,
    up: bool,
) -> f64 {
    let cf = finite_opt(c);
    let vv = if v.is_nan() { 0.0 } else { v };
    if !*started {
        *started = true;
        *prev_c = cf;
        *prev_v = Some(vv);
        *value = 1000.0;
        return 1000.0;
    }
    if let (Some(cur), Some(prev)) = (cf, *prev_c) {
        let close_change = if prev != 0.0 {
            (cur - prev) / prev
        } else {
            0.0
        };
        let pv = prev_v.unwrap_or(0.0);
        let hit = if up { vv > pv } else { vv < pv };
        if hit {
            *value *= 1.0 + close_change;
        }
    }
    if cf.is_some() {
        *prev_c = cf;
    }
    *prev_v = Some(vv);
    *value
}

/// `ta.pvt` / `ta.vpt` kernel (`_vpt_inc_update`).
fn pvt_step(value: &mut f64, prev_c: &mut Option<f64>, started: &mut bool, c: f64, v: f64) -> f64 {
    let cf = finite_opt(c);
    let vv = if v.is_nan() { 0.0 } else { v };
    if !*started {
        *started = true;
        *prev_c = cf;
        *value = 0.0;
        return 0.0;
    }
    if let (Some(cur), Some(prev)) = (cf, *prev_c) {
        if prev != 0.0 {
            *value += vv * ((cur - prev) / prev);
        }
    }
    if cf.is_some() {
        *prev_c = cf;
    }
    *value
}

enum VwapOut {
    Value(f64),
    Bands(f64, f64, f64),
}

/// `ta.vwap` kernel (`_vwap_inc_update`).
#[allow(clippy::too_many_arguments)]
fn vwap_step(
    cum_pv: &mut f64,
    cum_v: &mut f64,
    cum_p2v: &mut f64,
    day: &mut Option<f64>,
    price: f64,
    volume: f64,
    anchor: Option<&Value>,
    mult: Option<&Value>,
    time_day: Option<f64>,
) -> VwapOut {
    let mut reset = false;
    if anchor.is_none() {
        if let Some(d) = time_day {
            if let Some(prev) = *day {
                if prev != d {
                    reset = true;
                }
            }
            *day = Some(d);
        }
    }
    if let Some(a) = anchor {
        if value_truthy(a) {
            reset = true;
        }
    }
    if reset {
        *cum_pv = 0.0;
        *cum_v = 0.0;
        *cum_p2v = 0.0;
    }
    if price.is_nan() {
        let vwap = if *cum_v != 0.0 {
            *cum_pv / *cum_v
        } else {
            f64::NAN
        };
        return VwapOut::Value(vwap);
    }
    let v = if volume.is_nan() { 0.0 } else { volume };
    *cum_pv += price * v;
    *cum_v += v;
    *cum_p2v += price * price * v;
    let vwap = if *cum_v != 0.0 {
        *cum_pv / *cum_v
    } else {
        price
    };
    match mult {
        None => VwapOut::Value(vwap),
        Some(m) => {
            let mm = src_val(m);
            let sd = if *cum_v != 0.0 {
                (*cum_p2v / *cum_v - vwap * vwap).max(0.0).sqrt()
            } else {
                0.0
            };
            VwapOut::Bands(vwap, vwap + sd * mm, vwap - sd * mm)
        }
    }
}

/// Pine truthiness for an anchor condition.
fn value_truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => !f.is_nan() && *f != 0.0,
        Value::Na => false,
        Value::Str(s) => !s.is_empty(),
        Value::Series(s) => {
            let x = s.current();
            !x.is_nan() && x != 0.0
        }
        _ => false,
    }
}
