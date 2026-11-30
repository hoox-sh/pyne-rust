// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4k: ta.highestbars / ta.lowestbars / ta.wma / ta.bb / ta.bbw / ta.macd.
//!
//! Fixture: bars (o=h=c+1.5, l=c-1.5, v=1000), close = [10, 20, 30, 40, 35, 15, 25, 30].
//! All expected values are hand-derived from the reference formulas:
//!   wma(n)   = sum_{i} w_i * x_i / (n(n+1)/2), weights 1..n oldest→newest, full window required
//!   bb       = middle = sma, bands = middle ± mult * pop-stdev; na until the window is all non-na
//!   bbw      = (upper - lower) / middle, na if middle == 0
//!   macd     = ema(fast) - ema(slow); signal = ema(macd, signal); hist = macd - signal
//!   bars     = offset (0 = current bar, negative = bars ago); rightmost occurrence wins ties;
//!              na samples are skipped; na until the window fills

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

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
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

fn array_at(v: &Value, i: usize) -> Vec<f64> {
    match v {
        Value::Array(a) => a
            .borrow()
            .iter()
            .map(|e| num(e).unwrap_or(f64::NAN))
            .collect(),
        other => panic!("bar {i}: expected array, got {other:?}"),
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
            Value::Array(_) => {
                let got = array_at(got, i);
                assert_eq!(got.len(), want.len(), "bar {i} arity");
                for (j, (g, w)) in got.iter().zip(want.iter()).enumerate() {
                    if *w == "na" {
                        assert!(g.is_nan(), "bar {i} elem {j}: expected na, got {g}");
                    } else {
                        let wv: f64 = w.parse().unwrap();
                        assert!(
                            (g - wv).abs() < 1e-6,
                            "bar {i} elem {j}: got {g}, want {wv}"
                        );
                    }
                }
            }
            other => panic!("bar {i}: expected array or na, got {other:?}"),
        }
    }
}

// ──────────────────────── wma

#[test]
fn wma3_values() {
    assert_series(
        &run("ta.wma(close, 3)\n"),
        &[
            "na",
            "na",
            "23.333333",
            "33.333333",
            "35.833333",
            "25.833333",
            "23.333333",
            "25.833333",
        ],
    );
}

#[test]
fn wma2_values() {
    assert_series(
        &run("ta.wma(close, 2)\n"),
        &[
            "na",
            "16.666667",
            "26.666667",
            "36.666667",
            "36.666667",
            "21.666667",
            "21.666667",
            "28.333333",
        ],
    );
}

#[test]
fn wma_constant_source_is_constant_after_warmup() {
    assert_series(
        &run("ta.wma(close * 0 + 7, 3)\n"),
        &["na", "na", "7", "7", "7", "7", "7", "7"],
    );
}

#[test]
fn wma_na_window_blocks_output_until_clean() {
    // na at bar 4: windows covering bar 4 (bars 4..6) are na; bar 7 is clean again.
    let src = "x = bar_index == 4 ? na : close\nta.wma(x, 3)\n";
    assert_series(
        &run(src),
        &[
            "na",
            "na",
            "23.333333",
            "33.333333",
            "na",
            "na",
            "na",
            "25.833333",
        ],
    );
}

// ──────────────────────── highestbars / lowestbars

#[test]
fn highestbars3_values() {
    assert_series(
        &run("ta.highestbars(close, 3)\n"),
        &["na", "na", "0", "0", "-1", "-2", "-2", "0"],
    );
}

#[test]
fn lowestbars3_values() {
    assert_series(
        &run("ta.lowestbars(close, 3)\n"),
        &["na", "na", "-2", "-2", "-2", "0", "-1", "-2"],
    );
}

#[test]
fn bars_ties_prefer_rightmost() {
    // every sample equal -> the most recent bar wins the tie
    assert_series(
        &run("ta.highestbars(close * 0 + 1, 3)\n"),
        &["na", "na", "0", "0", "0", "0", "0", "0"],
    );
    assert_series(
        &run("ta.lowestbars(close * 0 + 1, 3)\n"),
        &["na", "na", "0", "0", "0", "0", "0", "0"],
    );
}

#[test]
fn bars_single_arg_form_uses_high_low() {
    // single-arg form: source defaults to high / low
    assert_series(
        &run("ta.highestbars(3)\n"),
        &["na", "na", "0", "0", "-1", "-2", "-2", "0"],
    );
    assert_series(
        &run("ta.lowestbars(3)\n"),
        &["na", "na", "-2", "-2", "-2", "0", "-1", "-2"],
    );
}

#[test]
fn bars_single_arg_tracks_high_not_close() {
    // custom bars where close ordering != high ordering
    let b = vec![
        Bar::new(1.0, 100.0, 5.0, 50.0, 1.0, 1),
        Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 2),
        Bar::new(1.0, 50.0, 9.0, 30.0, 1.0, 3),
    ];
    let script = parse("ta.highestbars(3)\n").unwrap();
    let out = eval_bars(&script, &b).unwrap();
    // bar 2: window highs = [100, 1, 50] -> max at offset 0 -> -2
    assert_eq!(out[2], Value::Float(-2.0));
    let script = parse("ta.lowestbars(3)\n").unwrap();
    let out = eval_bars(&script, &b).unwrap();
    // bar 2: window lows = [5, 1, 9] -> min at offset 1 -> -1
    assert_eq!(out[2], Value::Float(-1.0));
}

