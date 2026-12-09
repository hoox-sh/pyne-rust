// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Bare legacy indicators: `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev`
//! (batch 1) plus `dpo`, `emv`, `stochrsi`, `uo`, `kst`, `klinger`
//! (batch 2) and `donchian`, `ichimoku`, `cmf`, `garman_klass`, `parkinson`,
//! `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`,
//! `skewness`, `expected_value` (batch 3).
//!
//! These tags are **interpreter-only**: the IR lowerer has no `legacy.*`
//! knowledge and `src/ir/**` does not list them, so they run through
//! `eval_bars`/`eval_script` and never through the compiled backend.
//!
//! These are PYNE 0.7.6 indicators that Pine exposes as bare names (no `ta.`
//! qualifier) and that the classifier called out as still missing. Formulas
//! and warm-up/na rules follow the PYNE source of truth
//! (`pynescript/ast/evaluator/builtins/technical_submodules/*`):
//!
//! - `ao(fast=5, slow=34)` = `sma(hl2, fast) - sma(hl2, slow)`; `na` until
//!   the slow SMA window is clean.
//! - `apo(source, fast=12, slow=26)` = `ema(source, fast) - ema(source, slow)`;
//!   `na` until both EMAs seed.
//! - `aroon(length=14)`: `length+1`-bar window; `up`/`down` from the
//!   first-occurrence highest high / lowest low; returns `[down, up]`.
//! - `bb_pct(length=20, mult=2.0)`: close window; population stdev; `%B`
//!   clamped to `[0, 100]`; `upper == lower` → `50.0`.
//! - `cmo(source, length=14)`: `length+1`-bar window of signed deltas; any
//!   `na` in the window → `na`; zero denominator → `0.0`.
//! - `dev(source, length=20)`: mean absolute deviation over the last `length`
//!   samples; any `na` in the window → `na`.
//!
//! Batch 2 (see the per-function doc comments for the exact shape):
//!
//! - `dpo(length=20)`: `close[t - length//2] - sma(close, length)`; `na`
//!   until the `length`-bar close window is clean. This is the actual PYNE
//!   incremental form (`window[- (length//2 + 1)]`, i.e. `length//2` bars
//!   back); the classic "displace by `length/2 + 1`" wording counts the
//!   window edge differently.
//! - `emv(length=14)`: classic ease of movement
//!   `((high+low)/2 - (prevHigh+prevLow)/2) * (high-low) / volume`, then an
//!   SMA over the last `length` *valid* samples. PYNE computes
//!   `(distance / boxHeight) * (high-low) / volume`, whose `boxHeight`
//!   cancels to `distance / volume` — a deliberate divergence (documented on
//!   the function).
//! - `stochrsi(rsi_length=14, stoch_length=14)`: Wilder `ta.rsi` followed by
//!   `%K = 100 * (rsi - min) / (max - min)` over the last `stoch_length`
//!   valid RSI values; a flat RSI range → `50.0`. Scalar, not a dict.
//! - `uo(n1=7, n2=14, n3=28)`: Williams' ultimate oscillator,
//!   `100 * (4*a1 + 2*a2 + a3) / 7`, with per-bar
//!   `bp = close - min(low, prevClose)`,
//!   `tr = max(high, prevClose) - min(low, prevClose)`; `na` until more than
//!   `max(n1,n2,n3)` samples have been seen (the first sample has no
//!   previous close).
//! - `kst(l1=10, l2=15, l3=20, l4=30)`: `(roc1 + 2*roc2 + 3*roc3 + 4*roc4) / 10`
//!   with PYNE's ROC `(close - close[t-(len-1)]) / close[t-(len-1)] * 100`
//!   (lookback `len-1`, not `ta.roc`'s `len`); no smoothing.
//! - `klinger(fast=34, slow=55)`: classic Klinger, `vf = volume *
//!   |2*(DM/CM - 1)| * trend * 100` with `DM = high-low`,
//!   `CM = CM_prev + DM` while the `hlc3` trend persists else
//!   `DM_prev + DM`; `KO = ema(vf, fast) - ema(vf, slow)`. PYNE's `ta.klinger`
//!   instead EMA-smooths the *cumulative signed volume*, a different
//!   indicator (documented on the function).
//!
//! Batch 3 shapes (see the per-function doc comments for the exact rules):
//!
//! - `donchian(length=20)` returns `[mid, upper, lower]`; `na` until the
//!   `length`-bar high/low windows are full, `na`-tolerant inside them.
//! - `ichimoku(fast=9, slow=26, senkou_b=52)` returns
//!   `[tenkan, kijun, senkou_a, senkou_b]`, `na` per component until its own
//!   window is full.
//! - `cmf(period=20)` (or the 5-argument explicit form) allows partial
//!   windows, exactly like PYNE's incremental handler; zero volume → `0.0`.
//! - `garman_klass(period=20)` / `parkinson(period=20)`: windowed volatility
//!   estimators, `sqrt(mean_n(variance_sample))`; `na` until `period` valid
//!   samples.
//! - `atr_normalized(period=14)` = `100 * ta.atr(period) / close`.
//! - `sma_weighted(source, period=20, weight="linear")`: linear/quadratic/
//!   sqrt weights (oldest → newest); strict `na` window.
//! - `beta(s1, s2, length=20)` = `cov(s1, s2) / var(s2)`;
//!   `r_squared(s1, s2, length=20)` = `corr(s1, s2)^2` clipped to `[0, 1]`.
//! - `kurtosis(source, period=20)` = population excess kurtosis;
//!   `skewness(source, period=20)` = population skewness; zero stdev → `0.0`.
//! - `expected_value(returns, probabilities)` = `sum(r*p) / sum(p)` over the
//!   two arrays; mismatched lengths are a spanned error, zero total → `0.0`.
//!
//! Batch 4 adds the documented re-adjudicated trio and nine real legacy
//! indicators that were still missing (see the per-function doc comments):
//!
//! - `stoch_smooth(period=14, smooth_k=3, smooth_d=3)`: Lane's slow
//!   stochastic `[%K, %D]`, SMA-slowed (PYNE wrongly used `EMA(EMA)`).
//! - `rsi_divergence(source, rsi_length=14, pivot_length=5)`: regular
//!   price/RSI divergence on confirmed pivots (`-1` bearish, `1` bullish,
//!   `0` none).
//! - `momentum_divergence(source, momentum_length=10, pivot_length=5)`: the
//!   same pivot engine on `ta.mom` (`source - source[n]`).
//! - `fractal(period=2)`: Bill Williams fractal flags `[up, down]`.
//! - `zigzag(deviation=5.0)`: percentage-deviation zigzag; the value is the
//!   last confirmed swing price (staircase), `na` before the first reversal.
//! - `engulfing()`: bullish/bearish engulfing `-1`/`0`/`1`.
//! - `hammer()`: shape-only hammer `1.0`/`0.0`.
//! - `inside_bar_pattern()`: inside bar `1.0`/`0.0`.
//! - `double_top_bottom(tolerance=0.02, pivot_length=3)`: double top `-1`,
//!   double bottom `1`, within a relative tolerance of the confirmed pivots.
//! - `gap_detector()`: gap up `1`, gap down `-1`, else `0`.
//! - `cumulative_delta()`: cumulative signed volume using the bar midpoint
//!   (the OHLCV proxy from the parity survey; true delta needs bid/ask).
//! - `atr_stop(multiplier=2.0, period=14)`: `[long_stop, short_stop]` =
//!   `close -/+ multiplier * ta.atr(period)`.
//!
//! Two names the survey listed as candidates are **not** reimplemented here:
//! `percentrank` and `pivot_point_levels` already resolve as bare aliases to
//! `ta.percentrank` / `ta.pivot_point_levels` in `builtins.rs` + `ta.rs`, so a
//! legacy copy would shadow working behaviour. The slot went to
//! `cumulative_delta` and `atr_stop` instead.
//!
//! Batch 5 (this slice) ports the 20 highest-value bare extension names from
//! `parity/gaps.json` as PYNE-parity behaviour, including the hardcoded and
//! mock constants in the PYNE handlers:
//!
//! - `alert` — Pine's void alert call. There is no alert runtime here (the
//!   same model as `alertcondition`, which records instead of firing), so it
//!   returns `na`; host-side emission is out of layer.
//! - `box` — bare `box(x)` is the PYNE `_handle_type_cast` identity cast
//!   (`box(na)` → `na`), not a drawing constructor. `box.new`/`box.*` keep
//!   resolving through the `box` namespace: only the bare-call callee path
//!   consults `legacy::builtin_tag`, so this is safe.
//! - `adx` — delegates to the engine's `ta.adx` (the same PYNE `_adx` port);
//!   accepts `(length)`, `(diLength, adxSmoothing)` and
//!   `(high, low, close, length)`.
//! - `fixnan` — carry-forward per call site; `na` before the first real value.
//! - `tickerid` — the v3/v4 `prefix:ticker` string constructor.
//! - `macd_signal`, `trend_strength`, `risk_reward_ratio`, `liquidity_score`,
//!   `volume_momentum`, `momentum_filter`, `kelly_criterion`,
//!   `position_sizing`, `order_flow_imbalance`, `profit_lock_level`,
//!   `probability_of_movement`, `mean_reversion_score`, `fear_greed_index`,
//!   `gamma_levels`, `acceleration_factor` — **PYNE-parity heuristics**: the
//!   formulas, defaults, clamps and magic weights are copied from PYNE 0.7.6
//!   (`technical_submodules/advanced.py`, `strategies.py`, `core.py`,
//!   `volume.py`, `oscillators.py`), including its mock-ish constants. Each
//!   function's doc comment says so.
//!
//! `plotarrow` is deliberately **not** here: it is a plot-family builtin
//! (`PlotKind`/`plots.rs`), not a value indicator, and belongs to the plot
//! layer. Batch 7 adds it there, alongside `offset` and `max_bars_back` in
//! `builtins.rs`; those three are the non-indicator names from the same
//! `missing` bucket.
//!
//! Batch 6 ports the next 22 highest-value bare names from `parity/gaps.json`
//! (the 44 `missing` `<bare>` rows at that commit). Selection rule, applied to
//! that list: drop the three names with no indicator handler (`offset` is the
//! series-offset builtin, `max_bars_back` a declaration, `plotarrow` the plot
//! family above), drop the names whose PYNE handler is a mock result or a
//! caller-supplied meta-composite over other indicators' outputs, or needs a
//! data feed the chart does not carry; keep the rest. That leaves, in order:
//!
//! - real formulas from the survey's `legacy` bucket — `bid_ask_imbalance`,
//!   `breakeven_level`, `pullback_bounce_level`, `risk_reward_asymmetry`,
//!   `spread_analysis`, `trailing_exit_level`, `volume_profile_high`,
//!   `volume_profile_low`;
//! - concrete numeric heuristics — `breakout_detection`,
//!   `divergence_detector`, `ema_cross_signal`, `strategy_score`,
//!   `trend_confirmation_score`, `volume_weighted_momentum`, `volume_thrust`;
//! - bare aliases of `ta.*` handlers this engine already ships as exact PYNE
//!   ports (slice 37a) — `comovement`, `crowd_sentiment`, `market_condition`,
//!   `max_loss_level`, `smart_money_flow`, `voi`, `volatility_regime`.
//!
//! Every batch-6 formula is a direct port of the PYNE 0.7.6 handler's
//! bar-mode path (`_*_inc_update` where it exists, otherwise the list path
//! over the call site's capped history), including the mock-ish constants and
//! clamps; each doc comment says so. Engine conventions kept from the earlier
//! batches: a PYNE `dict` return becomes a positional `Value::Array` in the
//! handler's key order (the value model is map-based, but these v3/v4 names
//! predate maps and every other multi-output legacy name is an array), and a
//! missing/`na` scalar argument takes PYNE's non-numeric default instead of
//! raising (`_expect_number` raises in PYNE; here a series is `na` during
//! warm-up and must not abort the script).
//!
//! Batch 7 closes the last 19 bare extension names in `parity/gaps.json`:
//! `advanced_breakout_detector`, `contrarian_signal`, `correlation_filter`,
//! `drawdown_recovery_level`, `economic_impact_score`,
//! `employment_cycle_indicator`, `gdp_growth_proxy`,
//! `inflation_proxy_indicator`, `intelligent_strategy_synthesizer`,
//! `market_structure_pivot`, `market_timing_index`, `mean_reversion_entry`,
//! `multi_timeframe_signal`, `optimal_entry_zone`, `position_sizing_score`,
//! `regime_adaptive_signal`, `rsi_oversold_overbought`, `signal_confluence`,
//! `volatility_regime_score`. Every formula is the PYNE 0.7.6 handler selected
//! by the mixin MRO (`AdvancedIndicators` before `StrategiesIndicators`),
//! including its hardcoded constants and mock levels; each function's doc
//! comment carries the exact arithmetic and key order. The three names that
//! are not indicators moved out of this module: `offset` and `max_bars_back`
//! are utility builtins (`builtins.rs`), `plotarrow` is a plot-family record
//! (`plots.rs`), so all three run in both engines.
//!
//! State is per call site, keyed by the call's span start (the same identity
//! `ta.*` uses), and the per-bar memo mirrors `ta.rs`: a site evaluated twice
//! in one bar returns the cached value without advancing state. The legacy
//! indicators need composite state (two SMAs / two EMAs / paired high-low
//! windows) that a single [`crate::eval::ta::TaState`] cannot hold, so they
//! live in their own span-keyed map (`Env::legacy_state`) while reusing
//! `TaState::Sma`/`Smoothed` and `ta::sma_step`/`smoothed_step` for the
//! smoothing math.
//!
//! Deliberate divergences from the PYNE source:
//! - `ao`/`apo` reuse the engine's `ta.sma`/`ta.ema` kernels, so an `na`
//!   sample pauses the EMA seed (does not reset it) and holds/returns `na`
//!   after seeding, exactly like `ta.ema` here.
//! - `aroon` treats any `na` high/low in the window as `na` instead of
//!   reproducing Python's `max`/`min` NaN quirks.
//! - `cmo` is strict on `na` (the PYNE loop turns a NaN delta into NaN, which
//!   the engine reports as `na`); `dev` is strict (PYNE parity).
//! - A non-integral / non-numeric / `na` period is a spanned error here
//!   (PYNE silently falls back to the default for `ao`/`aroon`); an integral
//!   period `< 1` is `na` (PYNE `None`).
//! - `garman_klass` / `parkinson` follow the parity survey's windowed
//!   estimator (`sqrt(mean(...))`) rather than PYNE's stateless single-bar
//!   handlers, so both have a real warm-up (`na` until `period` valid
//!   samples). `donchian`/`ichimoku` return arrays in the engine's band order
//!   instead of PYNE's dicts.
//! - A batch-6 argument that is `na`/non-numeric takes the handler's own
//!   non-numeric default (0.0, 1000.0, `"stable"`, …) where PYNE's
//!   `_expect_number`/`_expect_int`/`_expect_list` would raise. A series is
//!   `na` during warm-up; raising there would abort every script.

use super::args::check_arity;
use super::ta::{self, TaState};
use super::{Env, EvalError, SiteKey, Value};
use crate::lexer::Span;
use std::collections::VecDeque;

/// Spanned error for a `legacy.*` call whose per-call-site state slot holds a
/// different [`LegacyState`] variant than the arm expects. Message shape
/// mirrors `ta::state_mismatch` so embedders see one uniform internal-error
/// wording across the interpreter. Only reachable via a key collision between
/// two `legacy.*` call sites; surfacing it as an ordinary error lets the
/// embedder report and continue instead of aborting.
fn legacy_state_mismatch(span: Span, tag: &str, expected: &str) -> EvalError {
    EvalError::at(
        span,
        format!("internal: `legacy.{tag}` expected state `{expected}`, found a different variant"),
    )
}

/// The bare legacy indicator names (batches 1–6).
pub(crate) const LEGACY_NAMES: &[&str] = &[
    "ao",
    "apo",
    "aroon",
    "bb_pct",
    "cmo",
    "dev",
    "dpo",
    "emv",
    "stochrsi",
    "uo",
    "kst",
    "klinger",
    "donchian",
    "ichimoku",
    "cmf",
    "garman_klass",
    "parkinson",
    "atr_normalized",
    "sma_weighted",
    "beta",
    "r_squared",
    "kurtosis",
    "skewness",
    "expected_value",
    "stoch_smooth",
    "rsi_divergence",
    "momentum_divergence",
    "fractal",
    "zigzag",
    "engulfing",
    "hammer",
    "inside_bar_pattern",
    "double_top_bottom",
    "gap_detector",
    "cumulative_delta",
    "atr_stop",
    // Batch 5: bare extension names.
    "alert",
    "box",
    "adx",
    "fixnan",
    "tickerid",
    "macd_signal",
    "trend_strength",
    "risk_reward_ratio",
    "liquidity_score",
    "volume_momentum",
    "momentum_filter",
    "kelly_criterion",
    "position_sizing",
    "order_flow_imbalance",
    "profit_lock_level",
    "probability_of_movement",
    "mean_reversion_score",
    "fear_greed_index",
    "gamma_levels",
    "acceleration_factor",
    // Batch 6: bare extension names.
    "bid_ask_imbalance",
    "breakeven_level",
    "pullback_bounce_level",
    "risk_reward_asymmetry",
    "spread_analysis",
    "trailing_exit_level",
    "volume_profile_high",
    "volume_profile_low",
    "breakout_detection",
    "divergence_detector",
    "ema_cross_signal",
    "strategy_score",
    "trend_confirmation_score",
    "volume_weighted_momentum",
    "volume_thrust",
    "comovement",
    "crowd_sentiment",
    "market_condition",
    "max_loss_level",
    "smart_money_flow",
    "voi",
    "volatility_regime",
    // Batch 7: the remaining bare extension names.
    "advanced_breakout_detector",
    "contrarian_signal",
    "correlation_filter",
    "drawdown_recovery_level",
    "economic_impact_score",
    "employment_cycle_indicator",
    "gdp_growth_proxy",
    "inflation_proxy_indicator",
    "intelligent_strategy_synthesizer",
    "market_structure_pivot",
    "market_timing_index",
    "mean_reversion_entry",
    "multi_timeframe_signal",
    "optimal_entry_zone",
    "position_sizing_score",
    "regime_adaptive_signal",
    "rsi_oversold_overbought",
    "signal_confluence",
    "volatility_regime_score",
];

/// Tag for a bare legacy indicator (`"ao"` → `"legacy.ao"`), or `None`.
pub(crate) fn builtin_tag(name: &str) -> Option<&'static str> {
    if !LEGACY_NAMES.contains(&name) {
        return None;
    }
    Some(match name {
        "ao" => "legacy.ao",
        "apo" => "legacy.apo",
        "aroon" => "legacy.aroon",
        "bb_pct" => "legacy.bb_pct",
        "cmo" => "legacy.cmo",
        "dev" => "legacy.dev",
        "dpo" => "legacy.dpo",
        "emv" => "legacy.emv",
        "stochrsi" => "legacy.stochrsi",
        "uo" => "legacy.uo",
        "kst" => "legacy.kst",
        "klinger" => "legacy.klinger",
        "donchian" => "legacy.donchian",
        "ichimoku" => "legacy.ichimoku",
        "cmf" => "legacy.cmf",
        "garman_klass" => "legacy.garman_klass",
        "parkinson" => "legacy.parkinson",
        "atr_normalized" => "legacy.atr_normalized",
        "sma_weighted" => "legacy.sma_weighted",
        "beta" => "legacy.beta",
        "r_squared" => "legacy.r_squared",
        "kurtosis" => "legacy.kurtosis",
        "skewness" => "legacy.skewness",
        "expected_value" => "legacy.expected_value",
        "stoch_smooth" => "legacy.stoch_smooth",
        "rsi_divergence" => "legacy.rsi_divergence",
        "momentum_divergence" => "legacy.momentum_divergence",
        "fractal" => "legacy.fractal",
        "zigzag" => "legacy.zigzag",
        "engulfing" => "legacy.engulfing",
        "hammer" => "legacy.hammer",
        "inside_bar_pattern" => "legacy.inside_bar_pattern",
        "double_top_bottom" => "legacy.double_top_bottom",
        "gap_detector" => "legacy.gap_detector",
        "cumulative_delta" => "legacy.cumulative_delta",
        "atr_stop" => "legacy.atr_stop",
        "alert" => "legacy.alert",
        "box" => "legacy.box",
        "adx" => "legacy.adx",
        "fixnan" => "legacy.fixnan",
        "tickerid" => "legacy.tickerid",
        "macd_signal" => "legacy.macd_signal",
        "trend_strength" => "legacy.trend_strength",
        "risk_reward_ratio" => "legacy.risk_reward_ratio",
        "liquidity_score" => "legacy.liquidity_score",
        "volume_momentum" => "legacy.volume_momentum",
        "momentum_filter" => "legacy.momentum_filter",
        "kelly_criterion" => "legacy.kelly_criterion",
        "position_sizing" => "legacy.position_sizing",
        "order_flow_imbalance" => "legacy.order_flow_imbalance",
        "profit_lock_level" => "legacy.profit_lock_level",
        "probability_of_movement" => "legacy.probability_of_movement",
        "mean_reversion_score" => "legacy.mean_reversion_score",
        "fear_greed_index" => "legacy.fear_greed_index",
        "gamma_levels" => "legacy.gamma_levels",
        "acceleration_factor" => "legacy.acceleration_factor",
        "bid_ask_imbalance" => "legacy.bid_ask_imbalance",
        "breakeven_level" => "legacy.breakeven_level",
        "pullback_bounce_level" => "legacy.pullback_bounce_level",
        "risk_reward_asymmetry" => "legacy.risk_reward_asymmetry",
        "spread_analysis" => "legacy.spread_analysis",
        "trailing_exit_level" => "legacy.trailing_exit_level",
        "volume_profile_high" => "legacy.volume_profile_high",
        "volume_profile_low" => "legacy.volume_profile_low",
        "breakout_detection" => "legacy.breakout_detection",
        "divergence_detector" => "legacy.divergence_detector",
        "ema_cross_signal" => "legacy.ema_cross_signal",
        "strategy_score" => "legacy.strategy_score",
        "trend_confirmation_score" => "legacy.trend_confirmation_score",
        "volume_weighted_momentum" => "legacy.volume_weighted_momentum",
        "volume_thrust" => "legacy.volume_thrust",
        "comovement" => "legacy.comovement",
        "crowd_sentiment" => "legacy.crowd_sentiment",
        "market_condition" => "legacy.market_condition",
        "max_loss_level" => "legacy.max_loss_level",
        "smart_money_flow" => "legacy.smart_money_flow",
        "voi" => "legacy.voi",
        "volatility_regime" => "legacy.volatility_regime",
        "advanced_breakout_detector" => "legacy.advanced_breakout_detector",
        "contrarian_signal" => "legacy.contrarian_signal",
        "correlation_filter" => "legacy.correlation_filter",
        "drawdown_recovery_level" => "legacy.drawdown_recovery_level",
        "economic_impact_score" => "legacy.economic_impact_score",
        "employment_cycle_indicator" => "legacy.employment_cycle_indicator",
        "gdp_growth_proxy" => "legacy.gdp_growth_proxy",
        "inflation_proxy_indicator" => "legacy.inflation_proxy_indicator",
        "intelligent_strategy_synthesizer" => "legacy.intelligent_strategy_synthesizer",
        "market_structure_pivot" => "legacy.market_structure_pivot",
        "market_timing_index" => "legacy.market_timing_index",
        "mean_reversion_entry" => "legacy.mean_reversion_entry",
        "multi_timeframe_signal" => "legacy.multi_timeframe_signal",
        "optimal_entry_zone" => "legacy.optimal_entry_zone",
        "position_sizing_score" => "legacy.position_sizing_score",
        "regime_adaptive_signal" => "legacy.regime_adaptive_signal",
        "rsi_oversold_overbought" => "legacy.rsi_oversold_overbought",
        "signal_confluence" => "legacy.signal_confluence",
        "volatility_regime_score" => "legacy.volatility_regime_score",
        // Every name in LEGACY_NAMES is asserted to resolve through this
        // table by the `tag_table_matches_names` unit test; this arm fires
        // only if the two are edited out of sync.
        _ => unreachable!("LEGACY_NAMES and the tag table must stay in sync"),
    })
}

