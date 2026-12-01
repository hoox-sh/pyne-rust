// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy-indicator shims for the tier-1 compiled backend.
//!
//! The bare PYNE/v3 indicator names (`ao`, `bb_pct`, `cmo`, …) lower to
//! `LoadBuiltin("legacy.<name>")` + `CallDyn`. Inlining ~40 stateful
//! recurrences into CLIF would duplicate `src/eval/legacy.rs`; instead the
//! compiled loop calls one `extern "C"` shim per call site, per bar, which
//! dispatches through the *same* `legacy::call` the VM uses. Fills, state,
//! memoisation, arity/type errors and NaN rules are therefore shared code,
//! not a reimplementation.
//!
//! What the shim needs and gets from [`RunState`]:
//! * the live `Env` (state + memo live there),
//! * the per-run argument scratch (`legacy_args`) written by generated code,
//!   with the argument kinds baked into the [`LegacySite`] plan,
//! * the seed series (`open`/`high`/`low`/`close`/`volume`/`hl2`/…) which
//!   [`super::strategy::pyne_rt_begin_bar`] appends to once per bar, exactly
//!   like the VM's per-bar seed push. Handlers such as `atr_normalized` read
//!   `close[1]`, so a scalar `close` would be wrong — the history matters.
//!
//! Scope: only scalar (float/na) legacy indicators are eligible. Array- and
//! string-returning names (`aroon`, `donchian`, `tickerid`, …) stay
//! ineligible and keep the documented compiled-mode error / `auto` fallback.
//! The shim additionally refuses any non-float result at runtime, so a
//! misclassified name can never produce a silently wrong value.

use crate::eval::{Env, EvalError, Value};

use super::compile::RunState;

/// Maximum number of positional arguments a compiled `legacy.*` call may
/// carry. Every eligible handler takes at most five; the cap keeps the
/// per-run scratch small and fixed.
pub(crate) const MAX_LEGACY_ARGS: usize = 8;

/// Canonical quiet NaN, matching `compile::CANON_NAN` and the ISA flag.
const CANON_NAN: f64 = f64::from_bits(0x7ff8_0000_0000_0000);

/// One compiled-in legacy call site. Arguments are runtime values, so the
/// plan stores only the bare name, span and per-argument lane kinds.
#[derive(Clone, Debug)]
pub(crate) struct LegacySite {
    /// Bare handler name (`"ao"`, not `"legacy.ao"`).
    pub name: &'static str,
    pub span: crate::lexer::Span,
    /// One `value_kind::{F64,I64,BOOL_I8}` byte per positional argument.
    pub kinds: Vec<u8>,
}

/// Scalar (float/na) legacy indicators the compiled backend can represent.
///
/// Deliberately excludes every array/string/bool-returning handler and the
/// identity cast `box`. Names are the bare PYNE tags from
/// `crate::eval::legacy::builtin_tag`.
const SCALAR_LEGACY: &[&str] = &[
    // batch 1–3: core indicators
    "ao",
    "apo",
    "bb_pct",
    "cmo",
    "dev",
    "dpo",
    "emv",
    "stochrsi",
    "uo",
    "kst",
    "klinger",
    "cmf",
    "garman_klass",
    "parkinson",
    "atr_normalized",
    "sma_weighted",
    "beta",
    "r_squared",
    "kurtosis",
    "skewness",
    // batch 4: re-adjudicated trio + patterns
    "rsi_divergence",
    "momentum_divergence",
    "zigzag",
    "engulfing",
    "hammer",
    "inside_bar_pattern",
    "double_top_bottom",
    "gap_detector",
    "cumulative_delta",
    // batch 5: numeric heuristics / aliases
    "adx",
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
    "acceleration_factor",
    // batch 6: numeric aliases of `ta.*` handlers
    "comovement",
    "crowd_sentiment",
    "max_loss_level",
    "smart_money_flow",
    "voi",
];

/// Map a `legacy.<name>` tag to its bare static name when the handler always
/// returns a float/na scalar. `None` means "not in the tier-1 scalar set".
pub(crate) fn scalar_name(tag: &str) -> Option<&'static str> {
    let bare = tag.strip_prefix("legacy.")?;
    SCALAR_LEGACY.iter().copied().find(|name| *name == bare)
}

/// True when `tag` is a `legacy.*` tag with a scalar handler.
pub(crate) fn is_supported_tag(tag: &str) -> bool {
    scalar_name(tag).is_some()
}