#[test]
fn bars_na_window_skips_na_samples() {
    // na at bar 4: bar 5 window = [40, 30, na? no...] -- window at bar 5 is bars 3,4,5 = [40, na, 15]
    // with na skipped, the max is 40 at offset -2
    let src = "x = bar_index == 4 ? na : close\nta.highestbars(x, 3)\n";
    // bar4 window [30,40,na] -> max 40 at idx 1 -> -1; bar5 [40,na,15] -> -2;
    // bar6 [na,15,25] -> 0; bar7 [15,25,30] -> 0
    assert_series(&run(src), &["na", "na", "0", "0", "-1", "-2", "0", "0"]);
}

#[test]
fn bars_all_na_window_is_na() {
    // x = [10, 20, 30, 40, na, na, na, na]
    // bar4: window [30,40,na] → max 40 @ 1 → -1; bar5: [40,na,na] → -2
    // bar6: [na,na,na] → all na → na; bar7: [na,na,na] → na
    let src = "x = bar_index >= 4 ? na : close\nta.highestbars(x, 3)\n";
    assert_series(&run(src), &["na", "na", "0", "0", "-1", "-2", "na", "na"]);
}

// ──────────────────────── bb / bbw

#[test]
fn bb_values() {
    assert_arrays(
        &run("ta.bb(close, 3, 2)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "36.329932", "3.670068"],
            &["30.0", "46.329932", "13.670068"],
            &["35.0", "43.164966", "26.835034"],
            &["30.0", "51.602469", "8.397531"],
            &["25.0", "41.329932", "8.670068"],
            &["23.333333", "35.805525", "10.861142"],
        ],
    );
}