/// Per-call-site state for the legacy indicators.
#[derive(Debug)]
pub(crate) enum LegacyState {
    /// `ao`: two independent SMA windows over `hl2`.
    Ao { fast: TaState, slow: TaState },
    /// `apo`: two independent EMA states over the source.
    Apo { fast: TaState, slow: TaState },
    /// `aroon`: paired high/low windows of `length + 1` samples.
    Aroon {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `bb_pct`: close window of `length` samples.
    BbPct { buf: VecDeque<f64> },
    /// `cmo`: source window of `length + 1` samples (na slots kept).
    Cmo { buf: VecDeque<f64> },
    /// `dev`: source window of `length` samples.
    Dev { buf: VecDeque<f64> },
    /// `dpo`: close window of `max(length, length//2 + 1)` samples.
    Dpo { buf: VecDeque<f64> },
    /// `emv`: previous high/low plus a ring of the last `length` valid
    /// per-bar samples (na samples are skipped, PYNE-style).
    Emv {
        prev_h: Option<f64>,
        prev_l: Option<f64>,
        window: VecDeque<f64>,
    },
    /// `stochrsi`: Wilder RSI state plus a ring of the last `stoch_length`
    /// valid RSI values.
    StochRsi { rsi: TaState, ring: VecDeque<f64> },
    /// `uo`: previous close plus a ring of `(bp, tr)` pairs (NaN = missing).
    Uo {
        prev_close: Option<f64>,
        window: VecDeque<(f64, f64)>,
    },
    /// `kst`: close window of `max(lengths)` samples.
    Kst { buf: VecDeque<f64> },
    /// `klinger`: `hlc3` trend/CM recurrence plus the fast/slow EMA legs over
    /// the volume force.
    Klinger {
        prev_hlc: Option<f64>,
        prev_trend: f64,
        prev_dm: f64,
        cm: f64,
        fast: TaState,
        slow: TaState,
    },
    /// `donchian`: paired high/low windows of `length` samples.
    Donchian {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `ichimoku`: paired high/low windows of `max(fast, slow, senkou_b)`.
    Ichimoku {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `cmf`: `(money_flow, volume)` pairs over the last `period` bars
    /// (partial windows allowed, like PYNE).
    Cmf { window: VecDeque<(f64, f64)> },
    /// `garman_klass`: ring of the last `period` valid per-bar variances.
    GarmanKlass { window: VecDeque<f64> },
    /// `parkinson`: ring of the last `period` valid per-bar variances.
    Parkinson { window: VecDeque<f64> },
    /// `atr_normalized`: Wilder ATR state over true range.
    AtrNormalized { atr: TaState },
    /// `sma_weighted`: source window of `period` samples.
    SmaWeighted { buf: VecDeque<f64> },
    /// `beta`: paired source windows of `length` samples.
    Beta { a: VecDeque<f64>, b: VecDeque<f64> },
    /// `r_squared`: paired source windows of `length` samples.
    RSquared { a: VecDeque<f64>, b: VecDeque<f64> },
    /// `kurtosis`: source window of `period` samples.
    Kurtosis { buf: VecDeque<f64> },
    /// `skewness`: source window of `period` samples.
    Skewness { buf: VecDeque<f64> },
    /// `stoch_smooth`: paired high/low windows plus the `%K` and `%D` SMA legs.
    StochSmooth {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
        k: TaState,
        d: TaState,
    },
    /// `rsi_divergence`: Wilder RSI state plus the shared pivot ring.
    RsiDivergence { rsi: TaState, track: PivotTrack },
    /// `momentum_divergence`: source ring for `ta.mom` plus the pivot ring.
    MomentumDivergence {
        src_ring: VecDeque<f64>,
        track: PivotTrack,
    },
    /// `fractal`: price-only pivot ring.
    Fractal { track: PivotTrack },
    /// `zigzag`: direction (`0` unknown, `1` up, `-1` down), the current
    /// extreme and the last confirmed swing price (`NaN` until set).
    Zigzag { dir: i8, extreme: f64, last: f64 },
    /// `engulfing`: previous bar's open/close.
    Engulfing {
        prev_open: Option<f64>,
        prev_close: Option<f64>,
    },
    /// `inside_bar_pattern`: previous bar's high/low.
    InsideBar {
        prev_high: Option<f64>,
        prev_low: Option<f64>,
    },
    /// `double_top_bottom`: price-only pivot ring.
    DoubleTopBottom { track: PivotTrack },
    /// `gap_detector`: previous bar's high/low.
    GapDetector {
        prev_high: Option<f64>,
        prev_low: Option<f64>,
    },
    /// `cumulative_delta`: running signed volume.
    CumulativeDelta { cum: f64 },
    /// `atr_stop`: Wilder ATR state over true range.
    AtrStop { atr: TaState },
    /// `fixnan`: last non-`na` value at this call site.
    FixNan { last: Option<Value> },
    /// `liquidity_score`: last `period` volume/volatility/spread samples.
    LiquidityScore {
        volume: VecDeque<f64>,
        volatility: VecDeque<f64>,
        spread: VecDeque<f64>,
    },
    /// `volume_momentum`: last `period + 1` numeric volume samples.
    VolumeMomentum { window: VecDeque<f64> },
    /// `momentum_filter`: last `period` momentum/volume samples.
    MomentumFilter {
        momentum: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `order_flow_imbalance`: last `period` high/low/close/volume samples.
    OrderFlowImbalance {
        high: VecDeque<f64>,
        low: VecDeque<f64>,
        close: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `mean_reversion_score`: bars seen (the period is a warm-up gate).
    MeanReversionScore { seen: usize },
    /// `acceleration_factor`: last `period + 1` momentum samples.
    AccelerationFactor { window: VecDeque<f64> },
    /// `pullback_bounce_level`: capped high/low history (PYNE materializes the
    /// series and slices the last `lookback`).
    PullbackBounce {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `spread_analysis`: capped bid/ask history.
    SpreadAnalysis {
        bid: VecDeque<f64>,
        ask: VecDeque<f64>,
    },
    /// `volume_profile_high`: capped price/volume history (no period).
    VolumeProfileHigh {
        price: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `volume_profile_low`: capped close/volume history.
    VolumeProfileLow {
        close: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `divergence_detector`: capped price/indicator history.
    DivergenceDetector {
        price: VecDeque<f64>,
        indicator: VecDeque<f64>,
    },
    /// `ema_cross_signal`: previous fast/slow samples plus the sample count
    /// (the handler needs two bars before it reports anything but neutral).
    EmaCrossSignal {
        prev_fast: Option<f64>,
        prev_slow: Option<f64>,
        count: usize,
    },
    /// `volume_weighted_momentum`: `n + 1` price samples and `n` volume
    /// samples, so the oldest delta still has its previous price.
    VolumeWeightedMomentum {
        price: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `volume_thrust`: previous close (the handler needs `close[1]`).
    VolumeThrust { closes: VecDeque<f64> },
    /// `advanced_breakout_detector`: capped price/volume history (the handler
    /// reads the last two prices and the last `lookback` volumes).
    AdvancedBreakout {
        price: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `employment_cycle_indicator`: capped cyclical/defensive/unemployment
    /// history (the handler reads each list's first and last sample).
    EmploymentCycle {
        cyclical: VecDeque<f64>,
        defensive: VecDeque<f64>,
        unemployment: VecDeque<f64>,
    },
    /// `gdp_growth_proxy`: capped breadth/volume/momentum history.
    GdpGrowthProxy {
        breadth: VecDeque<f64>,
        volume: VecDeque<f64>,
        momentum: VecDeque<f64>,
    },
    /// `inflation_proxy_indicator`: capped USD/commodity/yield history.
    InflationProxy {
        usd: VecDeque<f64>,
        commodities: VecDeque<f64>,
        yields: VecDeque<f64>,
    },
    /// `intelligent_strategy_synthesizer`: capped category histories (the
    /// handler averages every numeric sample in each category).
    StrategySynthesizer {
        trend: VecDeque<f64>,
        momentum: VecDeque<f64>,
        volatility: VecDeque<f64>,
        volume: VecDeque<f64>,
    },
    /// `market_structure_pivot`: capped high/low history (the handler slices
    /// the last `period` samples).
    MarketStructurePivot {
        highs: VecDeque<f64>,
        lows: VecDeque<f64>,
    },
    /// `volatility_regime_score`: previous ATR sample for the momentum flag.
    VolatilityRegimeScore { prev_atr: Option<f64> },
}

/// Shared pivot-confirmation ring for `fractal`, the two divergence detectors
/// and `double_top_bottom`.
///
/// Each sample is `(high, low, oscillator)`; the oscillator is `0.0` for the
/// price-only patterns. A pivot at the ring's centre is confirmed only when
/// the ring holds `2*period + 1` samples, so a pivot is reported `period` bars
/// after it occurs. Ties break the pivot (strict `>` / `<`), and any `na`
/// high/low in the window suppresses the confirmation.
#[derive(Debug, Default)]
pub(crate) struct PivotTrack {
    ring: VecDeque<(f64, f64, f64)>,
    /// Most recent confirmed pivot high: `(price, oscillator)`.
    last_high: Option<(f64, f64)>,
    /// Most recent confirmed pivot low: `(price, oscillator)`.
    last_low: Option<(f64, f64)>,
}

/// Entry point. `name` is the bare indicator name (`"ao"`, not `"legacy.ao"`).
pub(crate) fn call(
    name: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    let bar = env.bar_index() as u64;
    let key = SiteKey::Span(span.start, span.end);
    if let Some((memo_bar, memo_val)) = env.ta_memo_get(key) {
        if memo_bar == bar {
            return Ok(memo_val);
        }
    }
    let result = dispatch(name, args, span, env, key)?;
    env.ta_memo_set(key, bar, clone_value(&result));
    Ok(result)
}

fn dispatch(
    name: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    match name {
        "ao" => ao(args, span, env, key),
        "apo" => apo(args, span, env, key),
        "aroon" => aroon(args, span, env, key),
        "bb_pct" => bb_pct(args, span, env, key),
        "cmo" => cmo(args, span, env, key),
        "dev" => dev(args, span, env, key),
        "dpo" => dpo(args, span, env, key),
        "emv" => emv(args, span, env, key),
        "stochrsi" => stochrsi(args, span, env, key),
        "uo" => uo(args, span, env, key),
        "kst" => kst(args, span, env, key),
        "klinger" => klinger(args, span, env, key),
        "donchian" => donchian(args, span, env, key),
        "ichimoku" => ichimoku(args, span, env, key),
        "cmf" => cmf(args, span, env, key),
        "garman_klass" => garman_klass(args, span, env, key),
        "parkinson" => parkinson(args, span, env, key),
        "atr_normalized" => atr_normalized(args, span, env, key),
        "sma_weighted" => sma_weighted(args, span, env, key),
        "beta" => beta(args, span, env, key),
        "r_squared" => r_squared(args, span, env, key),
        "kurtosis" => kurtosis(args, span, env, key),
        "skewness" => skewness(args, span, env, key),
        "expected_value" => expected_value(args, span),
        "stoch_smooth" => stoch_smooth(args, span, env, key),
        "rsi_divergence" => rsi_divergence(args, span, env, key),
        "momentum_divergence" => momentum_divergence(args, span, env, key),
        "fractal" => fractal(args, span, env, key),
        "zigzag" => zigzag(args, span, env, key),
        "engulfing" => engulfing(args, span, env, key),
        "hammer" => hammer(args, span, env),
        "inside_bar_pattern" => inside_bar_pattern(args, span, env, key),
        "double_top_bottom" => double_top_bottom(args, span, env, key),
        "gap_detector" => gap_detector(args, span, env, key),
        "cumulative_delta" => cumulative_delta(args, span, env, key),
        "atr_stop" => atr_stop(args, span, env, key),
        "alert" => alert(args),
        "box" => box_cast(args, span),
        "adx" => adx(args, span, env),
        "fixnan" => fixnan(args, span, env, key),
        "tickerid" => tickerid(args, span),
        "macd_signal" => macd_signal(args, span),
        "trend_strength" => trend_strength(args, span),
        "risk_reward_ratio" => risk_reward_ratio(args, span),
        "liquidity_score" => liquidity_score(args, span, env, key),
        "volume_momentum" => volume_momentum(args, span, env, key),
        "momentum_filter" => momentum_filter(args, span, env, key),
        "kelly_criterion" => kelly_criterion(args, span),
        "position_sizing" => position_sizing(args, span),
        "order_flow_imbalance" => order_flow_imbalance(args, span, env, key),
        "profit_lock_level" => profit_lock_level(args, span),
        "probability_of_movement" => probability_of_movement(args, span),
        "mean_reversion_score" => mean_reversion_score(args, span, env, key),
        "fear_greed_index" => fear_greed_index(args, span),
        "gamma_levels" => gamma_levels(args, span),
        "acceleration_factor" => acceleration_factor(args, span, env, key),
        "bid_ask_imbalance" => bid_ask_imbalance(args, span),
        "breakeven_level" => breakeven_level(args, span),
        "pullback_bounce_level" => pullback_bounce_level(args, span, env, key),
        "risk_reward_asymmetry" => risk_reward_asymmetry(args, span),
        "spread_analysis" => spread_analysis(args, span, env, key),
        "trailing_exit_level" => trailing_exit_level(args, span),
        "volume_profile_high" => volume_profile_high(args, span, env, key),
        "volume_profile_low" => volume_profile_low(args, span, env, key),
        "breakout_detection" => breakout_detection(args, span),
        "divergence_detector" => divergence_detector(args, span, env, key),
        "ema_cross_signal" => ema_cross_signal(args, span, env, key),
        "strategy_score" => strategy_score(args, span),
        "trend_confirmation_score" => trend_confirmation_score(args, span),
        "volume_weighted_momentum" => volume_weighted_momentum(args, span, env, key),
        "volume_thrust" => volume_thrust(args, span, env, key),
        "comovement" => comovement(args, span, env),
        "crowd_sentiment" => crowd_sentiment(args, span, env),
        "market_condition" => market_condition(args, span, env),
        "max_loss_level" => max_loss_level(args, span, env),
        "smart_money_flow" => smart_money_flow(args, span, env),
        "voi" => voi(args, span, env),
        "volatility_regime" => volatility_regime(args, span, env),
        "advanced_breakout_detector" => advanced_breakout_detector(args, span, env, key),
        "contrarian_signal" => contrarian_signal(args, span),
        "correlation_filter" => correlation_filter(args, span),
        "drawdown_recovery_level" => drawdown_recovery_level(args, span),
        "economic_impact_score" => economic_impact_score(args, span),
        "employment_cycle_indicator" => employment_cycle_indicator(args, span, env, key),
        "gdp_growth_proxy" => gdp_growth_proxy(args, span, env, key),
        "inflation_proxy_indicator" => inflation_proxy_indicator(args, span, env, key),
        "intelligent_strategy_synthesizer" => {
            intelligent_strategy_synthesizer(args, span, env, key)
        }
        "market_structure_pivot" => market_structure_pivot(args, span, env, key),
        "market_timing_index" => market_timing_index(args, span),
        "mean_reversion_entry" => mean_reversion_entry(args, span),
        "multi_timeframe_signal" => multi_timeframe_signal(args, span),
        "optimal_entry_zone" => optimal_entry_zone(args, span),
        "position_sizing_score" => position_sizing_score(args, span),
        "regime_adaptive_signal" => regime_adaptive_signal(args, span),
        "rsi_oversold_overbought" => rsi_oversold_overbought(args, span),
        "signal_confluence" => signal_confluence(args, span),
        "volatility_regime_score" => volatility_regime_score(args, span, env, key),
        _ => Err(EvalError::at(
            span,
            format!("unknown legacy builtin `{name}`"),
        )),
    }
}

fn ao(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "ao", span)?;
    let fast = period_arg(args, 0, 5, "ao", span)?;
    let slow = period_arg(args, 1, 34, "ao", span)?;
    if fast == 0 || slow == 0 {
        return Ok(Value::Na);
    }
    let hl2 = hl2_value(env);
    let mut st = env.legacy_state(key, || LegacyState::Ao {
        fast: new_sma(),
        slow: new_sma(),
    });
    let LegacyState::Ao {
        fast: fast_state,
        slow: slow_state,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "ao", "Ao"));
    };
    let fast_v = ta::sma_step(fast_state, hl2, fast);
    let slow_v = ta::sma_step(slow_state, hl2, slow);
    Ok(subtract(&fast_v, &slow_v))
}

fn apo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 3, "apo", span)?;
    let src = ta::src_val(&args[0]);
    let fast = period_arg(args, 1, 12, "apo", span)?;
    let slow = period_arg(args, 2, 26, "apo", span)?;
    if fast == 0 || slow == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Apo {
        fast: new_smoothed(),
        slow: new_smoothed(),
    });
    let LegacyState::Apo {
        fast: fast_state,
        slow: slow_state,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "apo", "Apo"));
    };
    let fast_v = ta::smoothed_step(fast_state, src, fast, true);
    let slow_v = ta::smoothed_step(slow_state, src, slow, true);
    Ok(subtract(&fast_v, &slow_v))
}

fn aroon(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "aroon", span)?;
    let len = period_arg(args, 0, 14, "aroon", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let window = len + 1;
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::Aroon {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::Aroon { highs, lows } = &mut *st else {
        return Err(legacy_state_mismatch(span, "aroon", "Aroon"));
    };
    push_window(highs, high, window);
    push_window(lows, low, window);
    if highs.len() < window || lows.len() < window {
        return Ok(Value::Na);
    }
    if highs.iter().chain(lows.iter()).any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    // First occurrence wins on ties (strict `>`/`<` keeps the earlier index).
    let mut hh_i = 0usize;
    for (i, &v) in highs.iter().enumerate().skip(1) {
        if v > highs[hh_i] {
            hh_i = i;
        }
    }
    let mut ll_i = 0usize;
    for (i, &v) in lows.iter().enumerate().skip(1) {
        if v < lows[ll_i] {
            ll_i = i;
        }
    }
    let len_f = len as f64;
    let bars_since_hh = (window - 1 - hh_i) as f64;
    let bars_since_ll = (window - 1 - ll_i) as f64;
    let up = 100.0 * (len_f - bars_since_hh) / len_f;
    let down = 100.0 * (len_f - bars_since_ll) / len_f;
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        vec![to_value(down), to_value(up)],
    ))))
}

fn bb_pct(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "bb_pct", span)?;
    let len = period_arg(args, 0, 20, "bb_pct", span)?;
    let mult = number_arg(args, 1, 2.0, "bb_pct", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::BbPct {
        buf: VecDeque::new(),
    });
    let LegacyState::BbPct { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "bb_pct", "BbPct"));
    };
    push_window(buf, close, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let variance = buf.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / len as f64;
    let sd = variance.sqrt();
    let upper = mean + mult * sd;
    let lower = mean - mult * sd;
    if upper == lower {
        return Ok(Value::Float(50.0));
    }
    let pct = 100.0 * (close - lower) / (upper - lower);
    Ok(to_value(pct.clamp(0.0, 100.0)))
}

fn cmo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "cmo", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 14, "cmo", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let window = len + 1;
    let mut st = env.legacy_state(key, || LegacyState::Cmo {
        buf: VecDeque::new(),
    });
    let LegacyState::Cmo { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "cmo", "Cmo"));
    };
    push_window(buf, src, window);
    if buf.len() < window || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mut up = 0.0;
    let mut down = 0.0;
    for (&a, &b) in buf.iter().zip(buf.iter().skip(1)) {
        let diff = b - a;
        if diff > 0.0 {
            up += diff;
        } else {
            down += -diff;
        }
    }
    let denom = up + down;
    if denom == 0.0 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value(100.0 * (up - down) / denom))
}

fn dev(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "dev", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 20, "dev", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Dev {
        buf: VecDeque::new(),
    });
    let LegacyState::Dev { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "dev", "Dev"));
    };
    push_window(buf, src, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let mad = buf.iter().map(|v| (v - mean).abs()).sum::<f64>() / len as f64;
    Ok(to_value(mad))
}

/// `dpo(length=20)` = `close[t - length//2] - sma(close, length)`.
///
/// PYNE `_dpo_inc_update` keeps `max(length, length//2 + 1)` closes and reads
/// `window[-(length//2 + 1)]`, which is exactly `length//2` bars before the
/// current close. Strict on `na`: any `na` in the `length`-bar window → `na`.
fn dpo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "dpo", span)?;
    let len = period_arg(args, 0, 20, "dpo", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let cap = len.max(len / 2 + 1);
    let mut st = env.legacy_state(key, || LegacyState::Dpo {
        buf: VecDeque::new(),
    });
    let LegacyState::Dpo { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "dpo", "Dpo"));
    };
    push_window(buf, close, cap);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let mean = buf.iter().sum::<f64>() / len as f64;
    let displaced = buf[buf.len() - 1 - len / 2];
    Ok(to_value(displaced - mean))
}

/// `emv(length=14)` = classic ease of movement, SMA-smoothed over the last
/// `length` valid samples.
///
/// Per-bar sample (PYNE guards): `na` on the first bar, a missing/`na`
/// high/low/volume, zero volume, or a zero-height bar. Otherwise
/// `distance * (high - low) / volume` with
/// `distance = (high+low)/2 - (prevHigh+prevLow)/2`.
///
/// Divergence from PYNE: `_emv` computes
/// `(distance / boxHeight) * (high - low) / volume`, so its `boxHeight`
/// cancels and it actually returns `distance / volume`. This port keeps the
/// classic `distance * (high - low) / volume` factor the card asks for; the
/// two differ by `high - low` whenever the bar has height.
fn emv(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "emv", span)?;
    let len = period_arg(args, 0, 14, "emv", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let volume = context_value(env, "volume");
    let mut st = env.legacy_state(key, || LegacyState::Emv {
        prev_h: None,
        prev_l: None,
        window: VecDeque::new(),
    });
    let LegacyState::Emv {
        prev_h,
        prev_l,
        window,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "emv", "Emv"));
    };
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
    let mean = window.iter().sum::<f64>() / len as f64;
    Ok(to_value(mean))
}

