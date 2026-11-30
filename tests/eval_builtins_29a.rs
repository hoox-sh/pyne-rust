// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 29a: core-builtin tail — `math.tan/isfinite/round_to_mintick`,
//! `str.trim/repeat/pos/join/match/format_time`, `color.r/g/b/t`,
//! `color.from_gradient`, `runtime.error`, `ta.cum`, `ta.roc`.
//! PYNE references: `builtins/numeric.py`, `builtins/strings.py`,
//! `builtins/color.py`, `builtins/logging.py` (`runtime.error`),
//! `builtins/technical_submodules/*` (`ta.cum`, `ta.roc`).
//!
//! Every check runs BOTH engines (interpreter and IR/VM) and asserts they
//! agree; error cases must carry a span.

use pyne::eval::{eval_bars, eval_script, Value};
use pyne::ir::{eval_bars_ir, eval_script_ir};
use pyne::parser::parse;

fn bars8() -> Vec<pyne::eval::Bar> {
    // close = [10, 20, 30, 40, 35, 15, 25, 30]
    let closes = [10.0, 20.0, 30.0, 40.0, 35.0, 15.0, 25.0, 30.0];
    closes
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            pyne::eval::Bar::new(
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
    let script = parse(src).unwrap();
    eval_bars(&script, &bars8()).unwrap()
}

fn run_bars_ir(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap();
    eval_bars_ir(&script, &bars8()).unwrap().values
}

/// Both engines must agree on the value. `na != na` under `Value::eq`, so
/// compare kind-wise for na / NaN.
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    match (&a, &b) {
        (Value::Na, Value::Na) => {}
        (Value::Float(x), Value::Float(y)) if x.is_nan() && y.is_nan() => {}
        _ => assert_eq!(a, b, "engine divergence for {src:?}"),
    }
    a
}

fn check_err(src: &str, needle: &str) {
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

/// Na-aware value equality (Value derives PartialEq with NaN != NaN).
fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        _ => a == b,
    }
}

// ── math.tan ─────────────────────────────────────────────────

#[test]
fn tan_values() {
    match check("math.tan(0)\n") {
        Value::Float(f) => assert_eq!(f, 0.0),
        other => panic!("expected float, got {other:?}"),
    }
    match check("math.tan(0.7853981633974483)\n") {
        Value::Float(f) => assert!((f - 1.0).abs() < 1e-12, "tan(pi/4) ≈ 1, got {f}"),
        other => panic!("expected float, got {other:?}"),
    }
    assert!(matches!(check("math.tan(na)\n"), Value::Na));
    match check("math.tan(1)\n") {
        Value::Float(f) => assert!((f - 1.5574077246549023).abs() < 1e-12),
        other => panic!("expected float, got {other:?}"),
    }
}

// ── math.isfinite ────────────────────────────────────────────

#[test]
fn isfinite_values() {
    assert_eq!(check("math.isfinite(1.5)\n"), Value::Bool(true));
    assert_eq!(check("math.isfinite(0)\n"), Value::Bool(true));
    assert_eq!(check("math.isfinite(1e400)\n"), Value::Bool(false));
    assert!(matches!(check("math.isfinite(na)\n"), Value::Na));
    assert_eq!(check("math.isfinite(true)\n"), Value::Bool(true));
}

// ── math.round_to_mintick ────────────────────────────────────

#[test]
fn round_to_mintick_values() {
    match check("math.round_to_mintick(1.2345)\n") {
        Value::Float(f) => assert!((f - 1.2345).abs() < 1e-9),
        other => panic!("expected float, got {other:?}"),
    }
    match check("math.round_to_mintick(2.675)\n") {
        Value::Float(f) => assert!((f - 2.675).abs() < 1e-9),
        other => panic!("expected float, got {other:?}"),
    }
    assert!(matches!(check("math.round_to_mintick(na)\n"), Value::Na));
    // negative values round to nearest tick too
    match check("math.round_to_mintick(-1.2345)\n") {
        Value::Float(f) => assert!((f + 1.2345).abs() < 1e-9),
        other => panic!("expected float, got {other:?}"),
    }
}

// ── str.trim ─────────────────────────────────────────────────

#[test]
fn trim_values() {
    assert_eq!(check("str.trim('  hello  ')\n"), Value::Str("hello".into()));
    assert_eq!(check("str.trim('   ')\n"), Value::Str("".into()));
    assert_eq!(check("str.trim('a b')\n"), Value::Str("a b".into()));
    assert!(matches!(check("str.trim(na)\n"), Value::Na));
    assert_eq!(check("str.trim(123)\n"), Value::Str("123".into()));
    // non-breaking space (U+00A0) is whitespace for Python str.strip
    assert_eq!(check("str.trim('\u{a0}x\u{a0}')\n"), Value::Str("x".into()));
}

// ── str.repeat ───────────────────────────────────────────────

