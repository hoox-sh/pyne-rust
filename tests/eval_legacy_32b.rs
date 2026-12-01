// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Legacy bare indicators, batch 3: `donchian`, `ichimoku`, `cmf`,
//! `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`,
//! `r_squared`, `kurtosis`, `skewness`, `expected_value`.
//!
//! Fixtures (all hand-derived, cross-checked against the PYNE 0.7.6 handlers
//! in `pynescript/ast/evaluator/builtins/technical_submodules/*`):
//!
//! - base: close = [10, 20, 30, 40, 35, 15, 25, 30], high = close + 1.5,
//!   low = close - 1.5, open = close, volume = 1000 (`hl2 == hlc3 == close`).
//! - `bars_na_bar3`: bar 3 is `na` in open/high/low/close.
//! - `bars_vol`: open = [10..17], high = [12,13,14,16,16,17,19,19],
//!   low = [9,10,11,12,13,14,15,16], close = [11..18] — exercises both
//!   Garman-Klass terms (open != close).
//! - `bars_cmf`: asymmetric high/low around close so CLV is non-zero.
//!
//! `donchian`/`ichimoku` return arrays (`[mid, upper, lower]` and
//! `[tenkan, kijun, senkou_a, senkou_b]`) because the value model has no
//! dict; every other name returns a scalar.
//!
//! These tags are interpreter-only: the IR lowerer has no `legacy.*`
//! knowledge and `src/ir/**` is out of scope, so the tests run through
//! `eval_bars` (the wiring point batch 1/2 used). There is no second engine
//! to compare against for these names.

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

