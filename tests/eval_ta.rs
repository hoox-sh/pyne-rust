// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4h: ta.* core with per-call-site state.
//!
//! Reference values are either (a) computed independently from these fixtures,
//! or (b) taken from PYNE's evaluator driven with a per-bar `PineSeries`
//! feed (see docs/port/slice-4h-handoff.md §oracle). Divergences PYNE≠Pine and
//! PYNE-internal inconsistencies are noted there.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars8() -> Vec<Bar> {
    // close = [10, 20, 30, 40, 35, 15, 25, 30]
    let closes = [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars8()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars8()).unwrap_err()
}

fn expect_value(tok: &str) -> Value {
    match tok {
        "na" => Value::Na,
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => match tok.parse::<i64>() {
            Ok(i) => Value::Int(i),
            Err(_) => Value::Float(tok.parse::<f64>().expect("bad expected literal")),
        },
    }
}

fn close_enough(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => (x - y).abs() < 1e-6 || (x.is_nan() && y.is_nan()),
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => {
            (*x as f64 - y).abs() < 1e-6
        }
        _ => a == b,
    }
}

fn assert_vals(actual: &[Value], expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        let want = expect_value(want);
        assert!(
            close_enough(got, &want),
            "bar {i}: got {got:?}, want {want:?}",
        );
    }
}

// ───────────────────────────────────────────── sma / sma windows

#[test]
fn sma_warmup_and_values() {
    assert_vals(
        &run("ta.sma(close, 3)\n"),
        &["na", "na", "20", "30", "35", "30", "25", "23.333333"],
    );
}

#[test]
fn sma_with_scalar_source() {
    // scalar source: same value every bar
    assert_vals(
        &run("ta.sma(7, 3)\n"),
        &["na", "na", "7", "7", "7", "7", "7", "7"],
    );
}

#[test]
fn sma_window_strictly_last_n() {
    assert_vals(
        &run("ta.sma(close, 2)\n"),
        &["na", "15", "25", "35", "37.5", "25", "20", "27.5"],
    );
}

// ───────────────────────────────────────────── ema / rma

#[test]
fn ema_matches_pine_seed_and_alpha() {
    // seed = SMA(3); alpha = 2/(3+1) = 0.5
    assert_vals(
        &run("ta.ema(close, 3)\n"),
        &["na", "na", "20", "30", "32.5", "23.75", "24.375", "27.1875"],
    );
}

#[test]
fn rma_matches_rma_seed_and_alpha() {
    assert_vals(
        &run("ta.rma(close, 3)\n"),
        &[
            "na",
            "na",
            "20",
            "26.666667",
            "29.444444",
            "24.629630",
            "24.753086",
            "26.502058",
        ],
    );
}

// ───────────────────────────────────────────── stdev

#[test]
fn stdev_population_default() {
    assert_vals(
        &run("ta.stdev(close, 3)\n"),
        &[
            "na",
            "na",
            "8.164966",
            "8.164966",
            "4.082483",
            "10.801234",
            "8.164966",
            "6.236096",
        ],
    );
}

#[test]
fn stdev_p_is_population() {
    assert_vals(
        &run("ta.stdev.p(close, 3)\n"),
        &[
            "na",
            "na",
            "8.164966",
            "8.164966",
            "4.082483",
            "10.801234",
            "8.164966",
            "6.236096",
        ],
    );
}

#[test]
fn stdev_sample_with_biased_false() {
    // sample (n-1): bars 2..8: [10,10,5,13.228756, 10, 7.637626]
    assert_vals(
        &run("ta.stdev(close, 3, false)\n"),
        &["na", "na", "10", "10", "5", "13.228756", "10", "7.637626"],
    );
}

// ───────────────────────────────────────────── highest / lowest

#[test]
fn highest_lowest_windows() {
    assert_vals(
        &run("ta.highest(close, 3)\n"),
        &["na", "na", "30", "40", "40", "40", "35", "30"],
    );
    assert_vals(
        &run("ta.lowest(close, 3)\n"),
        &["na", "na", "10", "20", "30", "15", "15", "15"],
    );
}

#[test]
fn highest_of_window_of_ones() {
    assert_vals(
        &run("ta.highest(close, 1)\n"),
        &["10", "20", "30", "40", "35", "15", "25", "30"],
    );
}

// ───────────────────────────────────────────── change / mom

#[test]
fn change_is_diff_from_prev() {
    assert_vals(
        &run("ta.change(close)\n"),
        &["na", "10", "10", "10", "-5", "-20", "10", "5"],
    );
}

