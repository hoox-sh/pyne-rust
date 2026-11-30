// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4l (tail): ta.stoch / ta.dmi / ta.supertrend / ta.kc / ta.kcw /
//! ta.linreg / ta.vwma / ta.alma / ta.swma.
//!
//! Fixture: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//! low = close - 1.5, volume = [100 .. 800]. All expected values are
//! hand-verified against the PYNE bar-mode (incremental) kernels — see
//! docs/port/slice-4l-handoff.md for the oracle procedure.
//!
//! Formulas:
//!   stoch  = 100 * (c - ll) / (hh - ll) over `length`; hh == ll -> 50;
//!            any na in the high/low window or na source -> na
//!   dmi    = (+DI, -DI, ADX); +DM/-DM/TR Wilder-smoothed (RMA); bar 0 has
//!            TR = na (DI leg DM = 0, ADX leg DM = na); DI is na until the
//!            ATR seeds (bar `di_len`); ADX is 0.0 until the adxSmoothing
//!            leg seeds (bar ~2*adx_len), then RMA of DX
//!   supertrend = mid +- factor * ATR(Wilder), direction -1 if close >= mid
//!            else +1; ATR na -> width 0 (band collapses to mid)
//!   kc     = [ema(src, len), ema + mult * ATR(len), ema - mult * ATR(len)];
//!            ATR uses the source as its close leg; warm-up -> upper == lower
//!   kcw    = upper - lower (na while kc is na)
//!   linreg = OLS over the window, skip-na with compressed x = 0..n-1;
//!            fitted value at x = n - 1 - offset
//!   vwma   = sum(src*vol) / sum(vol) over the window; any na in either
//!            window -> na; sum(vol) == 0 -> na
//!   alma   = sum(w_i * x_i) / sum(w_i), w = exp(-(i-m)^2 / 2s^2),
//!            m = offset*(len-1), s = len/sigma; na in window -> na
//!   swma   = (x0 + 2*x1 + 2*x2 + x3) / 6 over the last 4 bars

use pyne::eval::{eval_bars, Bar, EvalError, Value};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    let vols = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    closes
        .iter()
        .zip(vols.iter())
        .enumerate()
        .map(|(i, (&c, &v))| Bar::new(c, c + 1.5, c - 1.5, c, v, (i as i64 + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

fn run_bars(src: &str, b: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, b).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// na-aware equality: Na == Na, Int == Int, Float == Float (exact).
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => false,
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

fn assert_arrays(actual: &[Value], expected: &[&[&str]]) {
    assert_eq!(actual.len(), expected.len());
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        match got {
            Value::Na => assert!(
                want.iter().all(|w| *w == "na"),
                "bar {i}: expected array, got na"
            ),
            Value::Array(a) => {
                let a = a.borrow();
                assert_eq!(a.len(), want.len(), "bar {i} arity");
                for (j, (g, w)) in a.iter().zip(want.iter()).enumerate() {
                    if *w == "na" {
                        assert!(matches!(g, Value::Na), "bar {i} elem {j}: expected na");
                    } else {
                        let wv: f64 = w.parse().unwrap();
                        match num(g) {
                            Some(f) => assert!(
                                (f - wv).abs() < 1e-6,
                                "bar {i} elem {j}: got {f}, want {wv}"
                            ),
                            None => panic!("bar {i} elem {j}: expected number {wv}, got {g:?}"),
                        }
                    }
                }
            }
            other => panic!("bar {i}: expected array or na, got {other:?}"),
        }
    }
}

// ──────────────────────── stoch

#[test]
fn stoch_one_arg_values() {
    assert_series(
        &run("ta.stoch(3)\n"),
        &[
            "na",
            "na",
            "93.478261",
            "93.478261",
            "50.0",
            "5.357143",
            "50.0",
            "91.666667",
        ],
    );
}

#[test]
fn stoch_two_arg_form_ignores_d_period() {
    // PYNE: (kLength, dPeriod) — dPeriod accepted and ignored, %K returned.
    let two = run("ta.stoch(2, 5)\n");
    let one = run("ta.stoch(2)\n");
    for (i, (a, b)) in two.iter().zip(one.iter()).enumerate() {
        assert!(val_eq(a, b), "bar {i}: {a:?} vs {b:?}");
    }
    assert_series(
        &one,
        &[
            "na",
            "88.461538",
            "88.461538",
            "88.461538",
            "18.75",
            "6.521739",
            "88.461538",
            "81.25",
        ],
    );
}

#[test]
fn stoch_four_arg_form() {
    assert_series(
        &run("ta.stoch(close, high, low, 3)\n"),
        &[
            "na",
            "na",
            "93.478261",
            "93.478261",
            "50.0",
            "5.357143",
            "50.0",
            "91.666667",
        ],
    );
}

#[test]
fn stoch_flat_high_low_yields_fifty() {
    // hh == ll every bar -> 50.0 after warm-up
    let flat: Vec<Bar> = (0..6)
        .map(|i| Bar::new(7.0, 7.0, 7.0, 7.0, 100.0, (i + 1) as i64))
        .collect();
    assert_series(
        &run_bars("ta.stoch(3)\n", &flat),
        &["na", "na", "50.0", "50.0", "50.0", "50.0"],
    );
}

#[test]
fn stoch_na_in_high_window_poisons_until_clean() {
    let src = "hh = bar_index == 4 ? na : high\nta.stoch(close, hh, low, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "93.478261",
            "93.478261",
            "na",
            "na",
            "na",
            "91.666667",
        ],
    );
}

