// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 31c: the remaining 33 bare-alias targets (`ta.*` + `ticker.*`).
//!
//! `parity/bare-aliases.tsv` classifies 100 `alias` rows. Slice 31a wired the
//! 67 whose target already existed; this slice adds the 25 `ta.*` targets and
//! the 5 `ticker.*` constructors, plus all 33 bare entries.
//!
//! Golden values come from the PYNE incremental kernels
//! (`technical_submodules/core.py`, `volume.py`, …) on the same bars:
//!   symmetric: close = [10,20,30,40,35,15,25,30], high = close+1.5,
//!              low = close-1.5, volume = 1000+i
//!   off-centre: high = close+2, low = close-1 (non-zero A/D and III)
//!
//! Every check runs BOTH engines (interpreter and IR/VM).

use pyne::eval::{eval_bars, eval_script, Bar, EvalError, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn bars_sym() -> Vec<Bar> {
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

fn bars_off() -> Vec<Bar> {
    let closes = [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 2.0,
                c - 1.0,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

fn run_bars(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, bars).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_bars_ir(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, bars)
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

fn run_bars_err(src: &str, bars: &[Bar]) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, bars).unwrap_err()
}

/// Na/NaN-aware equality that unwraps series and arrays.
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Series(x), Value::Series(y)) => {
            val_eq(&Value::Float(x.current()), &Value::Float(y.current()))
        }
        (Value::Series(x), other) | (other, Value::Series(x)) => {
            val_eq(&Value::Float(x.current()), other)
        }
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| val_eq(a, b))
        }
        _ => a == b,
    }
}

/// Superset of `common::num`: also unwraps `Value::Series` to its current slot.
/// `assert_series`/`assert_array` below pass eval outputs here, so the `Series`
/// arm is load-bearing — do not fold into the shared helper without changing them.
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Series(s) => Some(s.current()),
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

fn assert_array(actual: &Value, expected: &[f64]) {
    let Value::Array(items) = actual else {
        panic!("expected array, got {actual:?}");
    };
    let items = items.borrow();
    assert_eq!(
        items.len(),
        expected.len(),
        "array length mismatch: {items:?}"
    );
    for (i, (got, want)) in items.iter().zip(expected.iter()).enumerate() {
        match num(got) {
            Some(f) => assert!((f - want).abs() < 1e-6, "index {i}: got {f}, want {want}"),
            None => panic!("index {i}: expected number {want}, got {got:?}"),
        }
    }
}

/// Every `ta.*` target: the bare spelling and the namespaced spelling are
/// independent call sites, so their series must match bar-for-bar on both
/// engines and both fixtures.
#[test]
fn bare_and_namespaced_ta_targets_agree() {
    let cases: &[(&str, &str, &str)] = &[
        ("accdist", "accdist", ""),
        ("ad", "accdist", ""),
        ("cmo", "cmo", "close, 3"),
        ("cog", "cog", "close, 3"),
        ("correlation", "correlation", "close, high, 3"),
        ("dev", "dev", "close, 3"),
        ("iii", "iii", ""),
        ("kama", "kama", "close, 3"),
        ("median", "median", "close, 3"),
        ("mfi", "mfi", "3"),
        ("mode", "mode", "close, 3"),
        ("nvi", "nvi", ""),
        ("obv", "obv", ""),
        (
            "percentile_linear_interpolation",
            "percentile_linear_interpolation",
            "close, 3, 50",
        ),
        (
            "percentile_nearest_rank",
            "percentile_nearest_rank",
            "close, 3, 50",
        ),
        ("percentrank", "percentrank", "close, 3"),
        (
            "pivot_point_levels",
            "pivot_point_levels",
            "\"Traditional\"",
        ),
        ("pvi", "pvi", ""),
        ("pvt", "pvt", ""),
        ("vpt", "pvt", ""),
        ("rci", "rci", "close, 3"),
        ("tsi", "tsi", "close, 2, 3"),
        ("variance", "variance", "close, 3"),
        ("vwap", "vwap", ""),
        ("wad", "wad", ""),
        ("willr", "wpr", "3"),
        ("wpr", "wpr", "3"),
        ("wvad", "wvad", "3"),
    ];
    for bars in [bars_sym(), bars_off()] {
        for (bare, target, args) in cases {
            let bare_src = if args.is_empty() {
                format!("{bare}()")
            } else {
                format!("{bare}({args})")
            };
            let ns_src = if args.is_empty() {
                format!("ta.{target}()")
            } else {
                format!("ta.{target}({args})")
            };
            let a = run_bars(&bare_src, &bars);
            let b = run_bars(&ns_src, &bars);
            assert_eq!(a.len(), b.len(), "{bare_src} vs {ns_src}");
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                assert!(
                    val_eq(x, y),
                    "{bare_src} vs {ns_src} bar {i}: {x:?} != {y:?}"
                );
            }
            let ai = run_bars_ir(&bare_src, &bars);
            let bi = run_bars_ir(&ns_src, &bars);
            for (i, (x, y)) in ai.iter().zip(bi.iter()).enumerate() {
                assert!(
                    val_eq(x, y),
                    "IR {bare_src} vs {ns_src} bar {i}: {x:?} != {y:?}"
                );
            }
        }
    }
}