/// `stochrsi(rsi_length=14, stoch_length=14)` = Wilder RSI, then
/// `%K = 100 * (rsi - min) / (max - min)` over the last `stoch_length` valid
/// RSI values; a flat range → `50.0`.
///
/// Divergence from PYNE: `_builtin_ta_stochrsi` returns a dict
/// `{stochrsi, signal}`, uses a simple (non-Wilder) RSI, and maps a flat
/// range to `0.0`. The card specifies a scalar, Wilder RSI and `50.0`, so
/// this port returns a bare float. An `na` close follows `ta.rsi` here: the
/// shared `rsi_step` yields `na` on the `na` bar and the next one, then the
/// RSI resumes from the current close (the valid-RSI ring is not advanced).
fn stochrsi(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "stochrsi", span)?;
    let rsi_len = period_arg(args, 0, 14, "stochrsi", span)?;
    let stoch_len = period_arg(args, 1, 14, "stochrsi", span)?;
    if rsi_len == 0 || stoch_len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::StochRsi {
        rsi: new_rsi(),
        ring: VecDeque::new(),
    });
    let LegacyState::StochRsi { rsi, ring } = &mut *st else {
        return Err(legacy_state_mismatch(span, "stochrsi", "StochRsi"));
    };
    let rsi_f = match ta::rsi_step(rsi, close, rsi_len) {
        Value::Float(f) => f,
        _ => return Ok(Value::Na),
    };
    push_window(ring, rsi_f, stoch_len);
    if ring.len() < stoch_len {
        return Ok(Value::Na);
    }
    let mut hi = f64::NEG_INFINITY;
    let mut lo = f64::INFINITY;
    for &v in ring.iter() {
        hi = hi.max(v);
        lo = lo.min(v);
    }
    let range = hi - lo;
    if range == 0.0 {
        return Ok(Value::Float(50.0));
    }
    Ok(to_value(100.0 * (rsi_f - lo) / range))
}

/// `uo(n1=7, n2=14, n3=28)` = `100 * (4*a1 + 2*a2 + a3) / 7`.
///
/// Per-bar `bp = close - min(low, prevClose)` and
/// `tr = max(high, prevClose) - min(low, prevClose)` (PYNE `_uo_avg`); each
/// `a` is the `bp`/`tr` ratio over its window. `na` until more than
/// `max(n1,n2,n3)` samples exist, because the oldest sample has no previous
/// close; a zero `tr` window → `na`.
fn uo(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "uo", span)?;
    let n1 = period_arg(args, 0, 7, "uo", span)?;
    let n2 = period_arg(args, 1, 14, "uo", span)?;
    let n3 = period_arg(args, 2, 28, "uo", span)?;
    if n1 == 0 || n2 == 0 || n3 == 0 {
        return Ok(Value::Na);
    }
    let need = n1.max(n2).max(n3);
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Uo {
        prev_close: None,
        window: VecDeque::new(),
    });
    let LegacyState::Uo { prev_close, window } = &mut *st else {
        return Err(legacy_state_mismatch(span, "uo", "Uo"));
    };
    let pair = match *prev_close {
        Some(pc) if !pc.is_nan() && !high.is_nan() && !low.is_nan() && !close.is_nan() => {
            let low_ref = low.min(pc);
            let high_ref = high.max(pc);
            (close - low_ref, high_ref - low_ref)
        }
        _ => (f64::NAN, f64::NAN),
    };
    *prev_close = Some(close);
    push_pair_window(window, pair, need);
    if window.len() < need {
        return Ok(Value::Na);
    }
    let avg = |length: usize| -> Option<f64> {
        let mut bp = 0.0;
        let mut tr = 0.0;
        for &(b, t) in window.iter().skip(window.len() - length) {
            if b.is_nan() || t.is_nan() {
                return None;
            }
            bp += b;
            tr += t;
        }
        if tr == 0.0 {
            None
        } else {
            Some(bp / tr)
        }
    };
    let (Some(a1), Some(a2), Some(a3)) = (avg(n1), avg(n2), avg(n3)) else {
        return Ok(Value::Na);
    };
    Ok(to_value(100.0 * (4.0 * a1 + 2.0 * a2 + a3) / 7.0))
}

/// `kst(l1=10, l2=15, l3=20, l4=30)` =
/// `(roc1 + 2*roc2 + 3*roc3 + 4*roc4) / 10`.
///
/// ROC follows PYNE's `_kst_inc_update`: `(close - close[t-(len-1)]) /
/// close[t-(len-1)] * 100` (lookback `len-1`, not `ta.roc`'s `len`); a zero
/// base yields `0.0`. No smoothing. `na` until `max(lengths)` closes are in
/// the window and every base is clean.
fn kst(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 4, "kst", span)?;
    let lengths = [
        period_arg(args, 0, 10, "kst", span)?,
        period_arg(args, 1, 15, "kst", span)?,
        period_arg(args, 2, 20, "kst", span)?,
        period_arg(args, 3, 30, "kst", span)?,
    ];
    if lengths.contains(&0) {
        return Ok(Value::Na);
    }
    let keep = lengths.iter().copied().max().unwrap_or(0);
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Kst {
        buf: VecDeque::new(),
    });
    let LegacyState::Kst { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "kst", "Kst"));
    };
    push_window(buf, close, keep);
    if buf.len() < keep || close.is_nan() {
        return Ok(Value::Na);
    }
    let mut rocs = [0.0f64; 4];
    for (slot, &len) in rocs.iter_mut().zip(lengths.iter()) {
        let base = buf[buf.len() - len];
        if base.is_nan() {
            return Ok(Value::Na);
        }
        *slot = if base == 0.0 {
            0.0
        } else {
            (close - base) / base * 100.0
        };
    }
    let value = (rocs[0] + 2.0 * rocs[1] + 3.0 * rocs[2] + 4.0 * rocs[3]) / 10.0;
    Ok(to_value(value))
}

/// `klinger(fast=34, slow=55)` = classic Klinger oscillator.
///
/// `hlc3 = (high+low+close)/3`, `trend = sign(hlc3 - prevHlc3)`,
/// `dm = high-low`, `cm = cm_prev + dm` while the trend is unchanged else
/// `dm_prev + dm`, and
/// `vf = volume * |2*(dm/cm - 1)| * trend * 100`; the oscillator is
/// `ema(vf, fast) - ema(vf, slow)` (SMA-seeded EMAs, like `ta.ema`).
///
/// Divergence from PYNE: `_builtin_ta_klinger` EMA-smooths the *cumulative
/// signed volume* (`cum += sign(close-prevClose)*volume`) and subtracts the
/// two EMAs of that cumulant — a different indicator that ignores high/low
/// and the CM/DM force. This port implements the classic volume-force form
/// the card asks for. A zero `dm` bar contributes `vf = 0`; a missing OHLCV
/// sample returns `na` without advancing the recurrence.
fn klinger(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "klinger", span)?;
    let fast_len = period_arg(args, 0, 34, "klinger", span)?;
    let slow_len = period_arg(args, 1, 55, "klinger", span)?;
    if fast_len == 0 || slow_len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let volume = context_value(env, "volume");
    if high.is_nan() || low.is_nan() || close.is_nan() || volume.is_nan() {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Klinger {
        prev_hlc: None,
        prev_trend: 0.0,
        prev_dm: 0.0,
        cm: 0.0,
        fast: new_smoothed(),
        slow: new_smoothed(),
    });
    let LegacyState::Klinger {
        prev_hlc,
        prev_trend,
        prev_dm,
        cm,
        fast,
        slow,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "klinger", "Klinger"));
    };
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
    // Canonical Klinger force: VF = volume * |2*(DM/CM - 1)| * trend * 100.
    let vf = if dm == 0.0 {
        0.0
    } else {
        volume * (2.0 * (dm / next_cm - 1.0)).abs() * trend * 100.0
    };
    *prev_hlc = Some(hlc);
    *prev_trend = trend;
    *prev_dm = dm;
    *cm = next_cm;
    let fast_v = ta::smoothed_step(fast, vf, fast_len, true);
    let slow_v = ta::smoothed_step(slow, vf, slow_len, true);
    Ok(subtract(&fast_v, &slow_v))
}

/// `donchian(length=20)` = Donchian channel `[mid, upper, lower]`.
///
/// `upper = highest(high, length)`, `lower = lowest(low, length)`,
/// `mid = (upper + lower) / 2`. `na` until the `length`-bar high/low windows
/// are full; `na` samples inside a full window are skipped (PYNE's sliding
/// highest/lowest do the same). An all-`na` window (or either side empty)
/// yields `na` for the whole call.
fn donchian(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "donchian", span)?;
    let len = period_arg(args, 0, 20, "donchian", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::Donchian {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::Donchian { highs, lows } = &mut *st else {
        return Err(legacy_state_mismatch(span, "donchian", "Donchian"));
    };
    push_window(highs, high, len);
    push_window(lows, low, len);
    if highs.len() < len || lows.len() < len {
        return Ok(Value::Na);
    }
    let (Some(upper), Some(lower)) = (window_max(highs, len), window_min(lows, len)) else {
        return Ok(Value::Na);
    };
    let mid = (upper + lower) * 0.5;
    Ok(number_array(&[mid, upper, lower]))
}

/// `ichimoku(fast=9, slow=26, senkou_b=52)` = Ichimoku cloud components
/// `[tenkan, kijun, senkou_a, senkou_b]`.
///
/// `tenkan`/`kijun`/`senkou_b` are `(highest(high, n) + lowest(low, n)) / 2`
/// for `n = fast` / `slow` / `senkou_b`; `senkou_a = (tenkan + kijun) / 2`.
/// Each component is `na` until its own window is full; `na` samples inside a
/// full window are skipped. The array is always returned once the periods are
/// valid, with `na` in the components that are still warming up.
fn ichimoku(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "ichimoku", span)?;
    let fast = period_arg(args, 0, 9, "ichimoku", span)?;
    let slow = period_arg(args, 1, 26, "ichimoku", span)?;
    let span_b = period_arg(args, 2, 52, "ichimoku", span)?;
    if fast == 0 || slow == 0 || span_b == 0 {
        return Ok(Value::Na);
    }
    let keep = fast.max(slow).max(span_b);
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::Ichimoku {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::Ichimoku { highs, lows } = &mut *st else {
        return Err(legacy_state_mismatch(span, "ichimoku", "Ichimoku"));
    };
    push_window(highs, high, keep);
    push_window(lows, low, keep);
    let mid = |n: usize| -> Option<f64> {
        if highs.len() < n || lows.len() < n {
            return None;
        }
        Some((window_max(highs, n)? + window_min(lows, n)?) * 0.5)
    };
    let tenkan = mid(fast);
    let kijun = mid(slow);
    let senkou_a = match (tenkan, kijun) {
        (Some(t), Some(k)) => Some((t + k) * 0.5),
        _ => None,
    };
    let senkou_b = mid(span_b);
    let mk = |v: Option<f64>| match v {
        Some(x) => to_value(x),
        None => Value::Na,
    };
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        vec![mk(tenkan), mk(kijun), mk(senkou_a), mk(senkou_b)],
    ))))
}

/// `cmf(period=20)` or `cmf(close, high, low, volume, period)` = Chaikin
/// Money Flow.
///
/// `clv = ((close - low) - (high - close)) / (high - low)` (zero range → 0),
/// `mf = clv * volume`, `CMF = sum(mf, period) / sum(volume, period)`.
/// PYNE allows partial windows: the running sums cover the available bars up
/// to `period`, so there is no warm-up `na`. A zero/negative volume sum →
/// `0.0`; an `na` high/low/close contributes `clv = 0`, an `na` volume
/// contributes `0`.
fn cmf(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    let (close, high, low, volume, period) = if args.len() == 5 {
        (
            ta::src_val(&args[0]),
            ta::src_val(&args[1]),
            ta::src_val(&args[2]),
            ta::src_val(&args[3]),
            period_arg(args, 4, 20, "cmf", span)?,
        )
    } else {
        check_arity(args, 0, 1, "cmf", span)?;
        (
            context_value(env, "close"),
            context_value(env, "high"),
            context_value(env, "low"),
            context_value(env, "volume"),
            period_arg(args, 0, 20, "cmf", span)?,
        )
    };
    if period == 0 {
        return Ok(Value::Na);
    }
    let clv = if high.is_nan() || low.is_nan() || close.is_nan() {
        0.0
    } else {
        let range = high - low;
        if range == 0.0 {
            0.0
        } else {
            ((close - low) - (high - close)) / range
        }
    };
    let vol = if volume.is_nan() { 0.0 } else { volume };
    let mut st = env.legacy_state(key, || LegacyState::Cmf {
        window: VecDeque::new(),
    });
    let LegacyState::Cmf { window } = &mut *st else {
        return Err(legacy_state_mismatch(span, "cmf", "Cmf"));
    };
    push_pair_window(window, (clv * vol, vol), period);
    let mut mf_sum = 0.0;
    let mut vol_sum = 0.0;
    for &(mf, v) in window.iter() {
        mf_sum += mf;
        vol_sum += v;
    }
    if vol_sum > 0.0 {
        Ok(to_value(mf_sum / vol_sum))
    } else {
        Ok(Value::Float(0.0))
    }
}

/// `garman_klass(period=20)` = windowed Garman-Klass volatility.
///
/// Per-bar variance sample `0.5*ln(H/L)^2 - (2ln2-1)*ln(C/O)^2`; the output
/// is `sqrt(mean(sample, period))` over the last `period` valid samples.
/// `na` until `period` valid samples; a bar with `na`/non-positive OHLC,
/// `H <= L` or `O <= 0` is skipped. A negative mean (the estimator can go
/// negative for a single bar) yields `na` through `sqrt`.
///
/// Divergence from PYNE: its handler returns the square root of the *current
/// bar's* variance with no window; this port follows the parity survey's
/// windowed estimator so it has a real warm-up.
fn garman_klass(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "garman_klass", span)?;
    let len = period_arg(args, 0, 20, "garman_klass", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let open = context_value(env, "open");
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
    let mut st = env.legacy_state(key, || LegacyState::GarmanKlass {
        window: VecDeque::new(),
    });
    let LegacyState::GarmanKlass { window } = &mut *st else {
        return Err(legacy_state_mismatch(span, "garman_klass", "GarmanKlass"));
    };
    if let Some(x) = sample {
        push_window(window, x, len);
    }
    if window.len() < len {
        return Ok(Value::Na);
    }
    let mean = window.iter().sum::<f64>() / len as f64;
    Ok(to_value(mean.sqrt()))
}

/// `parkinson(period=20)` = windowed Parkinson volatility.
///
/// Per-bar variance sample `ln(H/L)^2 / (4*ln2)`; the output is
/// `sqrt(mean(sample, period))` over the last `period` valid samples. `na`
/// until `period` valid samples; a bar with `na`/non-positive high or low, or
/// `H <= L`, is skipped.
///
/// Divergence from PYNE: its handler returns the current bar's value with no
/// window; this port follows the parity survey's `sqrt(mean(...))` estimator.
fn parkinson(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "parkinson", span)?;
    let len = period_arg(args, 0, 20, "parkinson", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let sample = if high.is_nan() || low.is_nan() || high <= low || high <= 0.0 || low <= 0.0 {
        None
    } else {
        let hl = (high / low).ln();
        Some(hl * hl / (4.0 * std::f64::consts::LN_2))
    };
    let mut st = env.legacy_state(key, || LegacyState::Parkinson {
        window: VecDeque::new(),
    });
    let LegacyState::Parkinson { window } = &mut *st else {
        return Err(legacy_state_mismatch(span, "parkinson", "Parkinson"));
    };
    if let Some(x) = sample {
        push_window(window, x, len);
    }
    if window.len() < len {
        return Ok(Value::Na);
    }
    let mean = window.iter().sum::<f64>() / len as f64;
    Ok(to_value(mean.sqrt()))
}

/// `atr_normalized(period=14)` = `100 * ta.atr(period) / close`.
///
/// Reuses the engine's Wilder ATR kernel (`TaState::Smoothed` with
/// `ema_like = false`, SMA-seeded), so the warm-up matches `ta.atr`. The ATR
/// step always runs (even on an `na` bar) to keep the seed aligned; an `na`
/// or zero close, or an unseeded ATR, yields `na`.
fn atr_normalized(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "atr_normalized", span)?;
    let len = period_arg(args, 0, 14, "atr_normalized", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let tr = bar_tr(env);
    let mut st = env.legacy_state(key, || LegacyState::AtrNormalized {
        atr: new_smoothed(),
    });
    let LegacyState::AtrNormalized { atr } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "atr_normalized",
            "AtrNormalized",
        ));
    };
    let atr_v = ta::smoothed_step(atr, tr, len, false);
    if close.is_nan() || close == 0.0 {
        return Ok(Value::Na);
    }
    match atr_v {
        Value::Float(f) => Ok(to_value(100.0 * f / close)),
        _ => Ok(Value::Na),
    }
}

/// `sma_weighted(source, period=20, weight="linear")` = weighted moving
/// average with selectable weights.
///
/// Weights are assigned oldest → newest: `linear` `1..n` (identical to
/// `ta.wma`), `quadratic` `(i+1)^2`, `sqrt` `(i+1)^0.5`. Any other weight
/// string falls back to `linear` (PYNE does the same). Strict on `na`: the
/// window must be full and clean.
fn sma_weighted(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 1, 3, "sma_weighted", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 20, "sma_weighted", span)?;
    let weight = string_arg(args, 2, "linear", "sma_weighted", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::SmaWeighted {
        buf: VecDeque::new(),
    });
    let LegacyState::SmaWeighted { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "sma_weighted", "SmaWeighted"));
    };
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
    Ok(to_value(total / wsum))
}

/// `beta(series1, series2, length=20)` = `cov(s1, s2) / var(s2)`.
///
/// Population moments over the last `length` calendar samples; strict on
/// `na` (short window or any `na` → `na`). `var(s2) == 0` → `0.0`.
fn beta(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 2, 3, "beta", span)?;
    let a = ta::src_val(&args[0]);
    let b = ta::src_val(&args[1]);
    let len = period_arg(args, 2, 20, "beta", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Beta {
        a: VecDeque::new(),
        b: VecDeque::new(),
    });
    let LegacyState::Beta { a: wa, b: wb } = &mut *st else {
        return Err(legacy_state_mismatch(span, "beta", "Beta"));
    };
    push_window(wa, a, len);
    push_window(wb, b, len);
    if wa.len() < len || wb.len() < len || wa.iter().chain(wb.iter()).any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let (mean_a, mean_b) = (mean(wa), mean(wb));
    let cov = wa
        .iter()
        .zip(wb.iter())
        .map(|(&x, &y)| (x - mean_a) * (y - mean_b))
        .sum::<f64>()
        / len as f64;
    let var_b = wb.iter().map(|&y| (y - mean_b) * (y - mean_b)).sum::<f64>() / len as f64;
    if var_b == 0.0 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value(cov / var_b))
}

/// `r_squared(series1, series2, length=20)` = `corr(s1, s2)^2` clipped to
/// `[0, 1]`.
///
/// Population moments over the last `length` calendar samples; strict on
/// `na`. `var(s1) == 0` or `var(s2) == 0` → `0.0`.
fn r_squared(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 2, 3, "r_squared", span)?;
    let a = ta::src_val(&args[0]);
    let b = ta::src_val(&args[1]);
    let len = period_arg(args, 2, 20, "r_squared", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::RSquared {
        a: VecDeque::new(),
        b: VecDeque::new(),
    });
    let LegacyState::RSquared { a: wa, b: wb } = &mut *st else {
        return Err(legacy_state_mismatch(span, "r_squared", "RSquared"));
    };
    push_window(wa, a, len);
    push_window(wb, b, len);
    if wa.len() < len || wb.len() < len || wa.iter().chain(wb.iter()).any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let (mean_a, mean_b) = (mean(wa), mean(wb));
    let cov = wa
        .iter()
        .zip(wb.iter())
        .map(|(&x, &y)| (x - mean_a) * (y - mean_b))
        .sum::<f64>()
        / len as f64;
    let var_a = wa.iter().map(|&x| (x - mean_a) * (x - mean_a)).sum::<f64>() / len as f64;
    let var_b = wb.iter().map(|&y| (y - mean_b) * (y - mean_b)).sum::<f64>() / len as f64;
    if var_a == 0.0 || var_b == 0.0 {
        return Ok(Value::Float(0.0));
    }
    let corr = cov / (var_a * var_b).sqrt();
    Ok(to_value((corr * corr).clamp(0.0, 1.0)))
}

/// `kurtosis(source, period=20)` = population excess kurtosis.
///
/// `E[(x - mean)^4] / stdev^4 - 3` over the last `period` samples; strict on
/// `na`; zero stdev → `0.0`.
fn kurtosis(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "kurtosis", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 20, "kurtosis", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Kurtosis {
        buf: VecDeque::new(),
    });
    let LegacyState::Kurtosis { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "kurtosis", "Kurtosis"));
    };
    push_window(buf, src, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let m = mean(buf);
    let var = buf.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / len as f64;
    let sd = var.sqrt();
    if sd == 0.0 {
        return Ok(Value::Float(0.0));
    }
    let fourth = buf.iter().map(|&v| (v - m).powi(4)).sum::<f64>() / len as f64;
    Ok(to_value(fourth / sd.powi(4) - 3.0))
}

/// `skewness(source, period=20)` = population skewness.
///
/// `E[(x - mean)^3] / stdev^3` over the last `period` samples; strict on
/// `na`; zero stdev → `0.0`.
fn skewness(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 2, "skewness", span)?;
    let src = ta::src_val(&args[0]);
    let len = period_arg(args, 1, 20, "skewness", span)?;
    if len == 0 {
        return Ok(Value::Na);
    }
    let mut st = env.legacy_state(key, || LegacyState::Skewness {
        buf: VecDeque::new(),
    });
    let LegacyState::Skewness { buf } = &mut *st else {
        return Err(legacy_state_mismatch(span, "skewness", "Skewness"));
    };
    push_window(buf, src, len);
    if buf.len() < len || buf.iter().any(|v| v.is_nan()) {
        return Ok(Value::Na);
    }
    let m = mean(buf);
    let var = buf.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / len as f64;
    let sd = var.sqrt();
    if sd == 0.0 {
        return Ok(Value::Float(0.0));
    }
    let third = buf.iter().map(|&v| (v - m).powi(3)).sum::<f64>() / len as f64;
    Ok(to_value(third / sd.powi(3)))
}