#[test]
fn bb_destructured() {
    let out = run("[m, u, l] = ta.bb(close, 3, 2)\n[m, u, l]\n");
    match &out[2] {
        Value::Array(a) => {
            let v = a.borrow();
            assert!((num(&v[0]).unwrap() - 20.0).abs() < 1e-9);
            assert!((num(&v[1]).unwrap() - 36.329932).abs() < 1e-6);
            assert!((num(&v[2]).unwrap() - 3.670068).abs() < 1e-6);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn bbw_values() {
    assert_series(
        &run("ta.bbw(close, 3, 2)\n"),
        &[
            "na", "na", "1.632993", "1.088662", "0.466569", "1.440165", "1.306395", "1.069045",
        ],
    );
}

#[test]
fn bbw_zero_band_width() {
    // mult = 0 → upper == lower == middle; bandwidth 0
    assert_series(
        &run("ta.bbw(close, 3, 0)\n"),
        &["na", "na", "0", "0", "0", "0", "0", "0"],
    );
}

#[test]
fn bb_zero_mult_bands_equal_middle() {
    assert_arrays(
        &run("ta.bb(close, 3, 0)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "20.0", "20.0"],
            &["30.0", "30.0", "30.0"],
            &["35.0", "35.0", "35.0"],
            &["30.0", "30.0", "30.0"],
            &["25.0", "25.0", "25.0"],
            &["23.333333", "23.333333", "23.333333"],
        ],
    );
}

#[test]
fn bb_mult_from_variable_and_series() {
    let three = &[
        &["na", "na", "na"][..],
        &["na", "na", "na"][..],
        &["20.0", "36.329932", "3.670068"][..],
        &["30.0", "46.329932", "13.670068"][..],
        &["35.0", "43.164966", "26.835034"][..],
        &["30.0", "51.602469", "8.397531"][..],
        &["25.0", "41.329932", "8.670068"][..],
        &["23.333333", "35.805525", "10.861142"][..],
    ];
    // scalar variable mult
    assert_arrays(&run("m = 2.0\nta.bb(close, 3, m)\n"), three);
    // series mult (close*0+2 is a series) — same numbers while m == 2
    assert_arrays(&run("m = close * 0 + 2\nta.bb(close, 3, m)\n"), three);
}

#[test]
fn bb_independent_call_sites() {
    // two call sites with different mult: middle identical, bands differ
    let out = run("a = ta.bb(close, 3, 2)\nb = ta.bb(close, 3, 3)\na[0] == b[0]\n");
    assert_eq!(out[7], Value::Bool(true));
    let out = run("a = ta.bb(close, 3, 2)\nb = ta.bb(close, 3, 3)\na[1] == b[1]\n");
    assert_eq!(out[7], Value::Bool(false));
}

#[test]
fn bb_na_in_window_gives_na() {
    let src = "x = bar_index == 4 ? na : close\nta.bb(x, 3, 2)\n";
    assert_arrays(
        &run(src),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["20.0", "36.329932", "3.670068"],
            &["30.0", "46.329932", "13.670068"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["23.333333", "35.805525", "10.861142"],
        ],
    );
}

// ──────────────────────── macd

#[test]
fn macd_values() {
    assert_arrays(
        &run("ta.macd(close, 3, 6, 3)\n"),
        &[
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["na", "na", "na"],
            &["-1.25", "na", "na"],
            &["-0.625", "na", "na"],
            &["0.758929", "-0.372024", "1.130952"],
        ],
    );
}

#[test]
fn macd_destructured_members() {
    let out = run("[m, s, h] = ta.macd(close, 3, 6, 3)\nm\n");
    assert!((num(&out[7]).unwrap() - 0.758928571429).abs() < 1e-9);
    let out = run("[m, s, h] = ta.macd(close, 3, 6, 3)\ns\n");
    assert!((num(&out[7]).unwrap() - -0.372023809524).abs() < 1e-9);
    let out = run("[m, s, h] = ta.macd(close, 3, 6, 3)\nh\n");
    assert!((num(&out[7]).unwrap() - 1.130952380952).abs() < 1e-9);
    assert!(matches!(out[0], Value::Na));
}

#[test]
fn macd_subscript_on_result() {
    let out = run("x = ta.macd(close, 3, 6, 3)\nx[0]\n");
    assert!((num(&out[7]).unwrap() - 0.758928571429).abs() < 1e-9);
    let out = run("x = ta.macd(close, 3, 6, 3)\nx[2]\n");
    assert!((num(&out[7]).unwrap() - 1.130952380952).abs() < 1e-9);
    let out = run("x = ta.macd(close, 3, 6, 3)\nx[2]\n");
    assert!(matches!(out[0], Value::Na));
}

#[test]
fn macd_array_sums_are_finite_once_ready() {
    // same call twice per script: array.sum must agree once macd is seeded
    let out = run(
        "a = ta.macd(close, 3, 6, 3)\nb = ta.macd(close, 3, 6, 3)\narray.sum(a) == array.sum(b)\n",
    );
    assert_eq!(out[5], Value::Bool(true));
    assert_eq!(out[7], Value::Bool(true));
}

#[test]
fn macd_na_input_delays_seed() {
    // na at bar 4: slow EMA seeds one bar later, macd appears at bar 6/7
    let src = "x = bar_index == 4 ? na : close\n[m, s, h] = ta.macd(x, 3, 6, 3)\nm\n";
    let out = run(src);
    assert!(matches!(out[0], Value::Na));
    assert!(matches!(out[4], Value::Na));
    assert!(matches!(out[5], Value::Na));
    // bar 6: macd = ema3(23.75) - ema6 seed (mean of 10,20,30,40,15,25 = 140/6)
    let f = num(&out[6]).unwrap();
    assert!((f - (23.75 - 140.0 / 6.0)).abs() < 1e-9, "got {f}");
    // bar 7: ema3 = 26.875 (na at bar 4 skipped), ema6 = 2/7*30 + 5/7*(140/6)
    let f = num(&out[7]).unwrap();
    assert!(
        (f - (26.875 - (2.0 / 7.0 * 30.0 + 5.0 / 7.0 * (140.0 / 6.0)))).abs() < 1e-9,
        "got {f}"
    );
    // signal/hist never seed (only two non-na macd values)
    let out_s = run(&src.replace("m\n", "s\n"));
    assert!(out_s.iter().all(|v| matches!(v, Value::Na)));
}

// ──────────────────────── errors with spans

#[test]
fn wma_requires_length() {
    let err = run_err("ta.wma(close)\n");
    assert!(err.message.contains("length"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn bb_requires_mult() {
    let err = run_err("ta.bb(close, 3)\n");
    assert!(err.message.contains("3 arguments"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn bb_mult_must_be_number() {
    let err = run_err("ta.bb(close, 3, \"x\")\n");
    assert!(err.message.contains("number"), "{err}");
    assert!(err.span.is_some());
    let err = run_err("ta.bb(close, 3, true)\n");
    assert!(err.message.contains("number"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn bb_length_must_be_positive_int() {
    let err = run_err("ta.bb(close, 0, 2)\n");
    assert!(err.message.contains("positive integer"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn macd_requires_four_args() {
    let err = run_err("ta.macd(close, 3, 6)\n");
    assert!(err.message.contains("4 arguments"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn macd_lengths_must_be_positive_ints() {
    let err = run_err("ta.macd(close, 0, 6, 3)\n");
    assert!(err.message.contains("positive integer"), "{err}");
    let err = run_err("ta.macd(close, 3, 6, 2.5)\n");
    assert!(err.message.contains("positive integer"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn highestbars_length_validation() {
    let err = run_err("ta.highestbars(close, 0)\n");
    assert!(err.message.contains("positive integer"), "{err}");
    assert!(err.span.is_some());
    let err = run_err("ta.highestbars(close, \"3\")\n");
    assert!(err.span.is_some());
    let err = run_err("ta.highestbars(close, 3, 4)\n");
    assert!(err.message.contains("(source, length)"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn wma_length_validation() {
    let err = run_err("ta.wma(close, -1)\n");
    assert!(err.message.contains("length"), "{err}");
    assert!(err.span.is_some());
}
