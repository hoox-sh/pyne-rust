// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7e: ta.sar and ta.pivotlow/ta.pivothigh.
//!
//! Oracle: the PYNE bar-mode incremental kernels (`_sar_inc_update`,
//! `_pivothigh_inc_update`/`_pivotlow_inc_update`) driven one bar at a time.
//! Expected series were generated with the repo-pinned `pynescript` package.
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5 (same fixture as tests/eval_ta_tail.rs).
//!
//! Notes on pinned behavior:
//! - `ta.sar` seed bar (first valid bar) yields na; the next bar emits the seed
//!   value (that bar's low); from the third bar the Wilder step applies with
//!   EP/AF updated before the reversal check and the clamp to the previous
//!   two bars on non-reversal bars. na high/low holds the previous sar
//!   (post-seed) and is skipped pre-seed; na on the second bar still emits
//!   the seed, with a 0.0 clamp window (PYNE `except: 0.0` quirk, pinned here).
//! - `ta.pivothigh`/`ta.pivotlow` confirm `right` bars after the pivot; left
//!   neighbors may tie, right neighbors may not; na neighbors are skipped;
//!   na center yields na; na bars count towards the warm-up.
//! - Negative left/right yields na (PYNE returns na, not an error).

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                100.0 * (i as f64 + 1.0),
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_with_closes(closes: &[f64]) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                100.0 * (i as f64 + 1.0),
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_with_deltas(closes: &[f64], delta: f64) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + delta,
                c - delta,
                c,
                100.0 * (i as f64 + 1.0),
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_on(src: &str, b: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, b).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn assert_series(actual: &[Value], expected: &[Option<f64>]) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "length mismatch: {actual:?} vs {expected:?}"
    );
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        match want {
            None => assert!(
                matches!(got, Value::Na),
                "bar {i}: expected na, got {got:?}"
            ),
            Some(w) => match num(got) {
                Some(f) => assert!((f - w).abs() < 1e-6, "bar {i}: got {f}, want {w}"),
                None => panic!("bar {i}: expected number {w}, got {got:?}"),
            },
        }
    }
}

// ──────────────────────────── ta.sar: oracle values ────────────────────────────

#[test]
fn sar_seed_then_wilder_step_matches_oracle() {
    // seed bar: na; bar 1: seed = low[0]; bars 2+: Wilder step, clamp to the
    // previous two lows on non-reversal bars.
    let out = run("ta.sar(0.02, 0.02, 0.2)\n");
    assert_series(
        &out,
        &[
            None,
            Some(8.5),
            Some(8.5),
            Some(9.42),
            Some(11.3448),
            Some(13.154112),
            Some(13.5),
            Some(13.5),
        ],
    );
}

#[test]
fn sar_long_to_short_flip_matches_oracle() {
    // Strong uptrend then a crash; sar flips long → short at the bar where
    // low < sar; the first short bar emits ep (the prior extreme), and the
    // short-side clamp (max with previous two highs) dominates afterwards.
    let closes: Vec<f64> = vec![10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 8.0, 7.0, 6.0];
    let b = bars_with_deltas(&closes, 1.0);
    let out = run_on("ta.sar(0.02, 0.02, 0.2)\n", &b);
    assert_series(
        &out,
        &[
            None,
            Some(9.0),
            Some(9.0),
            Some(9.24),
            Some(9.7056),
            Some(10.449152),
            Some(11.5042368),
            Some(23.0),
            Some(23.0),
            Some(22.32),
        ],
    );
}

#[test]
fn sar_steady_decline_flip_matches_oracle() {
    // Declining tape from the start: seed on bar 0, emit on bar 1, flip short
    // on bar 2 (low < sar) and ride the trend down.
    let closes: Vec<f64> = vec![50.0, 48.0, 46.0, 44.0, 42.0, 40.0, 38.0, 36.0, 34.0, 32.0];
    let b = bars_with_deltas(&closes, 1.0);
    let out = run_on("ta.sar(0.02, 0.02, 0.2)\n", &b);
    assert_series(
        &out,
        &[
            None,
            Some(49.0),
            Some(51.0),
            Some(50.88),
            Some(50.5648),
            Some(49.990912),
            Some(49.11163904),
            Some(47.900475136),
            Some(46.35241812),
            Some(44.48307958),
        ],
    );
}

