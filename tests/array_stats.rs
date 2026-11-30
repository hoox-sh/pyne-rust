// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 23a: array statistics — `array.covariance`, `array.stdev`,
//! `array.median`, `array.mode` — with the SoT (pynescript `arrays.py`)
//! semantics:
//!
//! - na elements are skipped (median/covariance/mode count raw elements,
//!   skipping only the `na` payload; stdev keeps int/float elements, bools
//!   excluded, matching the SoT filter).
//! - `biased` defaults to true (population); `false` selects the sample
//!   (n-1) estimator. The covariance third argument also accepts the legacy
//!   non-bool int/float as a trailing-window length (SoT legacy path).
//! - Empty / all-na / fewer than two usable samples → na.
//! - `covariance(id1, id2)` pairs elements positionally after independent
//!   na filtering, truncated to the shorter side (front-aligned).
//!
//! Every value assertion runs through BOTH engines (interpreter and IR).

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

/// Both engines must agree on the value. (`na` never equals itself, so it
/// is compared structurally instead of with `==`.)
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    let an = matches!(a, Value::Na);
    let bn = matches!(b, Value::Na);
    assert!(
        an == bn && (an || a == b),
        "engine divergence for {src:?}: {a:?} vs {b:?}"
    );
    a
}

fn run_err(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

fn run_err_ir(src: &str) -> EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script).unwrap_err()
}

fn check_err(src: &str, needle: &str) {
    for (engine, err) in [("interp", run_err(src)), ("ir", run_err_ir(src))] {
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

fn assert_na(v: &Value) {
    assert!(matches!(v, Value::Na), "expected na, got {v:?}");
}

fn assert_close(v: &Value, expected: f64) {
    match v {
        Value::Float(f) => assert!((f - expected).abs() < 1e-9, "expected ~{expected}, got {f}"),
        Value::Int(i) => assert!(
            (*i as f64 - expected).abs() < 1e-9,
            "expected ~{expected}, got int {i}"
        ),
        other => panic!("expected float ~{expected}, got {other:?}"),
    }
}

// ─────────────────────────────── covariance

#[test]
fn covariance_known_values_biased_default() {
    // population (biased) covariance of (1..5) with (2,4,6,8,10) is exactly 4.0
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(a, b)\n"),
        4.0,
    );
    // explicit biased=true matches the default
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(a, b, true)\n"),
        4.0,
    );
    // unbiased (sample) covariance: 20 / (5 - 1) = 5.0
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(a, b, false)\n"),
        5.0,
    );
}

#[test]
fn covariance_named_args_any_order() {
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(id1=a, id2=b)\n"),
        4.0,
    );
    // written order must not matter for named args
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(id2=b, id1=a)\n"),
        4.0,
    );
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(id1=a, id2=b, biased=false)\n"),
        5.0,
    );
}

#[test]
fn covariance_skips_na_per_side_then_pairs() {
    // na elements drop out of each side independently, then pairs align
    // front-to-back truncated to the shorter filtered side.
    // nums1 = [1, 3], nums2 = [10, 20, 30] → n = 2 → pairs (1,10), (3,20)
    // cov_pop = ((1-2)*(10-15) + (3-2)*(20-15)) / 2 = (5 + 5) / 2 = 5.0
    assert_close(
        &check("a = array.from(1, na, 3)\nb = array.from(10, 20, 30)\narray.covariance(a, b)\n"),
        5.0,
    );
    // unbiased: 10 / (2 - 1) = 10.0
    assert_close(
        &check(
            "a = array.from(1, na, 3)\nb = array.from(10, 20, 30)\narray.covariance(a, b, false)\n",
        ),
        10.0,
    );
}

#[test]
fn covariance_legacy_trailing_window() {
    // Legacy SoT third argument: a non-bool int/float = trailing window length.
    // window 3 over a=[1..7], b=[2,4,...,14]: pairs (5,10),(6,12),(7,14)
    // mean1=6, mean2=12 → (2+0+2)/3 ≈ 1.3333 (biased), /2 = 2.0 (window<2 → na)
    let src = "a = array.from(1, 2, 3, 4, 5, 6, 7)\nb = array.from(2, 4, 6, 8, 10, 12, 14)\n";
    assert_close(
        &check(&format!("{src}array.covariance(a, b, 3)\n")),
        4.0 / 3.0,
    );
    assert_close(
        &check(&format!("{src}array.covariance(a, b, 3.0)\n")),
        4.0 / 3.0,
    );
    // non-integral windows truncate toward zero like Python int()
    assert_close(
        &check(&format!("{src}array.covariance(a, b, 3.9)\n")),
        4.0 / 3.0,
    );
    // window < 2 → na
    assert_na(&check(&format!("{src}array.covariance(a, b, 1)\n")));
    // window longer than the data → na
    assert_na(&check(&format!("{src}array.covariance(a, b, 99)\n")));
    // na as the third argument → bool(None) == false → sample covariance
    assert_close(
        &check(&format!("{src}array.covariance(a, b, na)\n")),
        56.0 / 6.0,
    );
}

