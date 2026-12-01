// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 32a: `ta.sum` / `ta.range` / `ta.max` / `ta.min` / `ta.adx` /
//! `ta.ao` / `ta.aroon` / `ta.uo` / `ta.vpt` / `ta.cmf` / `ta.dpo` / `ta.kst`.
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5, volume = [100 .. 800]. Every expected value below was
//! produced by the PYNE bar-mode runtime (`Runtime.run(..., mode="interpret")`,
//! pynescript 0.7.x) over the same bars, so the tests pin PYNE parity rather
//! than a hand-rolled formula.
//!
//! Formulas (PYNE incremental kernels):
//!   sum   = rolling sum over `length`; strict window (any na → na)
//!   range = highest - lowest over `length`; na samples are skipped
//!   max   = highest(source, length); 1-arg form = full-history extreme
//!   min   = lowest(source, length);  1-arg form = full-history extreme
//!   adx   = nan-first DM / Wilder RMAs; 0.0 while warming up; the 2-arg form
//!           lets the *second* period drive the ADX (PYNE quirk)
//!   ao    = sma(hl2, fast) - sma(hl2, slow); defaults 5 / 34
//!   aroon = [aroonDown, aroonUp] over a length+1 high/low window; ties pick
//!           the oldest sample; Python max/min NaN-comparison rule
//!   uo    = 100 * (4*a1 + 2*a2 + a3) / 7 over buying-pressure/TR pairs
//!   vpt   = cumulative volume * (close - prev) / prev (alias of ta.pvt)
//!   cmf   = sum(mfv) / sum(volume) over `period`; partial windows allowed
//!   dpo   = close[length/2 + 1] - sma(close, length)
//!   kst   = sum(roc_i * i) / 10 over four lookbacks
//!
//! Length < 1 → na (adx → 0.0, per PYNE); na / non-integral length → a
//! spanned error.

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars_sym() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    let vols = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    closes
        .iter()
        .zip(vols.iter())
        .enumerate()
        .map(|(i, (&c, &v))| Bar::new(c, c + 1.5, c - 1.5, c, v, (i as i64 + 1) * 1000))
        .collect()
}

/// Asymmetric bar shapes (high/low are not symmetric around close) so the
/// money-flow and aroon windows are non-trivial.
fn bars_asym() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    let highs = [11.0f64, 22.0, 29.0, 42.0, 36.0, 18.0, 27.0, 33.0];
    let lows = [9.0f64, 18.0, 27.0, 38.0, 34.0, 13.0, 23.0, 28.0];
    let vols = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    closes
        .iter()
        .zip(highs.iter())
        .zip(lows.iter())
        .zip(vols.iter())
        .enumerate()
        .map(|(i, (((&c, &h), &l), &v))| Bar::new(c, h, l, c, v, (i as i64 + 1) * 1000))
        .collect()
}

/// Bar 3 is a full na bar (OHLC all na).
fn bars_na_close() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, f64::NAN, 35.0, 15.0, 25.0, 30.0];
    let vols = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    closes
        .iter()
        .zip(vols.iter())
        .enumerate()
        .map(|(i, (&c, &v))| {
            if c.is_nan() {
                Bar::new(
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    v,
                    (i as i64 + 1) * 1000,
                )
            } else {
                Bar::new(c, c + 1.5, c - 1.5, c, v, (i as i64 + 1) * 1000)
            }
        })
        .collect()
}

/// Every OHLC value is 7.0 (zero range, zero true range).
fn bars_flat() -> Vec<Bar> {
    (0..8)
        .map(|i| Bar::new(7.0, 7.0, 7.0, 7.0, 100.0, (i as i64 + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    run_bars(src, &bars_sym())
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars_ir(&script, bars)
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// na-aware equality, recursing into Pine tuples (arrays).
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| val_eq(a, b))
        }
        _ => false,
    }
}

fn arr(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.borrow().clone(),
        other => panic!("expected a Pine tuple (array), got {other:?}"),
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

fn assert_ir_agrees(src: &str) {
    assert_ir_agrees_bars(src, &bars_sym());
}

fn assert_ir_agrees_bars(src: &str, bars: &[Bar]) {
    let interp = run_bars(src, bars);
    let ir = run_ir_bars(src, bars);
    assert_eq!(interp.len(), ir.len(), "length mismatch for {src:?}");
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        assert!(
            val_eq(a, b),
            "bar {i}: interpreter {a:?} != ir {b:?} for {src:?}"
        );
    }
}

