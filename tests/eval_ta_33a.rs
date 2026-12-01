// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 33a: the Pyne indicator remainder exposed under `ta.*` —
//! `ta.apo`, `ta.bb_pct`, `ta.donchian`, `ta.emv`, `ta.ichimoku`,
//! `ta.stochrsi`, `ta.klinger`, `ta.garman_klass`, `ta.parkinson`,
//! `ta.atr_normalized`, `ta.sma_weighted`, `ta.beta`, `ta.r_squared`,
//! `ta.kurtosis`, `ta.skewness`.
//!
//! These names already exist as bare legacy indicators; the slice adds the
//! v6-style `ta.*` namespace with its own call-site state. Every expected
//! value below is copied from the matching bare-indicator test
//! (`tests/eval_legacy_31b.rs`, `31d`, `32b`), which in turn pinned the PYNE
//! 0.7.x incremental kernels over the same fixtures. A cross-check test also
//! asserts `ta.X(...)` and bare `X(...)` agree bar for bar.
//!
//! Formulas:
//!   bb_pct       = 100*(close-lower)/(upper-lower), clamped [0,100]; flat 50
//!   apo          = ema(src, fast) - ema(src, slow)
//!   emv          = SMA(distance * (high-low) / volume) over valid samples
//!   stochrsi     = %K over the last stoch_length Wilder RSI values; flat 50
//!   klinger      = ema(vf, fast) - ema(vf, slow), classic CM/DM volume force
//!   donchian     = [mid, highest(high,n), lowest(low,n)]
//!   ichimoku     = [tenkan, kijun, senkou_a, senkou_b]
//!   garman_klass = sqrt(mean(0.5*ln(H/L)^2 - (2ln2-1)*ln(C/O)^2, n))
//!   parkinson    = sqrt(mean(ln(H/L)^2 / (4ln2), n))
//!   atr_normalized = 100 * atr(n) / close
//!   sma_weighted = weighted MA with linear/quadratic/sqrt weights
//!   beta         = cov(s1,s2) / var(s2); r_squared = corr(s1,s2)^2
//!   kurtosis     = E[(x-m)^4]/sd^4 - 3; skewness = E[(x-m)^3]/sd^3
//!
//! Length < 1 → na (not an error); na / non-integral length → a spanned
//! error. Every test runs the interpreter and (where the value is testable)
//! asserts the IR engine agrees.

use pyne::eval::{eval_bars, Bar, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    let closes = [10.0f64, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| Bar::new(c, c + 1.5, c - 1.5, c, 1000.0, (i as i64 + 1) * 1000))
        .collect()
}

/// Bar 3 (index 3) is a full na bar.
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

/// Asymmetric OHLC with a non-trivial open, for the volatility estimators.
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

/// Constant close so every delta is 0 (flat RSI / flat %K range).
fn bars_flat() -> Vec<Bar> {
    (0..8)
        .map(|i| Bar::new(5.0, 6.5, 3.5, 5.0, 1000.0, (i + 1) * 1000))
        .collect()
}

fn run(src: &str) -> Vec<Value> {
    run_bars(src, &bars())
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

/// Array-valued series. An empty `want` slice means the whole bar is `na`.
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
        let items = arr(got);
        assert_eq!(items.len(), want.len(), "bar {i}: array length mismatch");
        for (j, (v, w)) in items.iter().zip(want.iter()).enumerate() {
            if *w == "na" {
                assert!(
                    matches!(v, Value::Na),
                    "bar {i}[{j}]: expected na, got {v:?}"
                );
                continue;
            }
            let w: f64 = w.parse().expect("bad literal");
            match num(v) {
                Some(f) => assert!((f - w).abs() < 1e-6, "bar {i}[{j}]: got {f}, want {w}"),
                None => panic!("bar {i}[{j}]: expected number {w}, got {v:?}"),
            }
        }
    }
}

