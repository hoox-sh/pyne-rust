// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators: `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev`.
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5, so `hl2 == close`. Expected values are hand-derived
//! and cross-checked against the PYNE 0.7.6 reference handlers
//! (`pynescript/ast/evaluator/builtins/technical_submodules/*`) driven with
//! the same per-bar prefixes:
//!   ao     = sma(hl2, fast) - sma(hl2, slow); na until the slow window fills
//!   apo    = ema(src, fast) - ema(src, slow); na until both EMAs seed
//!   aroon  = [down, up] over a length+1 window, first-occurrence extremes
//!   bb_pct = clamp(0,100, 100*(close-lower)/(upper-lower)); flat → 50
//!   cmo    = 100*(up-down)/(up+down) over length+1 samples; zero denom → 0
//!   dev    = mean absolute deviation over length samples
//!
//! The legacy tags are interpreter-only: the IR lowerer has no `legacy.*`
//! knowledge and `src/ir/**` is out of this card's scope, so these tests run
//! through `eval_bars` (the wiring point the card asks for).

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

/// Same fixture with bar 3 (index 3) na in open/high/low/close.
fn bars_na_bar3() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, f64::NAN, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            if c.is_nan() {
                Bar::new(
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    400.0,
                    (i as i64 + 1) * 1000,
                )
            } else {
                Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000)
            }
        })
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    run_bars(src, &bars())
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    run_err_bars(src, &bars())
}

fn run_err_bars(src: &str, bars: &[Bar]) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_err()
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn assert_series(actual: &[Value], expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        if *want == "na" {
            assert!(
                matches!(got, Value::Na),
                "bar {i}: expected na, got {got:?}"
            );
            continue;
        }
        let want: f64 = want.parse().expect("bad literal");
        match num(got) {
            Some(f) => assert!((f - want).abs() < 1e-6, "bar {i}: got {f}, want {want}"),
            None => panic!("bar {i}: expected number {want}, got {got:?}"),
        }
    }
}

/// `aroon` returns `[down, up]`; accept `na` during warm-up.
fn assert_pairs(actual: &[Value], expected: &[&[&str]]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        match got {
            Value::Na => assert!(
                want.iter().all(|w| *w == "na"),
                "bar {i}: expected a pair, got na"
            ),
            Value::Array(items) => {
                let items = items.borrow();
                assert_eq!(items.len(), want.len(), "bar {i}: arity");
                for (j, (g, w)) in items.iter().zip(want.iter()).enumerate() {
                    if *w == "na" {
                        assert!(
                            matches!(g, Value::Na),
                            "bar {i} elem {j}: expected na, got {g:?}"
                        );
                    } else {
                        let wv: f64 = w.parse().expect("bad literal");
                        let gv = num(g)
                            .unwrap_or_else(|| panic!("bar {i} elem {j}: not a number: {g:?}"));
                        assert!(
                            (gv - wv).abs() < 1e-6,
                            "bar {i} elem {j}: got {gv}, want {wv}"
                        );
                    }
                }
            }
            other => panic!("bar {i}: expected array or na, got {other:?}"),
        }
    }
}

// ─────────────────────────── ao ───────────────────────────

#[test]
fn ao_values() {
    assert_series(
        &run("ao(2, 3)\n"),
        &["na", "na", "5.0", "5.0", "2.5", "-5.0", "-5.0", "4.166667"],
    );
}

#[test]
fn ao_default_slow_never_fills_on_eight_bars() {
    assert_series(&run("ao()\n"), &["na"; 8]);
    assert_series(&run("ao(2)\n"), &["na"; 8]);
}

#[test]
fn ao_zero_length_is_na_not_error() {
    assert_series(&run("ao(0, 3)\n"), &["na"; 8]);
    assert_series(&run("ao(2, -3)\n"), &["na"; 8]);
}

