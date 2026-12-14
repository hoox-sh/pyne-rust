// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `time()` / `time_close()` with `bars_back` + `timeframe_bars_back`.
//!
//! Port of pynescript `tests/test_timeframe_bars_back.py` (0.7.7). SoT:
//! `pynescript/ast/evaluator/builtins/utility.py` (`_eval_time_builtin`) and
//! `builtins/timeframe.py` (`_eval_time_call`, `_bucket_width_units`,
//! `_coerce_bars_back`, `timeframes_equivalent`). This engine keeps bar
//! times in epoch *seconds* (PYNE: milliseconds); bucket math is written to
//! match both unit conventions.
//!
//! Every case runs through both the interpreter and the IR VM; the two must
//! agree value-for-value (same as the SoT suite asserts both hosts agree).
//!
//! SoT bar set: 8 bars of 15 minutes starting 2024-01-01 00:00:00 UTC
//! (1704067200000 ms = 1704067200 s).

use pyne::eval::{eval_bars_with_timeframe as interp_run, Bar, Value};
use pyne::ir::eval_bars_ir_with_timeframe as ir_run;
use pyne::parser::parse;

const T0: i64 = 1_704_067_200; // 2024-01-01 00:00:00 UTC
const STEP: i64 = 15 * 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

fn bars_15m() -> Vec<Bar> {
    (0..8)
        .map(|i| {
            let c = 100.0 + i as f64;
            Bar::new(c, c + 1.0, c - 1.0, c, 1.0, T0 + i as i64 * STEP)
        })
        .collect()
}

fn opens(bars: &[Bar]) -> Vec<i64> {
    bars.iter().map(|b| b.time).collect()
}

fn closes(bars: &[Bar]) -> Vec<i64> {
    let mut out: Vec<i64> = bars.iter().map(|b| b.time).collect();
    let last = *out.last().unwrap();
    out.remove(0);
    out.push(last + DAY);
    out
}

fn hours(bars: &[Bar]) -> Vec<i64> {
    bars.iter()
        .map(|b| b.time - b.time.rem_euclid(HOUR))
        .collect()
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Na => f64::NAN,
        other => panic!("expected number-ish value, got {other:?}"),
    }
}

/// Run `src` (a single trailing expression) on both engines; assert they agree.
fn both(src: &str, bars: &[Bar], tf: &str) -> Vec<f64> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = interp_run(&script, bars, tf)
        .unwrap_or_else(|e| panic!("interpreter failed for {src:?}: {e}"));
    let ir = ir_run(&script, bars, tf)
        .unwrap_or_else(|e| panic!("IR failed for {src:?}: {e}"))
        .values;
    assert_eq!(
        interp.len(),
        bars.len(),
        "interpreter bar count for {src:?}"
    );
    assert_eq!(ir.len(), bars.len(), "IR bar count for {src:?}");
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        let (a, b) = (num(a), num(b));
        assert!(
            a == b || (a.is_nan() && b.is_nan()),
            "interpreter/IR diverge on bar {i} for {src:?}: {a} vs {b}"
        );
    }
    interp.iter().map(num).collect()
}

fn both_err(src: &str, bars: &[Bar], tf: &str) -> (String, String) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = interp_run(&script, bars, tf).expect_err("interpreter must fail");
    let ir = ir_run(&script, bars, tf).expect_err("IR must fail");
    (interp.message, ir.message)
}

fn assert_eq_nan(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        if e.is_nan() {
            assert!(a.is_nan(), "bar {i}: expected NaN, got {a}");
        } else {
            assert_eq!(a, e, "bar {i}");
        }
    }
}

// ── Chart timeframe ─────────────────────────────────────────────────────