#[test]
fn mom_is_close_minus_n_back() {
    assert_vals(
        &run("ta.mom(close, 3)\n"),
        &["na", "na", "na", "30", "15", "-15", "-15", "-5"],
    );
}

// ───────────────────────────────────────────── crossover / crossunder / cross

#[test]
fn crossover_detects_up_cross() {
    assert_vals(
        &run("ta.crossover(close, 25.0)\n"),
        &[
            "false", "false", "true", "false", "false", "false", "false", "true",
        ],
    );
}

#[test]
fn crossunder_detects_down_cross() {
    assert_vals(
        &run("ta.crossunder(close, 25.0)\n"),
        &[
            "false", "false", "false", "false", "false", "true", "false", "false",
        ],
    );
}

#[test]
fn cross_fires_either_direction() {
    assert_vals(
        &run("ta.cross(close, 25.0)\n"),
        &[
            "false", "false", "true", "false", "false", "true", "false", "true",
        ],
    );
}

#[test]
fn crossover_against_sma_fires() {
    // computed against the same evaluator; state independent per call site
    assert_vals(
        &run("ta.crossover(ta.sma(close, 2), ta.sma(close, 4))\n"),
        &[
            "false", "false", "false", "false", "false", "false", "false", "true",
        ],
    );
}

// ───────────────────────────────────────────── barssince / valuewhen

#[test]
fn barssince_counts_from_last_true() {
    assert_vals(
        &run("ta.barssince(close > 30.0)\n"),
        &["na", "na", "na", "0", "0", "1", "2", "3"],
    );
}

