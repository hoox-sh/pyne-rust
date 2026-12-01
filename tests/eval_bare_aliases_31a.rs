// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 31a: bare v3/v4 builtin aliases for targets that already exist.
//!
//! `parity/bare-aliases.tsv` classifies 100 `alias` rows; 67 pointed at a
//! namespaced Pine v6 builtin this engine already implemented. This slice adds
//! only those 67 (`src/eval/builtins.rs::bare_alias`). The remaining 33
//! targets landed in slice 31c (`tests/eval_alias_targets_31c.rs`).
//!
//! Every check runs BOTH engines (interpreter and IR/VM). Bare and namespaced
//! call sites are independent per-site state, so their series must match
//! bar-for-bar. A user-defined function wins over an alias; a non-function
//! binding loses to it (PYNE `_SITE_B`).

use pyne::eval::{eval_bars, eval_script, Bar, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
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

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

fn run_bars(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars(&script, &bars8()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_bars_ir(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_ir(&script, &bars8())
        .unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
        .values
}

/// Na/NaN-aware equality that also unwraps series and arrays (ta.* returns a
/// series per bar; multi-line builtins return arrays of numbers/series).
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

fn assert_scalar_both(bare: &str, namespaced: &str) {
    let a = run(bare);
    let b = run(namespaced);
    assert!(
        val_eq(&a, &b),
        "interp: {bare:?} => {a:?}, {namespaced:?} => {b:?}"
    );
    let ia = run_ir(bare);
    let ib = run_ir(namespaced);
    assert!(
        val_eq(&ia, &ib),
        "ir: {bare:?} => {ia:?}, {namespaced:?} => {ib:?}"
    );
    assert!(
        val_eq(&a, &ia),
        "engines diverge for {bare:?}: {a:?} vs {ia:?}"
    );
}

fn assert_series_both(bare: &str, namespaced: &str) {
    let a = run_bars(bare);
    let b = run_bars(namespaced);
    assert_eq!(a.len(), b.len(), "length mismatch for {bare:?}");
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        assert!(
            val_eq(x, y),
            "interp bar {i}: {bare:?} => {x:?}, {namespaced:?} => {y:?}"
        );
    }
    let ia = run_bars_ir(bare);
    let ib = run_bars_ir(namespaced);
    assert_eq!(ia.len(), ib.len(), "ir length mismatch for {bare:?}");
    for (i, (x, y)) in ia.iter().zip(ib.iter()).enumerate() {
        assert!(
            val_eq(x, y),
            "ir bar {i}: {bare:?} => {x:?}, {namespaced:?} => {y:?}"
        );
    }
    for (i, (x, y)) in a.iter().zip(ia.iter()).enumerate() {
        assert!(
            val_eq(x, y),
            "engines diverge for {bare:?} at bar {i}: {x:?} vs {y:?}"
        );
    }
}

fn assert_err_both(src: &str, needle: &str) {
    for (engine, script) in [("interp", src), ("ir", src)] {
        let script = parse(script).unwrap();
        let err = match engine {
            "interp" => eval_script(&script).unwrap_err(),
            _ => eval_script_ir(&script).unwrap_err(),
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

// ── math.* (22 aliases) ─────────────────────────────────────

#[test]
fn math_aliases_match_namespaced() {
    let pairs = [
        ("abs(-3)", "math.abs(-3)"),
        ("acos(0.5)", "math.acos(0.5)"),
        ("asin(0.5)", "math.asin(0.5)"),
        ("atan(1)", "math.atan(1)"),
        ("avg(2, 4)", "math.avg(2, 4)"),
        ("ceil(1.2)", "math.ceil(1.2)"),
        ("cos(0)", "math.cos(0)"),
        ("exp(1)", "math.exp(1)"),
        ("floor(1.8)", "math.floor(1.8)"),
        ("log(1)", "math.log(1)"),
        ("log10(100)", "math.log10(100)"),
        ("max(1, 2)", "math.max(1, 2)"),
        ("min(1, 2)", "math.min(1, 2)"),
        ("pow(2, 3)", "math.pow(2, 3)"),
        ("random()", "math.random()"),
        ("round(1.6)", "math.round(1.6)"),
        ("round_to_mintick(1.234)", "math.round_to_mintick(1.234)"),
        ("sign(-2)", "math.sign(-2)"),
        ("sin(0)", "math.sin(0)"),
        ("sqrt(9)", "math.sqrt(9)"),
        ("sum(1, 2, 3)", "math.sum(1, 2, 3)"),
        ("tan(0)", "math.tan(0)"),
    ];
    for (bare, ns) in pairs {
        assert_scalar_both(&format!("{bare}\n"), &format!("{ns}\n"));
    }
}

// ── str.* (2 aliases) ───────────────────────────────────────

#[test]
fn str_aliases_match_namespaced() {
    assert_scalar_both("tonumber(\"2.5\")\n", "str.tonumber(\"2.5\")\n");
    assert_scalar_both("tostring(3.5)\n", "str.tostring(3.5)\n");
    assert_scalar_both("tostring(true)\n", "str.tostring(true)\n");
}

// ── ta.* (41 aliases) ───────────────────────────────────────

#[test]
fn ta_aliases_match_namespaced() {
    // Representative sample across the state families the 41 ta aliases hit.
    let pairs = [
        ("sma(close, 3)", "ta.sma(close, 3)"),
        ("ema(close, 3)", "ta.ema(close, 3)"),
        ("rma(close, 3)", "ta.rma(close, 3)"),
        ("atr(3)", "ta.atr(3)"),
        ("rsi(close, 3)", "ta.rsi(close, 3)"),
        ("highest(high, 3)", "ta.highest(high, 3)"),
        ("lowest(low, 3)", "ta.lowest(low, 3)"),
        ("change(close)", "ta.change(close)"),
        ("mom(close, 2)", "ta.mom(close, 2)"),
        ("roc(close, 2)", "ta.roc(close, 2)"),
        ("cum(close)", "ta.cum(close)"),
        ("crossover(close, 20)", "ta.crossover(close, 20)"),
        ("crossunder(close, 20)", "ta.crossunder(close, 20)"),
        ("cross(close, 20)", "ta.cross(close, 20)"),
        ("barssince(close > 15)", "ta.barssince(close > 15)"),
        (
            "valuewhen(close > 15, close, 0)",
            "ta.valuewhen(close > 15, close, 0)",
        ),
        ("rising(close, 2)", "ta.rising(close, 2)"),
        ("falling(close, 2)", "ta.falling(close, 2)"),
        ("stdev(close, 3)", "ta.stdev(close, 3)"),
        ("wma(close, 3)", "ta.wma(close, 3)"),
        ("dema(close, 3)", "ta.dema(close, 3)"),
        ("tema(close, 3)", "ta.tema(close, 3)"),
        ("hma(close, 4)", "ta.hma(close, 4)"),
        ("cci(3)", "ta.cci(3)"),
        ("vwma(close, 3)", "ta.vwma(close, 3)"),
        ("alma(close, 3)", "ta.alma(close, 3)"),
        ("swma(close)", "ta.swma(close)"),
        ("linreg(close, 3, 0)", "ta.linreg(close, 3, 0)"),
        ("sar(0.02, 0.02, 0.2)", "ta.sar(0.02, 0.02, 0.2)"),
        ("pivothigh(high, 1, 1)", "ta.pivothigh(high, 1, 1)"),
        ("pivotlow(low, 1, 1)", "ta.pivotlow(low, 1, 1)"),
        ("bb(close, 3, 2)", "ta.bb(close, 3, 2)"),
        ("bbw(close, 3, 2)", "ta.bbw(close, 3, 2)"),
        ("macd(close, 2, 3, 2)", "ta.macd(close, 2, 3, 2)"),
        (
            "stoch(close, high, low, 3)",
            "ta.stoch(close, high, low, 3)",
        ),
        ("dmi(3, 3)", "ta.dmi(3, 3)"),
        ("supertrend(3, 2)", "ta.supertrend(3, 2)"),
        ("kc(close, 3, 2)", "ta.kc(close, 3, 2)"),
        ("kcw(close, 3, 2)", "ta.kcw(close, 3, 2)"),
        ("highestbars(high, 3)", "ta.highestbars(high, 3)"),
        ("lowestbars(low, 3)", "ta.lowestbars(low, 3)"),
    ];
    for (bare, ns) in pairs {
        assert_series_both(&format!("{bare}\n"), &format!("{ns}\n"));
    }
}

// ── request.* (2 aliases) ───────────────────────────────────

#[test]
fn request_aliases_match_namespaced() {
    // Default options carry the Noop provider: both forms are na on every bar.
    for (bare, ns) in [
        (
            "security(\"MSFT\", \"D\", \"close\")\n",
            "request.security(\"MSFT\", \"D\", \"close\")\n",
        ),
        (
            "security_lower_tf(\"MSFT\", \"60\", \"close\")\n",
            "request.security_lower_tf(\"MSFT\", \"60\", \"close\")\n",
        ),
    ] {
        let a = run_bars(bare);
        let b = run_bars(ns);
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert!(val_eq(x, y), "interp bar {i}: {x:?} vs {y:?}");
        }
        let ia = run_bars_ir(bare);
        let ib = run_bars_ir(ns);
        for (i, (x, y)) in ia.iter().zip(ib.iter()).enumerate() {
            assert!(val_eq(x, y), "ir bar {i}: {x:?} vs {y:?}");
        }
    }
}

// ── precedence ──────────────────────────────────────────────

#[test]
fn user_function_wins_over_alias() {
    // A user `sma` shadows the bare alias; the namespaced builtin still works.
    let src = "sma(src, len) => 42.0\nsma(close, 3)\n";
    for v in run_bars(src) {
        assert!(val_eq(&v, &Value::Float(42.0)), "interp: {v:?}");
    }
    for v in run_bars_ir(src) {
        assert!(val_eq(&v, &Value::Float(42.0)), "ir: {v:?}");
    }
    // math alias shadowing too.
    let src = "abs(x) => 99.0\nabs(-3)\n";
    assert!(val_eq(&run(src), &Value::Float(99.0)));
    assert!(val_eq(&run_ir(src), &Value::Float(99.0)));
}

#[test]
fn non_function_binding_loses_to_alias() {
    // PYNE `_SITE_B`: a non-function binding loses to the builtin.
    let src = "sma = 7\nsma(close, 3)\n";
    assert_series_both(src, "ta.sma(close, 3)\n");
}

// ── unknown / not-yet-implemented names still fail ──────────

#[test]
fn unknown_bare_names_still_error() {
    assert_err_both("not_a_builtin(1)\n", "unknown function `not_a_builtin`");
    // `regime_adaptive_signal` is still an unimplemented legacy row; it must
    // stay unresolved rather than map to a missing function. (`atr_stop`,
    // `cmo`, `donchian`, `bid_ask_imbalance` and the other legacy slices used
    // to be examples here; 31b/32b/33c/38b now implement them.)
    assert_err_both(
        "regime_adaptive_signal(1, 2, 3, 4)\n",
        "unknown function `regime_adaptive_signal`",
    );
    // `wpr`/`willr` resolve to `ta.wpr` as of slice 31c, so they are no
    // longer unknown; the remaining targets are covered there.
}

#[test]
fn arity_errors_carry_span_in_both_engines() {
    // Same error text as the namespaced call, with a span, in both engines.
    for src in ["sma(close)\n", "math.abs(1, 2)\n", "str.tonumber()\n"] {
        let script = parse(src).unwrap();
        let e = eval_script(&script).unwrap_err();
        assert!(e.span.is_some(), "interp span missing for {src:?}: {e}");
        let script = parse(src).unwrap();
        let e = eval_script_ir(&script).unwrap_err();
        assert!(e.span.is_some(), "ir span missing for {src:?}: {e}");
    }
}