/// `expected_value(returns, probabilities)` = `sum(r_i * p_i) / sum(p_i)`.
///
/// Both arguments are arrays (a scalar is treated as a one-element array,
/// PYNE-style). Non-numeric/`na` entries count as `0.0`; a zero probability
/// sum yields `0.0`; mismatched lengths are a spanned error.
fn expected_value(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 2, 2, "expected_value", span)?;
    let returns = numeric_vec(&args[0]);
    let probs = numeric_vec(&args[1]);
    if returns.len() != probs.len() {
        return Err(EvalError::at(
            span,
            format!(
                "`expected_value` returns and probabilities must have the same length ({} vs {})",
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

// ─────────────────────── batch 4: patterns / divergence ───────────────────────

/// `stoch_smooth(period=14, smooth_k=3, smooth_d=3)` = Lane's slow stochastic
/// `[%K, %D]`.
///
/// Raw `%K = 100 * (close - lowest(low, period)) / (highest(high, period) -
/// lowest(low, period))`; `%K = SMA(raw, smooth_k)`; `%D = SMA(%K, smooth_d)`.
/// A flat high/low window (`highest == lowest`) yields raw `%K = 50.0`.
///
/// Returns `na` until the `period`-bar high/low window is full, then a
/// two-element array whose components are `na` while their SMA legs warm up.
/// An `na` close returns `na` without advancing the SMA legs.
/// This is the documented slow stochastic; PYNE's `EMA(EMA(...))` is wrong.
fn stoch_smooth(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "stoch_smooth", span)?;
    let period = period_arg(args, 0, 14, "stoch_smooth", span)?;
    let smooth_k = period_arg(args, 1, 3, "stoch_smooth", span)?;
    let smooth_d = period_arg(args, 2, 3, "stoch_smooth", span)?;
    if period == 0 || smooth_k == 0 || smooth_d == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::StochSmooth {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
        k: new_sma(),
        d: new_sma(),
    });
    let LegacyState::StochSmooth { highs, lows, k, d } = &mut *st else {
        return Err(legacy_state_mismatch(span, "stoch_smooth", "StochSmooth"));
    };
    push_window(highs, high, period);
    push_window(lows, low, period);
    if highs.len() < period || lows.len() < period {
        return Ok(Value::Na);
    }
    let (Some(hh), Some(ll)) = (window_max(highs, period), window_min(lows, period)) else {
        return Ok(Value::Na);
    };
    if close.is_nan() {
        return Ok(Value::Na);
    }
    let raw = if hh == ll {
        50.0
    } else {
        100.0 * (close - ll) / (hh - ll)
    };
    let k_v = ta::sma_step(k, raw, smooth_k);
    let d_v = match &k_v {
        Value::Float(f) => ta::sma_step(d, *f, smooth_d),
        _ => Value::Na,
    };
    Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        vec![k_v, d_v],
    ))))
}

/// `rsi_divergence(source=close, rsi_length=14, pivot_length=5)` = regular
/// price/RSI divergence on confirmed pivots.
///
/// A pivot is the centre of a symmetric `2*pivot_length + 1` window that is
/// strictly the highest high (pivot high) or lowest low (pivot low). Bearish
/// (`-1`): the new pivot high is above the previous pivot high while RSI is
/// below its previous pivot-high value. Bullish (`1`): the new pivot low is
/// below the previous pivot low while RSI is above its previous pivot-low
/// value. Returns `na` until the pivot ring is full, then `-1`/`0`/`1`.
fn rsi_divergence(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "rsi_divergence", span)?;
    let src = match args.first() {
        Some(v) => ta::src_val(v),
        None => context_value(env, "close"),
    };
    let rsi_len = period_arg(args, 1, 14, "rsi_divergence", span)?;
    let pivot = period_arg(args, 2, 5, "rsi_divergence", span)?;
    if rsi_len == 0 || pivot == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let need = 2 * pivot + 1;
    let mut st = env.legacy_state(key, || LegacyState::RsiDivergence {
        rsi: new_rsi(),
        track: PivotTrack::default(),
    });
    let LegacyState::RsiDivergence { rsi, track } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "rsi_divergence",
            "RsiDivergence",
        ));
    };
    let osc = match ta::rsi_step(rsi, src, rsi_len) {
        Value::Float(f) => f,
        _ => f64::NAN,
    };
    push_triple(&mut track.ring, (high, low, osc), need);
    if track.ring.len() < need {
        return Ok(Value::Na);
    }
    let Some((center, is_high, is_low)) = pivot_center(&track.ring, pivot) else {
        return Ok(Value::Na);
    };
    let (ch, cl, co) = track.ring[center];
    Ok(Value::Float(pivot_divergence_signal(
        track, ch, cl, co, is_high, is_low,
    )))
}

/// `momentum_divergence(source=close, momentum_length=10, pivot_length=5)` =
/// the same pivot engine as [`rsi_divergence`] on `ta.mom`
/// (`osc = source - source[momentum_length]`).
fn momentum_divergence(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 3, "momentum_divergence", span)?;
    let src = match args.first() {
        Some(v) => ta::src_val(v),
        None => context_value(env, "close"),
    };
    let mom_len = period_arg(args, 1, 10, "momentum_divergence", span)?;
    let pivot = period_arg(args, 2, 5, "momentum_divergence", span)?;
    if mom_len == 0 || pivot == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let need = 2 * pivot + 1;
    let mut st = env.legacy_state(key, || LegacyState::MomentumDivergence {
        src_ring: VecDeque::new(),
        track: PivotTrack::default(),
    });
    let LegacyState::MomentumDivergence { src_ring, track } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "momentum_divergence",
            "MomentumDivergence",
        ));
    };
    push_window(src_ring, src, mom_len + 1);
    let osc = if src_ring.len() > mom_len {
        let base = src_ring[src_ring.len() - 1 - mom_len];
        if base.is_nan() || src.is_nan() {
            f64::NAN
        } else {
            src - base
        }
    } else {
        f64::NAN
    };
    push_triple(&mut track.ring, (high, low, osc), need);
    if track.ring.len() < need {
        return Ok(Value::Na);
    }
    let Some((center, is_high, is_low)) = pivot_center(&track.ring, pivot) else {
        return Ok(Value::Na);
    };
    let (ch, cl, co) = track.ring[center];
    Ok(Value::Float(pivot_divergence_signal(
        track, ch, cl, co, is_high, is_low,
    )))
}

/// Shared regular-divergence comparison for the two detectors. Updates the
/// last confirmed pivots and returns `-1` (bearish), `1` (bullish) or `0`.
fn pivot_divergence_signal(
    track: &mut PivotTrack,
    ch: f64,
    cl: f64,
    co: f64,
    is_high: bool,
    is_low: bool,
) -> f64 {
    let mut signal = 0.0;
    if is_high && !co.is_nan() {
        if let Some((ph, po)) = track.last_high {
            if ch > ph && co < po {
                signal = -1.0;
            }
        }
        track.last_high = Some((ch, co));
    }
    if is_low && !co.is_nan() {
        if let Some((pl, po)) = track.last_low {
            if cl < pl && co > po {
                signal = 1.0;
            }
        }
        track.last_low = Some((cl, co));
    }
    signal
}

/// `fractal(period=2)` = Bill Williams fractal flags `[up, down]`.
///
/// `up = 1.0` when the bar `period` bars ago was strictly the highest high of
/// its `2*period + 1` window; `down = 1.0` when it was strictly the lowest
/// low. Returns `na` until the window is full, then a two-element `0`/`1`
/// array (a bar may be neither or, rarely, both).
fn fractal(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "fractal", span)?;
    let period = period_arg(args, 0, 2, "fractal", span)?;
    if period == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let need = 2 * period + 1;
    let mut st = env.legacy_state(key, || LegacyState::Fractal {
        track: PivotTrack::default(),
    });
    let LegacyState::Fractal { track } = &mut *st else {
        return Err(legacy_state_mismatch(span, "fractal", "Fractal"));
    };
    push_triple(&mut track.ring, (high, low, 0.0), need);
    if track.ring.len() < need {
        return Ok(Value::Na);
    }
    let Some((_, is_high, is_low)) = pivot_center(&track.ring, period) else {
        return Ok(Value::Na);
    };
    Ok(number_array(&[
        if is_high { 1.0 } else { 0.0 },
        if is_low { 1.0 } else { 0.0 },
    ]))
}

/// `zigzag(deviation=5.0)` = percentage-deviation zigzag on `close`.
///
/// The line starts in an up leg at the first close. In an up leg it tracks the
/// running high and reverses when close falls `deviation` percent below that
/// high; in a down leg it tracks the running low and reverses when close rises
/// `deviation` percent above it. The value is the last confirmed swing price
/// (a staircase), `na` until the first reversal. A non-positive or non-finite
/// deviation is a spanned error.
fn zigzag(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "zigzag", span)?;
    let deviation = number_arg(args, 0, 5.0, "zigzag", span)?;
    if !deviation.is_finite() || deviation <= 0.0 {
        return Err(EvalError::at(
            span,
            "`zigzag` deviation must be a positive number".to_string(),
        ));
    }
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Zigzag {
        dir: 0,
        extreme: f64::NAN,
        last: f64::NAN,
    });
    let LegacyState::Zigzag { dir, extreme, last } = &mut *st else {
        return Err(legacy_state_mismatch(span, "zigzag", "Zigzag"));
    };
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
    Ok(to_value(*last))
}

/// `engulfing()` = bullish (`1`) / bearish (`-1`) engulfing, else `0`.
///
/// Bullish: the previous bar is bearish, the current bar is bullish, and the
/// current body covers the previous body (`open <= prev_close` and
/// `close >= prev_open`). Bearish mirrors it. `na` on the first bar or on an
/// `na` open/close; the previous bar is only updated from finite values.
fn engulfing(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 0, "engulfing", span)?;
    let open = context_value(env, "open");
    let close = context_value(env, "close");
    let mut st = env.legacy_state(key, || LegacyState::Engulfing {
        prev_open: None,
        prev_close: None,
    });
    let LegacyState::Engulfing {
        prev_open,
        prev_close,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "engulfing", "Engulfing"));
    };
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
    Ok(to_value(result))
}

/// `hammer()` = shape-only hammer `1.0` / `0.0`.
///
/// A hammer has a real body (`0 < body <= 0.34 * range`), a lower shadow at
/// least twice the body, and an upper shadow no larger than
/// `max(body, 0.1 * range)`. Trend context is deliberately ignored (that is
/// what distinguishes a hammer from a hanging man). `na` on an `na` OHLC bar.
fn hammer(args: &[Value], span: Span, env: &Env) -> Result<Value, EvalError> {
    check_arity(args, 0, 0, "hammer", span)?;
    let open = context_value(env, "open");
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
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
    let is_hammer = lower >= 2.0 * body && upper <= body.max(0.1 * range) && body <= 0.34 * range;
    Ok(Value::Float(if is_hammer { 1.0 } else { 0.0 }))
}

/// `inside_bar_pattern()` = inside bar `1.0` / `0.0`.
///
/// Inside bar: `high < prev_high && low > prev_low`. `na` on the first bar or
/// an `na` high/low; the previous bar is only updated from finite values.
fn inside_bar_pattern(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 0, "inside_bar_pattern", span)?;
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::InsideBar {
        prev_high: None,
        prev_low: None,
    });
    let LegacyState::InsideBar {
        prev_high,
        prev_low,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "inside_bar_pattern",
            "InsideBar",
        ));
    };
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
    Ok(to_value(result))
}

/// `double_top_bottom(tolerance=0.02, pivot_length=3)` = double top (`-1`) /
/// double bottom (`1`) / none (`0`).
///
/// Uses the same confirmed-pivot engine as the divergence detectors. A double
/// top is two consecutive pivot highs within `tolerance * |price|` of each
/// other; a double bottom is the mirror on pivot lows. Returns `na` until the
/// pivot ring is full, then `-1`/`0`/`1`.
fn double_top_bottom(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "double_top_bottom", span)?;
    let tolerance = number_arg(args, 0, 0.02, "double_top_bottom", span)?;
    let pivot = period_arg(args, 1, 3, "double_top_bottom", span)?;
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(EvalError::at(
            span,
            "`double_top_bottom` tolerance must be a non-negative number".to_string(),
        ));
    }
    if pivot == 0 {
        return Ok(Value::Na);
    }
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let need = 2 * pivot + 1;
    let mut st = env.legacy_state(key, || LegacyState::DoubleTopBottom {
        track: PivotTrack::default(),
    });
    let LegacyState::DoubleTopBottom { track } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "double_top_bottom",
            "DoubleTopBottom",
        ));
    };
    push_triple(&mut track.ring, (high, low, 0.0), need);
    if track.ring.len() < need {
        return Ok(Value::Na);
    }
    let Some((center, is_high, is_low)) = pivot_center(&track.ring, pivot) else {
        return Ok(Value::Na);
    };
    let (ch, cl, _) = track.ring[center];
    let mut signal = 0.0;
    if is_high {
        if let Some((ph, _)) = track.last_high {
            if (ch - ph).abs() <= tolerance * ch.abs() {
                signal = -1.0;
            }
        }
        track.last_high = Some((ch, 0.0));
    }
    if is_low {
        if let Some((pl, _)) = track.last_low {
            if (cl - pl).abs() <= tolerance * cl.abs() {
                signal = 1.0;
            }
        }
        track.last_low = Some((cl, 0.0));
    }
    Ok(Value::Float(signal))
}

/// `gap_detector()` = gap up `1` / gap down `-1` / none `0`.
///
/// Gap up: `low > prev_high`; gap down: `high < prev_low`. `na` on the first
/// bar or an `na` high/low; the previous bar is only updated from finite
/// values.
fn gap_detector(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 0, "gap_detector", span)?;
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let mut st = env.legacy_state(key, || LegacyState::GapDetector {
        prev_high: None,
        prev_low: None,
    });
    let LegacyState::GapDetector {
        prev_high,
        prev_low,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(span, "gap_detector", "GapDetector"));
    };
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
    Ok(to_value(result))
}

/// `cumulative_delta()` = running signed volume.
///
/// Per bar: `+volume` when `close > (high + low) / 2`, `-volume` when
/// `close < mid`, `0` when equal. This is the OHLCV proxy from the parity
/// survey; true order-flow delta needs bid/ask or tick data. An `na` OHLCV bar
/// returns `na` without changing the running sum.
fn cumulative_delta(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 0, 0, "cumulative_delta", span)?;
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    let close = context_value(env, "close");
    let volume = context_value(env, "volume");
    let mut st = env.legacy_state(key, || LegacyState::CumulativeDelta { cum: 0.0 });
    let LegacyState::CumulativeDelta { cum } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "cumulative_delta",
            "CumulativeDelta",
        ));
    };
    if high.is_nan() || low.is_nan() || close.is_nan() || volume.is_nan() {
        return Ok(Value::Na);
    }
    let mid = (high + low) * 0.5;
    if close > mid {
        *cum += volume;
    } else if close < mid {
        *cum -= volume;
    }
    Ok(Value::Float(*cum))
}

/// `atr_stop(multiplier=2.0, period=14)` = `[long_stop, short_stop]`.
///
/// `long_stop = close - multiplier * ta.atr(period)` and
/// `short_stop = close + multiplier * ta.atr(period)`. Reuses the engine's
/// Wilder ATR kernel, so the warm-up matches `ta.atr`; `na` until ATR seeds,
/// or on an `na` close. A non-finite multiplier is a spanned error.
fn atr_stop(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "atr_stop", span)?;
    let multiplier = number_arg(args, 0, 2.0, "atr_stop", span)?;
    let period = period_arg(args, 1, 14, "atr_stop", span)?;
    if !multiplier.is_finite() {
        return Err(EvalError::at(
            span,
            "`atr_stop` multiplier must be a finite number".to_string(),
        ));
    }
    if period == 0 {
        return Ok(Value::Na);
    }
    let close = context_value(env, "close");
    let tr = bar_tr(env);
    let mut st = env.legacy_state(key, || LegacyState::AtrStop {
        atr: new_smoothed(),
    });
    let LegacyState::AtrStop { atr } = &mut *st else {
        return Err(legacy_state_mismatch(span, "atr_stop", "AtrStop"));
    };
    let atr_v = ta::smoothed_step(atr, tr, period, false);
    match atr_v {
        Value::Float(f) if !close.is_nan() => Ok(number_array(&[
            close - multiplier * f,
            close + multiplier * f,
        ])),
        _ => Ok(Value::Na),
    }
}

// ─────────────────────── batch 5: bare extensions ───────────────────────

/// `alert(message, freq?)` — Pine's void alert call.
///
/// PYNE's `_builtin_alert` emits a host alert; this engine has no alert
/// runtime (the same model as `alertcondition`, which records into the run
/// instead of firing). The value is Pine's void `na`; host-side emission is
/// outside the legacy layer. Zero-argument `alert()` is a soft no-op in PYNE
/// and is accepted here too.
fn alert(_args: &[Value]) -> Result<Value, EvalError> {
    Ok(Value::Na)
}

/// `box(x)` — bare drawing-type cast.
///
/// PYNE's `_handle_type_cast` returns `args[0]` (or `None`); `box(na)` is the
/// identity cast used by typed scripts, not a constructor. `box.new` and the
/// other members still resolve through the `box` namespace because only the
/// bare-call callee path consults [`builtin_tag`].
fn box_cast(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 0, 1, "box", span)?;
    Ok(args.first().cloned().unwrap_or(Value::Na))
}

/// `adx(length)` / `adx(diLength, adxSmoothing)` / `adx(high, low, close,
/// length)` — bare ADX.
///
/// Delegates to the engine's `ta.adx`, which is the same PYNE `_adx` port
/// (Wilder RMA on TR/+DM/-DM, then an RMA on DX). The span-keyed memo is
/// shared, so a site still advances once per bar.
fn adx(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("adx", args, span, env)
}

/// `fixnan(x)` — replace `na` with the last non-`na` value at this call site.
///
/// PYNE parity: there is no zero seed; a site that starts `na` stays `na`
/// until the first real sample. Ints/bools/strings are carried verbatim.
fn fixnan(args: &[Value], span: Span, env: &mut Env, key: SiteKey) -> Result<Value, EvalError> {
    check_arity(args, 1, 1, "fixnan", span)?;
    let raw = match &args[0] {
        Value::Series(s) => s.current_value(),
        other => other.clone(),
    };
    let mut st = env.legacy_state(key, || LegacyState::FixNan { last: None });
    let LegacyState::FixNan { last } = &mut *st else {
        return Err(legacy_state_mismatch(span, "fixnan", "FixNan"));
    };
    match raw {
        Value::Na => Ok(last.clone().unwrap_or(Value::Na)),
        Value::Float(f) if f.is_nan() => Ok(last.clone().unwrap_or(Value::Na)),
        other => {
            *last = Some(other.clone());
            Ok(other)
        }
    }
}

/// `tickerid(prefix, ticker?)` — v3/v4 `prefix:ticker` constructor.
///
/// PYNE parity (`tickerid_v4`): `tickerid("NASDAQ", "AAPL")` →
/// `"NASDAQ:AAPL"`; a one-argument call is the full ticker; `na`/empty →
/// `""`. Components are `str()`-coerced and stripped.
fn tickerid(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 0, 2, "tickerid", span)?;
    let prefix = args.first().map(scalar_text).unwrap_or_default();
    let ticker = args.get(1).map(scalar_text).unwrap_or_default();
    let prefix = prefix.trim();
    let ticker = ticker.trim();
    let out = if !prefix.is_empty() && !ticker.is_empty() {
        format!("{prefix}:{ticker}")
    } else if !ticker.is_empty() {
        ticker.to_string()
    } else {
        prefix.to_string()
    };
    Ok(Value::Str(std::rc::Rc::from(out)))
}

/// **PYNE-parity heuristic** — `macd_signal(macd_line, signal_line)`.
///
/// PYNE `_builtin_ta_macd_signal`: `float(macd) - float(signal)`; either side
/// `na` → `na`.
fn macd_signal(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 2, 2, "macd_signal", span)?;
    let macd = ta::src_val(&args[0]);
    let signal = ta::src_val(&args[1]);
    if macd.is_nan() || signal.is_nan() {
        return Ok(Value::Na);
    }
    Ok(to_value(macd - signal))
}

/// **PYNE-parity heuristic** — `trend_strength(adx, rsi, period)`.
///
/// PYNE `_builtin_ta_trend_strength` ignores the first argument (the period)
/// and mixes `clamp(adx, 0, 100) * 0.6` with
/// `|rsi - 50| / 50 * 40`, clamped to `[0, 100]`. Non-numeric defaults:
/// ADX 20, RSI 50.
fn trend_strength(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "trend_strength", span)?;
    let adx = num_or(&args[1], 20.0).clamp(0.0, 100.0);
    let rsi = num_or(&args[2], 50.0);
    let rsi_extremeness = (rsi - 50.0).abs() / 50.0;
    let strength = adx * 0.6 + rsi_extremeness * 40.0;
    Ok(to_value(strength.clamp(0.0, 100.0)))
}

/// **PYNE-parity heuristic** — `risk_reward_ratio(entry, stop, target)`.
///
/// PYNE `_builtin_ta_risk_reward_ratio`: `(target - entry) / (entry - stop)`;
/// `|risk| < 1e-10` → `na`; non-numeric defaults 0.
fn risk_reward_ratio(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "risk_reward_ratio", span)?;
    let entry = num_or(&args[0], 0.0);
    let stop = num_or(&args[1], 0.0);
    let target = num_or(&args[2], 0.0);
    let risk = entry - stop;
    if risk.abs() < 1e-10 {
        return Ok(Value::Na);
    }
    Ok(to_value((target - entry) / risk))
}

/// **PYNE-parity heuristic** — `liquidity_score(volume, volatility, spread,
/// period)`.
///
/// PYNE `_builtin_ta_liquidity_score` / `_liquidity_score_inc_update`: last-N
/// averages divide by `period` even when samples are missing; 0.4/0.3/0.3 mix
/// of `min(100, vol_avg/100)`, `max(0, 100 - vola_avg*50)` and
/// `max(0, 100 - spread_avg*100)`, clamped `[0, 100]`. `period <= 0` or a
/// short window → `50.0`.
fn liquidity_score(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "liquidity_score", span)?;
    let period = period_arg(args, 3, 0, "liquidity_score", span)?;
    if period == 0 {
        return Ok(Value::Float(50.0));
    }
    let volume = ta::src_val(&args[0]);
    let volatility = ta::src_val(&args[1]);
    let spread = ta::src_val(&args[2]);
    let mut st = env.legacy_state(key, || LegacyState::LiquidityScore {
        volume: VecDeque::new(),
        volatility: VecDeque::new(),
        spread: VecDeque::new(),
    });
    let LegacyState::LiquidityScore {
        volume: vol_window,
        volatility: vola_window,
        spread: spread_window,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "liquidity_score",
            "LiquidityScore",
        ));
    };
    push_window(vol_window, volume, period);
    push_window(vola_window, volatility, period);
    push_window(spread_window, spread, period);
    if vol_window.len() < period || vola_window.len() < period || spread_window.len() < period {
        return Ok(Value::Float(50.0));
    }
    let vol_avg = sum_valid(vol_window) / period as f64;
    let vol_score = (vol_avg / 100.0).min(100.0);
    let vola_avg = sum_valid(vola_window) / period as f64;
    let volatility_score = (100.0 - vola_avg * 50.0).max(0.0);
    let spread_avg = sum_valid(spread_window) / period as f64;
    let spread_score = (100.0 - spread_avg * 100.0).max(0.0);
    let liquidity = vol_score * 0.4 + volatility_score * 0.3 + spread_score * 0.3;
    Ok(to_value(liquidity.clamp(0.0, 100.0)))
}