#[test]
fn sar_na_bar_holds_previous_sar() {
    // na high on bar 3: post-seed na bar holds the sar and does not advance
    // the clamp window.
    let out = run("h = bar_index == 3 ? na : high\nta.sar(h, low, 0.02, 0.02, 0.2)\n");
    assert_series(
        &out,
        &[
            None,
            Some(8.5),
            Some(8.5),
            Some(8.5),
            Some(9.42),
            Some(11.0448),
            Some(12.572112),
            Some(13.5),
        ],
    );
}

#[test]
fn sar_na_second_bar_emits_seed_with_zero_clamp() {
    // PYNE quirk pinned: an na sample on the emit bar still prints the seed
    // value; the clamp window records 0.0 for the na sample (float(None)
    // TypeError → 0.0 in PYNE's except branch).
    let closes: Vec<f64> = vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
    let b = bars_with_deltas(&closes, 1.5);
    let out = run_on(
        "h = bar_index == 1 ? na : high\nta.sar(h, low, 0.02, 0.02, 0.2)\n",
        &b,
    );
    assert_series(
        &out,
        &[
            None,
            Some(8.5),
            Some(0.0),
            Some(0.0),
            Some(2.49),
            Some(6.4108),
        ],
    );
}

#[test]
fn sar_leading_na_bars_delay_seeding() {
    // na bars before the first valid bar consume no state; the first valid
    // bar seeds.
    let out = run_on(
        "h = bar_index < 1 ? na : high\nl = bar_index < 1 ? na : low\nta.sar(h, l, 0.02, 0.02, 0.2)\n",
        &bars(),
    );
    assert_series(
        &out,
        &[
            None,
            None,
            Some(18.5),
            Some(18.5),
            Some(19.42),
            Some(41.5),
            Some(40.94),
            Some(40.3912),
        ],
    );
}

#[test]
fn sar_exclusive_5arg_form_matches_context_form() {
    let context = run("ta.sar(0.02, 0.02, 0.2)\n");
    let explicit = run("ta.sar(high, low, 0.02, 0.02, 0.2)\n");
    assert_eq!(context.len(), explicit.len());
    for (i, (a, b)) in context.iter().zip(explicit.iter()).enumerate() {
        match (a, b) {
            (Value::Na, Value::Na) => {}
            (Value::Float(x), Value::Float(y)) => {
                assert!((x - y).abs() < 1e-12, "bar {i}: {x} vs {y}")
            }
            _ => panic!("bar {i}: mismatch {a:?} vs {b:?}"),
        }
    }
}

#[test]
fn sar_acceleration_factor_caps_at_maximum() {
    // af must saturate at `maximum` (0.05), not overshoot it. Oracle from
    // the PYNE incremental kernel.
    let out = run("ta.sar(0.05, 0.05, 0.05)\n");
    assert_series(
        &out,
        &[
            None,
            Some(8.5),
            Some(8.5),
            Some(9.65),
            Some(11.2425),
            Some(12.755375),
            Some(13.5),
            Some(13.5),
        ],
    );
}

fn assert_same_scalars(a: &[Value], b: &[Value]) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        match (x, y) {
            (Value::Na, Value::Na) => {}
            (Value::Float(p), Value::Float(q)) => {
                assert!((p - q).abs() < 1e-12, "bar {i}: {p} vs {q}")
            }
            (Value::Int(p), Value::Int(q)) => assert_eq!(p, q, "bar {i}"),
            _ => panic!("bar {i}: mismatch {x:?} vs {y:?}"),
        }
    }
}