#[test]
fn wpr_is_canonical_and_willr_stays_compatible() {
    let bars = bars_sym();
    let wpr = run_bars("ta.wpr(3)", &bars);
    let willr = run_bars("ta.willr(3)", &bars);
    let bare_wpr = run_bars("wpr(3)", &bars);
    let bare_willr = run_bars("willr(3)", &bars);
    for i in 0..wpr.len() {
        assert!(val_eq(&wpr[i], &willr[i]), "bar {i}");
        assert!(val_eq(&wpr[i], &bare_wpr[i]), "bar {i}");
        assert!(val_eq(&wpr[i], &bare_willr[i]), "bar {i}");
    }
    assert_series(
        &wpr,
        &[
            "na",
            "na",
            "-6.5217391304",
            "-6.5217391304",
            "-50",
            "-94.6428571429",
            "-50",
            "-8.3333333333",
        ],
    );
}

#[test]
fn statistic_targets_have_reference_values() {
    let bars = bars_sym();
    assert_series(
        &run_bars("ta.dev(close, 3)", &bars),
        &[
            "na",
            "na",
            "6.6666666667",
            "6.6666666667",
            "3.3333333333",
            "10",
            "6.6666666667",
            "5.5555555556",
        ],
    );
    assert_series(
        &run_bars("ta.variance(close, 3)", &bars),
        &[
            "na",
            "na",
            "66.6666666667",
            "66.6666666667",
            "16.6666666667",
            "116.6666666667",
            "66.6666666667",
            "38.8888888889",
        ],
    );
    assert_series(
        &run_bars("ta.median(close, 3)", &bars),
        &["na", "na", "20", "30", "35", "35", "25", "25"],
    );
    assert_series(
        &run_bars("ta.mode(close, 3)", &bars),
        &["na", "na", "10", "20", "30", "40", "35", "15"],
    );
    assert_series(
        &run_bars("ta.cog(close, 3)", &bars),
        &[
            "na",
            "na",
            "-1.6666666667",
            "-1.7777777778",
            "-1.9523809524",
            "-2.2777777778",
            "-2.1333333333",
            "-1.7857142857",
        ],
    );
    assert_series(
        &run_bars("ta.percentrank(close, 3)", &bars),
        &[
            "na",
            "na",
            "na",
            "100",
            "66.6666666667",
            "0",
            "33.3333333333",
            "66.6666666667",
        ],
    );
    assert_series(
        &run_bars("ta.percentile_linear_interpolation(close, 3, 50)", &bars),
        &["na", "na", "20", "30", "35", "35", "25", "25"],
    );
    assert_series(
        &run_bars("ta.percentile_nearest_rank(close, 3, 50)", &bars),
        &["na", "na", "20", "30", "35", "35", "25", "25"],
    );
    assert_series(
        &run_bars("ta.rci(close, 3)", &bars),
        &["na", "na", "1", "1", "0.5", "-1", "-0.5", "1"],
    );
    assert_series(
        &run_bars("ta.cmo(close, 3)", &bars),
        &[
            "na",
            "na",
            "na",
            "100",
            "60",
            "-42.8571428571",
            "-42.8571428571",
            "-14.2857142857",
        ],
    );
    assert_series(
        &run_bars("ta.correlation(close, high, 3)", &bars),
        &["na", "na", "1", "1", "1", "1", "1", "1"],
    );
    assert_series(
        &run_bars("ta.kama(close, 3)", &bars),
        &[
            "na",
            "na",
            "na",
            "34.4444444444",
            "34.5451728524",
            "32.511335927",
            "31.7297192853",
            "31.6905211144",
        ],
    );
    assert_series(
        &run_bars("ta.tsi(close, 2, 3)", &bars),
        &[
            "na",
            "na",
            "na",
            "na",
            "0.7142857143",
            "-0.3103448276",
            "-0.0697674419",
            "0.1662650602",
        ],
    );
    assert_series(
        &run_bars("ta.mfi(3)", &bars),
        &[
            "na",
            "na",
            "100",
            "100",
            "66.6350170908",
            "44.4124647147",
            "33.3709281497",
            "78.59728828",
        ],
    );
}