/// **PYNE-parity heuristic** — `volume_momentum(volume, period)`.
///
/// PYNE `_builtin_ta_volume_momentum` / `_volume_momentum_inc_update`: ROC of
/// the period-SMA of numeric volume, last N vs the previous N (shifted by
/// one); `period <= 0`, a short window or a zero old SMA → `0.0`; result
/// clipped to `[-100, 100]`.
fn volume_momentum(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 2, 2, "volume_momentum", span)?;
    let period = period_arg(args, 1, 0, "volume_momentum", span)?;
    if period == 0 {
        return Ok(Value::Float(0.0));
    }
    let volume = ta::src_val(&args[0]);
    let mut st = env.legacy_state(key, || LegacyState::VolumeMomentum {
        window: VecDeque::new(),
    });
    let LegacyState::VolumeMomentum { window } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "volume_momentum",
            "VolumeMomentum",
        ));
    };
    if !volume.is_nan() {
        push_window(window, volume, period + 1);
    }
    if window.len() < period + 1 {
        return Ok(Value::Float(0.0));
    }
    let vols: Vec<f64> = window.iter().copied().collect();
    // Window is `period + 1` long: PYNE's `old` is `v[-period-1:-1]` (first
    // `period`) and `new` is `v[-period:]` (last `period`, i.e. `vols[1..]`).
    let old_vol = vols[..period].iter().sum::<f64>() / period as f64;
    let new_vol = vols[1..].iter().sum::<f64>() / period as f64;
    if old_vol == 0.0 {
        return Ok(Value::Float(0.0));
    }
    let momentum = ((new_vol - old_vol) / old_vol) * 100.0;
    Ok(to_value(momentum.clamp(-100.0, 100.0)))
}

/// **PYNE-parity heuristic** — `momentum_filter(momentum, volume, period)`.
///
/// PYNE `_builtin_ta_momentum_filter` / `_momentum_filter_inc_update`: the
/// last-N volume-weighted mean. `vol_sum` includes every numeric volume; the
/// numerator only pairs numeric momentum with numeric volume. A short window,
/// no paired sample or a zero `vol_sum` → `0.0`.
fn momentum_filter(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "momentum_filter", span)?;
    let period = period_arg(args, 2, 0, "momentum_filter", span)?;
    if period == 0 {
        return Ok(Value::Float(0.0));
    }
    let momentum = ta::src_val(&args[0]);
    let volume = ta::src_val(&args[1]);
    let mut st = env.legacy_state(key, || LegacyState::MomentumFilter {
        momentum: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::MomentumFilter {
        momentum: mom_window,
        volume: vol_window,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "momentum_filter",
            "MomentumFilter",
        ));
    };
    push_window(mom_window, momentum, period);
    push_window(vol_window, volume, period);
    if mom_window.len() < period || vol_window.len() < period {
        return Ok(Value::Float(0.0));
    }
    let vol_sum = sum_valid(vol_window);
    let mut weighted = 0.0;
    let mut paired = 0usize;
    for (m, v) in mom_window.iter().zip(vol_window.iter()) {
        if !m.is_nan() && !v.is_nan() {
            weighted += m * v;
            paired += 1;
        }
    }
    if paired == 0 || vol_sum == 0.0 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value(weighted / vol_sum))
}

/// **PYNE-parity heuristic** — `kelly_criterion(win_rate, avg_win, avg_loss)`.
///
/// PYNE `_builtin_ta_kelly_criterion`: `win_rate` clamped to `[0, 1]`;
/// `|avg_win| < 1e-10` → `0.0`; else `(w*avg_win - (1-w)*avg_loss) /
/// avg_win`, floored at 0. Non-numeric defaults: 0.5 / 1 / 1.
fn kelly_criterion(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "kelly_criterion", span)?;
    let win_rate = num_or(&args[0], 0.5).clamp(0.0, 1.0);
    let avg_win = num_or(&args[1], 1.0);
    let avg_loss = num_or(&args[2], 1.0);
    if avg_win.abs() < 1e-10 {
        return Ok(Value::Float(0.0));
    }
    let kelly = (win_rate * avg_win - (1.0 - win_rate) * avg_loss) / avg_win;
    Ok(to_value(kelly.max(0.0)))
}

/// **PYNE-parity heuristic** — `position_sizing(account, risk_pct, entry,
/// stop)`.
///
/// PYNE `_builtin_ta_position_sizing`: `account * (risk_pct / 100) /
/// |entry - stop|`, floored at 0; `|entry - stop| < 1e-10` → `0.0`.
/// Non-numeric defaults: 10000 / 0.01 / 100 / 95.
fn position_sizing(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "position_sizing", span)?;
    let account = num_or(&args[0], 10000.0);
    let risk_pct = num_or(&args[1], 0.01);
    let entry = num_or(&args[2], 100.0);
    let stop = num_or(&args[3], 95.0);
    let risk_amount = account * (risk_pct / 100.0);
    let stop_distance = entry - stop;
    if stop_distance.abs() < 1e-10 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value((risk_amount / stop_distance.abs()).max(0.0)))
}

/// **PYNE-parity heuristic** — `order_flow_imbalance(high, low, close,
/// volume, period)`.
///
/// PYNE `_builtin_ta_order_flow_imbalance` / `_order_flow_imbalance_inc_update`:
/// over the last `period` bars, a close above the high/low midpoint counts
/// the bar's volume as buy, otherwise sell; `(buy - sell) / total`, or `0.0`
/// when the window is short, `period <= 0`, or total volume is 0. Missing
/// samples coerce to 0 (PYNE's non-numeric guard).
fn order_flow_imbalance(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "order_flow_imbalance", span)?;
    let period = period_arg(args, 4, 0, "order_flow_imbalance", span)?;
    if period == 0 {
        return Ok(Value::Float(0.0));
    }
    let high = ta::src_val(&args[0]);
    let low = ta::src_val(&args[1]);
    let close = ta::src_val(&args[2]);
    let volume = ta::src_val(&args[3]);
    let mut st = env.legacy_state(key, || LegacyState::OrderFlowImbalance {
        high: VecDeque::new(),
        low: VecDeque::new(),
        close: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::OrderFlowImbalance {
        high: h_window,
        low: l_window,
        close: c_window,
        volume: v_window,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "order_flow_imbalance",
            "OrderFlowImbalance",
        ));
    };
    push_window(h_window, high, period);
    push_window(l_window, low, period);
    push_window(c_window, close, period);
    push_window(v_window, volume, period);
    if h_window.len() < period || l_window.len() < period {
        return Ok(Value::Float(0.0));
    }
    let mut buy_vol = 0.0;
    let mut sell_vol = 0.0;
    for (((h, l), c), v) in h_window
        .iter()
        .zip(l_window.iter())
        .zip(c_window.iter())
        .zip(v_window.iter())
    {
        let h = nan_zero(*h);
        let l = nan_zero(*l);
        let c = nan_zero(*c);
        let v = nan_zero(*v);
        if h > l {
            let midpoint = (h + l) / 2.0;
            if c > midpoint {
                buy_vol += v;
            } else {
                sell_vol += v;
            }
        }
    }
    let total = buy_vol + sell_vol;
    if total == 0.0 {
        return Ok(Value::Float(0.0));
    }
    Ok(to_value((buy_vol - sell_vol) / total))
}

/// **PYNE-parity heuristic** — `profit_lock_level(entry, current, trail_pct,
/// direction)`.
///
/// PYNE `_builtin_ta_profit_lock_level` / `_profit_lock_level_inc_update`:
/// `trail_pct` clamped to `[0, 1]`; long (`direction > 0`) →
/// `max(entry*0.9, current*(1 - trail))`; short →
/// `min(entry*1.1, current*(1 + trail))`. Non-numeric defaults:
/// 100 / 100 / 0.05 / 1.0.
fn profit_lock_level(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "profit_lock_level", span)?;
    let entry = num_or(&args[0], 100.0);
    let current = num_or(&args[1], 100.0);
    let trail = num_or(&args[2], 0.05).clamp(0.0, 1.0);
    let direction = num_or(&args[3], 1.0);
    let stop = if direction > 0.0 {
        (entry * 0.9).max(current - current * trail)
    } else {
        (entry * 1.1).min(current + current * trail)
    };
    Ok(to_value(stop))
}

/// **PYNE-parity heuristic** — `probability_of_movement(current, target, atr,
/// period)`.
///
/// PYNE `_builtin_ta_probability_of_movement`: `min(1, |target-current| /
/// (atr*sqrt(period))) * 0.8 + 0.1`, clamped `[0, 1]`; a zero current/atr or
/// expected move → `0.5`. Non-numeric defaults: 100 / 100 / 1.
fn probability_of_movement(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "probability_of_movement", span)?;
    let current = num_or(&args[0], 100.0);
    let target = num_or(&args[1], 100.0);
    let atr = num_or(&args[2], 1.0);
    let period = period_arg(args, 3, 1, "probability_of_movement", span)?;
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

/// **PYNE-parity heuristic** — `mean_reversion_score(close, sma, stdev,
/// period)`.
///
/// PYNE `_builtin_ta_mean_reversion_score` / `_mean_reversion_score_inc_update`:
/// `period` is a warm-up gate, not a rolling window. Before warm-up or
/// `period <= 0` → `50.0`; after, non-numeric defaults close/sma 100 and
/// stdev 1; `sd == 0` → `50.0`; else `min(100, |close-sma|/sd * 20)`, clamped
/// `[0, 100]`.
fn mean_reversion_score(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "mean_reversion_score", span)?;
    let period = period_arg(args, 3, 0, "mean_reversion_score", span)?;
    if period == 0 {
        return Ok(Value::Float(50.0));
    }
    let mut st = env.legacy_state(key, || LegacyState::MeanReversionScore { seen: 0 });
    let LegacyState::MeanReversionScore { seen } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "mean_reversion_score",
            "MeanReversionScore",
        ));
    };
    *seen += 1;
    if *seen < period {
        return Ok(Value::Float(50.0));
    }
    let close = num_or(&args[0], 100.0);
    let sma = num_or(&args[1], 100.0);
    let stdev = num_or(&args[2], 1.0);
    if stdev == 0.0 {
        return Ok(Value::Float(50.0));
    }
    let score = ((close - sma).abs() / stdev * 20.0).min(100.0);
    Ok(to_value(score.clamp(0.0, 100.0)))
}

/// **PYNE-parity heuristic** — `fear_greed_index(rsi, vix_proxy,
/// put_call_ratio, breadth)`.
///
/// PYNE `_builtin_ta_fear_greed_index` / `_fear_greed_index_inc_update`:
/// `((rsi-50) + (vix-2)*10 + (1-put_call)*50 + (breadth-0.5)*100) / 4`,
/// clamped `[-100, 100]`. Non-numeric defaults: 50 / 2 / 1 / 0.5. This is
/// PYNE's fabricated chart-adjacent blend, not the published CNN index.
fn fear_greed_index(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "fear_greed_index", span)?;
    let rsi = num_or(&args[0], 50.0);
    let vix = num_or(&args[1], 2.0);
    let put_call = num_or(&args[2], 1.0);
    let breadth = num_or(&args[3], 0.5);
    let rsi_fear = (rsi - 50.0) * 1.0;
    let vix_fear = (vix - 2.0) * 10.0;
    let put_call_fear = (1.0 - put_call) * 50.0;
    let breadth_fear = (breadth - 0.5) * 100.0;
    let fear_index = (rsi_fear + vix_fear + put_call_fear + breadth_fear) / 4.0;
    Ok(to_value(fear_index.clamp(-100.0, 100.0)))
}

/// **PYNE-parity heuristic** — `gamma_levels(volatility, current_price,
/// period)`.
///
/// PYNE `_builtin_ta_gamma_levels`: a volatility band mislabeled as gamma
/// levels — `price ± price * volatility * sqrt(period)`, returned as
/// `[high, low]`. Non-numeric defaults: volatility 0.02, price 100. This is
/// PYNE parity, not an options-chain gamma calculation.
fn gamma_levels(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "gamma_levels", span)?;
    let volatility = num_or(&args[0], 0.02);
    let current_price = num_or(&args[1], 100.0);
    let period = period_arg(args, 2, 0, "gamma_levels", span)?;
    let vol_adjusted = volatility * (period as f64).sqrt();
    let gamma_distance = current_price * vol_adjusted;
    Ok(number_array(&[
        current_price + gamma_distance,
        current_price - gamma_distance,
    ]))
}

/// **PYNE-parity heuristic** — `acceleration_factor(momentum, period)`.
///
/// PYNE `_builtin_ta_acceleration_factor` / `_acceleration_factor_inc_update`:
/// last `period + 1` momentum samples; `old = mean(all but last)`,
/// `new = last numeric`; `|old| < 1e-10` → `0.0`; else
/// `(new - old) / old`, clamped `[-2, 2]`. A short window or fewer than two
/// numeric samples → `0.0`.
fn acceleration_factor(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 2, 2, "acceleration_factor", span)?;
    let period = period_arg(args, 1, 0, "acceleration_factor", span)?;
    if period == 0 {
        return Ok(Value::Float(0.0));
    }
    let momentum = ta::src_val(&args[0]);
    let mut st = env.legacy_state(key, || LegacyState::AccelerationFactor {
        window: VecDeque::new(),
    });
    let LegacyState::AccelerationFactor { window } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "acceleration_factor",
            "AccelerationFactor",
        ));
    };
    push_window(window, momentum, period + 1);
    if window.len() < period + 1 {
        return Ok(Value::Float(0.0));
    }
    let clean: Vec<f64> = window.iter().copied().filter(|v| !v.is_nan()).collect();
    if clean.len() < 2 {
        return Ok(Value::Float(0.0));
    }
    let old_mom = clean[..clean.len() - 1].iter().sum::<f64>() / (clean.len() - 1) as f64;
    let new_mom = *clean.last().unwrap();
    if old_mom.abs() < 1e-10 {
        return Ok(Value::Float(0.0));
    }
    let acceleration = (new_mom - old_mom) / old_mom;
    Ok(to_value(acceleration.clamp(-2.0, 2.0)))
}

// ─────────────── batch 6: bare extension names ───────────────

/// **PYNE-parity heuristic** — `bid_ask_imbalance(bid_size, ask_size,
/// bid_price, ask_price)` → `[imbalance_ratio, spread]`.
///
/// PYNE `_builtin_ta_bid_ask_imbalance` (`volume.py`): a zero total size
/// returns `[0.0, 0.0]`; otherwise `(bid - ask) / (bid + ask)` and
/// `ask - bid` (spread `0.0` when `bid_price <= 0`). Missing/non-numeric
/// arguments read as `0.0`.
fn bid_ask_imbalance(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "bid_ask_imbalance", span)?;
    let bid_size = num_or(&args[0], 0.0);
    let ask_size = num_or(&args[1], 0.0);
    let bid_price = num_or(&args[2], 0.0);
    let ask_price = num_or(&args[3], 0.0);
    let total = bid_size + ask_size;
    if total == 0.0 {
        return Ok(mixed_array(vec![to_value(0.0), to_value(0.0)]));
    }
    let imbalance = (bid_size - ask_size) / total;
    let spread = if bid_price > 0.0 {
        ask_price - bid_price
    } else {
        0.0
    };
    Ok(mixed_array(vec![to_value(imbalance), to_value(spread)]))
}

/// **PYNE-parity heuristic** — `breakeven_level(entry_price, quantity,
/// commission, slippage, direction)` →
/// `[breakeven_price, total_cost, move_required_percent]`.
///
/// PYNE `_builtin_ta_breakeven_level` (`strategies.py`):
/// `cost = commission + slippage * quantity`;
/// `impact = cost / quantity` (`0` when `quantity <= 0`); the level is
/// `entry + impact` for `direction >= 0` and `entry - impact` otherwise;
/// `move_required = |level - entry| / entry * 100` (`0` when `entry <= 0`).
fn breakeven_level(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "breakeven_level", span)?;
    let entry = num_or(&args[0], 0.0);
    let quantity = num_or(&args[1], 0.0);
    let commission = num_or(&args[2], 0.0);
    let slippage = num_or(&args[3], 0.0);
    let direction = num_or(&args[4], 0.0);
    let cost = commission + slippage * quantity;
    let price_impact = if quantity > 0.0 { cost / quantity } else { 0.0 };
    let breakeven = if direction >= 0.0 {
        entry + price_impact
    } else {
        entry - price_impact
    };
    let move_required = if entry > 0.0 {
        (breakeven - entry).abs() / entry * 100.0
    } else {
        0.0
    };
    Ok(mixed_array(vec![
        to_value(breakeven),
        to_value(cost),
        to_value(move_required),
    ]))
}

/// **PYNE-parity heuristic** — `pullback_bounce_level(high, low, close,
/// trend_direction, lookback)` → `[primary_level, bounce_probability,
/// support_strength]`.
///
/// PYNE `_builtin_ta_pullback_bounce_level` (`advanced.py`): swing high/low
/// over the last `lookback` samples (the `close` argument is arity-only);
/// `range = high - low`; the primary level is `low + range * 0.382` in an
/// uptrend (`trend_direction > 0`) and `high - range * 0.382` otherwise;
/// `bounce = min(0.95, 0.5 + range / high)`;
/// `support = min(100, range / high * 100)`. No samples or
/// `lookback <= 0` → `[100.0, 0.5, 50.0]`. A zero swing high yields ratios
/// `0.0` (Python would raise `ZeroDivisionError`).
fn pullback_bounce_level(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "pullback_bounce_level", span)?;
    let trend_dir = int_or(args, 3, 0, "pullback_bounce_level", span)?;
    let lookback = int_or(args, 4, 0, "pullback_bounce_level", span)?;
    let mut st = env.legacy_state(key, || LegacyState::PullbackBounce {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::PullbackBounce { highs, lows } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "pullback_bounce_level",
            "PullbackBounce",
        ));
    };
    let high_hist = hist_or_array(&args[0], highs);
    let low_hist = hist_or_array(&args[1], lows);
    let default = || mixed_array(vec![to_value(100.0), to_value(0.5), to_value(50.0)]);
    if lookback <= 0 || high_hist.is_empty() || low_hist.is_empty() {
        return Ok(default());
    }
    let lookback = lookback as usize;
    let highs = numeric_only(&last_n(&high_hist, lookback));
    let lows = numeric_only(&last_n(&low_hist, lookback));
    if highs.is_empty() || lows.is_empty() {
        return Ok(default());
    }
    let swing_high = highs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let swing_low = lows.iter().copied().fold(f64::INFINITY, f64::min);
    let range = swing_high - swing_low;
    let primary = if trend_dir > 0 {
        swing_low + range * 0.382
    } else {
        swing_high - range * 0.382
    };
    let ratio = if swing_high != 0.0 {
        range / swing_high
    } else {
        0.0
    };
    let bounce = (0.5 + ratio).min(0.95);
    let support = (ratio * 100.0).min(100.0);
    Ok(mixed_array(vec![
        to_value(primary),
        to_value(bounce),
        to_value(support),
    ]))
}

/// **PYNE-parity heuristic** — `risk_reward_asymmetry(entry, stop, target,
/// win_rate)` → `[ratio, expected_value, kelly_percent, is_favorable]`.
///
/// PYNE `_builtin_ta_risk_reward_asymmetry` (`strategies.py`):
/// `risk = |entry - stop|`, `reward = |target - entry|`,
/// `rr = reward / risk` (`0` when `risk == 0`),
/// `EV = win * reward - (1 - win) * risk`,
/// `kelly = win - (1 - win) / rr` (`0` when `rr == 0`), reported as a
/// percentage; `is_favorable = EV > 0`. PYNE's duplicate alias keys
/// (`risk_reward_ratio`, `kelly_percentage`) are the same two numbers and are
/// not repeated in the array.
fn risk_reward_asymmetry(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "risk_reward_asymmetry", span)?;
    let entry = num_or(&args[0], 0.0);
    let stop = num_or(&args[1], 0.0);
    let target = num_or(&args[2], 0.0);
    let win_rate = num_or(&args[3], 0.0);
    let risk = (entry - stop).abs();
    let reward = (target - entry).abs();
    let ratio = if risk > 0.0 { reward / risk } else { 0.0 };
    let expected_value = win_rate * reward - (1.0 - win_rate) * risk;
    let kelly = if ratio > 0.0 {
        win_rate - (1.0 - win_rate) / ratio
    } else {
        0.0
    };
    Ok(mixed_array(vec![
        to_value(ratio),
        to_value(expected_value),
        to_value(kelly * 100.0),
        Value::Bool(expected_value > 0.0),
    ]))
}

/// **PYNE-parity heuristic** — `spread_analysis(bid, ask, period)` →
/// `[avg_spread, spread_percent, spread_trend]`.
///
/// PYNE `_builtin_ta_spread_analysis` (`economics.py`): per-bar spreads
/// `ask - bid` over the last `period` samples, kept only when
/// `ask > bid > 0`; the average of those; the percent of the current mid
/// (`(ask + bid) / 2`, `100.0` when either is missing); the trend compares
/// the window's last spread with its first (`> 1.1x` increasing,
/// `< 0.9x` decreasing, else stable). Short history, `period <= 0` or no
/// valid spread → `[0.0, 0.0, "stable"]`.
fn spread_analysis(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "spread_analysis", span)?;
    let period = int_or(args, 2, 0, "spread_analysis", span)?;
    let mut st = env.legacy_state(key, || LegacyState::SpreadAnalysis {
        bid: VecDeque::new(),
        ask: VecDeque::new(),
    });
    let LegacyState::SpreadAnalysis { bid, ask } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "spread_analysis",
            "SpreadAnalysis",
        ));
    };
    let bid_hist = hist_or_array(&args[0], bid);
    let ask_hist = hist_or_array(&args[1], ask);
    let default = || mixed_array(vec![to_value(0.0), to_value(0.0), str_value("stable")]);
    if period <= 0 || bid_hist.len() < period as usize || ask_hist.len() < period as usize {
        return Ok(default());
    }
    let period = period as usize;
    let bid_window = last_n(&bid_hist, period);
    let ask_window = last_n(&ask_hist, period);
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
    let last_bid = bid_window[period - 1];
    let last_ask = ask_window[period - 1];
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
    Ok(mixed_array(vec![
        to_value(avg_spread),
        to_value(spread_percent),
        str_value(trend),
    ]))
}

/// **PYNE-parity heuristic** — `trailing_exit_level(entry, current, atr,
/// multiplier, step)` → `[trail_stop, protected_profit,
/// risk_reward_current]`.
///
/// PYNE `_builtin_ta_trailing_exit_level` (`strategies.py`): in profit
/// (`current > entry`) the stop is `max(entry * 1.001, current - atr * mult)`
/// — the hardcoded `1.001` floor is PYNE's, not a standard trailing rule —
/// and `protected_profit = current - entry`; otherwise the stop is
/// `current + atr * mult` and nothing is protected.
/// `risk_reward_current = |current - entry| / atr` (`0` when `atr <= 0`).
/// The `step` argument is arity-only in PYNE and here.
fn trailing_exit_level(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "trailing_exit_level", span)?;
    let entry = num_or(&args[0], 0.0);
    let current = num_or(&args[1], 0.0);
    let atr = num_or(&args[2], 0.0);
    let multiplier = num_or(&args[3], 0.0);
    let (trail_stop, protected) = if current > entry {
        (
            (entry * 1.001).max(current - atr * multiplier),
            (current - entry).max(0.0),
        )
    } else {
        (current + atr * multiplier, 0.0)
    };
    let risk_reward = if atr > 0.0 {
        (current - entry).abs() / atr
    } else {
        0.0
    };
    Ok(mixed_array(vec![
        to_value(trail_stop),
        to_value(protected),
        to_value(risk_reward),
    ]))
}