#[test]
fn ao_arity_and_length_errors() {
    let err = run_err("ao(1, 2, 3)\n");
    assert!(err.message.contains("takes 0..=2"), "{err}");
    assert!(err.span.is_some(), "arity error must carry a span");

    let err = run_err("ao(2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some(), "length error must carry a span");
}

// ─────────────────────────── apo ───────────────────────────

#[test]
fn apo_values() {
    assert_series(
        &run("apo(close, 2, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "10.0",
            "6.0",
            "-1.733333",
            "-0.151111",
            "1.538963",
        ],
    );
}

#[test]
fn apo_default_slow_never_seeds_on_eight_bars() {
    assert_series(&run("apo(close)\n"), &["na"; 8]);
}

#[test]
fn apo_requires_a_source_and_rejects_extra_args() {
    let err = run_err("apo()\n");
    assert!(err.message.contains("takes 1..=3"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("apo(close, 2, 4, 5)\n");
    assert!(err.message.contains("takes 1..=3"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("apo(close, 2.5, 4)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── aroon ───────────────────────────

#[test]
fn aroon_values() {
    assert_pairs(
        &run("aroon(2)\n"),
        &[
            &["na", "na"],
            &["na", "na"],
            &["0.0", "100.0"],
            &["0.0", "100.0"],
            &["0.0", "50.0"],
            &["100.0", "0.0"],
            &["50.0", "0.0"],
            &["0.0", "100.0"],
        ],
    );
}

#[test]
fn aroon_default_never_fills_on_eight_bars() {
    assert_pairs(
        &run("aroon()\n"),
        &[
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
        ],
    );
}

#[test]
fn aroon_arity_and_length_errors() {
    let err = run_err("aroon(1, 2)\n");
    assert!(err.message.contains("takes 0..=1"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("aroon(2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn aroon_strict_on_na_window() {
    // Any na high/low in the length+1 window yields na; the pair recovers
    // once the window is clean again.
    assert_pairs(
        &run_bars("aroon(2)\n", &bars_na_bar3()),
        &[
            &["na", "na"],
            &["na", "na"],
            &["0.0", "100.0"],
            &["na", "na"],
            &["na", "na"],
            &["na", "na"],
            &["50.0", "0.0"],
            &["0.0", "100.0"],
        ],
    );
}

// ─────────────────────────── bb_pct ───────────────────────────

#[test]
fn bb_pct_values() {
    assert_series(
        &run("bb_pct(3, 2.0)\n"),
        &[
            "na",
            "na",
            "80.618622",
            "80.618622",
            "50.0",
            "15.281746",
            "50.0",
            "76.726124",
        ],
    );
}

#[test]
fn bb_pct_default_mult_matches_explicit() {
    assert_series(
        &run("bb_pct(3)\n"),
        &[
            "na",
            "na",
            "80.618622",
            "80.618622",
            "50.0",
            "15.281746",
            "50.0",
            "76.726124",
        ],
    );
}

#[test]
fn bb_pct_flat_window_is_fifty() {
    // length 1 → sma == close, stdev == 0, so upper == lower → 50.0.
    assert_series(&run("bb_pct(1, 2.0)\n"), &["50.0"; 8]);
}

#[test]
fn bb_pct_tracked_mult_matches_scalar() {
    assert_series(
        &run("m = 2.0\nbb_pct(3, m)\n"),
        &[
            "na",
            "na",
            "80.618622",
            "80.618622",
            "50.0",
            "15.281746",
            "50.0",
            "76.726124",
        ],
    );
}

#[test]
fn bb_pct_strict_on_na_window() {
    assert_series(
        &run_bars("bb_pct(3, 2.0)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "80.618622",
            "na",
            "na",
            "na",
            "50.0",
            "76.726124",
        ],
    );
}

#[test]
fn bb_pct_arity_and_length_errors() {
    let err = run_err("bb_pct(3, 2.0, 1)\n");
    assert!(err.message.contains("takes 0..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("bb_pct(2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("bb_pct(3, true)\n");
    assert!(err.message.contains("must be a number"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── cmo ───────────────────────────

#[test]
fn cmo_values() {
    assert_series(
        &run("cmo(close, 2)\n"),
        &[
            "na",
            "na",
            "100.0",
            "100.0",
            "33.333333",
            "-100.0",
            "-33.333333",
            "100.0",
        ],
    );
}

#[test]
fn cmo_default_length_never_fills_on_eight_bars() {
    assert_series(&run("cmo(close)\n"), &["na"; 8]);
}

#[test]
fn cmo_zero_denominator_is_zero() {
    // Constant source → every delta is 0 → denom 0 → 0.0 once warm.
    assert_series(
        &run("cmo(close * 0, 2)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn cmo_strict_on_na_window() {
    assert_series(
        &run_bars("cmo(close, 2)\n", &bars_na_bar3()),
        &["na", "na", "100.0", "na", "na", "na", "-33.333333", "100.0"],
    );
}

#[test]
fn cmo_requires_a_source_and_rejects_extra_args() {
    let err = run_err("cmo()\n");
    assert!(err.message.contains("takes 1..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("cmo(close, 2, 3)\n");
    assert!(err.message.contains("takes 1..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("cmo(close, 2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── dev ───────────────────────────

#[test]
fn dev_values() {
    assert_series(
        &run("dev(close, 3)\n"),
        &[
            "na", "na", "6.666667", "6.666667", "3.333333", "10.0", "6.666667", "5.555556",
        ],
    );
}

#[test]
fn dev_default_length_never_fills_on_eight_bars() {
    assert_series(&run("dev(close)\n"), &["na"; 8]);
}

#[test]
fn dev_strict_on_na_window() {
    assert_series(
        &run_bars("dev(close, 3)\n", &bars_na_bar3()),
        &[
            "na", "na", "6.666667", "na", "na", "na", "6.666667", "5.555556",
        ],
    );
}

#[test]
fn dev_zero_length_is_na_not_error() {
    assert_series(&run("dev(close, 0)\n"), &["na"; 8]);
    assert_series(&run("dev(close, -3)\n"), &["na"; 8]);
}

#[test]
fn dev_requires_a_source_and_rejects_extra_args() {
    let err = run_err("dev()\n");
    assert!(err.message.contains("takes 1..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("dev(close, 2, 3)\n");
    assert!(err.message.contains("takes 1..=2"), "{err}");
    assert!(err.span.is_some());

    let err = run_err("dev(close, 2.5)\n");
    assert!(err.message.contains("must be a positive integer"), "{err}");
    assert!(err.span.is_some());
}

// ─────────────────────────── wiring ───────────────────────────

#[test]
fn user_function_shadows_legacy_builtin() {
    // A user-defined `ao` wins over the bare builtin (PYNE `_SITE_B`).
    assert_series(&run("ao(a, b) => 42.0\nao(2, 3)\n"), &["42.0"; 8]);
}

#[test]
fn non_function_binding_loses_to_legacy_builtin() {
    // A non-function binding of the same name does not shadow the builtin.
    assert_series(
        &run("ao = 7.0\nao(2, 3)\n"),
        &["na", "na", "5.0", "5.0", "2.5", "-5.0", "-5.0", "4.166667"],
    );
}

#[test]
fn legacy_rejects_named_arguments() {
    let err = run_err("ao(fast = 2)\n");
    assert!(
        err.message.contains("does not accept named arguments"),
        "{err}"
    );
    assert!(err.span.is_some());

    let err = run_err("bb_pct(length = 3)\n");
    assert!(
        err.message.contains("does not accept named arguments"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn distinct_call_sites_have_independent_state() {
    // Two sites must each advance once per bar; if they shared state the
    // second call would be one bar ahead and the difference would not be 0.
    assert_series(
        &run("ao(2, 3) - ao(2, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn same_site_twice_in_one_bar_is_memoized() {
    // The loop re-executes the same `ao` site twice per bar; the per-bar memo
    // must return the cached value without advancing state, so the result
    // matches a single call.
    let looped = run("x = 0.0\nfor i = 0 to 1\n    x := ao(2, 3)\nx\n");
    let single = run("ao(2, 3)\n");
    assert_series(
        &looped,
        &["na", "na", "5.0", "5.0", "2.5", "-5.0", "-5.0", "4.166667"],
    );
    assert_eq!(looped.len(), single.len());
}