#[test]
fn chart_timeframe_bars_back_both_hosts() {
    let bars = bars_15m();
    let opens = opens(&bars);
    let closes = closes(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();

    assert_eq_nan(&both("time\n", &bars, "15"), &f(opens.clone()));
    assert_eq_nan(
        &both(
            "time(timeframe.period, timeframe_bars_back=2)\n",
            &bars,
            "15",
        ),
        &f(opens.iter().map(|t| t - 2 * STEP).collect()),
    );
    assert_eq_nan(
        &both(
            "time(timeframe.period, timeframe_bars_back=-1)\n",
            &bars,
            "15",
        ),
        &f(opens.iter().map(|t| t + STEP).collect()),
    );
    assert_eq_nan(
        &both(
            "time_close(timeframe.period, timeframe_bars_back=2)\n",
            &bars,
            "15",
        ),
        &f(closes.iter().map(|t| t - 2 * STEP).collect()),
    );
    assert_eq_nan(
        &both(
            "time_close(timeframe.period, timeframe_bars_back=-1)\n",
            &bars,
            "15",
        ),
        &f(closes.iter().map(|t| t + STEP).collect()),
    );
}

// ── Coarser (hourly) timeframe ──────────────────────────────────────────

#[test]
fn coarser_timeframe_bars_back_both_hosts() {
    let bars = bars_15m();
    let hour = hours(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();

    assert_eq_nan(&both("time(\"60\")\n", &bars, "15"), &f(hour.clone()));
    assert_eq_nan(
        &both("time(\"60\", timeframe_bars_back=1)\n", &bars, "15"),
        &f(hour.iter().map(|h| h - HOUR).collect()),
    );
    assert_eq_nan(
        &both("time(\"60\", timeframe_bars_back=-1)\n", &bars, "15"),
        &f(hour.iter().map(|h| h + HOUR).collect()),
    );
    assert_eq_nan(
        &both("time(\"60\", timeframe_bars_back=3)\n", &bars, "15"),
        &f(hour.iter().map(|h| h - 3 * HOUR).collect()),
    );
    // time_close returns the shifted bucket end: (start - N*width) + width.
    assert_eq_nan(
        &both("time_close(\"60\", timeframe_bars_back=1)\n", &bars, "15"),
        &f(hour.clone()),
    );
    assert_eq_nan(
        &both("time_close(\"60\", timeframe_bars_back=-1)\n", &bars, "15"),
        &f(hour.iter().map(|h| h + 2 * HOUR).collect()),
    );
    // Named-argument form of the timeframe itself.
    assert_eq_nan(
        &both(
            "time(timeframe=\"60\", timeframe_bars_back=2)\n",
            &bars,
            "15",
        ),
        &f(hour.iter().map(|h| h - 2 * HOUR).collect()),
    );
}

// ── bars_back (chart-bar shift, applied first) ──────────────────────────

#[test]
fn chart_bars_back_both_hosts() {
    let bars = bars_15m();
    let opens = opens(&bars);
    let closes = closes(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();
    let at = |values: &[i64], back: i64| -> Vec<f64> {
        (0..values.len())
            .map(|i| values[i.saturating_sub(back.max(0) as usize)] as f64)
            .collect()
    };

    assert_eq_nan(&both("time\n", &bars, "15"), &f(opens.clone()));
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=1)\n", &bars, "15"),
        &at(&opens, 1),
    );
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=3)\n", &bars, "15"),
        &at(&opens, 3),
    );
    assert_eq_nan(
        &both("time_close(timeframe.period, bars_back=1)\n", &bars, "15"),
        &at(&closes, 1),
    );
    assert_eq_nan(
        &both("time_close(timeframe.period, bars_back=2)\n", &bars, "15"),
        &at(&closes, 2),
    );
    // A negative chart shift clamps to the current bar (no future samples).
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=-1)\n", &bars, "15"),
        &f(opens.clone()),
    );
}

#[test]
fn bars_back_beyond_history_clamps_to_oldest() {
    let bars = bars_15m();
    let opens = opens(&bars);
    // 10 > 8 bars of history: PYNE clamps to the oldest sample, not na.
    let expect: Vec<f64> = vec![opens[0] as f64; opens.len()];
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=10)\n", &bars, "15"),
        &expect,
    );
    // positions 0..2 have less than `back` bars of history: clamp to bar 0.
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=2)\n", &bars, "15"),
        &[
            opens[0] as f64,
            opens[0] as f64,
            opens[0] as f64,
            opens[1] as f64,
            opens[2] as f64,
            opens[3] as f64,
            opens[4] as f64,
            opens[5] as f64,
        ],
    );
}

// ── Combined: bars_back first, then timeframe_bars_back ────────────────