/// **PYNE-parity heuristic** — `volume_profile_high(price, volume)` → POC
/// price.
///
/// PYNE `_builtin_ta_volume_profile_high` (`advanced.py`): the price of the
/// first sample with the strictly highest numeric volume over the whole
/// supplied history (`_SERIES_MAX` = 256 samples); a missing price at that
/// sample reports `0.0`. Unequal/empty lists → `0.0`.
fn volume_profile_high(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 2, 2, "volume_profile_high", span)?;
    let mut st = env.legacy_state(key, || LegacyState::VolumeProfileHigh {
        price: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::VolumeProfileHigh { price, volume } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "volume_profile_high",
            "VolumeProfileHigh",
        ));
    };
    let prices = hist_or_array(&args[0], price);
    let volumes = hist_or_array(&args[1], volume);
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
    Ok(to_value(max_price))
}

/// **PYNE-parity heuristic** — `volume_profile_low(close, volume, period,
/// levels)` → LVN price.
///
/// PYNE `_builtin_ta_volume_profile_low` (`advanced.py`): the last `period`
/// `(close, volume)` pairs are bucketed into `levels` equal price buckets
/// between the window's min and max close; the returned price is the lower
/// edge of the first bucket with the lowest volume. A flat window returns the
/// min price; short history, `period <= 0`, `levels <= 0` or no valid pair
/// returns the last close (`na` when there is none).
fn volume_profile_low(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "volume_profile_low", span)?;
    let period = int_or(args, 2, 0, "volume_profile_low", span)?;
    let levels = int_or(args, 3, 10, "volume_profile_low", span)?;
    let mut st = env.legacy_state(key, || LegacyState::VolumeProfileLow {
        close: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::VolumeProfileLow { close, volume } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "volume_profile_low",
            "VolumeProfileLow",
        ));
    };
    let closes = hist_or_array(&args[0], close);
    let volumes = hist_or_array(&args[1], volume);
    let last_close = closes.last().copied().unwrap_or(f64::NAN);
    if period <= 0 || levels <= 0 || closes.len() < period as usize {
        return Ok(to_value(last_close));
    }
    let period = period as usize;
    let levels = levels as usize;
    let closes = last_n(&closes, period);
    let volumes = last_n(&volumes, period);
    if volumes.len() < period {
        return Ok(to_value(last_close));
    }
    let data: Vec<(f64, f64)> = closes
        .iter()
        .zip(volumes.iter())
        .filter(|(p, v)| !p.is_nan() && !v.is_nan())
        .map(|(p, v)| (*p, *v))
        .collect();
    if data.is_empty() {
        return Ok(to_value(last_close));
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
    Ok(to_value(min_price + min_idx as f64 * bucket_size))
}

/// **PYNE-parity heuristic** — `breakout_detection(close, resistance,
/// support)` → `[is_breakout, breakout_type, breakout_strength]`.
///
/// PYNE `_builtin_ta_breakout_detection` (`advanced.py`): a close above the
/// resistance is a resistance breakout with strength
/// `(close - resistance) / resistance * 100`; below the support it is a
/// support breakout with `(support - close) / support * 100`; otherwise
/// `[false, "none", 0.0]`. A non-positive level yields strength `0.0`.
fn breakout_detection(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "breakout_detection", span)?;
    let close = num_or(&args[0], 0.0);
    let resistance = num_or(&args[1], 0.0);
    let support = num_or(&args[2], 0.0);
    if close > resistance {
        let strength = if resistance > 0.0 {
            (close - resistance) / resistance * 100.0
        } else {
            0.0
        };
        return Ok(mixed_array(vec![
            Value::Bool(true),
            str_value("resistance"),
            to_value(strength),
        ]));
    }
    if close < support {
        let strength = if support > 0.0 {
            (support - close) / support * 100.0
        } else {
            0.0
        };
        return Ok(mixed_array(vec![
            Value::Bool(true),
            str_value("support"),
            to_value(strength),
        ]));
    }
    Ok(mixed_array(vec![
        Value::Bool(false),
        str_value("none"),
        to_value(0.0),
    ]))
}

/// **PYNE-parity heuristic** — `divergence_detector(price, indicator,
/// lookback)` → `[is_bullish, is_bearish, strength]`.
///
/// PYNE `_builtin_ta_divergence_detector` (`advanced.py`) compares the first
/// and last numeric sample of the last `lookback` bars: bullish = price lower
/// while the indicator is higher; bearish = price higher while the indicator
/// is lower; `strength = min(1.0, |indicator_last - indicator_first| / 100)`.
/// Fewer than `lookback` samples or fewer than two numeric samples on either
/// side → `[false, false, 0.0]`.
fn divergence_detector(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "divergence_detector", span)?;
    let lookback = int_or(args, 2, 0, "divergence_detector", span)?;
    let mut st = env.legacy_state(key, || LegacyState::DivergenceDetector {
        price: VecDeque::new(),
        indicator: VecDeque::new(),
    });
    let LegacyState::DivergenceDetector { price, indicator } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "divergence_detector",
            "DivergenceDetector",
        ));
    };
    let prices = hist_or_array(&args[0], price);
    let indicators = hist_or_array(&args[1], indicator);
    let neutral = || mixed_array(vec![Value::Bool(false), Value::Bool(false), to_value(0.0)]);
    if lookback < 1 || prices.len() < lookback as usize || indicators.len() < lookback as usize {
        return Ok(neutral());
    }
    let lookback = lookback as usize;
    let prices = numeric_only(&last_n(&prices, lookback));
    let indicators = numeric_only(&last_n(&indicators, lookback));
    if prices.len() < 2 || indicators.len() < 2 {
        return Ok(neutral());
    }
    let price_last = prices[prices.len() - 1];
    let ind_last = indicators[indicators.len() - 1];
    let bullish = price_last < prices[0] && ind_last > indicators[0];
    let bearish = price_last > prices[0] && ind_last < indicators[0];
    let strength = ((ind_last - indicators[0]).abs() / 100.0).min(1.0);
    Ok(mixed_array(vec![
        Value::Bool(bullish),
        Value::Bool(bearish),
        to_value(strength),
    ]))
}

/// **PYNE-parity heuristic** — `ema_cross_signal(fast_ema, slow_ema,
/// threshold)` → `[signal, strength, trend_direction]`.
///
/// PYNE `_builtin_ta_ema_cross_signal` / `_ema_cross_signal_inc_update`
/// (`moving_averages.py`, `core.py`): the last two samples of each series
/// give `diff = fast - slow` and `prev_diff`; a crossover
/// (`prev_diff <= 0 < diff`) above the threshold is `"buy"`, a crossunder
/// (`prev_diff >= 0 > diff`) above it is `"sell"`, else `"neutral"`.
/// `strength = |diff|`, `trend_direction = 1` when `diff > 0` else `-1`.
/// The first bar (and any missing sample, coerced to `0.0`) reports
/// `["neutral", 0.0, 0]`.
fn ema_cross_signal(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "ema_cross_signal", span)?;
    let fast = num_or(&args[0], 0.0);
    let slow = num_or(&args[1], 0.0);
    let threshold = num_or(&args[2], 0.0);
    let mut st = env.legacy_state(key, || LegacyState::EmaCrossSignal {
        prev_fast: None,
        prev_slow: None,
        count: 0,
    });
    let LegacyState::EmaCrossSignal {
        prev_fast,
        prev_slow,
        count,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "ema_cross_signal",
            "EmaCrossSignal",
        ));
    };
    *count += 1;
    let neutral = || mixed_array(vec![str_value("neutral"), to_value(0.0), Value::Int(0)]);
    if *count < 2 || prev_fast.is_none() || prev_slow.is_none() {
        *prev_fast = Some(fast);
        *prev_slow = Some(slow);
        return Ok(neutral());
    }
    let prev_fast_v = prev_fast.unwrap_or(fast);
    let prev_slow_v = prev_slow.unwrap_or(slow);
    let diff = fast - slow;
    let prev_diff = prev_fast_v - prev_slow_v;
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
    *prev_fast = Some(fast);
    *prev_slow = Some(slow);
    Ok(mixed_array(vec![
        str_value(signal),
        to_value(strength),
        Value::Int(trend_direction),
    ]))
}

/// **PYNE-parity heuristic** — `strategy_score(rsi, macd, ema_cross, trend)`
/// → score in `[-100, 100]`.
///
/// PYNE `_builtin_ta_strategy_score` (`advanced.py`):
/// `rsi` normalized as `(rsi - 50) / 50 * 25`, `macd` as
/// `clamp(macd * 50, -25, 25)`, `ema_cross` as `+25`/`-25` (a non-bool
/// argument counts as false), `trend` as `(trend - 50) / 50 * 25`; the sum is
/// clamped to `[-100, 100]`. Defaults: rsi/trend `50`, macd `0`.
fn strategy_score(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "strategy_score", span)?;
    let rsi = num_or(&args[0], 50.0);
    let macd = num_or(&args[1], 0.0);
    let ema_cross = matches!(current_value(&args[2]), Value::Bool(true));
    let trend = num_or(&args[3], 50.0);
    let rsi_normalized = (rsi - 50.0) / 50.0 * 25.0;
    let macd_normalized = (macd * 50.0).clamp(-25.0, 25.0);
    let ema_bonus = if ema_cross { 25.0 } else { -25.0 };
    let trend_normalized = (trend - 50.0) / 50.0 * 25.0;
    let score = rsi_normalized + macd_normalized + ema_bonus + trend_normalized;
    Ok(to_value(score.clamp(-100.0, 100.0)))
}

/// **PYNE-parity heuristic** — `trend_confirmation_score(momentum,
/// trend_alignment, strength, rsi, rsi_alignment, support_distance)` → score
/// in `[0, 100]`.
///
/// PYNE `_builtin_ta_trend_confirmation_score` /
/// `_trend_confirmation_score_inc_update` (`advanced.py`, `core.py`):
/// `min(100, |momentum| * 20) * 0.25 + max(0, (alignment + 1) / 2 * 100) * 0.3
/// + min(100, strength * 50) * 0.25 + rsi_score * 0.15 + bonus`, where
/// `rsi_score` is `min(100, |rsi - 50| * 2)` when `|rsi - 50| > 10` else
/// `40`, and the bonus is `20` when `|rsi_alignment| > 0.5`. Defaults:
/// `0 / 0 / 1 / 50 / 0`. The sixth argument (`support_distance`) is unused by
/// PYNE after the arity check, so an all-`na` call scores `33.5`.
fn trend_confirmation_score(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 6, 6, "trend_confirmation_score", span)?;
    let momentum = num_or(&args[0], 0.0);
    let trend_alignment = num_or(&args[1], 0.0);
    let strength = num_or(&args[2], 1.0);
    let rsi = num_or(&args[3], 50.0);
    let rsi_alignment = num_or(&args[4], 0.0);
    let momentum_score = (momentum.abs() * 20.0).min(100.0);
    let trend_score = ((trend_alignment + 1.0) / 2.0 * 100.0).max(0.0);
    let strength_score = (strength * 50.0).min(100.0);
    let rsi_deviation = (rsi - 50.0).abs();
    let rsi_score = if rsi_deviation > 10.0 {
        (rsi_deviation * 2.0).min(100.0)
    } else {
        40.0
    };
    let alignment_bonus = if rsi_alignment.abs() > 0.5 { 20.0 } else { 0.0 };
    let total = momentum_score * 0.25
        + trend_score * 0.3
        + strength_score * 0.25
        + rsi_score * 0.15
        + alignment_bonus;
    Ok(to_value(total.clamp(0.0, 100.0)))
}

/// **PYNE-parity heuristic** — `volume_weighted_momentum(series, volume,
/// length)` → `sum(Δprice * volume) / sum(volume)` over the last `length`
/// bars.
///
/// PYNE `_builtin_ta_volume_weighted_momentum` /
/// `_volume_weighted_momentum_inc_update` (`volume.py`, `core.py`): the price
/// ring keeps `length + 1` samples so the oldest delta has its previous
/// price; a missing price anywhere in the window → `na`; a missing volume
/// counts as `0`; a zero volume sum → `0.0`. Fewer than `length` samples →
/// `na`.
fn volume_weighted_momentum(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "volume_weighted_momentum", span)?;
    let length = int_or(args, 2, 0, "volume_weighted_momentum", span)?;
    if length < 1 {
        return Ok(Value::Na);
    }
    let n = length as usize;
    let mut st = env.legacy_state(key, || LegacyState::VolumeWeightedMomentum {
        price: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::VolumeWeightedMomentum { price, volume } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "volume_weighted_momentum",
            "VolumeWeightedMomentum",
        ));
    };
    push_window(price, ta::src_val(&args[0]), n + 1);
    push_window(volume, ta::src_val(&args[1]), n);
    if volume.len() < n {
        return Ok(Value::Na);
    }
    let prices: Vec<f64> = price.iter().copied().collect();
    let volumes: Vec<f64> = volume.iter().copied().collect();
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
        let volume = volumes[volumes.len() - 1 - i];
        let volume = if volume.is_nan() { 0.0 } else { volume };
        momentum_sum += (current - previous) * volume;
        volume_sum += volume;
    }
    Ok(if volume_sum > 0.0 {
        to_value(momentum_sum / volume_sum)
    } else {
        to_value(0.0)
    })
}

/// **PYNE-parity heuristic** — `volume_thrust(close, volume, volume_sma,
/// sensitivity)` → `bool`.
///
/// PYNE `_builtin_ta_volume_thrust` / `_volume_thrust_inc_update`
/// (`advanced.py`, `core.py`): a volume spike (`volume > vol_sma *
/// (1 + sensitivity)`, default sensitivity `0.3`) **and** a price move
/// (`|close - prevClose| / prevClose > 0.01`). The first bar's previous close
/// is PYNE's `100.0` placeholder; a non-numeric sample falls back to
/// `100.0` (close) or `1000.0` (volumes).
///
/// Divergence from `ta.volume_thrust`: that engine member (slice 34b) is the
/// `volume / SMA(volume, length)` ratio, not PYNE's spike predicate, so the
/// bare name ports the handler here instead of delegating.
fn volume_thrust(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "volume_thrust", span)?;
    let close = num_or(&args[0], 100.0);
    let volume = num_or(&args[1], 1000.0);
    let volume_sma = num_or(&args[2], 1000.0);
    let sensitivity = num_or(&args[3], 0.3);
    let mut st = env.legacy_state(key, || LegacyState::VolumeThrust {
        closes: VecDeque::new(),
    });
    let LegacyState::VolumeThrust { closes } = &mut *st else {
        return Err(legacy_state_mismatch(span, "volume_thrust", "VolumeThrust"));
    };
    push_window(closes, close, 2);
    let current = closes[closes.len() - 1];
    let previous = if closes.len() > 1 {
        closes[closes.len() - 2]
    } else {
        100.0
    };
    let volume_spike = volume > volume_sma * (1.0 + sensitivity);
    let price_move = if previous != 0.0 {
        (current - previous).abs() / previous > 0.01
    } else {
        false
    };
    Ok(Value::Bool(volume_spike && price_move))
}

/// `comovement(series1, series2, length)` — bare alias of the engine's
/// `ta.comovement`, the PYNE `_comovement_inc_update` port: percent of the
/// window's bars where both series move in the same direction; `na` until the
/// window is full and when any sample is `na`.
fn comovement(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("comovement", args, span, env)
}

/// `crowd_sentiment(price_agreement, volume_agreement, time_agreement)` —
/// bare alias of `ta.crowd_sentiment`, the PYNE heuristic mean of the three
/// agreement inputs scaled to `[0, 100]` (`na` → `0.5`).
fn crowd_sentiment(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("crowd_sentiment", args, span, env)
}

/// `market_condition(close, atr, sma_period, stdev_period)` — bare alias of
/// `ta.market_condition`, the PYNE `_market_condition_inc_update` classifier
/// (`"volatile"`, `"trending_up"`, `"trending_down"`, `"ranging"`).
fn market_condition(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("market_condition", args, span, env)
}

/// `max_loss_level(entry, account, max_loss_pct)` — bare alias of
/// `ta.max_loss_level`, the PYNE stop price for a fixed account-percent loss.
fn max_loss_level(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("max_loss_level", args, span, env)
}

/// `smart_money_flow(price_change, volume, time_high, time_low)` — bare alias
/// of `ta.smart_money_flow`, the PYNE `_smart_money_flow_inc_update`
/// heuristic: signed `volume / 5000` capped at `±0.8` when the price move and
/// the time-of-extreme agree.
fn smart_money_flow(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("smart_money_flow", args, span, env)
}

/// `voi(buy_volume, sell_volume)` — bare alias of `ta.voi`, the PYNE
/// normalised volume imbalance `(buy - sell) / (buy + sell)`; zero total →
/// `0.0`.
fn voi(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("voi", args, span, env)
}

/// `volatility_regime(atr_series, period)` — bare alias of
/// `ta.volatility_regime`, the PYNE `_volatility_regime_inc_update` bins
/// (`"low"` / `"medium"` / `"high"` / `"extreme"`) over the last `period`
/// ATR samples.
fn volatility_regime(args: &[Value], span: Span, env: &mut Env) -> Result<Value, EvalError> {
    ta::call("volatility_regime", args, span, env)
}

// ─────────────────────────── batch 7: remaining bare extensions ───────────────────────────

/// **PYNE-parity heuristic** — `advanced_breakout_detector(price, volume,
/// level, lookback, volume_multiplier)` → `[breakout_detected, breakout_type,
/// pullback_probability]`.
///
/// PYNE `_builtin_ta_advanced_breakout_detector` (`advanced.py`): the last two
/// prices give a gap breakout (`current > level` and `prev <= level`), a close
/// breakout (`current > level` and `|current - level| < 0.5`) and a volume
/// break (`current_vol > avg_vol * (1 + volume_multiplier)`, average over the
/// last `lookback` volumes). Type precedence is `gap` → `volume_break` →
/// `close_above` → `none`; `pullback_probability = max(0.1, 0.8 - (current_vol
/// / avg_vol - 1) * 0.3)`. Missing samples take the handler's `100.0` /
/// `1000.0` fallbacks; `lookback <= 0` or fewer than two prices → the neutral
/// `[false, "none", 0.5]`.
fn advanced_breakout_detector(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "advanced_breakout_detector", span)?;
    let level = num_or(&args[2], 100.0);
    let lookback = int_or(args, 3, 0, "advanced_breakout_detector", span)?;
    let vol_mult = num_or(&args[4], 0.5);
    let mut st = env.legacy_state(key, || LegacyState::AdvancedBreakout {
        price: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::AdvancedBreakout { price, volume } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "advanced_breakout_detector",
            "AdvancedBreakout",
        ));
    };
    let price_hist = hist_or_array(&args[0], price);
    let volume_hist = hist_or_array(&args[1], volume);
    let neutral = || mixed_array(vec![Value::Bool(false), str_value("none"), to_value(0.5)]);
    if lookback <= 0 || price_hist.len() < 2 || volume_hist.is_empty() {
        return Ok(neutral());
    }
    let current_price = {
        let v = price_hist[price_hist.len() - 1];
        if v.is_nan() {
            100.0
        } else {
            v
        }
    };
    let prev_price = {
        let v = price_hist[price_hist.len() - 2];
        if v.is_nan() {
            100.0
        } else {
            v
        }
    };
    let current_vol = {
        let v = volume_hist[volume_hist.len() - 1];
        if v.is_nan() {
            1000.0
        } else {
            v
        }
    };
    let recent_vol = numeric_only(&last_n(&volume_hist, lookback as usize));
    let avg_vol = if recent_vol.is_empty() {
        1000.0
    } else {
        recent_vol.iter().sum::<f64>() / recent_vol.len() as f64
    };
    let gap_breakout = current_price > level && prev_price <= level;
    let close_breakout = current_price > level && (current_price - level).abs() < 0.5;
    let volume_break = current_vol > avg_vol * (1.0 + vol_mult);
    let detected = gap_breakout || close_breakout || volume_break;
    let breakout_type = if gap_breakout {
        "gap"
    } else if close_breakout && volume_break {
        "volume_break"
    } else if close_breakout {
        "close_above"
    } else {
        "none"
    };
    let pullback = if avg_vol != 0.0 {
        (0.8 - (current_vol / avg_vol - 1.0) * 0.3).max(0.1)
    } else {
        0.8
    };
    Ok(mixed_array(vec![
        Value::Bool(detected),
        str_value(breakout_type),
        to_value(pullback),
    ]))
}

/// **PYNE-parity heuristic** — `contrarian_signal(sentiment, volatility,
/// time_since_extreme)` → `[signal, strength, confidence]`.
///
/// PYNE `_builtin_ta_contrarian_signal` (`advanced.py`): the fixed bands are
/// `sentiment > 80 && volatility > 2 && time < 5` (or the mirrored `< 20`)
/// → `"strong_contrarian"` 0.9/0.8; `sentiment > 65 || sentiment < 35` →
/// `"mild_contrarian"` 0.6/0.6; `45 < sentiment < 55` → `"follow_crowd"`
/// 0.3/0.4; else `"neutral"` 0.5/0.5. Defaults `50.0 / 1.0 / 10`.
fn contrarian_signal(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "contrarian_signal", span)?;
    let sentiment = num_or(&args[0], 50.0);
    let volatility = num_or(&args[1], 1.0);
    let time_extreme = num_or(&args[2], 10.0);
    let (signal, strength, confidence) =
        if !(20.0..=80.0).contains(&sentiment) && volatility > 2.0 && time_extreme < 5.0 {
            ("strong_contrarian", 0.9, 0.8)
        } else if !(35.0..=65.0).contains(&sentiment) {
            ("mild_contrarian", 0.6, 0.6)
        } else if sentiment > 45.0 && sentiment < 55.0 {
            ("follow_crowd", 0.3, 0.4)
        } else {
            ("neutral", 0.5, 0.5)
        };
    Ok(mixed_array(vec![
        str_value(signal),
        to_value(strength),
        to_value(confidence),
    ]))
}

/// **PYNE-parity heuristic** — `correlation_filter(signal1, signal2, signal3,
/// num_signals, threshold)` → `[is_correlated, signal_agreement,
/// divergence_count]`.
///
/// PYNE `_builtin_ta_correlation_filter` (`advanced.py`) only reads each
/// list's last numeric sample. Every pair with a positive product is an
/// agreement; the rest diverge. `signal_agreement` is
/// `agreements / pairs * 100` (0 when there are no pairs) and
/// `is_correlated = signal_agreement / 100 >= threshold` (default `0.7`).
/// Fewer than two numeric last samples → `[false, 0, 0]`. `num_signals` is
/// validated as an integer but unused.
fn correlation_filter(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "correlation_filter", span)?;
    let _num_signals = int_or(args, 3, 0, "correlation_filter", span)?;
    let threshold = num_or(&args[4], 0.7);
    let last_vals: Vec<f64> = args.iter().take(3).filter_map(last_numeric_of).collect();
    let neutral = || mixed_array(vec![Value::Bool(false), Value::Int(0), Value::Int(0)]);
    if last_vals.len() < 2 {
        return Ok(neutral());
    }
    let mut agreements = 0i64;
    let mut divergences = 0i64;
    for i in 0..last_vals.len() {
        for j in (i + 1)..last_vals.len() {
            if last_vals[i] * last_vals[j] > 0.0 {
                agreements += 1;
            } else {
                divergences += 1;
            }
        }
    }
    let pairs = last_vals.len() * (last_vals.len() - 1) / 2;
    let signal_agreement = if pairs > 0 {
        agreements as f64 / pairs as f64 * 100.0
    } else {
        0.0
    };
    let is_correlated = signal_agreement / 100.0 >= threshold;
    Ok(mixed_array(vec![
        Value::Bool(is_correlated),
        to_value(signal_agreement),
        Value::Int(divergences),
    ]))
}