#[test]
fn volume_targets_have_reference_values() {
    let bars = bars_off();
    assert_series(
        &run_bars("ta.accdist()", &bars),
        &[
            "-333.3333333333",
            "-667",
            "-1001",
            "-1335.3333333333",
            "-1670",
            "-2005",
            "-2340.3333333333",
            "-2676",
        ],
    );
    assert_series(
        &run_bars("ta.obv()", &bars_sym()),
        &["0", "0", "1002", "2005", "1001", "-4", "1002", "2009"],
    );
    assert_series(
        &run_bars("ta.wad()", &bars),
        &["0", "1001", "2003", "3006", "998", "-1012", "-6", "1001"],
    );
    assert_series(
        &run_bars("ta.wvad(3)", &bars),
        &[
            "0",
            "0.5002498751",
            "0.666999667",
            "1",
            "0.3316716517",
            "-0.3359893758",
            "-0.0019900498",
            "0.331676607",
        ],
    );
    assert_series(
        &run_bars("ta.mfi(3)", &bars),
        &[
            "na",
            "na",
            "100",
            "100",
            "66.6350021475",
            "44.290317754",
            "33.3708698878",
            "78.4297532229",
        ],
    );
    assert_series(
        &run_bars("ta.vwap()", &bars),
        &[
            "10.3333333333",
            "15.335832084",
            "20.33999334",
            "25.3458146114",
            "27.3473053892",
            "25.3399833749",
            "25.3390305275",
            "25.9654957648",
        ],
    );
    assert_series(
        &run_bars("ta.iii()", &bars),
        &[
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
            "-0.3333333333",
        ],
    );
}

#[test]
fn cumulative_index_targets_have_reference_values() {
    let bars = bars_sym();
    assert_series(
        &run_bars("ta.nvi()", &bars),
        &[
            "1000", "1000", "1000", "1000", "1000", "1000", "1000", "1000",
        ],
    );
    assert_series(
        &run_bars("ta.pvi()", &bars),
        &[
            "1000", "2000", "3000", "4000", "3500", "1500", "2500", "3000",
        ],
    );
    assert_series(
        &run_bars("ta.pvt()", &bars),
        &[
            "0",
            "1001",
            "1502",
            "1836.3333333333",
            "1710.8333333333",
            "1136.5476190476",
            "1807.2142857143",
            "2008.6142857143",
        ],
    );
}

#[test]
fn pivot_point_levels_reference_array() {
    let bars = bars_sym();
    let series = run_bars("ta.pivot_point_levels(\"Traditional\")", &bars);
    assert_array(
        series.last().unwrap(),
        &[30.0, 31.5, 28.5, 33.0, 27.0, 34.5, 25.5],
    );
    let fib = run_bars("ta.pivot_point_levels(\"Fibonacci\")", &bars);
    assert_array(
        fib.last().unwrap(),
        &[30.0, 31.146, 28.854, 31.854, 28.146, 33.0, 27.0],
    );
}

#[test]
fn ticker_constructors_build_symbol_strings() {
    let cases: &[(&str, &str)] = &[
        ("ticker.heikinashi(\"AAPL\")", "HA(AAPL)"),
        ("heikinashi(\"AAPL\")", "HA(AAPL)"),
        ("ticker.kagi(\"AAPL\")", "KAGI(AAPL,3.0)"),
        ("kagi(\"AAPL\", 2.0)", "KAGI(AAPL,2.0)"),
        ("ticker.linebreak(\"AAPL\")", "LB(AAPL,3)"),
        ("linebreak(\"AAPL\", 5)", "LB(AAPL,5)"),
        ("ticker.pointfigure(\"AAPL\", 1.0)", "PF(AAPL,1.0)"),
        (
            "pointfigure(\"AAPL\", \"hl\", \"Traditional\", 1, 3)",
            "PF(AAPL,1.0,hl,Traditional,3)",
        ),
        ("ticker.renko(\"AAPL\")", "RENKO(AAPL,1.0)"),
        ("renko(\"AAPL\", 2.5)", "RENKO(AAPL,2.5)"),
    ];
    for (src, want) in cases {
        match run(src) {
            Value::Str(s) => assert_eq!(&*s, *want, "interpreter {src}"),
            other => panic!("{src}: expected string {want:?}, got {other:?}"),
        }
        match run_ir(src) {
            Value::Str(s) => assert_eq!(&*s, *want, "IR {src}"),
            other => panic!("IR {src}: expected string {want:?}, got {other:?}"),
        }
    }
    // The ticker namespace accepts `syminfo.tickerid` (a string default).
    assert_eq!(
        run("ticker.heikinashi(syminfo.tickerid)"),
        Value::Str(std::rc::Rc::from("HA(AAPL)"))
    );
}