#[test]
fn repeat_values() {
    assert_eq!(check("str.repeat('ab', 3)\n"), Value::Str("ababab".into()));
    assert_eq!(check("str.repeat('x', 0)\n"), Value::Str("".into()));
    assert_eq!(check("str.repeat('x', -1)\n"), Value::Str("".into()));
    assert!(matches!(check("str.repeat(na, 2)\n"), Value::Na));
    assert!(matches!(check("str.repeat('a', na)\n"), Value::Na));
    assert_eq!(check("str.repeat(5, 2)\n"), Value::Str("55".into()));
    assert_eq!(check("str.repeat('ab', 2.9)\n"), Value::Str("abab".into()));
}

// ── str.pos ──────────────────────────────────────────────────

#[test]
fn pos_values() {
    assert_eq!(check("str.pos('hello', 'l')\n"), Value::Int(2));
    assert_eq!(check("str.pos('hello', 'x')\n"), Value::Int(-1));
    assert_eq!(check("str.pos('', 'a')\n"), Value::Int(-1));
    assert_eq!(check("str.pos('hello', '')\n"), Value::Int(0));
    assert!(matches!(check("str.pos(na, 'a')\n"), Value::Na));
    assert!(matches!(check("str.pos('abc', na)\n"), Value::Na));
    // character index, not byte index
    assert_eq!(check("str.pos('héllo', 'l')\n"), Value::Int(2));
}

// ── str.join ─────────────────────────────────────────────────

#[test]
fn join_values() {
    assert_eq!(
        check("str.join(array.from('a', 'b', 'c'), ',')\n"),
        Value::Str("a,b,c".into())
    );
    assert_eq!(
        check("str.join(array.from('a', na, 'b'), ',')\n"),
        Value::Str("a,,b".into())
    );
    assert_eq!(
        check("str.join(array.from('a', 'b'), na)\n"),
        Value::Str("ab".into())
    );
    assert!(matches!(check("str.join(na, ',')\n"), Value::Na));
    assert_eq!(
        check("str.join(array.from(), ',')\n"),
        Value::Str("".into())
    );
    check_err("str.join(1, ',')\n", "array");
}

// ── str.match ────────────────────────────────────────────────

#[test]
fn match_values() {
    assert_eq!(
        check("str.match('hello world', 'world')\n"),
        Value::Str("world".into())
    );
    assert!(matches!(check("str.match('hello', 'z')\n"), Value::Na));
    assert_eq!(check("str.match('abc123', '1')\n"), Value::Str("1".into()));
    assert!(matches!(check("str.match(na, 'x')\n"), Value::Na));
    assert!(matches!(check("str.match('abc', na)\n"), Value::Na));
    // first occurrence wins
    assert_eq!(check("str.match('aaa', 'a')\n"), Value::Str("a".into()));
    // regex metacharacters are a hard, spanned error (no regex crate)
    check_err("str.match('abc', 'a.c')\n", "regex");
    check_err("str.match('abc', 'a+')\n", "regex");
    check_err("str.match('abc', '[a]')\n", "regex");
}

// ── str.format_time ──────────────────────────────────────────

#[test]
fn format_time_values() {
    assert_eq!(
        check("str.format_time(0)\n"),
        Value::Str("1970-01-01T00:00:00Z".into())
    );
    assert_eq!(
        check("str.format_time(86400)\n"),
        Value::Str("1970-01-02T00:00:00Z".into())
    );
    assert_eq!(
        check("str.format_time(1700000000, \"yyyy-MM-dd\")\n"),
        Value::Str("2023-11-14".into())
    );
    // milliseconds stay milliseconds (>= 1e10)
    assert_eq!(
        check("str.format_time(1700000000000, \"yyyy-MM-dd\")\n"),
        Value::Str("2023-11-14".into())
    );
    assert_eq!(
        check("str.format_time(1700000000, \"HH:mm\")\n"),
        Value::Str("22:13".into())
    );
    // explicit timezone offsets
    assert_eq!(
        check("str.format_time(0, \"HH:mm\", \"UTC+2\")\n"),
        Value::Str("02:00".into())
    );
    assert_eq!(
        check("str.format_time(0, \"HH:mm\", \"GMT-5\")\n"),
        Value::Str("19:00".into())
    );
    // named month, 12-hour clock, am/pm
    assert_eq!(
        check("str.format_time(0, \"dd MMMM yyyy h:mm a\")\n"),
        Value::Str("01 January 1970 12:00 AM".into())
    );
    assert_eq!(check("str.format_time(na)\n"), Value::Str("NaN".into()));
}

// ── color.r / g / b / t / from_gradient ──────────────────────

#[test]
fn color_channels() {
    assert_eq!(check("color.r(color.red)\n"), Value::Int(0xf2));
    assert_eq!(check("color.g(color.green)\n"), Value::Int(0xab));
    assert_eq!(check("color.b(color.blue)\n"), Value::Int(0xff));
    assert_eq!(check("color.t(color.red)\n"), Value::Int(0));
    // na -> 0 channel, 100 transparency (PYNE `_as_color(None)`)
    assert_eq!(check("color.r(na)\n"), Value::Int(0));
    assert_eq!(check("color.t(na)\n"), Value::Int(100));
    // transparency round-trips through color.new
    assert_eq!(
        check("color.t(color.new(color.red, 100))\n"),
        Value::Int(100)
    );
    assert_eq!(check("color.t(color.new(color.red, 25))\n"), Value::Int(25));
    // unparseable string -> (0,0,0,0)
    assert_eq!(check("color.r('bogus')\n"), Value::Int(0));
    assert_eq!(check("color.t('bogus')\n"), Value::Int(100));
}