/// **PYNE-parity heuristic** — `drawdown_recovery_level(peak, current,
/// recovery_factor, period)` → 7 values in PYNE's key order:
/// `[recovery_level, percent_needed, estimated_time, confidence,
/// drawdown_percent, recovery_timeframe, recovery_confidence]`.
///
/// PYNE `_builtin_ta_drawdown_recovery_level` (`strategies.py`):
/// `drawdown = (peak - current) / peak` (0 when `peak <= 0`),
/// `recovery_needed = drawdown / (1 - drawdown)` (0 when `drawdown >= 1`),
/// `estimated_time = period * factor`; the confidence pair is the fixed
/// `80.0` / `0.8`. Defaults `100 / 100 / 1.0 / 0`.
fn drawdown_recovery_level(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "drawdown_recovery_level", span)?;
    let peak = num_or(&args[0], 100.0);
    let current = num_or(&args[1], 100.0);
    let factor = num_or(&args[2], 1.0);
    let period = int_or(args, 3, 0, "drawdown_recovery_level", span)?;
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
    Ok(mixed_array(vec![
        to_value(peak),
        to_value(recovery_needed * 100.0),
        to_value(estimated_time),
        to_value(80.0),
        to_value(drawdown * 100.0),
        to_value(estimated_time),
        to_value(0.8),
    ]))
}

/// **PYNE-parity heuristic** — `economic_impact_score(price_change,
/// volatility, volume_change)` → score in `[0, 100]`.
///
/// PYNE `_builtin_ta_economic_impact_score` (`advanced.py`):
/// `pc = min(100, |price_change| * 20)`, `vol = min(100, volatility * 30)`,
/// `vc = min(100, volume_change * 25)`, `impact = (pc + vol + vc) / 3`
/// clamped to `[0, 100]`. Missing/non-numeric samples are `0.0`.
fn economic_impact_score(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "economic_impact_score", span)?;
    let price_change = num_or(&args[0], 0.0);
    let volatility = num_or(&args[1], 0.0);
    let volume_change = num_or(&args[2], 0.0);
    let pc_score = (price_change.abs() * 20.0).min(100.0);
    let vol_score = (volatility * 30.0).min(100.0);
    let vc_score = (volume_change * 25.0).min(100.0);
    let impact = (pc_score + vol_score + vc_score) / 3.0;
    Ok(to_value(impact.clamp(0.0, 100.0)))
}

/// **PYNE-parity heuristic** — `employment_cycle_indicator(cyclical_stocks,
/// defensive_stocks, unemployment_proxy)` → `"early_cycle" | "mid_cycle" |
/// "late_cycle" | "recession"`.
///
/// PYNE `_builtin_ta_employment_cycle_indicator` (`advanced.py`): each list's
/// first and last numeric samples give `(last - first) / first` (0 when the
/// first sample is 0/non-numeric); the unemployment proxy is the last sample
/// (default `0.05`). Bands: cyclical > defensive and unemployment < 0.04 →
/// `early_cycle`; < 0.06 → `mid_cycle`; cyclical < defensive and unemployment
/// > 0.05 → `late_cycle`; else `recession`. An empty list → `mid_cycle`.
fn employment_cycle_indicator(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "employment_cycle_indicator", span)?;
    let mut st = env.legacy_state(key, || LegacyState::EmploymentCycle {
        cyclical: VecDeque::new(),
        defensive: VecDeque::new(),
        unemployment: VecDeque::new(),
    });
    let LegacyState::EmploymentCycle {
        cyclical,
        defensive,
        unemployment,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "employment_cycle_indicator",
            "EmploymentCycle",
        ));
    };
    let cyclical = hist_or_array(&args[0], cyclical);
    let defensive = hist_or_array(&args[1], defensive);
    let unemployment = hist_or_array(&args[2], unemployment);
    if cyclical.is_empty() || defensive.is_empty() || unemployment.is_empty() {
        return Ok(str_value("mid_cycle"));
    }
    let perf = |values: &[f64]| -> f64 {
        let first = values[0];
        let last = values[values.len() - 1];
        if first.is_nan() || last.is_nan() || first == 0.0 {
            0.0
        } else {
            (last - first) / first
        }
    };
    let cyc_perf = perf(&cyclical);
    let def_perf = perf(&defensive);
    let unemp = {
        let v = unemployment[unemployment.len() - 1];
        if v.is_nan() {
            0.05
        } else {
            v
        }
    };
    let cycle = if cyc_perf > def_perf && unemp < 0.04 {
        "early_cycle"
    } else if cyc_perf > def_perf && unemp < 0.06 {
        "mid_cycle"
    } else if cyc_perf < def_perf && unemp > 0.05 {
        "late_cycle"
    } else {
        "recession"
    };
    Ok(str_value(cycle))
}

/// **PYNE-parity heuristic** — `gdp_growth_proxy(market_breadth,
/// market_volume, price_momentum)` → growth estimate in `[-2, 4]`.
///
/// PYNE `_builtin_ta_gdp_growth_proxy` (`advanced.py`): `b_score =
/// (breadth_last or 0.5) * 2 - 1`, `v_change = (volume_last - volume_first) /
/// volume_first * 100`, `m_score = (momentum_last or 0) / 100`,
/// `gdp = b_score * 1.5 + v_change / 100 + m_score`, clamped to `[-2, 4]`.
/// An empty list → `0.0`.
fn gdp_growth_proxy(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "gdp_growth_proxy", span)?;
    let mut st = env.legacy_state(key, || LegacyState::GdpGrowthProxy {
        breadth: VecDeque::new(),
        volume: VecDeque::new(),
        momentum: VecDeque::new(),
    });
    let LegacyState::GdpGrowthProxy {
        breadth,
        volume,
        momentum,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "gdp_growth_proxy",
            "GdpGrowthProxy",
        ));
    };
    let breadth = hist_or_array(&args[0], breadth);
    let volume = hist_or_array(&args[1], volume);
    let momentum = hist_or_array(&args[2], momentum);
    if breadth.is_empty() || volume.is_empty() || momentum.is_empty() {
        return Ok(to_value(0.0));
    }
    let b_score = {
        let v = breadth[breadth.len() - 1];
        (if v.is_nan() { 0.5 } else { v }) * 2.0 - 1.0
    };
    let v_change = {
        let first = volume[0];
        let last = volume[volume.len() - 1];
        if first.is_nan() || last.is_nan() || first == 0.0 {
            0.0
        } else {
            (last - first) / first * 100.0
        }
    };
    let m_score = {
        let v = momentum[momentum.len() - 1];
        (if v.is_nan() { 0.0 } else { v }) / 100.0
    };
    let gdp = b_score * 1.5 + v_change / 100.0 + m_score;
    Ok(to_value(gdp.clamp(-2.0, 4.0)))
}

/// **PYNE-parity heuristic** — `inflation_proxy_indicator(usd_index,
/// commodity_prices, bond_yields)` → score in `[-100, 100]`.
///
/// PYNE `_builtin_ta_inflation_proxy_indicator` (`advanced.py`): the USD
/// change is negated (`-(last - first) / first * 100`), commodities use the
/// signed percent change, yields use the raw `last - first`; pressure is
/// `0.3 * usd + 0.4 * commodities + 0.3 * yields`, scaled by 10 and clamped.
/// An empty list → `0.0`.
fn inflation_proxy_indicator(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "inflation_proxy_indicator", span)?;
    let mut st = env.legacy_state(key, || LegacyState::InflationProxy {
        usd: VecDeque::new(),
        commodities: VecDeque::new(),
        yields: VecDeque::new(),
    });
    let LegacyState::InflationProxy {
        usd,
        commodities,
        yields,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "inflation_proxy_indicator",
            "InflationProxy",
        ));
    };
    let usd = hist_or_array(&args[0], usd);
    let commodities = hist_or_array(&args[1], commodities);
    let yields = hist_or_array(&args[2], yields);
    if usd.is_empty() || commodities.is_empty() || yields.is_empty() {
        return Ok(to_value(0.0));
    }
    let pct_change = |values: &[f64]| -> f64 {
        let first = values[0];
        let last = values[values.len() - 1];
        if first.is_nan() || last.is_nan() || first == 0.0 {
            0.0
        } else {
            (last - first) / first * 100.0
        }
    };
    let usd_change = -pct_change(&usd);
    let comm_change = pct_change(&commodities);
    let yields_change = {
        let first = yields[0];
        let last = yields[yields.len() - 1];
        if first.is_nan() || last.is_nan() {
            0.0
        } else {
            last - first
        }
    };
    let pressure = usd_change * 0.3 + comm_change * 0.4 + yields_change * 0.3;
    Ok(to_value((pressure * 10.0).clamp(-100.0, 100.0)))
}

/// **PYNE-parity heuristic** — `intelligent_strategy_synthesizer(trend,
/// momentum, volatility, volume, market_condition, risk_profile)` → 9 values
/// in PYNE's key order: `[composite_signal, confidence_level,
/// strategy_recommendation, risk_level, expected_return, holding_period,
/// stop_loss_priority, take_profit_priority, regime_alignment]`.
///
/// PYNE `_builtin_ta_intelligent_strategy_synthesizer` (`advanced.py`):
/// category averages (defaults `0 / 0 / 0.5 / 0`), `composite = 0.4 * trend +
/// 0.35 * momentum + 0.25 * volume` clamped to `[-1, 1]`, confidence from the
/// `|avg| > 0.3` agreement count minus `0.3 * volatility`, and the fixed
/// recommendation / risk / holding / priority tables. `market_condition`
/// defaults to `"ranging"`, `risk_profile` to `"balanced"`.
fn intelligent_strategy_synthesizer(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 6, 6, "intelligent_strategy_synthesizer", span)?;
    let market_condition =
        string_arg(args, 4, "ranging", "intelligent_strategy_synthesizer", span)?;
    let risk_profile = string_arg(
        args,
        5,
        "balanced",
        "intelligent_strategy_synthesizer",
        span,
    )?;
    let mut st = env.legacy_state(key, || LegacyState::StrategySynthesizer {
        trend: VecDeque::new(),
        momentum: VecDeque::new(),
        volatility: VecDeque::new(),
        volume: VecDeque::new(),
    });
    let LegacyState::StrategySynthesizer {
        trend,
        momentum,
        volatility,
        volume,
    } = &mut *st
    else {
        return Err(legacy_state_mismatch(
            span,
            "intelligent_strategy_synthesizer",
            "StrategySynthesizer",
        ));
    };
    let trend = numeric_only(&hist_or_array(&args[0], trend));
    let momentum = numeric_only(&hist_or_array(&args[1], momentum));
    let volatility = numeric_only(&hist_or_array(&args[2], volatility));
    let volume = numeric_only(&hist_or_array(&args[3], volume));
    let avg = |values: &[f64], default: f64| {
        if values.is_empty() {
            default
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        }
    };
    let trend_avg = avg(&trend, 0.0);
    let momentum_avg = avg(&momentum, 0.0);
    let volatility_avg = avg(&volatility, 0.5);
    let volume_avg = avg(&volume, 0.0);
    let volatility_normalized = volatility_avg.clamp(0.0, 1.0);
    let composite = trend_avg * 0.4 + momentum_avg * 0.35 + volume_avg * 0.25;
    let composite_signal = composite.clamp(-1.0, 1.0);
    let mut agreement_count = 0;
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
    let volatility_penalty = volatility_normalized * 0.3;
    let confidence_level = (base_confidence - volatility_penalty).clamp(0.1, 0.99);
    let recommendation = if composite_signal > 0.6 {
        if risk_profile == "aggressive" {
            "aggressive_long"
        } else {
            "conservative_long"
        }
    } else if composite_signal > 0.2 {
        "conservative_long"
    } else if composite_signal < -0.6 {
        if risk_profile == "aggressive" {
            "aggressive_short"
        } else {
            "conservative_short"
        }
    } else if composite_signal < -0.2 {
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
    let risk_level = (volatility_normalized * 50.0 * risk_mult).clamp(0.0, 100.0);
    let abs_signal = composite_signal.abs();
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
    let stop_loss_priority = if matches!(recommendation, "aggressive_short" | "conservative_short")
    {
        -0.7
    } else if matches!(recommendation, "aggressive_long" | "conservative_long") {
        -0.2
    } else {
        -0.15
    };
    let take_profit_priority = if matches!(recommendation, "aggressive_long" | "aggressive_short") {
        1.5
    } else if matches!(recommendation, "conservative_long" | "conservative_short") {
        1.0
    } else {
        0.5
    };
    let regime_alignment = match market_condition.as_str() {
        "trending_up" => {
            if composite_signal > 0.0 {
                90.0
            } else if composite_signal > -0.3 {
                60.0
            } else {
                30.0
            }
        }
        "trending_down" => {
            if composite_signal < 0.0 {
                90.0
            } else if composite_signal < 0.3 {
                60.0
            } else {
                30.0
            }
        }
        "ranging" => 50.0 + (1.0 - abs_signal) * 30.0,
        "volatile" => 30.0 + abs_signal * 40.0,
        _ => 40.0,
    };
    Ok(mixed_array(vec![
        to_value(composite_signal),
        to_value(confidence_level),
        str_value(recommendation),
        to_value(risk_level),
        to_value(expected_return),
        str_value(holding_period),
        to_value(stop_loss_priority),
        to_value(take_profit_priority),
        to_value(regime_alignment.clamp(0.0, 100.0)),
    ]))
}

/// **PYNE-parity heuristic** — `market_structure_pivot(high, low, close,
/// period, mode)` → `[pivot_price, structure, strength]`.
///
/// PYNE `_builtin_ta_market_structure_pivot` (`advanced.py`, which wins the
/// mixin MRO over `strategies.py`): the last `period` high/low samples give
/// `pivot_price = (max(high) + min(low)) / 2`; `mode` 0/1/else scale the range
/// by 2/1.5/0.5 into `strength` (capped at 100). `close` is required but
/// unused. Fewer than `period` samples or `period <= 0` → the neutral
/// `[100.0, "neutral", 50.0]`.
fn market_structure_pivot(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "market_structure_pivot", span)?;
    let period = int_or(args, 3, 0, "market_structure_pivot", span)?;
    let mode = int_or(args, 4, 0, "market_structure_pivot", span)?;
    let mut st = env.legacy_state(key, || LegacyState::MarketStructurePivot {
        highs: VecDeque::new(),
        lows: VecDeque::new(),
    });
    let LegacyState::MarketStructurePivot { highs, lows } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "market_structure_pivot",
            "MarketStructurePivot",
        ));
    };
    let high_hist = hist_or_array(&args[0], highs);
    let low_hist = hist_or_array(&args[1], lows);
    let neutral = || mixed_array(vec![to_value(100.0), str_value("neutral"), to_value(50.0)]);
    if period <= 0 || high_hist.len() < period as usize || low_hist.len() < period as usize {
        return Ok(neutral());
    }
    let period = period as usize;
    let h_vals = numeric_only(&last_n(&high_hist, period));
    let l_vals = numeric_only(&last_n(&low_hist, period));
    if h_vals.is_empty() || l_vals.is_empty() {
        return Ok(neutral());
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
    Ok(mixed_array(vec![
        to_value(pivot_price),
        str_value(structure),
        to_value(strength),
    ]))
}

/// **PYNE-parity heuristic** — `market_timing_index(trend, momentum,
/// volatility, sentiment)` → 6 values in PYNE's key order: `[score,
/// recommendation, regime, timing_index, market_condition, confidence]`.
///
/// PYNE `_builtin_ta_market_timing_index` (`strategies.py`):
/// `score = 0.3 * trend + 0.3 * momentum + 0.2 * volatility + 0.2 *
/// sentiment`; recommendation bands `> 80 strong_buy`, `> 60 buy`, `< 20
/// strong_sell`, `< 40 sell`, else `hold`; `regime = "trending"` when
/// `|trend| > 50`; `market_condition = "optimal_long"` when `score > 80`;
/// confidence is the fixed `0.85`. Defaults `50`.
fn market_timing_index(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "market_timing_index", span)?;
    let trend = num_or(&args[0], 50.0);
    let momentum = num_or(&args[1], 50.0);
    let volatility = num_or(&args[2], 50.0);
    let sentiment = num_or(&args[3], 50.0);
    let score = trend * 0.3 + momentum * 0.3 + volatility * 0.2 + sentiment * 0.2;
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
    Ok(mixed_array(vec![
        to_value(score),
        str_value(recommendation),
        str_value(regime),
        to_value(score),
        str_value(market_condition),
        to_value(0.85),
    ]))
}

/// **PYNE-parity heuristic** — `mean_reversion_entry(price, sma, stdev,
/// period, threshold)` → 8 values in PYNE's key order: `[entry_price,
/// stop_loss, take_profit, probability, reversion_probability, target_price,
/// z_score, is_mean_reversion_setup]`.
///
/// PYNE `_builtin_ta_mean_reversion_entry` (`strategies.py`): the last samples
/// give `z = (price - sma) / stdev` (0 when `stdev == 0`); the entry/stop/
/// target levels and probabilities are the handler's fixed mock values
/// (`100 / 95 / 105`, `0.7 / 0.75`); `is_mean_reversion_setup = |z| >
/// threshold` (default `2.0`). `period` is validated but unused.
fn mean_reversion_entry(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 5, 5, "mean_reversion_entry", span)?;
    let price = last_numeric_of(&args[0]).unwrap_or(0.0);
    let sma = last_numeric_of(&args[1]).unwrap_or(0.0);
    let stdev = last_numeric_of(&args[2]).unwrap_or(1.0);
    let _period = int_or(args, 3, 0, "mean_reversion_entry", span)?;
    let threshold = num_or(&args[4], 2.0);
    let z_score = if stdev != 0.0 {
        (price - sma) / stdev
    } else {
        0.0
    };
    Ok(mixed_array(vec![
        to_value(100.0),
        to_value(95.0),
        to_value(105.0),
        to_value(0.7),
        to_value(0.75),
        to_value(105.0),
        to_value(z_score),
        Value::Bool(z_score.abs() > threshold),
    ]))
}

/// **PYNE-parity heuristic** — `multi_timeframe_signal(signal_short,
/// signal_mid, signal_long, weight_short, weight_mid, weight_long)` → 3 values
/// in PYNE's key order: `[combined_signal, signal_agreement,
/// alignment_quality]`.
///
/// PYNE `_builtin_ta_multi_timeframe_signal` (`advanced.py`, the MRO winner):
/// `combined = s1*w1 + s2*w2 + s3*w3` clamped to `[-1, 1]`; agreement counts
/// 3 when all three share a sign, 2 when any same-sign pair does, else 0;
/// `alignment_quality = agreement / 3 * 100`. Defaults `0 / 0 / 0 / 0.33 /
/// 0.33 / 0.34`.
fn multi_timeframe_signal(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 6, 6, "multi_timeframe_signal", span)?;
    let s1 = num_or(&args[0], 0.0);
    let s2 = num_or(&args[1], 0.0);
    let s3 = num_or(&args[2], 0.0);
    let w1 = num_or(&args[3], 0.33);
    let w2 = num_or(&args[4], 0.33);
    let w3 = num_or(&args[5], 0.34);
    let combined = (s1 * w1 + s2 * w2 + s3 * w3).clamp(-1.0, 1.0);
    // PYNE counts same-sign pairs: all three agree → 3, any same-sign pair →
    // 2, otherwise 0.
    let positives = [s1, s2, s3].iter().filter(|v| **v > 0.0).count();
    let negatives = [s1, s2, s3].iter().filter(|v| **v < 0.0).count();
    let agreement = if positives == 3 || negatives == 3 {
        3
    } else if positives >= 2 || negatives >= 2 {
        2
    } else {
        0
    };
    let alignment_quality = agreement as f64 / 3.0 * 100.0;
    Ok(mixed_array(vec![
        to_value(combined),
        Value::Int(agreement),
        to_value(alignment_quality),
    ]))
}

/// **PYNE-parity heuristic** — `optimal_entry_zone(high, low, close, period)`
/// → 7 values in PYNE's key order: `[min, max, optimal, entry_zone_low,
/// entry_zone_high, best_entry, zone_strength]`.
///
/// PYNE `_builtin_ta_optimal_entry_zone` (`strategies.py`): the band is the
/// last close `* 0.99` / `* 1.01`, `optimal` is the close itself and
/// `zone_strength` is the fixed `85.0`; high/low and period do not influence
/// the levels. An empty close list returns the 3-value `[0, 0, 0]` early
/// form.
fn optimal_entry_zone(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "optimal_entry_zone", span)?;
    let _period = int_or(args, 3, 0, "optimal_entry_zone", span)?;
    let close_last = match &args[2] {
        Value::Array(items) => {
            let items = items.borrow();
            if items.is_empty() {
                return Ok(mixed_array(vec![
                    to_value(0.0),
                    to_value(0.0),
                    to_value(0.0),
                ]));
            }
            items.last().map(ta::src_val).unwrap_or(f64::NAN)
        }
        other => ta::src_val(other),
    };
    let c = if close_last.is_nan() { 0.0 } else { close_last };
    Ok(mixed_array(vec![
        to_value(c * 0.99),
        to_value(c * 1.01),
        to_value(c),
        to_value(c * 0.99),
        to_value(c * 1.01),
        to_value(c),
        to_value(85.0),
    ]))
}

/// **PYNE-parity heuristic** — `position_sizing_score(account_risk,
/// volatility, conviction, correlation)` → 4 values in PYNE's key order:
/// `[score, position_size_ratio, kelly_fraction, correlation_adjustment]`.
///
/// PYNE `_builtin_ta_position_sizing_score` (`strategies.py`):
/// `raw = risk / (volatility + 0.1) * conviction * (1 - correlation)`;
/// `score = clamp(raw * 0.1, 0, 1)`; `score` is reported as `score * 100`,
/// the ratio as `score`, the Kelly fraction as `score * 0.5` (the handler's
/// mock), and the adjustment as `1 - correlation`. Defaults `1 / 0.2 / 0.5 /
/// 0`.
fn position_sizing_score(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "position_sizing_score", span)?;
    let risk = num_or(&args[0], 1.0);
    let volatility = num_or(&args[1], 0.2);
    let conviction = num_or(&args[2], 0.5);
    let correlation = num_or(&args[3], 0.0);
    let raw = risk / (volatility + 0.1) * conviction * (1.0 - correlation);
    let score = (raw * 0.1).clamp(0.0, 1.0);
    Ok(mixed_array(vec![
        to_value(score * 100.0),
        to_value(score),
        to_value(score * 0.5),
        to_value(1.0 - correlation),
    ]))
}