#[test]
fn sar_two_call_sites_are_independent() {
    let both = run("a = ta.sar(0.02, 0.02, 0.2)\nb = ta.sar(0.08, 0.08, 0.5)\n[a, b]\n");
    let site_a = run("ta.sar(0.02, 0.02, 0.2)\n");
    let site_b = run("ta.sar(0.08, 0.08, 0.5)\n");
    assert_series(
        &site_b,
        &[
            None,
            Some(8.5),
            Some(8.5),
            Some(12.18),
            Some(19.2168),
            Some(41.5),
            Some(39.26),
            Some(37.1992),
        ],
    );
    for (i, bar) in both.iter().enumerate() {
        let Value::Array(pair) = bar else {
            panic!("bar {i}: expected array, got {bar:?}");
        };
        let pair = pair.borrow();
        match (&pair[0], &site_a[i]) {
            (Value::Na, Value::Na) => {}
            (Value::Float(x), Value::Float(y)) => {
                assert!((x - y).abs() < 1e-9, "bar {i}: site a {x} vs {y}")
            }
            _ => panic!("bar {i}: site a diverged: {:?} vs {:?}", pair[0], site_a[i]),
        }
        match (&pair[1], &site_b[i]) {
            (Value::Na, Value::Na) => {}
            (Value::Float(x), Value::Float(y)) => {
                assert!((x - y).abs() < 1e-9, "bar {i}: site b {x} vs {y}")
            }
            _ => panic!("bar {i}: site b diverged: {:?} vs {:?}", pair[1], site_b[i]),
        }
    }
}

