// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Strategy-call shims for the tier-1 compiled backend (phase 6b).
//!
//! The compiled loop calls three `extern "C"` shims per bar for
//! `strategy.*` work:
//! * [`pyne_rt_begin_bar`] — once per bar, before the script body:
//!   fills resting orders at this bar's open (`strategy.begin_bar`) and
//!   marks equity on the bar, exactly like the VM's per-bar prelude.
//! * [`pyne_rt_end_bar`] — after the body: equity mark-to-market.
//! * [`pyne_rt_strategy`] — `strategy.entry` / `strategy.close` calls from
//!   the compiled code, dispatched through the same `strategy::call` the
//!   VM uses, so fills, ordering, pyramiding and error semantics are shared
//!   code, not a reimplementation.
//!
//! The `strategy(...)` declaration is **not** executed per bar like in the
//! VM; it is applied once, before the bar loop, through the same
//! `plots_call("strategy", …)` the VM uses. The VM's own per-bar re-execution
//! is idempotent (`strategy::apply_declaration` overwrites the same state),
//! so applying once yields the identical final state, and identical traces.
//!
//! Safety: no unwinding crosses these FFI boundaries (everything is inside
//! `catch_unwind`). Failures set a thread-local error and return a non-zero
//! code; the compiled code converts that into its own exit path and
//! `run()` into an `EvalError` with the original span.

use std::cell::RefCell;

use crate::eval::{Env, EvalError, Value};

/// One compiled-in strategy call site. All arguments are compile-time
/// constants (enforced by eligibility), so the plan is just boxed values.
#[derive(Clone, Debug)]
pub(crate) enum StrategySite {
    /// `strategy("name", …)` — the declaration. Applied once, before the loop.
    Decl {
        args: Vec<Value>,
        named: Vec<(String, Value)>,
        span: crate::lexer::Span,
    },
    /// A per-bar strategy command (`strategy.entry` / `close` / `exit` /
    /// `order` / `cancel` / `cancel_all` / `close_all`). Dispatched through
    /// the same `strategy::call` the VM uses.
    Call {
        tag: &'static str,
        args: Vec<Value>,
        named: Vec<(String, Value)>,
        span: crate::lexer::Span,
    },
}

thread_local! {
    static SHIM_ERROR: RefCell<Option<EvalError>> = const { RefCell::new(None) };
}

/// Take the error stashed by a failed shim call (if any).
pub(crate) fn take_shim_error() -> Option<EvalError> {
    SHIM_ERROR.with(|e| e.borrow_mut().take())
}

pub(crate) fn store_shim_error(bar: i64, e: EvalError) {
    let wrapped = EvalError {
        message: format!("bar {bar}: {}", e.message),
        span: e.span,
    };
    SHIM_ERROR.with(|slot| *slot.borrow_mut() = Some(wrapped));
}

fn panic_msg(bar: i64) -> i32 {
    SHIM_ERROR.with(|slot| {
        *slot.borrow_mut() = Some(EvalError {
            message: format!("bar {bar}: strategy shim panicked"),
            span: None,
        })
    });
    crate::jit::JitExit::StrategyShim as i32
}

/// Apply the hoisted declaration exactly as the VM's per-bar path would on
/// bar 0 — `plots_call("strategy", …)`, same function, same arguments, same
/// span. Called once, before the bar loop (only when ≥ 1 bar runs).
pub(crate) fn apply_decl(env: &mut Env, site: &StrategySite, bars: usize) -> Result<(), EvalError> {
    let _ = bars;
    let StrategySite::Decl { args, named, span } = site else {
        return Ok(());
    };
    crate::eval::plots_call("strategy", args.clone(), named.clone(), *span, env).map(|_| ())
}

/// P1-2 (phase 8c) / P2-3 (phase 8e): the `RunState` session pointer and
/// the environment's session generation must both still match. Returns
/// `false` on a stale/mismatched session. Checked under
/// `cfg(debug_assertions)` at every shim boundary; a failure panics inside
/// the shim's `catch_unwind`, surfacing as an `EvalError` instead of UB.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
#[inline]
fn session_matches(
    env: &crate::eval::Env,
    stored: *const std::cell::RefCell<crate::eval::BarSession>,
    stored_gen: u64,
) -> bool {
    env.session_ptr() == Some(stored) && env.session_generation() == stored_gen
}