/// Both engines reject with a spanned error mentioning `needle`.
fn assert_err_both(src: &str, needle: &str) {
    for engine in ["interp", "ir"] {
        let script = parse(src).unwrap();
        let err = match engine {
            "interp" => eval_bars(&script, &bars_sym()).unwrap_err(),
            _ => eval_bars_ir(&script, &bars_sym()).unwrap_err(),
        };
        assert!(
            err.message.contains(needle),
            "{engine}: expected {needle:?} in {err} for {src:?}"
        );
        assert!(
            err.span.is_some(),
            "{engine}: error must carry a span for {src:?}"
        );
    }
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars_sym()).unwrap_err()
}

// ── ta.sum ──────────────────────────────────────────────────

#[test]
fn sum_values() {
    assert_series(
        &run("ta.sum(close, 2)\n"),
        &["na", "30.0", "50.0", "70.0", "75.0", "50.0", "40.0", "55.0"],
    );
}

#[test]
fn sum_values_len3() {
    assert_series(
        &run("ta.sum(close, 3)\n"),
        &["na", "na", "60.0", "90.0", "105.0", "90.0", "75.0", "70.0"],
    );
}

#[test]
fn sum_length_one_is_source() {
    assert_series(
        &run("ta.sum(close, 1)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0",
        ],
    );
}

#[test]
fn sum_na_poisons_window() {
    assert_series(
        &run_bars("ta.sum(close, 2)\n", &bars_na_close()),
        &["na", "30.0", "50.0", "na", "na", "50.0", "40.0", "55.0"],
    );
}