/// Append this bar's seed values to the environment's `Series` buffers.
///
/// Mirrors the VM's per-bar seed push (`ir::eval_bars_module_vm`): the same
/// eleven names, the same derived formulas, in the same slot types. Only
/// called when the module actually carries a legacy site, so non-legacy
/// compiled runs pay nothing.
///
/// # Safety
/// `ctx` must point to the live `RunState` for this run, and `env` must be
/// its environment (the one that carries the seed `Series`).
pub(crate) unsafe fn push_bar_seeds(ctx: *const RunState, env: &mut Env, bar: usize) {
    macro_rules! push {
        ($name:literal, $slot:expr) => {
            if let Some(Value::Series(series)) = env.get($name) {
                series.push_slot($slot);
            }
        };
    }

    push!(
        "open",
        crate::eval::Slot::Float(unsafe { *(*ctx).open.add(bar) })
    );
    push!(
        "high",
        crate::eval::Slot::Float(unsafe { *(*ctx).high.add(bar) })
    );
    push!(
        "low",
        crate::eval::Slot::Float(unsafe { *(*ctx).low.add(bar) })
    );
    push!(
        "close",
        crate::eval::Slot::Float(unsafe { *(*ctx).close.add(bar) })
    );
    push!(
        "volume",
        crate::eval::Slot::Float(unsafe { *(*ctx).volume.add(bar) })
    );
    push!(
        "hl2",
        crate::eval::Slot::Float(unsafe { *(*ctx).hl2.add(bar) })
    );
    push!(
        "hlc3",
        crate::eval::Slot::Float(unsafe { *(*ctx).hlc3.add(bar) })
    );
    push!(
        "ohlc4",
        crate::eval::Slot::Float(unsafe { *(*ctx).ohlc4.add(bar) })
    );
    push!(
        "hlcc4",
        crate::eval::Slot::Float(unsafe { *(*ctx).hlcc4.add(bar) })
    );
    push!(
        "time",
        crate::eval::Slot::Int(unsafe { *(*ctx).time.add(bar) })
    );
    push!("bar_index", crate::eval::Slot::Int(bar as i64));
}

/// `rt_legacy(ctx, site, bar_index) -> i32`
///
/// Dispatches one `legacy.*` call through [`crate::eval::legacy::call`].
/// Argument values were written to `RunState::legacy_args` by the generated
/// code; their kinds come from the plan. The result is written to
/// `RunState::legacy_out`. Returns 0 on success, 4 on failure with the error
/// stashed in the shared shim slot (the generated code exits with
/// `JitExit::StrategyShim`, which `run()` maps to that `EvalError`).
///
/// # Safety
/// `ctx` must point to the live `RunState` whose `env` outlives the call,
/// and `(*ctx).legacy_sites` must reference the plan this code was compiled
/// for (owned by the `CompiledModule`, which outlives the call).
#[no_mangle]
pub unsafe extern "C" fn pyne_rt_legacy(ctx: *mut RunState, site: i64, bar_index: i64) -> i32 {
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), EvalError> {
            #[cfg(debug_assertions)]
            {
                let env = unsafe { &*(*ctx).env };
                let ok = env.session_ptr() == Some(unsafe { (*ctx).session })
                    && env.session_generation() == unsafe { (*ctx).session_gen };
                assert!(
                    ok,
                    "compiled shim: stale session pointer in RunState (P1-2)"
                );
            }
            let env = unsafe { &mut *(*ctx).env };
            let sites = unsafe { &*(*ctx).legacy_sites };
            let Some(site) = sites.get(site as usize) else {
                return Err(EvalError {
                    message: format!("legacy shim: site index {site} out of range"),
                    span: None,
                });
            };
            let mut args = Vec::with_capacity(site.kinds.len());
            for (i, &kind) in site.kinds.iter().enumerate() {
                let raw = unsafe { (*ctx).legacy_args[i] };
                let value = match kind {
                    super::value_kind::F64 => {
                        if raw.is_nan() {
                            Value::Na
                        } else {
                            Value::Float(raw)
                        }
                    }
                    super::value_kind::I64 => Value::Int(raw.to_bits() as i64),
                    super::value_kind::BOOL_I8 => Value::Bool(raw.to_bits() != 0),
                    other => {
                        return Err(EvalError {
                            message: format!("legacy shim: unknown argument kind {other}"),
                            span: Some(site.span),
                        })
                    }
                };
                args.push(value);
            }
            let value = crate::eval::legacy::call(site.name, &args, site.span, env)?;
            let out = match value {
                Value::Na => CANON_NAN,
                Value::Float(f) => f,
                other => {
                    return Err(EvalError {
                        message: format!(
                            "legacy `{}` returned {} which tier 1 cannot represent as a float; \
                         this call must stay on the VM",
                            site.name,
                            crate::eval::type_name(&other)
                        ),
                        span: Some(site.span),
                    })
                }
            };
            unsafe { (*ctx).legacy_out = out };
            Ok(())
        }));
    match result {
        Ok(Ok(())) => crate::jit::JitExit::Ok as i32,
        Ok(Err(e)) => {
            super::strategy::store_shim_error(bar_index, e);
            crate::jit::JitExit::StrategyShim as i32
        }
        Err(_) => {
            super::strategy::store_shim_error(
                bar_index,
                EvalError {
                    message: "legacy shim panicked".to_string(),
                    span: None,
                },
            );
            crate::jit::JitExit::StrategyShim as i32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_supported_tag, scalar_name};

    #[test]
    fn scalar_set_covers_ao_and_rejects_arrays() {
        assert_eq!(scalar_name("legacy.ao"), Some("ao"));
        assert_eq!(scalar_name("legacy.bb_pct"), Some("bb_pct"));
        assert!(is_supported_tag("legacy.atr_normalized"));
        // Array/string/bool handlers stay ineligible.
        assert!(!is_supported_tag("legacy.aroon"));
        assert!(!is_supported_tag("legacy.donchian"));
        assert!(!is_supported_tag("legacy.tickerid"));
        assert!(!is_supported_tag("legacy.market_condition"));
        assert!(!is_supported_tag("legacy.breakout_detection"));
        assert!(!is_supported_tag("strategy.entry"));
    }
}