#[test]
fn color_from_gradient_values() {
    // halfway between #000000 and #ffffff → per-channel trunc(127.5) == 127
    assert_eq!(
        check("color.from_gradient(0.5, 0, 1, color.new('#000000'), color.new('#ffffff'))\n"),
        Value::Str("#7f7f7f".into())
    );
    // endpoints
    assert_eq!(
        check("color.from_gradient(0, 0, 1, color.new('#000000'), color.new('#ffffff'))\n"),
        Value::Str("#000000".into())
    );
    assert_eq!(
        check("color.from_gradient(1, 0, 1, color.new('#000000'), color.new('#ffffff'))\n"),
        Value::Str("#ffffff".into())
    );
    // clamped outside the range
    assert_eq!(
        check("color.from_gradient(5, 0, 1, color.new('#000000'), color.new('#ffffff'))\n"),
        Value::Str("#ffffff".into())
    );
    // na value -> first color
    assert_eq!(
        check("color.from_gradient(na, 0, 1, color.new('#112233'), color.new('#ffffff'))\n"),
        Value::Str("#112233".into())
    );
    // min == max -> ratio 0 -> first color
    assert_eq!(
        check("color.from_gradient(1, 1, 1, color.new('#112233'), color.new('#ffffff'))\n"),
        Value::Str("#112233".into())
    );
}

// ── runtime.error ────────────────────────────────────────────

#[test]
fn runtime_error_raises() {
    let src = "runtime.error('boom')\n";
    let e1 = {
        let s = parse(src).unwrap();
        eval_script(&s).unwrap_err()
    };
    assert!(e1.message.contains("boom"), "unexpected message: {e1}");
    let e2 = {
        let s = parse(src).unwrap();
        eval_script_ir(&s).unwrap_err()
    };
    assert!(e2.message.contains("boom"), "unexpected message: {e2}");
}

#[test]
fn runtime_error_message_joins_args() {
    let src = "runtime.error('a', 1, true)\n";
    let s = parse(src).unwrap();
    let e = eval_script(&s).unwrap_err();
    assert_eq!(e.message, "a 1 True");
}

// ── ta.cum / ta.roc ──────────────────────────────────────────

#[test]
fn cum_values() {
    let interp = run_bars("s = ta.cum(close)\ns\n");
    let ir = run_bars_ir("s = ta.cum(close)\ns\n");
    let expected = [10.0, 30.0, 60.0, 100.0, 135.0, 150.0, 175.0, 205.0];
    for (i, (got, want)) in interp.iter().zip(expected).enumerate() {
        match got {
            Value::Float(f) => assert!((f - want).abs() < 1e-9, "bar {i}: {f} != {want}"),
            other => panic!("bar {i}: expected float, got {other:?}"),
        }
    }
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        assert!(val_eq(a, b), "IR divergence at bar {i}: {a:?} vs {b:?}");
    }
}

#[test]
fn roc_values() {
    let interp = run_bars("r = ta.roc(close, 1)\nr\n");
    let ir = run_bars_ir("r = ta.roc(close, 1)\nr\n");
    let expected = [
        None,              // bar 0: not enough history
        Some(100.0),       // (20-10)/10 * 100
        Some(50.0),        // (30-20)/20 * 100
        Some(100.0 / 3.0), // (40-30)/30 * 100
        Some(-12.5),       // (35-40)/40 * 100
        Some(-57.142857142857),
        Some(66.66666666666667),
        Some(20.0),
    ];
    for (i, (got, want)) in interp.iter().zip(expected).enumerate() {
        match (got, want) {
            (Value::Na, None) => {}
            (Value::Float(f), Some(w)) => assert!((f - w).abs() < 1e-9, "bar {i}: {f} != {w}"),
            other => panic!("bar {i}: unexpected {other:?}"),
        }
    }
    for (i, (a, b)) in interp.iter().zip(ir.iter()).enumerate() {
        assert!(val_eq(a, b), "IR divergence at bar {i}: {a:?} vs {b:?}");
    }
}

#[test]
fn roc_zero_baseline_is_na() {
    // hand-build bars where an earlier close is 0
    let bars = vec![
        pyne::eval::Bar::new(0.0, 1.0, -1.0, 0.0, 1.0, 1000),
        pyne::eval::Bar::new(1.0, 1.5, 0.5, 1.0, 2.0, 2000),
    ];
    let src = "r = ta.roc(close, 1)\nr\n";
    let a = {
        let s = parse(src).unwrap();
        eval_bars(&s, &bars).unwrap()
    };
    let b = {
        let s = parse(src).unwrap();
        eval_bars_ir(&s, &bars).unwrap()
    };
    assert!(matches!(a[1], Value::Na));
    assert!(matches!(b.values[1], Value::Na));
}