fn assert_ir_agrees(src: &str) {
    assert_ir_agrees_bars(src, &bars());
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
            "interp" => eval_bars(&script, &bars()).unwrap_err(),
            _ => eval_bars_ir(&script, &bars()).unwrap_err(),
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

/// `ta.X(...)` matches bare legacy `X(...)` bar for bar (interpreter only:
/// the bare legacy tags are not known to the IR lowerer).
fn assert_matches_legacy(ta_src: &str, bare_src: &str) {
    let ta = run(ta_src);
    let bare = run(bare_src);
    assert_eq!(ta.len(), bare.len());
    for (i, (a, b)) in ta.iter().zip(bare.iter()).enumerate() {
        assert!(
            val_eq(a, b),
            "bar {i}: {ta_src} -> {a:?} != {bare_src} -> {b:?}"
        );
    }
}

// ── ta.bb_pct ────────────────────────────────────────────────

#[test]
fn bb_pct_values() {
    assert_series(
        &run("ta.bb_pct(3, 2.0)\n"),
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
    assert_ir_agrees("ta.bb_pct(3, 2.0)\n");
}

#[test]
fn bb_pct_default_mult_and_flat_window() {
    assert_series(
        &run("ta.bb_pct(3)\n"),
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
    assert_series(&run("ta.bb_pct(1, 2.0)\n"), &["50.0"; 8]);
}

#[test]
fn bb_pct_strict_on_na_window() {
    assert_series(
        &run_bars("ta.bb_pct(3, 2.0)\n", &bars_na_bar3()),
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
    assert_ir_agrees_bars("ta.bb_pct(3, 2.0)\n", &bars_na_bar3());
}

// ── ta.apo ───────────────────────────────────────────────────

#[test]
fn apo_values() {
    assert_series(
        &run("ta.apo(close, 2, 4)\n"),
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
    assert_ir_agrees("ta.apo(close, 2, 4)\n");
}

#[test]
fn apo_zero_length_is_na_not_error() {
    assert_series(&run("ta.apo(close, 0, 4)\n"), &["na"; 8]);
    assert_series(&run("ta.apo(close, 2, -4)\n"), &["na"; 8]);
}

// ── ta.emv ───────────────────────────────────────────────────

#[test]
fn emv_values() {
    assert_series(
        &run("ta.emv(2)\n"),
        &[
            "na", "na", "0.03", "0.03", "0.0075", "-0.0375", "-0.015", "0.0225",
        ],
    );
    assert_ir_agrees("ta.emv(2)\n");
}

#[test]
fn emv_skips_na_samples() {
    assert_series(
        &run_bars("ta.emv(2)\n", &bars_na_bar3()),
        &[
            "na", "na", "0.03", "0.03", "0.0225", "-0.0225", "-0.015", "0.0225",
        ],
    );
    assert_ir_agrees_bars("ta.emv(2)\n", &bars_na_bar3());
}

// ── ta.stochrsi ──────────────────────────────────────────────

#[test]
fn stochrsi_values() {
    assert_series(
        &run("ta.stochrsi(2, 2)\n"),
        &["na", "na", "na", "50.0", "0.0", "0.0", "100.0", "100.0"],
    );
    assert_ir_agrees("ta.stochrsi(2, 2)\n");
}

#[test]
fn stochrsi_flat_range_is_fifty() {
    assert_series(
        &run_bars("ta.stochrsi(2, 2)\n", &bars_flat()),
        &["na", "na", "na", "50.0", "50.0", "50.0", "50.0", "50.0"],
    );
    assert_ir_agrees_bars("ta.stochrsi(2, 2)\n", &bars_flat());
}

// ── ta.klinger ───────────────────────────────────────────────

#[test]
fn klinger_values() {
    assert_series(
        &run("ta.klinger(2, 3)\n"),
        &[
            "na",
            "na",
            "27777.777778",
            "21296.296296",
            "-28549.382716",
            "-32896.090535",
            "16233.710562",
            "24566.329447",
        ],
    );
    assert_ir_agrees("ta.klinger(2, 3)\n");
}

#[test]
fn klinger_na_bar_does_not_advance_state() {
    assert_series(
        &run_bars("ta.klinger(2, 3)\n", &bars_na_bar3()),
        &[
            "na",
            "na",
            "27777.777778",
            "na",
            "21296.296296",
            "-28549.382716",
            "5992.798354",
            "15307.784636",
        ],
    );
    assert_ir_agrees_bars("ta.klinger(2, 3)\n", &bars_na_bar3());
}

// ── ta.donchian ──────────────────────────────────────────────

#[test]
fn donchian_values() {
    assert_arrays(
        &run("ta.donchian(3)\n"),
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
    assert_ir_agrees("ta.donchian(3)\n");
}

#[test]
fn donchian_na_inside_window_is_skipped() {
    assert_arrays(
        &run_bars("ta.donchian(3)\n", &bars_na_bar3()),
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
    assert_ir_agrees_bars("ta.donchian(3)\n", &bars_na_bar3());
}

// ── ta.ichimoku ──────────────────────────────────────────────

#[test]
fn ichimoku_values() {
    assert_arrays(
        &run("ta.ichimoku(2, 3, 4)\n"),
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
    assert_ir_agrees("ta.ichimoku(2, 3, 4)\n");
}

#[test]
fn ichimoku_zero_length_is_na_not_error() {
    let na: &[&str] = &[];
    assert_arrays(&run("ta.ichimoku(0, 3, 4)\n"), &[na; 8]);
    assert_arrays(&run("ta.ichimoku(2, 0, 4)\n"), &[na; 8]);
}

// ── ta.garman_klass / ta.parkinson ───────────────────────────

#[test]
fn garman_klass_values() {
    assert_series(
        &run_bars("ta.garman_klass(3)\n", &bars_vol()),
        &[
            "na", "na", "0.178856", "0.180145", "0.168900", "0.159391", "0.145462", "0.138159",
        ],
    );
    assert_ir_agrees_bars("ta.garman_klass(3)\n", &bars_vol());
}

#[test]
fn garman_klass_skips_na_bars() {
    assert_series(
        &run_bars("ta.garman_klass(3)\n", &bars_na_bar3()),
        &[
            "na", "na", "0.143745", "0.143745", "0.081606", "0.098015", "0.101702", "0.103859",
        ],
    );
    assert_ir_agrees_bars("ta.garman_klass(3)\n", &bars_na_bar3());
}

#[test]
fn parkinson_values() {
    assert_series(
        &run_bars("ta.parkinson(3)\n", &bars_vol()),
        &[
            "na", "na", "0.158801", "0.158801", "0.148746", "0.140233", "0.128193", "0.121658",
        ],
    );
    assert_ir_agrees_bars("ta.parkinson(3)\n", &bars_vol());
}

// ── ta.atr_normalized ────────────────────────────────────────

#[test]
fn atr_normalized_values() {
    assert_series(
        &run("ta.atr_normalized(3)\n"),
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
    assert_ir_agrees("ta.atr_normalized(3)\n");
}

#[test]
fn atr_normalized_na_bar_holds_alignment() {
    assert_series(
        &run_bars("ta.atr_normalized(3)\n", &bars_na_bar3()),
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
    assert_ir_agrees_bars("ta.atr_normalized(3)\n", &bars_na_bar3());
}

// ── ta.sma_weighted ──────────────────────────────────────────

#[test]
fn sma_weighted_linear_values() {
    assert_series(
        &run("ta.sma_weighted(close, 3)\n"),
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
    assert_ir_agrees("ta.sma_weighted(close, 3)\n");
}

#[test]
fn sma_weighted_quadratic_and_sqrt() {
    assert_series(
        &run("ta.sma_weighted(close, 3, \"quadratic\")\n"),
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
    assert_series(
        &run("ta.sma_weighted(close, 3, \"sqrt\")\n"),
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
    assert_ir_agrees("ta.sma_weighted(close, 3, \"sqrt\")\n");
}

// ── ta.beta / ta.r_squared ───────────────────────────────────

#[test]
fn beta_values() {
    assert_series(
        &run("ta.beta(close, high, 3)\n"),
        &["na", "na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
    assert_series(
        &run("ta.beta(close, high * 2.0, 3)\n"),
        &["na", "na", "0.5", "0.5", "0.5", "0.5", "0.5", "0.5"],
    );
    assert_series(
        &run("ta.beta(close, close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_ir_agrees("ta.beta(close, high, 3)\n");
}

#[test]
fn r_squared_values() {
    assert_series(
        &run("ta.r_squared(close, high, 3)\n"),
        &["na", "na", "1.0", "1.0", "1.0", "1.0", "1.0", "1.0"],
    );
    assert_series(
        &run("ta.r_squared(close, close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_ir_agrees("ta.r_squared(close, high, 3)\n");
}

#[test]
fn beta_and_r_squared_strict_on_na_window() {
    assert_series(
        &run_bars("ta.beta(close, high, 3)\n", &bars_na_bar3()),
        &["na", "na", "1.0", "na", "na", "na", "1.0", "1.0"],
    );
    assert_series(
        &run_bars("ta.r_squared(close, high, 3)\n", &bars_na_bar3()),
        &["na", "na", "1.0", "na", "na", "na", "1.0", "1.0"],
    );
    assert_ir_agrees_bars("ta.beta(close, high, 3)\n", &bars_na_bar3());
}

// ── ta.kurtosis / ta.skewness ────────────────────────────────

#[test]
fn kurtosis_values() {
    assert_series(
        &run("ta.kurtosis(close, 4)\n"),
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
    assert_series(
        &run("ta.kurtosis(close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_ir_agrees("ta.kurtosis(close, 4)\n");
}

#[test]
fn skewness_values() {
    assert_series(
        &run("ta.skewness(close, 3)\n"),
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
    assert_series(
        &run("ta.skewness(close * 0 + 5, 3)\n"),
        &["na", "na", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0"],
    );
    assert_ir_agrees("ta.skewness(close, 3)\n");
}

// ── warm-up: defaults are na on an eight-bar fixture ─────────

#[test]
fn defaults_are_na_while_warming_up() {
    for src in [
        "ta.bb_pct()\n",
        "ta.apo(close)\n",
        "ta.emv()\n",
        "ta.stochrsi()\n",
        "ta.klinger()\n",
        "ta.donchian()\n",
        "ta.garman_klass()\n",
        "ta.parkinson()\n",
        "ta.atr_normalized()\n",
        "ta.sma_weighted(close)\n",
        "ta.beta(close, high)\n",
        "ta.r_squared(close, high)\n",
        "ta.kurtosis(close)\n",
        "ta.skewness(close)\n",
    ] {
        assert_series(&run(src), &["na"; 8]);
        assert_ir_agrees(src);
    }
    // ichimoku always returns a four-slot tuple, na while warming up.
    let all_na: &[&str] = &["na", "na", "na", "na"];
    assert_arrays(&run("ta.ichimoku()\n"), &[all_na; 8]);
    assert_ir_agrees("ta.ichimoku()\n");
}

// ── arity / argument errors carry a span in both engines ─────

#[test]
fn arity_errors_are_spanned() {
    for (src, needle) in [
        ("ta.bb_pct(1, 2, 3)\n", "takes 0..=2"),
        ("ta.apo()\n", "takes 1..=3"),
        ("ta.emv(1, 2)\n", "takes 0..=1"),
        ("ta.stochrsi(1, 2, 3)\n", "takes 0..=2"),
        ("ta.klinger(1, 2, 3)\n", "takes 0..=2"),
        ("ta.donchian(1, 2)\n", "takes 0..=1"),
        ("ta.ichimoku(1, 2, 3, 4)\n", "takes 0..=3"),
        ("ta.garman_klass(1, 2)\n", "takes 0..=1"),
        ("ta.parkinson(1, 2)\n", "takes 0..=1"),
        ("ta.atr_normalized(1, 2)\n", "takes 0..=1"),
        ("ta.sma_weighted()\n", "takes 1..=3"),
        ("ta.beta(close)\n", "takes 2..=3"),
        ("ta.r_squared(close)\n", "takes 2..=3"),
        ("ta.kurtosis()\n", "takes 1..=2"),
        ("ta.skewness()\n", "takes 1..=2"),
    ] {
        assert_err_both(src, needle);
    }
}

#[test]
fn length_and_type_errors_are_spanned() {
    for src in [
        "ta.bb_pct(2.5)\n",
        "ta.apo(close, 2.5)\n",
        "ta.emv(2.5)\n",
        "ta.stochrsi(2.5)\n",
        "ta.klinger(2.5)\n",
        "ta.donchian(2.5)\n",
        "ta.ichimoku(2, 2.5, 4)\n",
        "ta.garman_klass(2.5)\n",
        "ta.parkinson(2.5)\n",
        "ta.atr_normalized(2.5)\n",
        "ta.sma_weighted(close, 2.5)\n",
        "ta.beta(close, high, 2.5)\n",
        "ta.r_squared(close, high, 2.5)\n",
        "ta.kurtosis(close, 2.5)\n",
        "ta.skewness(close, 2.5)\n",
    ] {
        assert_err_both(src, "must be a positive integer");
    }
    assert_err_both("ta.sma_weighted(close, 3, 7)\n", "must be a string");
    assert_err_both("ta.bb_pct(3, true)\n", "must be a number");
}

// ── namespace parity with the bare legacy kernels ───────────

#[test]
fn ta_namespace_matches_bare_legacy_kernels() {
    assert_matches_legacy("ta.bb_pct(3, 2.0)\n", "bb_pct(3, 2.0)\n");
    assert_matches_legacy("ta.apo(close, 2, 4)\n", "apo(close, 2, 4)\n");
    assert_matches_legacy("ta.emv(2)\n", "emv(2)\n");
    assert_matches_legacy("ta.stochrsi(2, 2)\n", "stochrsi(2, 2)\n");
    assert_matches_legacy("ta.klinger(2, 3)\n", "klinger(2, 3)\n");
    assert_matches_legacy("ta.donchian(3)\n", "donchian(3)\n");
    assert_matches_legacy("ta.ichimoku(2, 3, 4)\n", "ichimoku(2, 3, 4)\n");
    assert_matches_legacy("ta.garman_klass(3)\n", "garman_klass(3)\n");
    assert_matches_legacy("ta.parkinson(3)\n", "parkinson(3)\n");
    assert_matches_legacy("ta.atr_normalized(3)\n", "atr_normalized(3)\n");
    assert_matches_legacy(
        "ta.sma_weighted(close, 3, \"sqrt\")\n",
        "sma_weighted(close, 3, \"sqrt\")\n",
    );
    assert_matches_legacy("ta.beta(close, high, 3)\n", "beta(close, high, 3)\n");
    assert_matches_legacy(
        "ta.r_squared(close, high, 3)\n",
        "r_squared(close, high, 3)\n",
    );
    assert_matches_legacy("ta.kurtosis(close, 4)\n", "kurtosis(close, 4)\n");
    assert_matches_legacy("ta.skewness(close, 3)\n", "skewness(close, 3)\n");
}