#[test]
fn sum_length_below_one_is_na() {
    assert_series(
        &run("ta.sum(close, 0)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn sum_arity_and_length_errors() {
    assert_err_both("ta.sum(close)\n", "ta.sum takes 2 arguments");
    assert_err_both("ta.sum(close, 2.5)\n", "ta.sum: length must be an integer");
    assert!(
        run_err("ta.sum(close, 2.5)\n").span.is_some(),
        "length error must carry a span"
    );
}

#[test]
fn sum_ir_agrees() {
    assert_ir_agrees("ta.sum(close, 3)\n");
    assert_ir_agrees_bars("ta.sum(close, 2)\n", &bars_na_close());
}

// ── ta.range ────────────────────────────────────────────────

#[test]
fn range_one_arg_uses_chart_high_low() {
    assert_series(
        &run("ta.range(3)\n"),
        &["na", "na", "23.0", "23.0", "13.0", "28.0", "23.0", "18.0"],
    );
}

#[test]
fn range_two_arg_uses_source() {
    assert_series(
        &run("ta.range(close, 2)\n"),
        &["na", "10.0", "10.0", "10.0", "5.0", "20.0", "10.0", "5.0"],
    );
}

#[test]
fn range_length_one_is_bar_range() {
    assert_series(
        &run("ta.range(1)\n"),
        &["3.0", "3.0", "3.0", "3.0", "3.0", "3.0", "3.0", "3.0"],
    );
}

#[test]
fn range_skips_na_samples() {
    assert_series(
        &run_bars("ta.range(close, 2)\n", &bars_na_close()),
        &["na", "10.0", "10.0", "0.0", "0.0", "20.0", "10.0", "5.0"],
    );
}

#[test]
fn range_arity_error() {
    assert_err_both("ta.range()\n", "ta.range takes a length");
    assert_err_both(
        "ta.range(1, 2, 3)\n",
        "ta.range takes a length, or (source, length)",
    );
}

#[test]
fn range_ir_agrees() {
    assert_ir_agrees("ta.range(3)\n");
    assert_ir_agrees("ta.range(close, 2)\n");
}

// ── ta.max / ta.min ─────────────────────────────────────────

#[test]
fn max_two_arg_is_highest() {
    assert_series(
        &run("ta.max(close, 2)\n"),
        &["na", "20.0", "30.0", "40.0", "40.0", "35.0", "25.0", "30.0"],
    );
}

#[test]
fn min_two_arg_is_lowest() {
    assert_series(
        &run("ta.min(close, 3)\n"),
        &["na", "na", "10.0", "20.0", "30.0", "15.0", "15.0", "15.0"],
    );
}

#[test]
fn max_one_arg_is_full_history() {
    assert_series(
        &run("ta.max(close)\n"),
        &[
            "10.0", "20.0", "30.0", "40.0", "40.0", "40.0", "40.0", "40.0",
        ],
    );
}

#[test]
fn min_one_arg_is_full_history() {
    assert_series(
        &run("ta.min(close)\n"),
        &[
            "10.0", "10.0", "10.0", "10.0", "10.0", "10.0", "10.0", "10.0",
        ],
    );
}

#[test]
fn max_and_min_skip_na_samples() {
    assert_series(
        &run_bars("ta.max(close, 2)\n", &bars_na_close()),
        &["na", "20.0", "30.0", "30.0", "35.0", "35.0", "25.0", "30.0"],
    );
    assert_series(
        &run_bars("ta.min(close, 2)\n", &bars_na_close()),
        &["na", "10.0", "20.0", "30.0", "35.0", "15.0", "15.0", "25.0"],
    );
    assert_series(
        &run_bars("ta.max(close)\n", &bars_na_close()),
        &[
            "10.0", "20.0", "30.0", "30.0", "35.0", "35.0", "35.0", "35.0",
        ],
    );
}

#[test]
fn max_min_arity_errors() {
    assert_err_both(
        "ta.max(1, 2, 3)\n",
        "ta.max takes (source) or (source, length)",
    );
    assert_err_both(
        "ta.min(1, 2, 3)\n",
        "ta.min takes (source) or (source, length)",
    );
}

#[test]
fn max_min_ir_agree() {
    assert_ir_agrees("ta.max(close, 2)\n");
    assert_ir_agrees("ta.min(close, 3)\n");
    assert_ir_agrees("ta.max(close)\n");
    assert_ir_agrees("ta.min(close)\n");
}

// ── ta.adx ──────────────────────────────────────────────────

#[test]
fn adx_values() {
    assert_series(
        &run("ta.adx(2)\n"),
        &[
            "0.0",
            "0.0",
            "0.0",
            "100.0",
            "66.666667",
            "65.151515",
            "35.207337",
            "34.270335",
        ],
    );
}

#[test]
fn adx_two_arg_uses_second_period() {
    // PYNE quirk: the 2-arg form passes the *second* period to the ADX leg.
    assert_series(
        &run("ta.adx(2, 3)\n"),
        &[
            "0.0",
            "0.0",
            "0.0",
            "0.0",
            "0.0",
            "62.424242",
            "44.841968",
            "38.503917",
        ],
    );
}

#[test]
fn adx_matches_dmi_third_output() {
    let dmi = run("ta.dmi(2, 2)\n");
    let adx = run("ta.adx(2)\n");
    assert_eq!(dmi.len(), adx.len());
    for (i, (d, a)) in dmi.iter().zip(adx.iter()).enumerate() {
        let third = arr(d).remove(2);
        assert!(val_eq(&third, a), "bar {i}: dmi[2] {third:?} != adx {a:?}");
    }
}

#[test]
fn adx_explicit_ohlc_form_matches_two_arg() {
    let short = run("ta.adx(2)\n");
    let explicit = run("ta.adx(high, low, close, 2)\n");
    assert_eq!(short.len(), explicit.len());
    for (i, (a, b)) in short.iter().zip(explicit.iter()).enumerate() {
        assert!(val_eq(a, b), "bar {i}: {a:?} != {b:?}");
    }
}

#[test]
fn adx_length_below_one_is_zero() {
    assert_series(
        &run("ta.adx(0)\n"),
        &["0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn adx_arity_error() {
    assert_err_both("ta.adx(1.5)\n", "ta.adx takes (length)");
    assert_err_both("ta.adx(1, 2, 3)\n", "ta.adx takes (length)");
}

#[test]
fn adx_ir_agrees() {
    assert_ir_agrees("ta.adx(2)\n");
    assert_ir_agrees("ta.adx(2, 3)\n");
}

// ── ta.ao ───────────────────────────────────────────────────

#[test]
fn ao_values() {
    assert_series(
        &run("ta.ao(2, 3)\n"),
        &["na", "na", "5.0", "5.0", "2.5", "-5.0", "-5.0", "4.166667"],
    );
}

#[test]
fn ao_defaults_warm_up_na() {
    // Default slow period is 34; eight bars never fill it.
    assert_series(
        &run("ta.ao()\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn ao_arity_error() {
    assert_err_both("ta.ao(1, 2, 3)\n", "ta.ao takes at most 2 arguments");
}

#[test]
fn ao_ir_agrees() {
    assert_ir_agrees("ta.ao(2, 3)\n");
}

// ── ta.aroon ────────────────────────────────────────────────

#[test]
fn aroon_pair_order_and_values() {
    // PYNE returns [aroonDown, aroonUp].
    assert_series(
        &run("[dn, up] = ta.aroon(3)\ndn\n"),
        &[
            "na",
            "na",
            "na",
            "0.0",
            "0.0",
            "100.0",
            "66.666667",
            "33.333333",
        ],
    );
    assert_series(
        &run("[dn, up] = ta.aroon(3)\nup\n"),
        &[
            "na",
            "na",
            "na",
            "100.0",
            "66.666667",
            "33.333333",
            "0.0",
            "0.0",
        ],
    );
}

#[test]
fn aroon_warmup_is_na_pair() {
    let out = run("ta.aroon(3)\n");
    for (i, v) in out.iter().take(3).enumerate() {
        let pair = arr(v);
        assert_eq!(pair.len(), 2, "bar {i}: expected a 2-tuple");
        assert!(
            matches!(pair[0], Value::Na) && matches!(pair[1], Value::Na),
            "bar {i}: expected [na, na], got {pair:?}"
        );
    }
}

#[test]
fn aroon_python_max_nan_rule() {
    // A na bar inside the window is never "better": a na at the oldest slot
    // freezes the extreme there (Python max/min key semantics).
    assert_series(
        &run_bars("[dn, up] = ta.aroon(3)\ndn\n", &bars_na_close()),
        &["na", "na", "na", "0.0", "0.0", "100.0", "0.0", "33.333333"],
    );
    assert_series(
        &run_bars("[dn, up] = ta.aroon(3)\nup\n", &bars_na_close()),
        &[
            "na",
            "na",
            "na",
            "66.666667",
            "100.0",
            "66.666667",
            "0.0",
            "0.0",
        ],
    );
}

#[test]
fn aroon_length_below_one_is_na_pair() {
    let out = run("ta.aroon(0)\n");
    for v in &out {
        let pair = arr(v);
        assert!(matches!(pair[0], Value::Na) && matches!(pair[1], Value::Na));
    }
}

#[test]
fn aroon_arity_error() {
    assert_err_both("ta.aroon(1, 2)\n", "ta.aroon takes at most 1 argument");
}

#[test]
fn aroon_ir_agrees() {
    assert_ir_agrees("[dn, up] = ta.aroon(3)\n[dn, up]\n");
    assert_ir_agrees_bars("[dn, up] = ta.aroon(3)\n[dn, up]\n", &bars_na_close());
}

// ── ta.uo ───────────────────────────────────────────────────

#[test]
fn uo_values() {
    assert_series(
        &run("ta.uo(2, 3, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "na",
            "68.306791",
            "21.968281",
            "35.759252",
            "65.144010",
        ],
    );
}

#[test]
fn uo_zero_true_range_is_na() {
    assert_series(
        &run_bars("ta.uo(2, 3, 4)\n", &bars_flat()),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn uo_arity_error() {
    assert_err_both("ta.uo(2, 3)\n", "ta.uo takes 3 arguments");
}

#[test]
fn uo_ir_agrees() {
    assert_ir_agrees("ta.uo(2, 3, 4)\n");
}

// ── ta.vpt ──────────────────────────────────────────────────

#[test]
fn vpt_values() {
    assert_series(
        &run("ta.vpt()\n"),
        &[
            "0.0",
            "200.0",
            "350.0",
            "483.333333",
            "420.833333",
            "77.976190",
            "544.642857",
            "704.642857",
        ],
    );
}

#[test]
fn vpt_matches_pvt() {
    let vpt = run("ta.vpt()\n");
    let pvt = run("ta.pvt()\n");
    for (i, (a, b)) in vpt.iter().zip(pvt.iter()).enumerate() {
        assert!(val_eq(a, b), "bar {i}: vpt {a:?} != pvt {b:?}");
    }
}

#[test]
fn vpt_arity_error() {
    assert_err_both("ta.vpt(1, 2)\n", "ta.vpt takes at most 1 argument");
}

#[test]
fn vpt_ir_agrees() {
    assert_ir_agrees("ta.vpt()\n");
}

// ── ta.cmf ──────────────────────────────────────────────────

#[test]
fn cmf_values() {
    assert_series(
        &run_bars("ta.cmf(2)\n", &bars_asym()),
        &[
            "0.0",
            "0.0",
            "1.2",
            "0.857143",
            "0.0",
            "-0.109091",
            "-0.092308",
            "-0.106667",
        ],
    );
}

#[test]
fn cmf_explicit_form_matches_period_form() {
    let period = run_bars("ta.cmf(2)\n", &bars_asym());
    let explicit = run_bars("ta.cmf(close, high, low, volume, 2)\n", &bars_asym());
    assert_eq!(period.len(), explicit.len());
    for (i, (a, b)) in period.iter().zip(explicit.iter()).enumerate() {
        assert!(val_eq(a, b), "bar {i}: {a:?} != {b:?}");
    }
}

#[test]
fn cmf_zero_range_bar_is_zero_flow() {
    assert_series(
        &run_bars("ta.cmf(2)\n", &bars_flat()),
        &["0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn cmf_arity_error() {
    assert_err_both("ta.cmf()\n", "ta.cmf takes a period");
    assert_err_both("ta.cmf(1, 2)\n", "ta.cmf takes a period");
}

#[test]
fn cmf_ir_agrees() {
    assert_ir_agrees_bars("ta.cmf(2)\n", &bars_asym());
}

// ── ta.dpo ──────────────────────────────────────────────────

#[test]
fn dpo_values() {
    assert_series(
        &run("ta.dpo(3)\n"),
        &["na", "na", "0.0", "0.0", "5.0", "5.0", "-10.0", "1.666667"],
    );
}

#[test]
fn dpo_length_one_is_zero() {
    assert_series(
        &run("ta.dpo(1)\n"),
        &["0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn dpo_arity_error() {
    assert_err_both("ta.dpo()\n", "ta.dpo takes 1 argument");
}

#[test]
fn dpo_ir_agrees() {
    assert_ir_agrees("ta.dpo(3)\n");
}

// ── ta.kst ──────────────────────────────────────────────────

#[test]
fn kst_values() {
    assert_series(
        &run("ta.kst(1, 2, 3, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "156.666667",
            "32.5",
            "-50.178571",
            "-10.238095",
            "28.285714",
        ],
    );
}

#[test]
fn kst_all_ones_is_zero() {
    assert_series(
        &run("ta.kst(1, 1, 1, 1)\n"),
        &["0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn kst_arity_error() {
    assert_err_both("ta.kst(1, 2, 3)\n", "ta.kst takes 4 arguments");
}

#[test]
fn kst_ir_agrees() {
    assert_ir_agrees("ta.kst(1, 2, 3, 4)\n");
}

// ── cross-cutting ───────────────────────────────────────────

/// All twelve names resolve through the `ta` namespace and evaluate in one
/// script without an "unknown member" error.
#[test]
fn all_slice_names_resolve() {
    let src = "a = ta.sum(close, 2)\n\
               b = ta.range(3)\n\
               c = ta.max(close, 2)\n\
               d = ta.min(close, 2)\n\
               e = ta.adx(2)\n\
               f = ta.ao(2, 3)\n\
               [g, h] = ta.aroon(3)\n\
               i = ta.uo(2, 3, 4)\n\
               j = ta.vpt()\n\
               k = ta.cmf(2)\n\
               l = ta.dpo(3)\n\
               m = ta.kst(1, 2, 3, 4)\n\
               a + b + c + d + e + f + g + h + i + j + k + l + m\n";
    let out = run(src);
    assert_eq!(out.len(), 8);
    assert_ir_agrees(src);
}

#[test]
fn non_integral_length_errors_carry_spans() {
    for src in [
        "ta.range(close, 1.5)\n",
        "ta.max(close, 1.5)\n",
        "ta.uo(1.5, 2, 3)\n",
        "ta.cmf(1.5)\n",
        "ta.dpo(1.5)\n",
        "ta.kst(1, 2, 3, 1.5)\n",
    ] {
        let err = run_err(src);
        assert!(
            err.message.contains("must be an integer"),
            "expected an integer-length error for {src:?}, got {err}"
        );
        assert!(err.span.is_some(), "error must carry a span for {src:?}");
    }
}

#[test]
fn scalar_arms_return_numbers_not_arrays() {
    // Every arm in this slice is scalar except ta.aroon.
    for src in [
        "ta.sum(close, 2)\n",
        "ta.range(3)\n",
        "ta.max(close, 2)\n",
        "ta.min(close, 2)\n",
        "ta.adx(2)\n",
        "ta.ao(2, 3)\n",
        "ta.uo(2, 3, 4)\n",
        "ta.vpt()\n",
        "ta.cmf(2)\n",
        "ta.dpo(3)\n",
        "ta.kst(1, 2, 3, 4)\n",
    ] {
        for v in run(src) {
            assert!(
                matches!(v, Value::Float(_) | Value::Int(_) | Value::Na),
                "expected a scalar from {src:?}, got {v:?}"
            );
        }
    }
}