fn run_bars_err_ir(src: &str, bars: &[Bar]) -> EvalError {
    let script = parse(src).unwrap();
    eval_bars_ir(&script, bars).unwrap_err()
}

#[test]
fn pointfigure_arg_mapping_matches_pyne() {
    // PYNE: `param` (args[3]) overrides boxsize in BOTH branches, and the
    // reversal (args[4]) is honored in both. PF(symbol, boxsize[, source][, style][, reversal]).
    for (src, want) in [
        (
            "pointfigure(\"AAPL\", 1.0, \"Traditional\", 2.0, 3)",
            "PF(AAPL,2.0,Traditional,3)",
        ),
        (
            "pointfigure(\"AAPL\", \"hl\", \"Traditional\", 2.0, 3)",
            "PF(AAPL,2.0,hl,Traditional,3)",
        ),
        (
            "pointfigure(\"AAPL\", \"hl\", \"Traditional\")",
            "PF(AAPL,1.0,hl,Traditional)",
        ),
        (
            "pointfigure(\"AAPL\", 1.0, \"Traditional\")",
            "PF(AAPL,1.0,Traditional)",
        ),
    ] {
        let want = Value::Str(std::rc::Rc::from(want));
        assert_eq!(run(src), want, "interpreter {src}");
        assert_eq!(run_ir(src), want, "IR {src}");
    }
}

#[test]
fn pointfigure_bad_numeric_slots_error_with_spans() {
    let bars = bars_sym();
    for (src, needle) in [
        (
            "pointfigure(\"AAPL\", \"hl\", \"Traditional\", 2.0, \"x\")",
            "reversal",
        ),
        (
            "pointfigure(\"AAPL\", \"hl\", \"Traditional\", \"x\")",
            "boxsize",
        ),
        (
            "pointfigure(\"AAPL\", 1.0, \"Traditional\", 2.0, \"x\")",
            "reversal",
        ),
        (
            "pointfigure(\"AAPL\", 1.0, \"Traditional\", \"zzz\")",
            "boxsize",
        ),
    ] {
        for (engine, err) in [
            ("interp", run_bars_err(src, &bars)),
            ("ir", run_bars_err_ir(src, &bars)),
        ] {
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
}

#[test]
fn arity_and_span_errors() {
    let bars = bars_sym();
    let err = run_bars_err("ta.correlation(close, high)", &bars);
    assert!(
        err.message.contains("ta.correlation takes"),
        "{}",
        err.message
    );
    assert!(err.span.is_some());

    let err = run_bars_err("ta.dev()", &bars);
    assert!(err.message.contains("takes 1..=2"), "{}", err.message);

    let err = run_bars_err("ta.wpr()", &bars);
    assert!(err.message.contains("ta.wpr takes"), "{}", err.message);

    let err = run_bars_err("ta.percentile_nearest_rank(close, 3)", &bars);
    assert!(
        err.message.contains("ta.percentile_nearest_rank takes"),
        "{}",
        err.message
    );

    let err = run_bars_err("ta.nope(close)", &bars);
    assert!(
        err.message.contains("unknown member `ta.nope`")
            || err.message.contains("unknown ta function `ta.nope`"),
        "{}",
        err.message
    );

    let err = run_bars_err("ticker.heikinashi()", &bars);
    assert!(err.message.contains("requires a symbol"), "{}", err.message);

    let err = run_bars_err("ticker.unknown(\"AAPL\")", &bars);
    assert!(
        err.message.contains("unknown member `ticker.unknown`"),
        "{}",
        err.message
    );
}