#[test]
fn barssince_never_true_is_na() {
    assert_vals(
        &run("ta.barssince(close > 1000.0)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn valuewhen_returns_latest_occurrence() {
    assert_vals(
        &run("ta.valuewhen(close > 30.0, close, 0)\n"),
        &["na", "na", "na", "40", "35", "35", "35", "35"],
    );
}

#[test]
fn valuewhen_occurrence_one_is_prior_hit() {
    assert_vals(
        &run("ta.valuewhen(close > 30.0, close, 1)\n"),
        &["na", "na", "na", "na", "40", "40", "40", "40"],
    );
}

// ───────────────────────────────────────────── rising / falling

#[test]
fn rising_falling_strict_monotonic_windows() {
    assert_vals(
        &run("ta.rising(close, 2)\n"),
        &[
            "false", "false", "true", "true", "false", "false", "false", "true",
        ],
    );
    assert_vals(
        &run("ta.falling(close, 2)\n"),
        &[
            "false", "false", "false", "false", "false", "true", "false", "false",
        ],
    );
}

// ───────────────────────────────────────────── tr / atr / rsi

#[test]
fn tr_uses_high_low_prev_close() {
    // bar 0: h-l; later bars max(h-l, |h-pc|, |l-pc|)
    assert_vals(
        &run("ta.tr()\n"),
        &["3", "11.5", "11.5", "11.5", "6.5", "21.5", "11.5", "6.5"],
    );
}

#[test]
fn atr_is_rma_of_tr() {
    assert_vals(
        &run("ta.atr(3)\n"),
        &[
            "na",
            "na",
            "8.666667",
            "9.611111",
            "8.574074",
            "12.882716",
            "12.421811",
            "10.447874",
        ],
    );
}

#[test]
fn rsi3_values() {
    assert_vals(
        &run("ta.rsi(close, 3)\n"),
        &[
            "na",
            "na",
            "na",
            "100",
            "80",
            "36.363636",
            "54.838710",
            "62.913907",
        ],
    );
}

#[test]
fn rsi14_not_enough_warmup() {
    assert_vals(
        &run("ta.rsi(close, 14)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

// ───────────────────────────────────────────── call-site independence + memo

#[test]
fn two_call_sites_same_args_are_independent() {
    // if the two sites shared state, the fill order would corrupt both.
    // na == na is false in this evaluator, so gate bar 0 on na() explicitly.
    let out = run("a = ta.sma(close, 2)\nb = ta.sma(close, 2)\n(na(a) and na(b)) or a == b\n");
    for v in out {
        assert_eq!(v, Value::Bool(true));
    }
}

#[test]
fn double_eval_same_site_is_memoized() {
    // f() evaluates the ta.sma call twice per bar; memo must prevent advancing twice per bar
    let out = run("f() => ta.sma(close, 2)\na = f()\nb = f()\na + b\n");
    // expected: 2 * sma(close, 2) per bar
    let expected = [30.0, 30.0, 50.0, 70.0, 75.0, 50.0, 40.0, 55.0]; // 2 * [15, 25, 35, 37.5, 25, 20, 27.5] shifted: bar0=na*2=na
    for (i, v) in out.iter().enumerate() {
        if i == 0 {
            assert!(matches!(v, Value::Na));
        } else {
            assert_eq!(*v, Value::Float(expected[i]), "bar {i}");
        }
    }
}

#[test]
fn state_is_fresh_per_eval_bars_run() {
    let first = run("ta.sma(close, 3)\n");
    let second = run("ta.sma(close, 3)\n");
    for (a, b) in first.iter().zip(second.iter()) {
        assert!(close_enough(a, b));
    }
}

#[test]
fn two_functions_get_independent_state() {
    let out = run("f() => ta.sma(close, 2)\ng() => ta.sma(close, 2)\n[f(), g()]\n");
    for (i, v) in out.into_iter().enumerate() {
        match v {
            Value::Array(pair) => {
                let pair = pair.borrow();
                assert!(close_enough(&pair[0], &pair[1]), "bar {i}: {pair:?}");
            }
            other => panic!("expected array, got {other:?}"),
        }
    }
}

// ───────────────────────────────────────────── input.source

#[test]
fn input_source_passes_through() {
    let a = run("s = input.source(close)\nta.sma(s, 2)\n");
    let b = run("ta.sma(close, 2)\n");
    for (x, y) in a.iter().zip(b.iter()) {
        assert!(close_enough(x, y), "{x:?} vs {y:?}");
    }
    assert!(run("s = input.source(7)\ns\n")
        .iter()
        .all(|v| matches!(v, Value::Int(7))));
}

// ───────────────────────────────────────────── errors

#[test]
fn unknown_ta_member_errors_with_span() {
    let err = run_err("ta.nosuch(close)\n");
    assert!(
        err.message.contains("ta.nosuch") || err.message.contains("unknown member"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn sma_needs_two_args() {
    let err = run_err("ta.sma(close)\n");
    assert!(
        err.message.contains("length") || err.message.contains("source"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn sma_rejects_bad_length() {
    let err = run_err("ta.sma(close, 0)\n");
    assert!(
        err.message.contains("positive integer") || err.message.contains("length"),
        "{err}"
    );
    let err = run_err("ta.sma(close, 'x')\n");
    assert!(err.message.contains("length"), "{err}");
    let err = run_err("ta.sma(close, na)\n");
    assert!(err.message.contains("length"), "{err}");
}

#[test]
fn cross_requires_two_args() {
    let err = run_err("ta.cross(close)\n");
    assert!(err.message.contains("2"), "{err}");
}

#[test]
fn tr_rejects_args() {
    let err = run_err("ta.tr(close)\n");
    assert!(err.message.contains("no arguments"), "{err}");
}

#[test]
fn stdev_rejects_third_non_bool() {
    let err = run_err("ta.stdev(close, 3, \"x\")\n");
    assert!(err.message.contains("biased"), "{err}");
}

#[test]
fn stdev_p_member_call_works() {
    assert_vals(
        &run("ta.stdev.p(close, 3)\n"),
        &[
            "na",
            "na",
            "8.164966",
            "8.164966",
            "4.082483",
            "10.801234",
            "8.164966",
            "6.236096",
        ],
    );
}

#[test]
fn valuewhen_rejects_bad_occurrence() {
    let err = run_err("ta.valuewhen(close > 30, close, 'x')\n");
    assert!(err.message.contains("occurrence"), "{err}");
}

#[test]
fn atr_rejects_bad_length() {
    let err = run_err("ta.atr(0)\n");
    assert!(
        err.message.contains("positive") || err.message.contains("length"),
        "{err}"
    );
}

// ───────────────────────────────────────────── na interplay

#[test]
fn na_source_gives_na_and_recovers() {
    // na literal in the middle: sma window containing na yields na, then recovers
    assert_vals(
        &run("x = na\nif bar_index == 2\n    x := close\nelse\n    x := na\nta.sma(x, 2)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn na_source_sma_recovers_after_window_clears() {
    // one na value at bar 4: sma3 → na at bars 4..6, recovers at 7
    let script = "x = bar_index == 4 ? na : close\nta.sma(x, 3)\n";
    assert_vals(
        &run(script),
        &["na", "na", "20", "30", "na", "na", "na", "23.333333"],
    );
}

#[test]
fn crossover_with_na_operand_is_false() {
    assert_vals(
        &run("a = bar_index == 3 ? na : close\nta.crossover(a, 25.0)\n"),
        &[
            "false", "false", "true", "false", "false", "false", "false", "true",
        ],
    );
}