#[test]
fn bars_back_applies_before_timeframe_bars_back() {
    let bars = bars_15m();
    let opens = opens(&bars);
    let n = opens.len();
    let shifted_open = |i: usize, back: usize| opens[i.saturating_sub(back)];
    let shifted_hour = |i: usize, back: usize| shifted_open(i, back) / HOUR * HOUR;

    let h_b1_tf1: Vec<f64> = (0..n).map(|i| (shifted_hour(i, 1) - HOUR) as f64).collect();
    assert_eq_nan(
        &both(
            "time(\"60\", bars_back=1, timeframe_bars_back=1)\n",
            &bars,
            "15",
        ),
        &h_b1_tf1,
    );

    let h_b1_tff1: Vec<f64> = (0..n).map(|i| (shifted_hour(i, 1) + HOUR) as f64).collect();
    assert_eq_nan(
        &both(
            "time(\"60\", bars_back=1, timeframe_bars_back=-1)\n",
            &bars,
            "15",
        ),
        &h_b1_tff1,
    );

    let hc_b2_tf1: Vec<f64> = (0..n).map(|i| shifted_hour(i, 2) as f64).collect();
    assert_eq_nan(
        &both(
            "time_close(\"60\", bars_back=2, timeframe_bars_back=1)\n",
            &bars,
            "15",
        ),
        &hc_b2_tf1,
    );

    // 5-argument positional form == bars_back=1, timeframe_bars_back=2.
    let pos5: Vec<f64> = (0..n)
        .map(|i| (shifted_hour(i, 1) - 2 * HOUR) as f64)
        .collect();
    assert_eq_nan(
        &both("time(\"60\", \"0930-1600\", \"UTC\", 1, 2)\n", &bars, "15"),
        &pos5,
    );
    let tc_pos5: Vec<f64> = (0..n).map(|i| (shifted_hour(i, 1) - HOUR) as f64).collect();
    assert_eq_nan(
        &both(
            "time_close(\"60\", \"0930-1600\", \"UTC\", 1, 2)\n",
            &bars,
            "15",
        ),
        &tc_pos5,
    );
}

// ── na handling ──────────────────────────────────────────────────────────

#[test]
fn na_bars_back_is_ignored() {
    let bars = bars_15m();
    let opens = opens(&bars);
    let hour = hours(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();
    assert_eq_nan(
        &both("time(\"60\", timeframe_bars_back=na)\n", &bars, "15"),
        &f(hour),
    );
    assert_eq_nan(
        &both("time(timeframe.period, bars_back=na)\n", &bars, "15"),
        &f(opens),
    );
}

// ── Argument-shape errors (both hosts agree) ─────────────────────────────

#[test]
fn too_many_positional_args_is_an_error() {
    let bars = bars_15m();
    let (a, b) = both_err(
        "time(\"60\", \"0930-1600\", \"UTC\", 1, 2, 3)\n",
        &bars,
        "15",
    );
    assert!(a.contains("extra arguments"), "interpreter: {a}");
    assert!(b.contains("extra arguments"), "ir: {b}");
}

#[test]
fn unknown_kwarg_is_an_error_naming_it() {
    let bars = bars_15m();
    let (a, b) = both_err("time(\"60\", bogus=1)\n", &bars, "15");
    assert!(a.contains("bogus"), "interpreter: {a}");
    assert!(b.contains("bogus"), "ir: {b}");
}

#[test]
fn finer_timeframe_is_an_error() {
    let bars = bars_15m();
    let (a, b) = both_err("time(\"5\")\n", &bars, "15");
    assert!(a.contains("timeframe '5'"), "interpreter: {a}");
    assert!(b.contains("timeframe '5'"), "ir: {b}");
}

#[test]
fn na_timeframe_is_an_error() {
    let bars = bars_15m();
    let (a, b) = both_err("time(na)\n", &bars, "15");
    assert!(a.contains("timeframe 'na'"), "interpreter: {a}");
    assert!(b.contains("timeframe 'na'"), "ir: {b}");
}

// ── Named/positional binding details ─────────────────────────────────────

#[test]
fn session_and_timezone_are_accepted_and_ignored() {
    let bars = bars_15m();
    let hour = hours(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();
    assert_eq_nan(
        &both("time(\"60\", \"0930-1600\", \"UTC\")\n", &bars, "15"),
        &f(hour.clone()),
    );
    assert_eq_nan(
        &both(
            "time(\"60\", session=\"0930-1600\", timezone=\"UTC\")\n",
            &bars,
            "15",
        ),
        &f(hour),
    );
}

#[test]
fn chart_equivalent_timeframe_spellings_match_the_chart_path() {
    let bars = bars_15m();
    let opens = opens(&bars);
    let f = |v: Vec<i64>| v.iter().map(|&x| x as f64).collect::<Vec<_>>();
    // "900" (minutes) is chart-equivalent to "15"; "900S"/"15M" are not the
    // same number of minutes — use "900" only, plus an equivalent chart tf.
    assert_eq_nan(&both("time(\"15\")\n", &bars, "15"), &f(opens.clone()));
    assert_eq_nan(&both("time(\"\")\n", &bars, "15"), &f(opens.clone()));
}

#[test]
fn timestamp_units_match_chart_unit_seconds() {
    // This engine's bar times are epoch seconds (PYNE: ms). The bucket math
    // must use the same unit as the stamps.
    let bars = bars_15m();
    let opens = opens(&bars);
    let out = both("time(\"60\")\n", &bars, "15");
    for (v, o) in out.iter().zip(opens.iter()) {
        assert_eq!(*v as i64, o - o.rem_euclid(HOUR));
    }
}