/// **PYNE-parity heuristic** — `regime_adaptive_signal(signal_strength,
/// volatility_regime, trend_regime, period)` → 7 values in PYNE's key order:
/// `[signal, strength, confidence, adapted_signal, regime_fit,
/// strategy_recommendation, signal_confidence]`.
///
/// PYNE `_builtin_ta_regime_adaptive_signal` (`strategies.py`): `"high"`
/// volatility scales strength and fit by 0.8, `"ranging"` trend by 0.5;
/// `signal = "buy"` when the adapted strength is strictly above 0.5, else
/// `"sell"`; confidence is `adapted * 100`; the recommendation is
/// `"trend_following"` for `"trending"` else `"mean_reversion"`. Defaults
/// `0.5 / "normal" / "trending" / 0`; period is validated but unused.
fn regime_adaptive_signal(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "regime_adaptive_signal", span)?;
    let strength = num_or(&args[0], 0.5);
    let vol_regime = string_arg(args, 1, "normal", "regime_adaptive_signal", span)?;
    let trend_regime = string_arg(args, 2, "trending", "regime_adaptive_signal", span)?;
    let _period = int_or(args, 3, 0, "regime_adaptive_signal", span)?;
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
    Ok(mixed_array(vec![
        str_value(signal),
        to_value(adapted),
        to_value(adapted * 100.0),
        to_value(adapted),
        to_value(regime_fit),
        str_value(recommendation),
        to_value(adapted),
    ]))
}

/// **PYNE-parity heuristic** — `rsi_oversold_overbought(rsi, oversold,
/// overbought)` → `[is_oversold, is_overbought, rsi]`.
///
/// PYNE `_builtin_ta_rsi_oversold_overbought` /
/// `_rsi_oversold_overbought_inc_update` (`oscillators.py`, `core.py`): the
/// last RSI sample against two integer levels; oversold is strictly `<`,
/// overbought strictly `>` (equality is neither). A missing RSI yields
/// `[false, false, na]`. Defaults `30 / 70` for a missing/non-numeric level.
fn rsi_oversold_overbought(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 3, 3, "rsi_oversold_overbought", span)?;
    let oversold = int_or(args, 1, 30, "rsi_oversold_overbought", span)? as f64;
    let overbought = int_or(args, 2, 70, "rsi_oversold_overbought", span)? as f64;
    match last_numeric_of(&args[0]) {
        None => Ok(mixed_array(vec![
            Value::Bool(false),
            Value::Bool(false),
            Value::Na,
        ])),
        Some(r) => Ok(mixed_array(vec![
            Value::Bool(r < oversold),
            Value::Bool(r > overbought),
            to_value(r),
        ])),
    }
}

/// **PYNE-parity heuristic** — `signal_confluence(signals)` → 3 values in
/// PYNE's key order: `[signal_count, confluence_level, primary_signal]`.
///
/// PYNE `_builtin_ta_signal_confluence` (`advanced.py`) walks a dict's values:
/// numeric `> 0` counts bullish, `< 0` bearish; `confluence_level =
/// signal_count / len(signals)` (0 when empty); the primary signal is the
/// larger side, `"neutral"` on a tie. A non-map argument is treated as the
/// empty dict, exactly like PYNE's `isinstance(signals, dict)` guard.
fn signal_confluence(args: &[Value], span: Span) -> Result<Value, EvalError> {
    check_arity(args, 1, 1, "signal_confluence", span)?;
    let values: Vec<Value> = match &args[0] {
        Value::Map(map) => map.borrow().values(),
        _ => Vec::new(),
    };
    let total = if values.is_empty() { 1 } else { values.len() };
    let mut bullish = 0i64;
    let mut bearish = 0i64;
    let mut signal_count = 0i64;
    for value in &values {
        let x = ta::src_val(value);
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
    let confluence_level = if total > 0 {
        signal_count as f64 / total as f64
    } else {
        0.0
    };
    let primary = if bullish > bearish {
        "buy"
    } else if bearish > bullish {
        "sell"
    } else {
        "neutral"
    };
    Ok(mixed_array(vec![
        Value::Int(signal_count),
        to_value(confluence_level),
        str_value(primary),
    ]))
}

/// **PYNE-parity heuristic** — `volatility_regime_score(atr, volatility, vix,
/// threshold)` → `[regime, volatility_score, momentum]`.
///
/// PYNE `_builtin_ta_volatility_regime_score` (`advanced.py`):
/// `atr_score = min(100, atr * 20)`, `vol_score = min(100, volatility * 100)`,
/// `vix_score = min(100, vix * 2)`, `volatility_score = 0.4 * atr + 0.3 * vol
/// + 0.3 * vix`; regime bands at `threshold * 0.5 / 1 / 1.5` (default
/// `50`). Momentum compares the current ATR with the previous bar's
/// (`> 1.05` accelerating, `< 0.95` decelerating, else stable). Missing
/// samples take the handler's `2.0 / 0.02 / 15.0` fallbacks.
fn volatility_regime_score(
    args: &[Value],
    span: Span,
    env: &mut Env,
    key: SiteKey,
) -> Result<Value, EvalError> {
    check_arity(args, 4, 4, "volatility_regime_score", span)?;
    let atr = last_numeric_of(&args[0]).unwrap_or(2.0);
    let volatility = last_numeric_of(&args[1]).unwrap_or(0.02);
    let vix = last_numeric_of(&args[2]).unwrap_or(15.0);
    let threshold = num_or(&args[3], 50.0);
    let atr_score = (atr * 20.0).min(100.0);
    let vol_score = (volatility * 100.0).min(100.0);
    let vix_score = (vix * 2.0).min(100.0);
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
    let mut st = env.legacy_state(key, || LegacyState::VolatilityRegimeScore {
        prev_atr: None,
    });
    let LegacyState::VolatilityRegimeScore { prev_atr } = &mut *st else {
        return Err(legacy_state_mismatch(
            span,
            "volatility_regime_score",
            "VolatilityRegimeScore",
        ));
    };
    let momentum = match *prev_atr {
        Some(previous) if !previous.is_nan() => {
            if atr > previous * 1.05 {
                "accelerating"
            } else if atr < previous * 0.95 {
                "decelerating"
            } else {
                "stable"
            }
        }
        _ => "stable",
    };
    *prev_atr = Some(atr);
    Ok(mixed_array(vec![
        str_value(regime),
        to_value(volatility_score),
        str_value(momentum),
    ]))
}

// ─────────────────────────── helpers ───────────────────────────

/// PYNE `_SERIES_MAX`: handler helpers cap a materialized history at 256
/// samples, so an array argument is truncated the same way here.
const SERIES_MAX: usize = 256;

/// Build a `Value::Array` from mixed values: the positional stand-in for a
/// PYNE handler's `dict` return (the engine's multi-output convention).
fn mixed_array(values: Vec<Value>) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(values)))
}

fn str_value(s: &str) -> Value {
    Value::Str(std::rc::Rc::from(s))
}

/// Current scalar of a series argument, else the value itself (PYNE's
/// `_series_last`).
fn current_value(v: &Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        other => other.clone(),
    }
}

/// Last numeric sample of an array (chronological, last = current) or a
/// scalar/series current value; `None` when the list is empty or the sample is
/// `na`/non-numeric. This is PYNE's `isinstance(xs[-1], (int, float))` guard.
fn last_numeric_of(v: &Value) -> Option<f64> {
    match v {
        Value::Array(items) => items
            .borrow()
            .last()
            .map(ta::src_val)
            .filter(|x| !x.is_nan()),
        other => {
            let x = ta::src_val(other);
            (!x.is_nan()).then_some(x)
        }
    }
}

/// Effective history for a list-taking handler: an array argument is used
/// as-is (capped at [`SERIES_MAX`], PYNE's `_as_series`), a series/scalar is
/// appended to the call site's ring and the ring is returned.
fn hist_or_array(arg: &Value, ring: &mut VecDeque<f64>) -> Vec<f64> {
    match arg {
        Value::Array(items) => {
            let all: Vec<f64> = items.borrow().iter().map(ta::src_val).collect();
            let start = all.len().saturating_sub(SERIES_MAX);
            all[start..].to_vec()
        }
        other => {
            push_window(ring, ta::src_val(other), SERIES_MAX);
            ring.iter().copied().collect()
        }
    }
}

/// The last `n` samples of a history (`n` larger than the history → all).
fn last_n(values: &[f64], n: usize) -> Vec<f64> {
    let start = values.len().saturating_sub(n);
    values[start..].to_vec()
}

/// The numeric samples of a list (`na` slots dropped), PYNE's
/// `[x for x in xs if isinstance(x, (int, float))]`.
fn numeric_only(values: &[f64]) -> Vec<f64> {
    values.iter().copied().filter(|v| !v.is_nan()).collect()
}

/// Integral argument at `idx`, or `default` when absent/`na`; a non-integral
/// value is a spanned error (PYNE `_expect_int`).
fn int_or(
    args: &[Value],
    idx: usize,
    default: i64,
    name: &str,
    span: Span,
) -> Result<i64, EvalError> {
    let Some(v) = args.get(idx) else {
        return Ok(default);
    };
    let v = current_value(v);
    match v {
        Value::Na => Ok(default),
        Value::Float(f) if f.is_nan() => Ok(default),
        _ => match period_value(&v) {
            Some(i) => Ok(i),
            None => Err(EvalError::at(
                span,
                format!("`{name}` argument #{} must be an integer", idx + 1),
            )),
        },
    }
}

fn new_sma() -> TaState {
    TaState::Sma {
        buf: VecDeque::new(),
        sum: 0.0,
        nan: 0,
    }
}

fn new_smoothed() -> TaState {
    TaState::Smoothed {
        prev: None,
        seed: Vec::new(),
    }
}

fn new_rsi() -> TaState {
    TaState::Rsi {
        prev: None,
        avg_gain: None,
        avg_loss: None,
        seed_gain: Vec::new(),
        seed_loss: Vec::new(),
    }
}

fn push_window(buf: &mut VecDeque<f64>, v: f64, cap: usize) {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front();
    }
}

fn push_pair_window(buf: &mut VecDeque<(f64, f64)>, v: (f64, f64), cap: usize) {
    buf.push_back(v);
    if buf.len() > cap {
        buf.pop_front();
    }
}

fn push_triple(ring: &mut VecDeque<(f64, f64, f64)>, v: (f64, f64, f64), cap: usize) {
    ring.push_back(v);
    if ring.len() > cap {
        ring.pop_front();
    }
}

/// If `ring` holds a full `2*period + 1` window, return
/// `(center_index, is_high_pivot, is_low_pivot)`.
///
/// The centre is strictly the highest high and/or lowest low of the window
/// (ties break the pivot); any `na` high/low in the window returns `None`.
fn pivot_center(ring: &VecDeque<(f64, f64, f64)>, period: usize) -> Option<(usize, bool, bool)> {
    if ring.len() < 2 * period + 1 {
        return None;
    }
    let center = ring.len() - 1 - period;
    let (ch, cl, _) = ring[center];
    let mut is_high = true;
    let mut is_low = true;
    for (i, &(h, l, _)) in ring.iter().enumerate() {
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

/// Maximum of the last `n` samples, skipping `na`; `None` when the window is
/// short or entirely `na` (matches `ta.highest`/PYNE's sliding maximum).
fn window_max(buf: &VecDeque<f64>, n: usize) -> Option<f64> {
    if buf.len() < n {
        return None;
    }
    let mut best: Option<f64> = None;
    for &v in buf.iter().skip(buf.len() - n) {
        if v.is_nan() {
            continue;
        }
        best = Some(match best {
            Some(b) => b.max(v),
            None => v,
        });
    }
    best
}

/// Minimum of the last `n` samples, skipping `na`; mirror of [`window_max`].
fn window_min(buf: &VecDeque<f64>, n: usize) -> Option<f64> {
    if buf.len() < n {
        return None;
    }
    let mut best: Option<f64> = None;
    for &v in buf.iter().skip(buf.len() - n) {
        if v.is_nan() {
            continue;
        }
        best = Some(match best {
            Some(b) => b.min(v),
            None => v,
        });
    }
    best
}

fn mean(buf: &VecDeque<f64>) -> f64 {
    buf.iter().sum::<f64>() / buf.len() as f64
}

/// Build a `Value::Array` from floats (`NaN` → `na`).
fn number_array(values: &[f64]) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        values.iter().map(|&v| to_value(v)).collect(),
    )))
}

/// Current true range from the OHLCV context: `max(h-l, |h-prevClose|,
/// |l-prevClose|)`, `h-l` on the first bar (matches `ta.tr`).
fn bar_tr(env: &Env) -> f64 {
    let high = context_value(env, "high");
    let low = context_value(env, "low");
    if high.is_nan() || low.is_nan() {
        return f64::NAN;
    }
    let prev_close = context_prev(env, "close");
    if prev_close.is_nan() {
        high - low
    } else {
        (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs())
    }
}

/// The value `name` had one bar ago; `na` when it is not a series or is out
/// of range.
fn context_prev(env: &Env, name: &str) -> f64 {
    match env.get(name) {
        Some(Value::Series(s)) => s.at(1),
        _ => f64::NAN,
    }
}

/// String argument at `idx`, or `default` when absent/`na`; a non-string is a
/// spanned error.
fn string_arg(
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

/// Flatten an array argument to `f64` (`na`/non-numeric → `NaN`); a scalar is
/// a one-element vector (PYNE wraps non-list arguments).
fn numeric_vec(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(items) => items.borrow().iter().map(ta::src_val).collect(),
        other => vec![ta::src_val(other)],
    }
}

fn to_value(f: f64) -> Value {
    if f.is_nan() {
        Value::Na
    } else {
        Value::Float(f)
    }
}

/// Numeric argument, or `default` when it is `na`/non-numeric. Series read
/// their current bar (the heuristic handlers' `_series_last` contract).
fn num_or(v: &Value, default: f64) -> f64 {
    let x = ta::src_val(v);
    if x.is_nan() {
        default
    } else {
        x
    }
}

/// Sum of the finite samples in a window (missing samples contribute nothing).
fn sum_valid(buf: &VecDeque<f64>) -> f64 {
    buf.iter().filter(|v| !v.is_nan()).sum()
}

/// `na`/NaN → 0, matching PYNE's non-numeric coercion in the volume handlers.
fn nan_zero(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

/// `str()`-ish scalar text for `tickerid`: strings as-is, ints/bools via the
/// Pine spellings, floats with a trailing `.0` for integral values, `na` → "".
fn scalar_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) if f.is_nan() => String::new(),
        Value::Float(f) if f.fract() == 0.0 => format!("{f:.1}"),
        Value::Float(f) => format!("{f}"),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Na => String::new(),
        Value::Series(s) => scalar_text(&s.current_value()),
        _ => String::new(),
    }
}

/// `a - b`, or `na` if either side is `na` (the smoothing steps return
/// `Float` or `Na` only).
fn subtract(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => to_value(x - y),
        _ => Value::Na,
    }
}

/// Deep clone for the per-bar memo: arrays would otherwise share their inner
/// `Rc<RefCell<Vec<Value>>>` between the memo and the caller.
fn clone_value(v: &Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
            items.borrow().iter().map(clone_value).collect(),
        ))),
        other => other.clone(),
    }
}

fn context_value(env: &Env, name: &str) -> f64 {
    env.get(name).map(ta::src_val).unwrap_or(f64::NAN)
}

/// Current `hl2`; falls back to `(high + low) / 2` when the derived series is
/// not bound (single-shot `eval_script` has no OHLCV context).
fn hl2_value(env: &Env) -> f64 {
    if let Some(v) = env.get("hl2") {
        let x = ta::src_val(v);
        if !x.is_nan() {
            return x;
        }
    }
    let high = env.get("high").map(ta::src_val).unwrap_or(f64::NAN);
    let low = env.get("low").map(ta::src_val).unwrap_or(f64::NAN);
    (high + low) * 0.5
}

/// Integral value of a period argument, or `None` when it is `na`/fractional/
/// non-numeric (callers turn `None` into a spanned error).
fn period_value(v: &Value) -> Option<i64> {
    let f = match v {
        Value::Int(i) => return Some(*i),
        Value::Float(f) => *f,
        Value::Series(s) => s.current(),
        _ => return None,
    };
    if f.is_finite() && f.fract() == 0.0 {
        Some(f as i64)
    } else {
        None
    }
}

/// Period argument at `idx`, or `default` when absent. Integral `< 1` is
/// reported as `0` (caller returns `na`); anything non-integral is an error.
fn period_arg(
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

/// Numeric argument at `idx`, or `default` when absent/`na`. Series use their
/// current bar; bool/string/other are a spanned error.
fn number_arg(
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

#[cfg(test)]
mod tests {
    use super::{builtin_tag, LEGACY_NAMES};

    /// Pins the `builtin_tag` tag table against `LEGACY_NAMES`: every name
    /// the engine reports as a legacy builtin must resolve through the
    /// table. If the two drift, this fails — which is what makes the
    /// sync guard in `builtin_tag` an unreachable path in practice
    /// rather than a silent gap.
    #[test]
    fn tag_table_matches_names() {
        assert_eq!(LEGACY_NAMES.len(), 97);
        for name in LEGACY_NAMES {
            assert_eq!(
                builtin_tag(name),
                Some(match *name {
                    "ao" => "legacy.ao",
                    "apo" => "legacy.apo",
                    "aroon" => "legacy.aroon",
                    "bb_pct" => "legacy.bb_pct",
                    "cmo" => "legacy.cmo",
                    "dev" => "legacy.dev",
                    "dpo" => "legacy.dpo",
                    "emv" => "legacy.emv",
                    "stochrsi" => "legacy.stochrsi",
                    "uo" => "legacy.uo",
                    "kst" => "legacy.kst",
                    "klinger" => "legacy.klinger",
                    "donchian" => "legacy.donchian",
                    "ichimoku" => "legacy.ichimoku",
                    "cmf" => "legacy.cmf",
                    "garman_klass" => "legacy.garman_klass",
                    "parkinson" => "legacy.parkinson",
                    "atr_normalized" => "legacy.atr_normalized",
                    "sma_weighted" => "legacy.sma_weighted",
                    "beta" => "legacy.beta",
                    "r_squared" => "legacy.r_squared",
                    "kurtosis" => "legacy.kurtosis",
                    "skewness" => "legacy.skewness",
                    "expected_value" => "legacy.expected_value",
                    "stoch_smooth" => "legacy.stoch_smooth",
                    "rsi_divergence" => "legacy.rsi_divergence",
                    "momentum_divergence" => "legacy.momentum_divergence",
                    "fractal" => "legacy.fractal",
                    "zigzag" => "legacy.zigzag",
                    "engulfing" => "legacy.engulfing",
                    "hammer" => "legacy.hammer",
                    "inside_bar_pattern" => "legacy.inside_bar_pattern",
                    "double_top_bottom" => "legacy.double_top_bottom",
                    "gap_detector" => "legacy.gap_detector",
                    "cumulative_delta" => "legacy.cumulative_delta",
                    "atr_stop" => "legacy.atr_stop",
                    "alert" => "legacy.alert",
                    "box" => "legacy.box",
                    "adx" => "legacy.adx",
                    "fixnan" => "legacy.fixnan",
                    "tickerid" => "legacy.tickerid",
                    "macd_signal" => "legacy.macd_signal",
                    "trend_strength" => "legacy.trend_strength",
                    "risk_reward_ratio" => "legacy.risk_reward_ratio",
                    "liquidity_score" => "legacy.liquidity_score",
                    "volume_momentum" => "legacy.volume_momentum",
                    "momentum_filter" => "legacy.momentum_filter",
                    "kelly_criterion" => "legacy.kelly_criterion",
                    "position_sizing" => "legacy.position_sizing",
                    "order_flow_imbalance" => "legacy.order_flow_imbalance",
                    "profit_lock_level" => "legacy.profit_lock_level",
                    "probability_of_movement" => "legacy.probability_of_movement",
                    "mean_reversion_score" => "legacy.mean_reversion_score",
                    "fear_greed_index" => "legacy.fear_greed_index",
                    "gamma_levels" => "legacy.gamma_levels",
                    "acceleration_factor" => "legacy.acceleration_factor",
                    "bid_ask_imbalance" => "legacy.bid_ask_imbalance",
                    "breakeven_level" => "legacy.breakeven_level",
                    "pullback_bounce_level" => "legacy.pullback_bounce_level",
                    "risk_reward_asymmetry" => "legacy.risk_reward_asymmetry",
                    "spread_analysis" => "legacy.spread_analysis",
                    "trailing_exit_level" => "legacy.trailing_exit_level",
                    "volume_profile_high" => "legacy.volume_profile_high",
                    "volume_profile_low" => "legacy.volume_profile_low",
                    "breakout_detection" => "legacy.breakout_detection",
                    "divergence_detector" => "legacy.divergence_detector",
                    "ema_cross_signal" => "legacy.ema_cross_signal",
                    "strategy_score" => "legacy.strategy_score",
                    "trend_confirmation_score" => "legacy.trend_confirmation_score",
                    "volume_weighted_momentum" => "legacy.volume_weighted_momentum",
                    "volume_thrust" => "legacy.volume_thrust",
                    "comovement" => "legacy.comovement",
                    "crowd_sentiment" => "legacy.crowd_sentiment",
                    "market_condition" => "legacy.market_condition",
                    "max_loss_level" => "legacy.max_loss_level",
                    "smart_money_flow" => "legacy.smart_money_flow",
                    "voi" => "legacy.voi",
                    "volatility_regime" => "legacy.volatility_regime",
                    "advanced_breakout_detector" => "legacy.advanced_breakout_detector",
                    "contrarian_signal" => "legacy.contrarian_signal",
                    "correlation_filter" => "legacy.correlation_filter",
                    "drawdown_recovery_level" => "legacy.drawdown_recovery_level",
                    "economic_impact_score" => "legacy.economic_impact_score",
                    "employment_cycle_indicator" => "legacy.employment_cycle_indicator",
                    "gdp_growth_proxy" => "legacy.gdp_growth_proxy",
                    "inflation_proxy_indicator" => "legacy.inflation_proxy_indicator",
                    "intelligent_strategy_synthesizer" => "legacy.intelligent_strategy_synthesizer",
                    "market_structure_pivot" => "legacy.market_structure_pivot",
                    "market_timing_index" => "legacy.market_timing_index",
                    "mean_reversion_entry" => "legacy.mean_reversion_entry",
                    "multi_timeframe_signal" => "legacy.multi_timeframe_signal",
                    "optimal_entry_zone" => "legacy.optimal_entry_zone",
                    "position_sizing_score" => "legacy.position_sizing_score",
                    "regime_adaptive_signal" => "legacy.regime_adaptive_signal",
                    "rsi_oversold_overbought" => "legacy.rsi_oversold_overbought",
                    "signal_confluence" => "legacy.signal_confluence",
                    "volatility_regime_score" => "legacy.volatility_regime_score",
                    // This test is the check that keeps the sync guard in
                    // `builtin_tag` honest: any drift between LEGACY_NAMES
                    // and the tag table fails here.
                    other => panic!("LEGACY_NAMES entry {other:?} missing from tag table"),
                })
            );
        }
        assert_eq!(builtin_tag("sma"), None);
        assert_eq!(builtin_tag("ao "), None);
    }
}