/// `rt_begin_bar(ctx, bar_index) -> i32`
///
/// # Safety
/// `ctx` must point to the live `RunState` whose `env` outlives the call.
#[no_mangle]
pub unsafe extern "C" fn pyne_rt_begin_bar(
    ctx: *mut crate::jit::compile::RunState,
    bar_index: i64,
) -> i32 {
    let bar = bar_index as usize;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(debug_assertions)]
        {
            let env = unsafe { &*(*ctx).env };
            assert!(
                session_matches(env, (*ctx).session, (*ctx).session_gen),
                "compiled shim: stale session pointer in RunState (P1-2)"
            );
        }
        let open = unsafe { *(*ctx).open.add(bar) };
        let high = unsafe { *(*ctx).high.add(bar) };
        let low = unsafe { *(*ctx).low.add(bar) };
        let close = unsafe { *(*ctx).close.add(bar) };
        let time = unsafe { *(*ctx).time.add(bar) };
        let sess = unsafe { &*(*ctx).session };
        sess.borrow_mut()
            .strategy
            .begin_bar(bar, time, open, high, low, close);
        let prev_time = if bar > 0 {
            Some(unsafe { *(*ctx).time.add(bar - 1) })
        } else {
            None
        };
        let env = unsafe { &mut *(*ctx).env };
        env.set_bar_position(bar, prev_time);
        // Legacy handlers read `env.get("close")[1]` (true range, EMV, UO, …),
        // so the compiled run must append the same per-bar seed history the
        // VM builds. Only when the module carries a legacy site.
        if unsafe { (*ctx).legacy_live } != 0 {
            unsafe { super::legacy::push_bar_seeds(ctx, env, bar) };
        }
        crate::jit::JitExit::Ok as i32
    }));
    result.unwrap_or_else(|_| panic_msg(bar_index))
}

/// `rt_end_bar(ctx, bar_index) -> i32`
///
/// # Safety
/// `ctx` must point to the live `RunState` whose `env` outlives the call.
#[no_mangle]
pub unsafe extern "C" fn pyne_rt_end_bar(
    ctx: *mut crate::jit::compile::RunState,
    bar_index: i64,
) -> i32 {
    let bar = bar_index as usize;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(debug_assertions)]
        {
            let env = unsafe { &*(*ctx).env };
            assert!(
                session_matches(env, (*ctx).session, (*ctx).session_gen),
                "compiled shim: stale session pointer in RunState (P1-2)"
            );
        }
        let close = unsafe { *(*ctx).close.add(bar) };
        let sess = unsafe { &*(*ctx).session };
        sess.borrow_mut().strategy.end_bar(close);
        crate::jit::JitExit::Ok as i32
    }));
    result.unwrap_or_else(|_| panic_msg(bar_index))
}

/// `rt_strategy(ctx, site, bar_index) -> i32`
///
/// `site` indexes into the module's [`StrategySite`] plan. Returns 0 on
/// success, 4 on failure with the error stashed in `SHIM_ERROR`.
///
/// # Safety
/// `ctx` must point to the live `RunState` whose `env` outlives the call,
/// and `(*ctx).strategy_sites` must reference the plan this code was compiled
/// for (owned by the `CompiledModule`, which outlives the call).
#[no_mangle]
pub unsafe extern "C" fn pyne_rt_strategy(
    ctx: *mut crate::jit::compile::RunState,
    site: i64,
    bar_index: i64,
) -> i32 {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(debug_assertions)]
        {
            let env = unsafe { &*(*ctx).env };
            assert!(
                session_matches(env, (*ctx).session, (*ctx).session_gen),
                "compiled shim: stale session pointer in RunState (P1-2)"
            );
        }
        let env = unsafe { &mut *(*ctx).env };
        let sites = unsafe { &*(*ctx).strategy_sites };
        let Some(site_kind) = sites.get(site as usize) else {
            return Err(EvalError {
                message: format!("strategy shim: site index {site} out of range"),
                span: None,
            });
        };
        match site_kind {
            StrategySite::Call {
                tag,
                args,
                named,
                span,
            } => crate::eval::strategy_call(tag, args, named.clone(), *span, env),
            // Declaration sites are applied before the loop, never from JIT code.
            StrategySite::Decl { .. } => Ok(Value::Na),
        }
    }));
    match result {
        Ok(Ok(_)) => crate::jit::JitExit::Ok as i32,
        Ok(Err(e)) => {
            store_shim_error(bar_index, e);
            crate::jit::JitExit::StrategyShim as i32
        }
        Err(_) => panic_msg(bar_index),
    }
}

#[cfg(test)]
mod tests {
    use super::session_matches;
    use crate::eval::{BarSession, Env};

    #[test]
    fn stale_session_pointer_is_detected() {
        let mut env_a = Env::new();
        env_a.set_session(std::rc::Rc::new(std::cell::RefCell::new(
            BarSession::with_seed(7),
        )));
        let live = env_a.session_ptr().expect("session installed");
        let gen_a = env_a.session_generation();
        assert!(session_matches(&env_a, live, gen_a));

        // A session from a *different* environment must not match.
        let mut env_b = Env::new();
        env_b.set_session(std::rc::Rc::new(std::cell::RefCell::new(
            BarSession::with_seed(7),
        )));
        let stale = env_b.session_ptr().expect("session installed");
        assert!(!session_matches(&env_a, stale, env_b.session_generation()));

        // Same env, new session: generation bumps, so a stale generation is
        // rejected even if the new session lands on the same address.
        let gen_before = env_a.session_generation();
        env_a.set_session(std::rc::Rc::new(std::cell::RefCell::new(
            BarSession::with_seed(8),
        )));
        assert!(env_a.session_generation() > gen_before);
        assert!(!session_matches(&env_a, live, gen_before));
    }
}