fn bars_vol() -> Vec<Bar> {
    let open = [10.0f64, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0];
    let high = [12.0f64, 13.0, 14.0, 16.0, 16.0, 17.0, 19.0, 19.0];
    let low = [9.0f64, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0];
    let close = [11.0f64, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0];
    (0..8)
        .map(|i| {
            Bar::new(
                close[i],
                high[i],
                low[i],
                open[i],
                1000.0,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_cmf() -> Vec<Bar> {
    let close = [10.0f64, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0];
    let high = [12.0f64, 12.0, 14.0, 15.0, 15.0, 17.0, 18.0, 18.0];
    let low = [8.0f64, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0];
    let volume = [100.0f64, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    (0..8)
        .map(|i| {
            Bar::new(
                close[i],
                high[i],
                low[i],
                close[i],
                volume[i],
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn bars_zero_volume() -> Vec<Bar> {
    (0..8)
        .map(|i| Bar::new(10.0, 12.0, 8.0, 10.0, 0.0, (i + 1) * 1000))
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

/// Array-valued series. An empty `want` slice means the whole bar is `na`
/// (donchian warm-up); otherwise the bar must be an array of that arity.
fn assert_arrays(actual: &[Value], expected: &[&[&str]]) {
    assert_eq!(actual.len(), expected.len(), "length mismatch");
    for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        if want.is_empty() {
            assert!(
                matches!(got, Value::Na),
                "bar {i}: expected na, got {got:?}"
            );
            continue;
        }
        match got {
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
            other => panic!("bar {i}: expected array, got {other:?}"),
        }
    }
}

fn assert_span(err: &EvalError, needle: &str) {
    assert!(err.message.contains(needle), "{err}");
    assert!(err.span.is_some(), "error must carry a span: {err}");
}

// ─────────────────────────── donchian ───────────────────────────

#[test]
fn donchian_values() {
    assert_arrays(
        &run("donchian(3)\n"),
        &[
            &[],
            &[],
            &["20.0", "31.5", "8.5"],
            &["30.0", "41.5", "18.5"],
            &["35.0", "41.5", "28.5"],
            &["27.5", "41.5", "13.5"],
            &["25.0", "36.5", "13.5"],
            &["22.5", "31.5", "13.5"],
        ],
    );
}

#[test]
fn donchian_default_never_fills_on_eight_bars() {
    let na: &[&str] = &[];
    assert_arrays(&run("donchian()\n"), &[na; 8]);
}

#[test]
fn donchian_na_inside_window_is_skipped() {
    // The na bar still counts towards the window length; the max/min skip it.
    assert_arrays(
        &run_bars("donchian(3)\n", &bars_na_bar3()),
        &[
            &[],
            &[],
            &["20.0", "31.5", "8.5"],
            &["25.0", "31.5", "18.5"],
            &["32.5", "36.5", "28.5"],
            &["25.0", "36.5", "13.5"],
            &["25.0", "36.5", "13.5"],
            &["22.5", "31.5", "13.5"],
        ],
    );
}

#[test]
fn donchian_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("donchian(0)\n"), &[na; 8]);
    assert_arrays(&run("donchian(-3)\n"), &[na; 8]);
}

#[test]
fn donchian_arity_and_length_errors() {
    assert_span(&run_err("donchian(1, 2)\n"), "takes 0..=1");
    assert_span(&run_err("donchian(2.5)\n"), "must be a positive integer");
}

// ─────────────────────────── ichimoku ───────────────────────────

#[test]
fn ichimoku_values() {
    assert_arrays(
        &run("ichimoku(2, 3, 4)\n"),
        &[
            &["na", "na", "na", "na"],
            &["15.0", "na", "na", "na"],
            &["25.0", "20.0", "22.5", "na"],
            &["35.0", "30.0", "32.5", "25.0"],
            &["37.5", "35.0", "36.25", "30.0"],
            &["25.0", "27.5", "26.25", "27.5"],
            &["20.0", "25.0", "22.5", "27.5"],
            &["27.5", "22.5", "25.0", "25.0"],
        ],
    );
}

#[test]
fn ichimoku_default_never_fills_on_eight_bars() {
    let all_na: &[&str] = &["na", "na", "na", "na"];
    assert_arrays(&run("ichimoku()\n"), &[all_na; 8]);
}

#[test]
fn ichimoku_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("ichimoku(0, 3, 4)\n"), &[na; 8]);
    assert_arrays(&run("ichimoku(2, 0, 4)\n"), &[na; 8]);
    assert_arrays(&run("ichimoku(2, 3, 0)\n"), &[na; 8]);
}

#[test]
fn ichimoku_arity_and_length_errors() {
    assert_span(&run_err("ichimoku(1, 2, 3, 4)\n"), "takes 0..=3");
    assert_span(
        &run_err("ichimoku(2, 2.5, 4)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── cmf ───────────────────────────

#[test]
fn cmf_values_allow_partial_windows() {
    assert_series(
        &run_bars("cmf(3)\n", &bars_cmf()),
        &[
            "0.0", "0.222222", "0.111111", "0.074074", "0.138889", "0.111111", "0.092593",
            "0.126984",
        ],
    );
}

#[test]
fn cmf_explicit_form_matches_context_form() {
    assert_series(
        &run_bars("cmf(close, high, low, volume, 3)\n", &bars_cmf()),
        &[
            "0.0", "0.222222", "0.111111", "0.074074", "0.138889", "0.111111", "0.092593",
            "0.126984",
        ],
    );
}

#[test]
fn cmf_zero_volume_is_zero() {
    assert_series(&run_bars("cmf(3)\n", &bars_zero_volume()), &["0.0"; 8]);
}

#[test]
fn cmf_zero_length_is_na_not_error() {
    assert_series(&run("cmf(0)\n"), &["na"; 8]);
    assert_series(&run("cmf(-3)\n"), &["na"; 8]);
}

#[test]
fn cmf_arity_and_length_errors() {
    assert_span(&run_err("cmf(3, 4)\n"), "takes 0..=1");
    assert_span(&run_err("cmf(2.5)\n"), "must be a positive integer");
}

// ─────────────────────────── garman_klass ───────────────────────────

#[test]
fn garman_klass_values() {
    assert_series(
        &run_bars("garman_klass(3)\n", &bars_vol()),
        &[
            "na", "na", "0.178856", "0.180145", "0.168900", "0.159391", "0.145462", "0.138159",
        ],
    );
}

#[test]
fn garman_klass_default_never_fills_on_eight_bars() {
    assert_series(&run("garman_klass()\n"), &["na"; 8]);
}

#[test]
fn garman_klass_skips_na_bars() {
    // The na bar contributes no sample, so the 3-valid-sample window holds at
    // bar 3 and then rolls forward from bar 4.
    assert_series(
        &run_bars("garman_klass(3)\n", &bars_na_bar3()),
        &[
            "na", "na", "0.143745", "0.143745", "0.081606", "0.098015", "0.101702", "0.103859",
        ],
    );
}

#[test]
fn garman_klass_zero_length_is_na_not_error() {
    assert_series(&run("garman_klass(0)\n"), &["na"; 8]);
    assert_series(&run("garman_klass(-3)\n"), &["na"; 8]);
}

#[test]
fn garman_klass_arity_and_length_errors() {
    assert_span(&run_err("garman_klass(1, 2)\n"), "takes 0..=1");
    assert_span(
        &run_err("garman_klass(2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── parkinson ───────────────────────────

#[test]
fn parkinson_values() {
    assert_series(
        &run_bars("parkinson(3)\n", &bars_vol()),
        &[
            "na", "na", "0.158801", "0.158801", "0.148746", "0.140233", "0.128193", "0.121658",
        ],
    );
}

#[test]
fn parkinson_default_never_fills_on_eight_bars() {
    assert_series(&run("parkinson()\n"), &["na"; 8]);
}

#[test]
fn parkinson_zero_length_is_na_not_error() {
    assert_series(&run("parkinson(0)\n"), &["na"; 8]);
    assert_series(&run("parkinson(-3)\n"), &["na"; 8]);
}

#[test]
fn parkinson_arity_and_length_errors() {
    assert_span(&run_err("parkinson(1, 2)\n"), "takes 0..=1");
    assert_span(&run_err("parkinson(2.5)\n"), "must be a positive integer");
}

// ─────────────────────────── atr_normalized ───────────────────────────

#[test]
fn atr_normalized_values() {
    assert_series(
        &run("atr_normalized(3)\n"),
        &[
            "na",
            "na",
            "28.888889",
            "24.027778",
            "24.497354",
            "85.884774",
            "49.687243",
            "34.826246",
        ],
    );
}

#[test]
fn atr_normalized_default_never_fills_on_eight_bars() {
    assert_series(&run("atr_normalized()\n"), &["na"; 8]);
}

#[test]
fn atr_normalized_na_bar_holds_atr_alignment() {
    // The na bar yields na but does not advance the Wilder seed; the next bar
    // uses high-low because the previous close is na (same as ta.tr).
    assert_series(
        &run_bars("atr_normalized(3)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "28.888889",
            "na",
            "19.365079",
            "77.901235",
            "46.493827",
            "33.052126",
        ],
    );
}

#[test]
fn atr_normalized_zero_length_is_na_not_error() {
    assert_series(&run("atr_normalized(0)\n"), &["na"; 8]);
    assert_series(&run("atr_normalized(-3)\n"), &["na"; 8]);
}

#[test]
fn atr_normalized_arity_and_length_errors() {
    assert_span(&run_err("atr_normalized(1, 2)\n"), "takes 0..=1");
    assert_span(
        &run_err("atr_normalized(2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── sma_weighted ───────────────────────────

#[test]
fn sma_weighted_linear_values() {
    assert_series(
        &run("sma_weighted(close, 3)\n"),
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
fn sma_weighted_quadratic_values() {
    assert_series(
        &run("sma_weighted(close, 3, \"quadratic\")\n"),
        &[
            "na",
            "na",
            "25.714286",
            "35.714286",
            "36.071429",
            "22.5",
            "22.857143",
            "27.5",
        ],
    );
}

#[test]
fn sma_weighted_sqrt_values() {
    assert_series(
        &run("sma_weighted(close, 3, \"sqrt\")\n"),
        &[
            "na",
            "na",
            "21.765567",
            "31.765567",
            "35.499502",
            "27.851151",
            "24.000996",
            "24.676879",
        ],
    );
}

#[test]
fn sma_weighted_unknown_weight_falls_back_to_linear() {
    assert_series(
        &run("sma_weighted(close, 3, \"cubic\")\n"),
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
fn sma_weighted_strict_on_na_window() {
    assert_series(
        &run_bars("sma_weighted(close, 3)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "23.333333",
            "na",
            "na",
            "na",
            "23.333333",
            "25.833333",
        ],
    );
}

#[test]
fn sma_weighted_zero_length_is_na_not_error() {
    assert_series(&run("sma_weighted(close, 0)\n"), &["na"; 8]);
    assert_series(&run("sma_weighted(close, -3)\n"), &["na"; 8]);
}

#[test]
fn sma_weighted_arity_and_argument_errors() {
    assert_span(&run_err("sma_weighted()\n"), "takes 1..=3");
    assert_span(
        &run_err("sma_weighted(close, 3, \"linear\", 4)\n"),
        "takes 1..=3",
    );
    assert_span(
        &run_err("sma_weighted(close, 2.5)\n"),
        "must be a positive integer",
    );
    assert_span(&run_err("sma_weighted(close, 3, 7)\n"), "must be a string");
}

// ─────────────────────────── beta / r_squared ───────────────────────────

#[test]
fn beta_values() {
    assert_series(
        &run("beta(close, high, 3)\n"),
        &["na", "na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
    // cov(c, 2h) / var(2h) = 0.5 * cov(c, h) / var(h).
    assert_series(
        &run("beta(close, high * 2.0, 3)\n"),
        &["na", "na", "0.5", "0.5", "0.5", "0.5", "0.5", "0.5"],
    );
}

#[test]
fn beta_zero_variance_is_zero() {
    assert_series(
        &run("beta(close, close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn beta_default_never_fills_on_eight_bars() {
    assert_series(&run("beta(close, high)\n"), &["na"; 8]);
}

#[test]
fn beta_strict_on_na_window() {
    assert_series(
        &run_bars("beta(close, high, 3)\n", &bars_na_bar3()),
        &["na", "na", "1.0", "na", "na", "na", "1.0", "1.0"],
    );
}

#[test]
fn beta_zero_length_is_na_not_error() {
    assert_series(&run("beta(close, high, 0)\n"), &["na"; 8]);
    assert_series(&run("beta(close, high, -3)\n"), &["na"; 8]);
}

#[test]
fn beta_arity_and_length_errors() {
    assert_span(&run_err("beta(close)\n"), "takes 2..=3");
    assert_span(&run_err("beta(close, high, 3, 4)\n"), "takes 2..=3");
    assert_span(
        &run_err("beta(close, high, 2.5)\n"),
        "must be a positive integer",
    );
}

#[test]
fn r_squared_values() {
    assert_series(
        &run("r_squared(close, high, 3)\n"),
        &["na", "na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
}

#[test]
fn r_squared_zero_variance_is_zero() {
    assert_series(
        &run("r_squared(close, close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn r_squared_default_never_fills_on_eight_bars() {
    assert_series(&run("r_squared(close, high)\n"), &["na"; 8]);
}

#[test]
fn r_squared_strict_on_na_window() {
    assert_series(
        &run_bars("r_squared(close, high, 3)\n", &bars_na_bar3()),
        &["na", "na", "1.0", "na", "na", "na", "1.0", "1.0"],
    );
}

#[test]
fn r_squared_zero_length_is_na_not_error() {
    assert_series(&run("r_squared(close, high, 0)\n"), &["na"; 8]);
    assert_series(&run("r_squared(close, high, -3)\n"), &["na"; 8]);
}

#[test]
fn r_squared_arity_and_length_errors() {
    assert_span(&run_err("r_squared(close)\n"), "takes 2..=3");
    assert_span(&run_err("r_squared(close, high, 3, 4)\n"), "takes 2..=3");
    assert_span(
        &run_err("r_squared(close, high, 2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── kurtosis / skewness ───────────────────────────

#[test]
fn kurtosis_values() {
    assert_series(
        &run("kurtosis(close, 4)\n"),
        &[
            "na",
            "na",
            "na",
            "-1.36",
            "-1.154286",
            "-1.0",
            "-1.426602",
            "-1.154286",
        ],
    );
}

#[test]
fn kurtosis_flat_window_is_zero() {
    assert_series(
        &run("kurtosis(close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn kurtosis_default_never_fills_on_eight_bars() {
    assert_series(&run("kurtosis(close)\n"), &["na"; 8]);
}

#[test]
fn kurtosis_strict_on_na_window() {
    assert_series(
        &run_bars("kurtosis(close, 3)\n", &bars_na_bar3()),
        &["na", "na", "-1.5", "na", "na", "na", "-1.5", "-1.5"],
    );
}

#[test]
fn kurtosis_zero_length_is_na_not_error() {
    assert_series(&run("kurtosis(close, 0)\n"), &["na"; 8]);
    assert_series(&run("kurtosis(close, -3)\n"), &["na"; 8]);
}

#[test]
fn kurtosis_arity_and_length_errors() {
    assert_span(&run_err("kurtosis()\n"), "takes 1..=2");
    assert_span(&run_err("kurtosis(close, 3, 4)\n"), "takes 1..=2");
    assert_span(
        &run_err("kurtosis(close, 2.5)\n"),
        "must be a positive integer",
    );
}

#[test]
fn skewness_values() {
    assert_series(
        &run("skewness(close, 3)\n"),
        &[
            "na",
            "na",
            "0.0",
            "0.0",
            "0.0",
            "-0.595170",
            "0.0",
            "-0.381802",
        ],
    );
}

#[test]
fn skewness_flat_window_is_zero() {
    assert_series(
        &run("skewness(close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn skewness_default_never_fills_on_eight_bars() {
    assert_series(&run("skewness(close)\n"), &["na"; 8]);
}

#[test]
fn skewness_strict_on_na_window() {
    assert_series(
        &run_bars("skewness(close, 3)\n", &bars_na_bar3()),
        &["na", "na", "0.0", "na", "na", "na", "0.0", "-0.381802"],
    );
}

#[test]
fn skewness_zero_length_is_na_not_error() {
    assert_series(&run("skewness(close, 0)\n"), &["na"; 8]);
    assert_series(&run("skewness(close, -3)\n"), &["na"; 8]);
}

#[test]
fn skewness_arity_and_length_errors() {
    assert_span(&run_err("skewness()\n"), "takes 1..=2");
    assert_span(&run_err("skewness(close, 3, 4)\n"), "takes 1..=2");
    assert_span(
        &run_err("skewness(close, 2.5)\n"),
        "must be a positive integer",
    );
}

// ─────────────────────────── expected_value ───────────────────────────

#[test]
fn expected_value_values() {
    assert_series(
        &run("expected_value(array.from(10.0, 20.0, 30.0), array.from(0.2, 0.3, 0.5))\n"),
        &["23.0"; 8],
    );
}

#[test]
fn expected_value_normalizes_probabilities() {
    // (10*2 + 20*3) / (2 + 3) = 16.
    assert_series(
        &run("expected_value(array.from(10.0, 20.0), array.from(2.0, 3.0))\n"),
        &["16.0"; 8],
    );
}

#[test]
fn expected_value_zero_total_probability_is_zero() {
    assert_series(
        &run("expected_value(array.from(10.0, 20.0), array.from(0.0, 0.0))\n"),
        &["0.0"; 8],
    );
}

#[test]
fn expected_value_scalar_inputs_are_wrapped() {
    assert_series(&run("expected_value(10.0, 2.0)\n"), &["10.0"; 8]);
}

#[test]
fn expected_value_mismatched_lengths_is_spanned_error() {
    assert_span(
        &run_err("expected_value(array.from(1.0, 2.0), array.from(1.0))\n"),
        "same length",
    );
}

#[test]
fn expected_value_arity_error() {
    assert_span(&run_err("expected_value(array.from(1.0))\n"), "takes 2");
}

// ─────────────────────────── wiring ───────────────────────────

#[test]
fn user_function_shadows_legacy_builtins() {
    assert_series(&run("donchian(a) => 42.0\ndonchian(3)\n"), &["42.0"; 8]);
    assert_series(
        &run("skewness(a, b) => 7.0\nskewness(close, 3)\n"),
        &["7.0"; 8],
    );
}

#[test]
fn non_function_binding_loses_to_legacy_builtin() {
    assert_series(
        &run("beta = 7.0\nbeta(close, high, 3)\n"),
        &["na", "na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
}

#[test]
fn legacy_rejects_named_arguments() {
    for src in [
        "donchian(length = 3)\n",
        "ichimoku(fast = 2)\n",
        "cmf(period = 3)\n",
        "garman_klass(period = 3)\n",
        "parkinson(period = 3)\n",
        "atr_normalized(period = 3)\n",
        "sma_weighted(source = close)\n",
        "beta(series1 = close)\n",
        "r_squared(series1 = close)\n",
        "kurtosis(source = close)\n",
        "skewness(source = close)\n",
        "expected_value(returns = 1.0)\n",
    ] {
        let err = run_err(src);
        assert!(
            err.message.contains("does not accept named arguments"),
            "{src}: {err}"
        );
        assert!(err.span.is_some(), "{src}: missing span");
    }
}

#[test]
fn distinct_call_sites_have_independent_state() {
    assert_series(
        &run("beta(close, high, 3) - beta(close, high, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_series(
        &run("skewness(close, 3) - skewness(close, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
}

#[test]
fn same_site_twice_in_one_bar_is_memoized() {
    let looped = run("x = 0.0\nfor i = 0 to 1\n    x := sma_weighted(close, 3)\nx\n");
    assert_series(
        &looped,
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