#[test]
fn stoch_na_source_poisons_current_bar_only() {
    // source na affects only the current bar; windows track high/low
    let src = "x = bar_index == 4 ? na : close\nta.stoch(x, high, low, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "93.478261",
            "93.478261",
            "na",
            "5.357143",
            "50.0",
            "91.666667",
        ],
    );
}

#[test]
fn stoch_arity_and_type_errors() {
    assert!(run_err("ta.stoch(1, 2, 3)\n").message.contains("ta.stoch"));
    assert!(run_err("ta.stoch(1, 2, 3, 4, 5)\n")
        .message
        .contains("ta.stoch"));
    assert!(run_err("ta.stoch()\n").message.contains("ta.stoch"));
    // 2-arg form requires both args period-like. NOTE (slice 10b): PYNE
    // `_is_period_like` unwraps a series' `.current`, and every close on this
    // fixture is a whole float, so `close` *is* period-like in PYNE — the
    // engine must not error here either. Length then tracks the current
    // close per bar (>= 10 on this fixture), the window never fills across
    // 8 bars, and the result is na.
    assert_series(
        &run("ta.stoch(close, 3)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
    assert!(run_err("ta.stoch(3.5)\n").message.contains("length"));
    assert!(run_err("ta.stoch(close, high, low, \"x\")\n")
        .message
        .contains("length"));
    // length < 1 → na, not an error
    assert_series(
        &run("ta.stoch(0)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

// ──────────────────────── dmi

const DMI_2_2: [&[&str]; 8] = [
    &["na", "na", "0.0"],
    &["na", "na", "0.0"],
    &["65.217391", "0.0", "0.0"],
    &["76.086957", "0.0", "100.0"],
    &["48.611111", "27.777778", "66.666667"],
    &["14.344262", "73.770492", "65.151515"],
    &["45.560748", "42.056075", "35.207337"],
    &["55.817610", "28.301887", "34.270335"],
];

const DMI_3_3: [&[&str]; 8] = [
    &["na", "na", "0.0"],
    &["na", "na", "0.0"],
    &["na", "na", "0.0"],
    &["67.632850", "0.0", "0.0"],
    &["52.730697", "16.949153", "0.0"],
    &["25.191183", "56.680162", "62.424242"],
    &["43.430021", "39.942939", "44.841968"],
    &["50.136274", "31.945237", "38.503917"],
];

#[test]
fn dmi_2_2_values() {
    assert_arrays(&run("ta.dmi(2, 2)\n"), &DMI_2_2);
}

#[test]
fn dmi_3_3_values() {
    assert_arrays(&run("ta.dmi(3, 3)\n"), &DMI_3_3);
}

#[test]
fn dmi_four_arg_matches_two_arg_with_adx_eq_di_len() {
    let a = run("ta.dmi(high, low, close, 3)\n");
    let b = run("ta.dmi(3, 3)\n");
    for (x, y) in a.iter().zip(b.iter()) {
        match (x, y) {
            (Value::Array(a), Value::Array(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                for (x, y) in a.iter().zip(b.iter()) {
                    match (x, y) {
                        (Value::Na, Value::Na) => {}
                        (Value::Float(x), Value::Float(y)) => {
                            assert!((x - y).abs() < 1e-9, "{x} vs {y}")
                        }
                        _ => panic!("mismatch {x:?} vs {y:?}"),
                    }
                }
            }
            _ => panic!("expected arrays"),
        }
    }
}

#[test]
fn dmi_na_ohlc_4arg() {
    // h/l na at bar 4: DI bar 4 shifts (bar-3 DI seed still holds), ADX leg
    // skips the bar (nan DM) and reports 100 from bar 5 on.
    let src = "hh = bar_index == 4 ? na : high\nll = bar_index == 4 ? na : low\nxx = bar_index == 4 ? na : close\nta.dmi(hh, ll, xx, 3)\n";
    assert_arrays(
        &run(src),
        &[
            &["na", "na", "0.0"],
            &["na", "na", "0.0"],
            &["na", "na", "0.0"],
            &["67.632850", "0.0", "0.0"],
            &["24.691358", "61.111111", "0.0"],
            &["16.460905", "40.740741", "100.0"],
            &["31.614169", "31.983385", "100.0"],
            &["38.598546", "27.053140", "100.0"],
        ],
    );
}

#[test]
fn dmi_destructured() {
    let out = run("[p, m, a] = ta.dmi(2, 2)\n[p, m, a]\n");
    for (i, v) in out.iter().enumerate() {
        match v {
            Value::Array(a) => {
                let t = DMI_2_2[i];
                let a = a.borrow();
                for (j, (g, w)) in a.iter().zip(t.iter()).enumerate() {
                    if *w == "na" {
                        assert!(matches!(g, Value::Na), "bar {i} elem {j}");
                    } else {
                        let wv: f64 = w.parse().unwrap();
                        assert!((num(g).unwrap() - wv).abs() < 1e-6);
                    }
                }
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

#[test]
fn dmi_soft_na_and_arity() {
    assert_arrays(
        &run("ta.dmi(0, 2)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
        ],
    );
    assert!(run_err("ta.dmi(2)\n").message.contains("ta.dmi"));
    assert!(run_err("ta.dmi(2, 2, 2)\n").message.contains("ta.dmi"));
    assert!(run_err("ta.dmi(2, 2, 2, 2, 2)\n")
        .message
        .contains("ta.dmi"));
}

// ──────────────────────── supertrend

const SUPERTREND: [&[&str]; 8] = [
    &["10.0", "-1"],
    &["20.0", "-1"],
    &["17.0", "-1"],
    &["25.583333", "-1"],
    &["22.138889", "-1"],
    &["-4.324074", "-1"],
    &["6.367284", "-1"],
    &["14.328189", "-1"],
];

#[test]
fn supertrend_values() {
    assert_arrays(&run("ta.supertrend(1.5, 3)\n"), &SUPERTREND);
}

#[test]
fn supertrend_direction_is_int_and_downtrend_flips() {
    // bars whose close sits below the (high+low)/2 mid -> direction +1
    let bars: Vec<Bar> = [10.0f64, 12.0, 14.0, 13.0, 11.0, 9.0, 8.0, 7.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 3.0, c - 1.0, c, 100.0, (i as i64 + 1) * 1000))
        .collect();
    let out = run_bars("ta.supertrend(1.5, 3)\n", &bars);
    for (i, v) in out.iter().enumerate() {
        match v {
            Value::Array(a) => {
                let a = a.borrow();
                assert_eq!(a[1], Value::Int(1), "bar {i} direction");
                assert!(matches!(a[0], Value::Float(_)));
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

#[test]
fn supertrend_legacy_4arg_matches_2arg() {
    let a = run("ta.supertrend(high, low, 3, 1.5)\n");
    let b = run("ta.supertrend(1.5, 3)\n");
    for (x, y) in a.iter().zip(b.iter()) {
        match (x, y) {
            (Value::Array(a), Value::Array(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                assert_eq!(a[1], b[1]);
                match (num(&a[0]), num(&b[0])) {
                    (Some(x), Some(y)) => assert!((x - y).abs() < 1e-9),
                    _ => panic!("non-float supertrend"),
                }
            }
            _ => panic!("expected arrays"),
        }
    }
}

#[test]
fn supertrend_destructured() {
    let out = run("[s, d] = ta.supertrend(1.5, 3)\n[s, d]\n");
    for (i, v) in out.iter().enumerate() {
        match v {
            Value::Array(a) => {
                let a = a.borrow();
                let wv: f64 = SUPERTREND[i][0].parse().unwrap();
                assert!((num(&a[0]).unwrap() - wv).abs() < 1e-6);
                assert_eq!(a[1], Value::Int(-1));
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

#[test]
fn supertrend_arity_and_type_errors() {
    assert!(run_err("ta.supertrend(1.5)\n")
        .message
        .contains("supertrend"));
    assert!(run_err("ta.supertrend(\"x\", 3)\n")
        .message
        .contains("supertrend"));
    assert!(run_err("ta.supertrend(1.5, 0)\n")
        .message
        .contains("positive"));
    assert!(run_err("ta.supertrend(1.5, 2.5)\n")
        .message
        .contains("positive"));
}

// ──────────────────────── kc / kcw

const KC_3ARG: [&[&str]; 8] = [
    &["na", "na", "na"],
    &["na", "na", "na"],
    &["20.0", "33.0", "7.0"],
    &["30.0", "44.416667", "15.583333"],
    &["32.5", "45.361111", "19.638889"],
    &["23.75", "43.074074", "4.425926"],
    &["24.375", "43.007716", "5.742284"],
    &["27.1875", "42.859311", "11.515689"],
];

#[test]
fn kc_3arg_values() {
    assert_arrays(&run("ta.kc(close, 3, 1.5)\n"), &KC_3ARG);
}

#[test]
fn kc_legacy_4arg() {
    assert_arrays(
        &run("ta.kc(high, low, close, 3)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "28.666667", "11.333333"],
            &["30.0", "39.611111", "20.388889"],
            &["32.5", "41.074074", "23.925926"],
            &["23.75", "36.632716", "10.867284"],
            &["24.375", "36.796810", "11.953189"],
            &["27.1875", "37.635374", "16.739626"],
        ],
    );
}

#[test]
fn kc_legacy_5arg_mult() {
    assert_arrays(
        &run("ta.kc(high, low, close, 3, 2.0)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "37.333333", "2.666667"],
            &["30.0", "49.222222", "10.777778"],
            &["32.5", "49.648148", "15.351852"],
            &["23.75", "49.515432", "-2.015432"],
            &["24.375", "49.218621", "-0.468621"],
            &["27.1875", "48.083248", "6.291752"],
        ],
    );
}

#[test]
fn kc_na_source_holds_middle_zeroes_width() {
    let src = "x = bar_index == 4 ? na : close\nta.kc(x, 3, 1.5)\n";
    assert_arrays(
        &run(src),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "33.0", "7.0"],
            &["30.0", "44.416667", "15.583333"],
            &["30.0", "30.0", "30.0"],
            &["22.5", "22.5", "22.5"],
            &["23.75", "39.111111", "8.388889"],
            &["26.875", "40.365741", "13.384259"],
        ],
    );
}

#[test]
fn kcw_values() {
    assert_series(
        &run("ta.kcw(close, 3, 1.5)\n"),
        &[
            "na",
            "na",
            "26.0",
            "28.833333",
            "25.722222",
            "38.648148",
            "37.265432",
            "31.343621",
        ],
    );
}

#[test]
fn kc_destructured() {
    let out = run("[m, u, l] = ta.kc(close, 3, 1.5)\n[m, u, l]\n");
    for (i, v) in out.iter().enumerate() {
        match v {
            Value::Array(a) => {
                let a = a.borrow();
                let t = KC_3ARG[i];
                for (j, (g, w)) in a.iter().zip(t.iter()).enumerate() {
                    if *w == "na" {
                        assert!(matches!(g, Value::Na), "bar {i} elem {j}");
                    } else {
                        let wv: f64 = w.parse().unwrap();
                        assert!((num(g).unwrap() - wv).abs() < 1e-6);
                    }
                }
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

#[test]
fn kc_arity_and_type_errors() {
    assert!(run_err("ta.kc(close)\n").message.contains("ta.kc"));
    assert!(run_err("ta.kc(close, 3)\n").message.contains("ta.kc"));
    assert!(run_err("ta.kc(high, low, close, 3, \"x\")\n")
        .message
        .contains("mult"));
    assert!(run_err("ta.kc(close, 3, \"x\")\n").message.contains("mult"));
    assert!(run_err("ta.kc(close, 3, true)\n").message.contains("mult"));
    assert!(run_err("ta.kc(close, 0, 1.5)\n")
        .message
        .contains("positive"));
    assert!(run_err("ta.kcw(close, 3)\n").message.contains("ta.kcw"));
}

// ──────────────────────── linreg

#[test]
fn linreg_values() {
    assert_series(
        &run("ta.linreg(close, 3)\n"),
        &[
            "na",
            "na",
            "30.0",
            "40.0",
            "37.5",
            "17.5",
            "20.0",
            "30.833333",
        ],
    );
    assert_series(
        &run("ta.linreg(close, 3, 1)\n"),
        &[
            "na",
            "na",
            "20.0",
            "30.0",
            "35.0",
            "30.0",
            "25.0",
            "23.333333",
        ],
    );
    assert_series(
        &run("ta.linreg(close, 3, 2)\n"),
        &[
            "na",
            "na",
            "10.0",
            "20.0",
            "32.5",
            "42.5",
            "30.0",
            "15.833333",
        ],
    );
    assert_series(
        &run("ta.linreg(close, 2)\n"),
        &["na", "20.0", "30.0", "40.0", "35.0", "15.0", "25.0", "30.0"],
    );
}

#[test]
fn linreg_skip_na() {
    let src = "x = bar_index == 4 ? na : close\nta.linreg(x, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "30.0",
            "40.0",
            "40.0",
            "15.0",
            "25.0",
            "30.833333",
        ],
    );
    let src2 = "x = bar_index == 4 ? na : close\nta.linreg(x, 2)\n";
    assert_series(
        &run(src2),
        &["na", "20.0", "30.0", "40.0", "na", "na", "25.0", "30.0"],
    );
}

#[test]
fn linreg_na_offset_defaults_to_zero() {
    let a = run("ta.linreg(close, 3, na)\n");
    let b = run("ta.linreg(close, 3)\n");
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        assert!(val_eq(x, y), "bar {i}: {x:?} vs {y:?}");
    }
}

#[test]
fn linreg_length_below_two_is_na_not_error() {
    assert_series(
        &run("ta.linreg(close, 1)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn linreg_arity_and_type_errors() {
    assert!(run_err("ta.linreg(close)\n").message.contains("ta.linreg"));
    assert!(run_err("ta.linreg(close, 3, 1, 7)\n")
        .message
        .contains("ta.linreg"));
    assert!(run_err("ta.linreg(close, 2.5)\n")
        .message
        .contains("length"));
    assert!(run_err("ta.linreg(close, 3, \"x\")\n")
        .message
        .contains("offset"));
}

// ──────────────────────── vwma

const VWMA: [&str; 8] = [
    "na",
    "na",
    "23.333333",
    "32.222222",
    "35.416667",
    "28.333333",
    "24.444444",
    "24.047619",
];

#[test]
fn vwma_two_arg() {
    assert_series(&run("ta.vwma(close, 3)\n"), &VWMA);
}

#[test]
fn vwma_one_arg_uses_close_and_context_volume() {
    assert_series(&run("ta.vwma(3)\n"), &VWMA);
}

#[test]
fn vwma_three_arg_explicit_volume() {
    assert_series(&run("ta.vwma(close, volume, 3)\n"), &VWMA);
}

#[test]
fn vwma_na_source_window() {
    let src = "x = bar_index == 4 ? na : close\nta.vwma(x, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "23.333333",
            "32.222222",
            "na",
            "na",
            "na",
            "24.047619",
        ],
    );
}

#[test]
fn vwma_na_volume_window() {
    let src = "v = bar_index == 4 ? na : volume\nta.vwma(close, v, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "23.333333",
            "32.222222",
            "na",
            "na",
            "na",
            "24.047619",
        ],
    );
}

#[test]
fn vwma_zero_volume_is_na() {
    let zero_vol: Vec<Bar> = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 0.0, (i as i64 + 1) * 1000))
        .collect();
    assert_series(
        &run_bars("ta.vwma(close, 3)\n", &zero_vol),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn vwma_arity_and_type_errors() {
    assert!(run_err("ta.vwma()\n").message.contains("ta.vwma"));
    assert!(run_err("ta.vwma(close, 2.5)\n").message.contains("integer"));
    assert!(run_err("ta.vwma(close, \"x\")\n")
        .message
        .contains("integer"));
    assert!(run_err("ta.vwma(close, 3, 2.5)\n")
        .message
        .contains("integer"));
    assert!(run_err("ta.vwma(close, 3, 1, 1)\n")
        .message
        .contains("ta.vwma"));
    assert!(run_err("ta.vwma(2.5)\n").message.contains("ta.vwma"));
}

// ──────────────────────── alma

#[test]
fn alma_default_offset_sigma() {
    assert_series(
        &run("ta.alma(close, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "34.620277",
            "37.039143",
            "25.102394",
            "20.915380",
            "27.105900",
        ],
    );
    // explicit defaults must match
    assert_series(
        &run("ta.alma(close, 4, 0.85, 6)\n"),
        &[
            "na",
            "na",
            "na",
            "34.620277",
            "37.039143",
            "25.102394",
            "20.915380",
            "27.105900",
        ],
    );
}

#[test]
fn alma_explicit_params() {
    assert_series(
        &run("ta.alma(close, 3, 0.5, 2.0)\n"),
        &[
            "na",
            "na",
            "20.0",
            "30.0",
            "35.382980",
            "30.382980",
            "24.234040",
            "23.460993",
        ],
    );
}

#[test]
fn alma_na_window() {
    let src = "x = bar_index == 4 ? na : close\nta.alma(x, 4)\n";
    assert_series(
        &run(src),
        &["na", "na", "na", "34.620277", "na", "na", "na", "na"],
    );
}

#[test]
fn alma_length_below_one_is_na_not_error() {
    assert_series(
        &run("ta.alma(close, 0)\n"),
        &["na", "na", "na", "na", "na", "na", "na", "na"],
    );
}

#[test]
fn alma_arity_and_type_errors() {
    assert!(run_err("ta.alma(close)\n").message.contains("ta.alma"));
    assert!(run_err("ta.alma(close, 4, 0.85, 6, 1)\n")
        .message
        .contains("ta.alma"));
    assert!(run_err("ta.alma(close, 2.5)\n").message.contains("length"));
}

#[test]
fn alma_sigma_zero_gives_equal_weights() {
    // sigma == 0: PYNE incremental path uses uniform weights (== SMA)
    let alma = run("ta.alma(close, 3, 0.85, 0)\n");
    let sma = run("ta.sma(close, 3)\n");
    for (a, b) in alma.iter().zip(sma.iter()) {
        match (num(a), num(b)) {
            (Some(x), Some(y)) => assert!((x - y).abs() < 1e-9),
            (None, None) => {}
            _ => panic!("mismatch: {a:?} vs {b:?}"),
        }
    }
}

// ──────────────────────── swma

#[test]
fn swma_values() {
    assert_series(
        &run("ta.swma(close)\n"),
        &[
            "na",
            "na",
            "na",
            "25.0",
            "32.5",
            "32.5",
            "27.5",
            "24.166667",
        ],
    );
}

#[test]
fn swma_na_window() {
    let src = "x = bar_index == 4 ? na : close\nta.swma(x)\n";
    assert_series(
        &run(src),
        &["na", "na", "na", "25.0", "na", "na", "na", "na"],
    );
}

#[test]
fn swma_arity() {
    assert!(run_err("ta.swma()\n").message.contains("ta.swma"));
    assert!(run_err("ta.swma(close, 3)\n").message.contains("ta.swma"));
}

// ──────────────────────── call-site state + memoization

#[test]
fn same_site_double_eval_is_memoized() {
    // f() evaluates the ta.dmi call twice per bar; memo must prevent
    // advancing the state twice per bar.
    let out = run("f() => ta.dmi(3, 3)\na = f()\nb = f()\na[2] == b[2] ? 1 : 0\n");
    for (i, v) in out.iter().enumerate() {
        // bar 0..2 have adx == 0.0 on both sides; compare exact ints
        assert_eq!(*v, Value::Int(1), "bar {i}");
    }
}

#[test]
fn ta_kc_two_call_sites_are_independent() {
    let out = run("a = ta.kc(close, 3, 1.5)\nb = ta.kc(close, 3, 1.5)\n(na(a[1]) and na(b[1])) or a[1] == b[1]\n");
    for (i, v) in out.iter().enumerate() {
        assert_eq!(*v, Value::Bool(true), "bar {i}");
    }
}

#[test]
fn kc_and_kcw_are_independent_state() {
    // ta.kcw keeps its own kc state; both advance once per bar.
    let out = run("w = ta.kcw(close, 3, 1.5)\nk = ta.kc(close, 3, 1.5)\n[w, k[1] - k[2]]\n");
    for (i, v) in out.iter().enumerate() {
        match v {
            Value::Array(a) => {
                let a = a.borrow();
                match (num(&a[0]), num(&a[1])) {
                    (Some(x), Some(y)) => assert!((x - y).abs() < 1e-9, "bar {i}: {x} vs {y}"),
                    (None, None) => {}
                    _ => panic!("bar {i}: mismatch {a:?}"),
                }
            }
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

#[test]
fn fresh_runs_repeat_values() {
    let a = run("ta.dmi(3, 3)\n");
    let b = run("ta.dmi(3, 3)\n");
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b.iter()) {
        match (x, y) {
            (Value::Array(x), Value::Array(y)) => {
                let (x, y) = (x.borrow(), y.borrow());
                for (p, q) in x.iter().zip(y.iter()) {
                    match (p, q) {
                        (Value::Na, Value::Na) => {}
                        (Value::Float(p), Value::Float(q)) => assert_eq!(p, q),
                        _ => panic!("mismatch {p:?} vs {q:?}"),
                    }
                }
            }
            _ => panic!("expected arrays"),
        }
    }
}