#[test]
fn covariance_na_third_arg_means_unbiased() {
    // PYNE: bool(None) == False → na third argument selects the sample estimator.
    assert_close(
        &check("a = array.from(1, 2, 3, 4, 5)\nb = array.from(2, 4, 6, 8, 10)\narray.covariance(a, b, na)\n"),
        5.0,
    );
}

#[test]
fn covariance_empty_and_short() {
    assert_na(&check("array.covariance(array.from(), array.from())\n"));
    assert_na(&check("array.covariance(array.from(1), array.from(2))\n"));
    assert_na(&check(
        "array.covariance(array.from(1, na), array.from(1, 2))\n",
    ));
    assert_na(&check(
        "a = array.from(na, na)\nb = array.from(na, na)\narray.covariance(a, b)\n",
    ));
}

#[test]
fn covariance_wrong_arity_and_types() {
    check_err("a = array.from(1, 2)\narray.covariance(a)\n", "argument");
    check_err(
        "a = array.from(1, 2)\nb = array.from(1, 2)\narray.covariance(a, b, true, true)\n",
        "argument",
    );
    check_err("array.covariance(1, array.from(1))\n", "expects an array");
    check_err("array.covariance(array.from(1), 2)\n", "expects an array");
}

#[test]
fn covariance_named_arg_errors() {
    // unknown name
    check_err(
        "a = array.from(1, 2)\nb = array.from(1, 2)\narray.covariance(id1=a, id2=b, bogus=1)\n",
        "unknown named argument",
    );
    // positional/named collision on id1
    check_err(
        "a = array.from(1, 2)\nb = array.from(1, 2)\narray.covariance(a, id1=b, id2=b)\n",
        "already supplied positionally",
    );
}

// ─────────────────────────────── stdev

#[test]
fn stdev_known_values_population_default() {
    let src = "x = array.from(2, 4, 4, 4, 5, 5, 7, 9)\n";
    assert_close(&check(&format!("{src}array.stdev(x)\n")), 2.0);
    assert_close(&check(&format!("{src}array.stdev(x, true)\n")), 2.0);
    assert_close(
        &check(&format!("{src}array.stdev(x, false)\n")),
        2.138_089_935_299_395,
    );
}

#[test]
fn stdev_named_args() {
    let src = "x = array.from(2, 4, 4, 4, 5, 5, 7, 9)\n";
    assert_close(&check(&format!("{src}array.stdev(id=x)\n")), 2.0);
    assert_close(
        &check(&format!("{src}array.stdev(id=x, biased=false)\n")),
        2.138_089_935_299_395,
    );
    assert_close(
        &check(&format!("{src}array.stdev(biased=false, id=x)\n")),
        2.138_089_935_299_395,
    );
}

#[test]
fn stdev_skips_na() {
    assert_close(&check("array.stdev(array.from(1, na, 3))\n"), 1.0);
    assert_close(
        &check("array.stdev(array.from(1, na, 3), false)\n"),
        2.0_f64.sqrt(),
    );
    assert_na(&check("array.stdev(array.from(na, na))\n"));
}

#[test]
fn stdev_excludes_bools() {
    // SoT stdev keeps int/float only — bools are excluded from the sample.
    assert_close(&check("array.stdev(array.from(true, 1, 2))\n"), 0.5);
    // all-bool array → zero usable samples → na
    assert_na(&check("array.stdev(array.from(true, false))\n"));
}

#[test]
fn stdev_short_and_empty() {
    assert_na(&check("array.stdev(array.new<float>())\n"));
    assert_na(&check("array.stdev(array.from(42))\n"));
    assert_na(&check("array.stdev(array.from(42), false)\n"));
}

#[test]
fn stdev_arity_and_type_errors() {
    check_err("array.stdev()\n", "argument");
    check_err("array.stdev(array.from(1, 2), true, false)\n", "argument");
    check_err("array.stdev(42)\n", "expects an array");
    check_err(
        "array.stdev(array.from(1), bogus=1)\n",
        "unknown named argument",
    );
}

// ─────────────────────────────── median

#[test]
fn median_known_values() {
    assert_close(&check("array.median(array.from(3, 1, 2))\n"), 2.0);
    assert_close(&check("array.median(array.from(1, 2, 3, 4))\n"), 2.5);
    assert_close(&check("array.median(array.from(5))\n"), 5.0);
    assert_close(
        &check("array.median(array.from(1.5, 2.5, 4.5, 9.5))\n"),
        3.5,
    );
}

#[test]
fn median_skips_na() {
    assert_close(&check("array.median(array.from(na, 1, na, 3))\n"), 2.0);
    assert_close(
        &check("array.median(array.from(na, 1, 2, na, 3, 4))\n"),
        2.5,
    );
    assert_na(&check("array.median(array.from(na, na))\n"));
    assert_na(&check("array.median(array.new<float>())\n"));
}