#[test]
fn sar_same_site_double_eval_is_memoized() {
    // f() evaluates the same call site twice per bar; without memoization the
    // second call would advance the state and the values would diverge.
    let out =
        run("f() => ta.sar(0.02, 0.02, 0.2)\na = f()\nb = f()\n(a == b) or (na(a) and na(b))\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
}

#[test]
fn sar_arity_and_type_errors() {
    assert!(run_err("ta.sar()\n").message.contains("ta.sar"));
    assert!(run_err("ta.sar(0.02)\n").message.contains("ta.sar"));
    assert!(run_err("ta.sar(0.02, 0.02)\n").message.contains("ta.sar"));
    assert!(run_err("ta.sar(0.02, 0.02, 0.2, 0.5)\n")
        .message
        .contains("ta.sar"));
    // Series in a scalar slot reads its current value (7j-c: tracked float
    // bindings — e.g. `start = input.float(...)` — arrive as series, and the
    // 3-arg numeric form must accept them, like the 5-arg legacy form does).
    let sar = run("ta.sar(close, 0.02, 0.2)\n");
    assert_eq!(sar.len(), bars().len());
    // bool is not a number for the 3-arg form
    assert!(run_err("ta.sar(true, 0.02, 0.2)\n")
        .message
        .contains("ta.sar"));
    // 5-arg with a non-number in the start slot
    assert!(run_err("ta.sar(high, low, true, 0.02, 0.2)\n")
        .message
        .contains("argument #3"));
    assert!(run_err("ta.sar(high, low, 0.02, 0.02, true)\n")
        .message
        .contains("argument #5"));
    // 5-arg is the legacy explicit form and works
    let ok = run("ta.sar(high, low, 0.02, 0.02, 0.2)\n");
    assert_eq!(ok.len(), 8);
}

// ──────────────────────────── ta.pivotlow / ta.pivothigh ────────────────────────────

#[test]
fn pivotlow_values_match_oracle() {
    // Center = lowest low of the window confirmed 2 bars later; first
    // possible output at bar 4; here only bar 7 confirms (center = idx 5).
    let out = run("ta.pivotlow(close, 2, 2)\n");
    assert_series(
        &out,
        &[None, None, None, None, None, None, None, Some(15.0)],
    );
}

#[test]
fn pivothigh_values_match_oracle() {
    let out = run("ta.pivothigh(close, 2, 2)\n");
    assert_series(
        &out,
        &[None, None, None, None, None, Some(40.0), None, None],
    );
}

#[test]
fn pivotlow_two_arg_uses_context_low() {
    let out = run("ta.pivotlow(1, 1)\n");
    assert_series(
        &out,
        &[None, None, None, None, None, None, Some(13.5), None],
    );
}

#[test]
fn pivothigh_two_arg_uses_context_high() {
    let out = run("ta.pivothigh(1, 1)\n");
    assert_series(
        &out,
        &[None, None, None, None, Some(41.5), None, None, None],
    );
}

#[test]
fn pivotlow_left_ties_allowed() {
    // Tie on the left is allowed for a low pivot; the pivot confirms.
    let b = bars_with_closes(&[3.0, 3.0, 4.0, 3.0, 6.0]);
    let out = run_on("ta.pivotlow(close, 1, 1)\n", &b);
    assert_series(&out, &[None, None, Some(3.0), None, Some(3.0)]);
}

#[test]
fn pivotlow_right_tie_rejected() {
    // Tie on the right rejects the pivot (right side must clear strictly).
    let b = bars_with_closes(&[5.0, 3.0, 3.0, 4.0, 6.0]);
    let out = run_on("ta.pivotlow(close, 1, 1)\n", &b);
    assert_series(&out, &[None, None, None, Some(3.0), None]);
}

#[test]
fn pivothigh_left_ties_allowed() {
    let b = bars_with_closes(&[3.0, 3.0, 2.0, 3.0, 0.0]);
    let out = run_on("ta.pivothigh(close, 1, 1)\n", &b);
    assert_series(&out, &[None, None, Some(3.0), None, Some(3.0)]);
}

#[test]
fn pivothigh_right_tie_rejected() {
    let b = bars_with_closes(&[1.0, 3.0, 3.0, 2.0, 0.0]);
    let out = run_on("ta.pivothigh(close, 1, 1)\n", &b);
    assert_series(&out, &[None, None, None, Some(3.0), None]);
}

#[test]
fn pivotlow_na_center_is_na_but_neighbors_skipped() {
    // Center na → na; na neighbor is skipped (does not reject).
    let b = bars_with_closes(&[5.0, 3.0, 1.0, 3.0, 6.0]);
    let out = run_on(
        "x = bar_index == 2 ? na : close\nta.pivotlow(x, 1, 1)\n",
        &b,
    );
    assert_series(&out, &[None, None, Some(3.0), None, Some(3.0)]);
}

#[test]
fn pivot_zero_right_bars_confirms_on_the_bar() {
    let b = bars_with_closes(&[5.0, 3.0, 4.0, 2.0, 5.0]);
    let out = run_on("ta.pivotlow(close, 1, 0)\n", &b);
    assert_series(&out, &[None, Some(3.0), None, Some(2.0), None]);
    let b2 = bars_with_closes(&[1.0, 4.0, 2.0, 6.0, 3.0]);
    let out2 = run_on("ta.pivothigh(close, 1, 0)\n", &b2);
    assert_series(&out2, &[None, Some(4.0), None, Some(6.0), None]);
}

#[test]
fn pivothigh_2_left_1_right_matches_oracle() {
    let b = bars_with_closes(&[1.0, 2.0, 9.0, 3.0, 8.0, 7.0, 9.5, 2.0, 1.0]);
    let out = run_on("ta.pivothigh(close, 2, 1)\n", &b);
    assert_series(
        &out,
        &[
            None,
            None,
            None,
            Some(9.0),
            None,
            None,
            None,
            Some(9.5),
            None,
        ],
    );
}

#[test]
fn pivotlow_2_left_1_right_matches_oracle() {
    let b = bars_with_closes(&[9.0, 8.0, 1.0, 7.0, 2.0, 3.0, 0.5, 8.0, 9.0]);
    let out = run_on("ta.pivotlow(close, 2, 1)\n", &b);
    assert_series(
        &out,
        &[
            None,
            None,
            None,
            Some(1.0),
            None,
            None,
            None,
            Some(0.5),
            None,
        ],
    );
}

#[test]
fn pivot_monotonic_series_never_confirms() {
    // Strictly increasing close: no low pivot can confirm in bars 0..7
    // (every window's minimum is its oldest bar, never the center).
    let b = bars_with_closes(&[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]);
    let out = run_on("ta.pivotlow(close, 2, 2)\n", &b);
    assert_series(&out, &[None; 8]);
}

#[test]
fn pivot_na_warmup_counts_bars_not_samples() {
    // A leading na does not shorten the 5-bar warm-up for (2, 2).
    let b = bars_with_closes(&[10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0]);
    let out = run_on(
        "x = bar_index == 0 ? na : close\nta.pivotlow(x, 2, 2)\n",
        &b,
    );
    // n counts the na bar too: first possible confirmation still lands on
    // bar 7 (center bar 5 = 15.0), exactly as without the na.
    assert_series(
        &out,
        &[None, None, None, None, None, None, None, Some(15.0)],
    );
}

#[test]
fn pivot_negative_bars_yield_na_not_error() {
    let out = run("ta.pivotlow(close, -1, 2)\n");
    assert_series(&out, &[None; 8]);
    let out = run("ta.pivothigh(close, 2, -1)\n");
    assert_series(&out, &[None; 8]);
    let out = run("ta.pivotlow(close, -3, -1)\n");
    assert_series(&out, &[None; 8]);
}

#[test]
fn pivot_arity_and_type_errors() {
    assert!(run_err("ta.pivotlow()\n").message.contains("ta.pivotlow"));
    assert!(run_err("ta.pivotlow(close)\n")
        .message
        .contains("ta.pivotlow"));
    assert!(run_err("ta.pivotlow(close, 2, 2, 3)\n")
        .message
        .contains("ta.pivotlow"));
    assert!(run_err("ta.pivothigh(close)\n")
        .message
        .contains("ta.pivothigh"));
    // 2-arg with a non-integral first arg → same generic arity error (PYNE).
    assert!(run_err("ta.pivotlow(true, 2)\n")
        .message
        .contains("requires 2 or 3 arguments"));
    // 3-arg with na leftbars → integer error
    let e = run_err("ta.pivotlow(close, na, 2)\n");
    assert!(e.message.contains("leftbars"), "{e}");
    // 3-arg with na rightbars → integer error
    let e = run_err("ta.pivothigh(close, 2, na)\n");
    assert!(e.message.contains("rightbars"), "{e}");
    // non-integral bars → integer error
    let e = run_err("ta.pivotlow(close, 2.5, 2)\n");
    assert!(e.message.contains("integer"), "{e}");
    // bool source in 2-arg form is not period-like
    assert!(run_err("ta.pivothigh(true, 2)\n")
        .message
        .contains("requires 2 or 3 arguments"));
}

#[test]
fn pivot_two_call_sites_are_independent() {
    let both = run("a = ta.pivotlow(close, 2, 2)\nb = ta.pivotlow(close, 1, 1)\n[a, b]\n");
    let site_a = run("ta.pivotlow(close, 2, 2)\n");
    let site_b = run("ta.pivotlow(close, 1, 1)\n");
    for (i, bar) in both.iter().enumerate() {
        let Value::Array(pair) = bar else {
            panic!("bar {i}: expected array");
        };
        let pair = pair.borrow();
        for (site, solo) in [(&pair[0], &site_a), (&pair[1], &site_b)] {
            match (site, &solo[i]) {
                (Value::Na, Value::Na) => {}
                (Value::Float(x), Value::Float(y)) => {
                    assert!((x - y).abs() < 1e-9, "bar {i}: {x} vs {y}")
                }
                _ => panic!("bar {i}: diverged: {site:?} vs {:?}", solo[i]),
            }
        }
    }
}

#[test]
fn pivot_same_site_double_eval_is_memoized() {
    let out =
        run("f() => ta.pivotlow(close, 2, 2)\na = f()\nb = f()\n(a == b) or (na(a) and na(b))\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
}

#[test]
fn pivot_fresh_runs_repeat_values() {
    let a = run("ta.pivothigh(close, 2, 2)\n");
    let b = run("ta.pivothigh(close, 2, 2)\n");
    assert_same_scalars(&a, &b);
}

// ──────────────────────────── smoke-style scripts ────────────────────────────

/// Reduced from /tmp/pyne-smoke/111_ind_parabolic_sar.pine (the smoke corpus
/// entry for ta.sar): input-driven parabolic SAR plotted on the chart.
const PARABOLIC_SAR_SMOKE: &str = r#"//@version=6
indicator('Parabolic SAR', shorttitle='PSAR', overlay=true)
start = input.float(0.02, title='Start', minval=0.001, maxval=0.5, step=0.001)
increment = input.float(0.02, title='Increment', minval=0.001, maxval=0.5, step=0.001)
maximum = input.float(0.2, title='Maximum', minval=0.01, maxval=1.0, step=0.01)
psar = ta.sar(start, increment, maximum)
plot(psar, title='PSAR')
"#;

/// Reduced from /tmp/pyne-smoke/200_ind_rsi_divergence.pine (the smoke corpus
/// entry blocked on ta.pivotlow/ta.pivothigh): RSI pivot divergence scaffold.
const RSI_PIVOT_SMOKE: &str = r#"//@version=6
indicator('RSI Divergence', overlay=true)
lbL = input.int(2, title='Pivot Lookback Left', minval=1)
lbR = input.int(2, title='Pivot Lookback Right', minval=1)
osc = ta.rsi(close, 14)
pl = ta.pivotlow(osc, lbL, lbR)
ph = ta.pivothigh(osc, lbL, lbR)
plot(pl, title='Pivot Low')
plot(ph, title='Pivot High')
"#;

#[test]
fn smoke_parabolic_sar_script_runs() {
    let script = parse(PARABOLIC_SAR_SMOKE).expect("smoke script parses");
    let out = eval_bars_full(&script, &bars()).expect("smoke script evaluates");
    assert_eq!(out.values.len(), bars().len());
    assert_eq!(out.plots.len(), 8, "one plot call per bar");
    // The scalar path must produce the oracle SAR series; check the last bar.
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    let b2 = bars_with_closes(&closes);
    let direct = eval_bars(&parse("ta.sar(0.02, 0.02, 0.2)\n").unwrap(), &b2).unwrap();
    assert_series(
        &direct,
        &[
            None,
            Some(8.5),
            Some(8.5),
            Some(9.42),
            Some(11.3448),
            Some(13.154112),
            Some(13.5),
            Some(13.5),
        ],
    );
}

#[test]
fn smoke_rsi_pivot_script_runs() {
    let script = parse(RSI_PIVOT_SMOKE).expect("smoke script parses");
    let out = eval_bars_full(&script, &bars()).expect("smoke script evaluates");
    assert_eq!(out.values.len(), bars().len());
    assert_eq!(out.plots.len(), 16, "two plot calls per bar");
}

// ──────────────────────────── IR parity ────────────────────────────

fn assert_ir_parity(src: &str, bars: &[Bar]) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, bars);
    let ir = pyne::ir::eval_bars_ir(&script, bars);
    match (interp, ir) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.values.len(), b.values.len(), "value count: {src:?}");
            for (i, (x, y)) in a.values.iter().zip(b.values.iter()).enumerate() {
                assert_eq!(format!("{x}"), format!("{y}"), "bar {i}: {src:?}");
            }
        }
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message: {src:?}");
        }
        (a, b) => panic!("divergence for {src:?}\ninterp: {a:?}\nir: {b:?}"),
    }
}

fn ir_battery(srcs: &[&str], bars: &[Bar]) {
    for src in srcs {
        assert_ir_parity(src, bars);
    }
}

#[test]
fn sar_and_pivot_ir_parity() {
    let t = bars();
    ir_battery(
        &[
            "ta.sar(0.02, 0.02, 0.2)\n",
            "ta.sar(high, low, 0.02, 0.02, 0.2)\n",
            "ta.sar(0.02, 0.02, 0.2) + 1.0\n",
            "ta.pivotlow(low, 1, 1)\n",
            "ta.pivothigh(high, 1, 1)\n",
            "ta.pivotlow(close, 2, 2)\n",
            "ta.pivothigh(close, 2, 2)\n",
            "ta.pivotlow(close, 1, 0)\n",
            "ta.pivotlow(close, -1, 2)\n",
            "ta.pivothigh(close, 0, 2)\n",
            "x = bar_index == 3 ? na : close\nta.pivotlow(x, 1, 1)\n",
            "x = bar_index == 3 ? na : high\nta.sar(x, low, 0.02, 0.02, 0.2)\n",
            "a = ta.sar(0.02, 0.02, 0.2)\nb = ta.sar(0.08, 0.08, 0.5)\na - b\n",
            "p = ta.pivotlow(close, 2, 2)\nq = ta.pivothigh(close, 2, 2)\n(na(p) and na(q)) or p > q\n",
            "dir = ta.sar(0.02, 0.02, 0.2) < close ? 1 : -1\ndir\n",
            // error parity
            "ta.sar(0.02, 0.02)\n",
            "ta.pivotlow(close, 2)\n",
            "ta.pivotlow(close, na, 2)\n",
            "ta.pivotlow(close, 2, 2, 3)\n",
        ],
        &t,
    );
}