#[test]
fn median_counts_bools_and_numeric_strings() {
    // SoT `_numeric_values`: bools coerce to 0/1, numeric strings parse.
    assert_close(&check("array.median(array.from(true, 2, false))\n"), 1.0);
    assert_close(
        &check("array.median(array.from(\"1\", \"3\", \"2\"))\n"),
        2.0,
    );
}

#[test]
fn median_named_args_and_errors() {
    assert_close(
        &check("a = array.from(1, 2, 3, 4)\narray.median(id=a)\n"),
        2.5,
    );
    check_err(
        "array.median(array.from(1, 2), array.from(3))\n",
        "argument",
    );
    check_err("array.median(42)\n", "expects an array");
    check_err(
        "a = array.from(1)\narray.median(id=a, extra=1)\n",
        "unknown named argument",
    );
}

// ─────────────────────────────── mode

#[test]
fn mode_known_values() {
    assert_eq!(check("array.mode(array.from(1, 2, 2, 3))\n"), Value::Int(2));
    assert_eq!(
        check("array.mode(array.from(1.5, 2.5, 2.5))\n"),
        Value::Float(2.5)
    );
    assert_eq!(
        check("array.mode(array.from(true, true, false))\n"),
        Value::Bool(true)
    );
}

#[test]
fn mode_tie_goes_to_first_encountered() {
    // 1 and 2 occur once each… with counts [1:2, 2:2] the first-seen wins.
    assert_eq!(check("array.mode(array.from(1, 2, 2, 1))\n"), Value::Int(1));
    assert_eq!(check("array.mode(array.from(2, 1, 1, 2))\n"), Value::Int(2));
    // all distinct → first element wins
    assert_eq!(check("array.mode(array.from(7, 3, 9))\n"), Value::Int(7));
}

#[test]
fn mode_int_float_unify() {
    // int and float of the same value are the same mode (Python equality).
    assert_eq!(check("array.mode(array.from(1, 1.0, 2))\n"), Value::Int(1));
}

#[test]
fn mode_na_elements() {
    assert_na(&check("array.mode(array.from(na, na, 1))\n"));
    // 2 beats na (3 vs 2 occurrences)
    assert_eq!(
        check("array.mode(array.from(na, 2, na, 2, 3, 2))\n"),
        Value::Int(2)
    );
    // tie (na:2, 2:2) → first encountered wins, like statistics.mode on the SoT
    assert_na(&check("array.mode(array.from(na, 2, na, 2, 3))\n"));
    assert_na(&check("array.mode(array.new<int>())\n"));
}

#[test]
fn mode_strings() {
    assert_eq!(
        check("array.mode(array.from(\"b\", \"a\", \"b\", \"a\", \"a\"))\n"),
        Value::Str(std::rc::Rc::from("a".to_string()))
    );
}

#[test]
fn mode_named_args_and_errors() {
    assert_eq!(
        check("a = array.from(3, 1, 3)\narray.mode(id=a)\n"),
        Value::Int(3)
    );
    check_err("array.mode()\n", "argument");
    check_err("array.mode(array.from(1), array.from(2))\n", "argument");
    check_err("array.mode(42)\n", "expects an array");
    check_err(
        "a = array.from(1)\narray.mode(id=a, extra=1)\n",
        "unknown named argument",
    );
}

// ───────────────── 009-style named-arg call sheet (library-call shape)

#[test]
fn array_statistics_009_style() {
    // mirrors RicardoSantos/ArrayStatistics.pinescript: covariance + stdev +
    // median + mode used through keyword arguments exactly as in the corpus.
    let src = r#"
a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)
b = array.from(10.0, 9.0, 2.5, 6.0, 4.0)
r = array.covariance(id1=a, id2=b) / (array.stdev(id=a) * array.stdev(id=b))
m = array.median(id=a)
mo = array.mode(id=array.from(10, 3, 4, 5, 8, 3, 5, 2))
r
"#;
    // r = cov_pop / (pstdev(a) * pstdev(b)) = -3.0 / sqrt(2.0 * 8.16)
    let r = check(src);
    assert_close(&r, -0.742_610_657_232_505_7);
    // median / mode / stdev through the same named-arg spelling
    assert_close(
        &check("a = array.from(1.0, 2.0, 3.0, 4.0, 5.0)\narray.median(id=a)\n"),
        3.0,
    );
    assert_eq!(
        check("array.mode(id=array.from(10, 3, 4, 5, 8, 3, 5, 2))\n"),
        Value::Int(3)
    );
    assert_close(
        &check("a = array.from(2, 4, 4, 4, 5, 5, 7, 9)\narray.stdev(id=a)\n"),
        2.0,
    );
}

#[test]
fn statistics_match_python_reference_points() {
    // spot values verified against CPython statistics (same semantics the SoT uses)
    assert_close(
        &check("array.covariance(array.from(1, 3, 5), array.from(2, 6, 4))\n"),
        {
            // mean a = 3, mean b = 4; devs a: -2,0,2; devs b: -2,2,0 → products 4,0,0 → 4/3
            4.0 / 3.0
        },
    );
    assert_close(
        &check("array.stdev(array.from(1, 3), false)\n"),
        2.0_f64.sqrt(),
    );
}
