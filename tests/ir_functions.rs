// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5d: IR functions — definitions, calls (positional/named/defaults),
//! call frames, tuple returns, and destructuring, plus interpreter parity.
//!
//! Error messages and (where noted) spans must match `eval_script` exactly;
//! the parity battery at the bottom compares the two backends directly.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run_ir(src: &str) -> Result<Value, EvalError> {
    let script =
        parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script)
}

fn assert_int(src: &str, expected: i64) {
    match run_ir(src).unwrap_or_else(|e| panic!("{src:?}: {e}")) {
        Value::Int(i) => assert_eq!(i, expected, "{src:?}"),
        other => panic!("{src:?}: expected int {expected}, got {other:?}"),
    }
}

fn assert_err(src: &str, needle: &str) -> EvalError {
    match run_ir(src) {
        Ok(v) => panic!("{src:?}: expected error, got {v:?}"),
        Err(e) => {
            assert!(e.message.contains(needle), "expected {needle:?} in {e}");
            e
        }
    }
}

// ──────────────────────────── bodies & values

#[test]
fn expression_body_returns_value() {
    assert_int("f(x) => x * 2\nf(21)\n", 42);
}

#[test]
fn block_body_returns_last_value() {
    assert_int("f(x) =>\n    y = x * 2\n    y + 1\nf(20)\n", 41);
}

#[test]
fn block_body_assignment_value_is_returned() {
    assert_int("f() =>\n    x = 42\nf()\n", 42);
}

#[test]
fn zero_arg_function() {
    assert_int("answer() => 42\nanswer()\n", 42);
}

#[test]
fn nested_calls() {
    assert_int("f(x) => x * 2\ng(x) => f(f(x)) + 1\ng(5)\n", 21);
}

#[test]
fn call_result_flows_into_expressions() {
    assert_int("f() => 41\ny = f() + 1\ny\n", 42);
}

#[test]
fn calls_inside_arithmetic() {
    assert_int("f(x) => x + 1\nf(1) + f(2) + f(3)\n", 9);
}

#[test]
fn function_value_alias() {
    assert_int("add(a, b) => a + b\nalias = add\nalias(2, 3)\n", 5);
}

#[test]
fn function_value_is_a_function_value() {
    assert!(matches!(
        run_ir("f() => 1\nf\n").unwrap(),
        Value::Function(_)
    ));
}

#[test]
fn function_visible_before_later_redefinition() {
    assert_int("f(x) => x + 1\nf(x) => x + 100\nf(1)\n", 101);
}

// ──────────────────────────── scoping

#[test]
fn function_sees_globals() {
    assert_int("g = 10\nf() => g * 2\nf()\n", 20);
}

#[test]
fn function_can_mutate_global_with_reassign() {
    assert_int("g = 1\nf() =>\n    g := 40\nf()\ng\n", 40);
}

#[test]
fn caller_locals_not_visible() {
    let err = assert_err("f() =>\n    q = 99\n    0\ng() => q\nf()\ng()\n", "q");
    assert!(err.span.is_some());
}

#[test]
fn caller_locals_not_visible_plain() {
    assert_err("f() => x\ng() =>\n    x = 99\n    f()\ng()\n", "x");
}

#[test]
fn params_shadow_globals() {
    assert_int("v = 100\nf(v) => v + 1\nf(1)\n", 2);
}

#[test]
fn locals_shadow_globals_and_do_not_leak() {
    assert_int("v = 100\nf() =>\n    v = 1\n    v\nf()\nv\n", 100);
}

#[test]
fn function_defined_inside_block_callable_inside_block() {
    assert_int(
        "v = if true\n    helper(x) => x + 1\n    helper(9)\nelse\n    0\nv\n",
        10,
    );
}

#[test]
fn function_defined_inside_block_not_visible_outside() {
    assert_err(
        "if true\n    helper(x) => x + 1\nhelper(9)\n",
        "unknown function `helper`",
    );
}

// ──────────────────────────── arguments

#[test]
fn named_args_any_order() {
    assert_int("f(a, b) => a - b\nf(b=10, a=1)\n", -9);
}

#[test]
fn named_and_positional_mixed() {
    assert_int("f(a, b) => a - b\nf(1, b=10)\n", -9);
}

#[test]
fn defaults_apply_when_omitted() {
    assert_int("f(a, b = 2) => a + b * 10\nf(1)\n", 21);
    assert_int("f(a, b = 2) => a + b * 10\nf(1, 3)\n", 31);
}

#[test]
fn default_references_earlier_param() {
    assert_int("f(a, b = a * 2) => b\nf(7)\n", 14);
}

#[test]
fn default_references_earlier_default() {
    assert_int("f(a, b = 1, c = a + b) => c\nf(2)\n", 3);
    assert_int("f(a, b = 1, c = a + b) => c\nf(2, 20)\n", 22);
}

#[test]
fn all_defaults_omitted() {
    assert_int("f(a = 1, b = 2) => a + b\nf()\n", 3);
}

#[test]
fn named_arg_overrides_default_and_keeps_others() {
    assert_int("f(a, b = 100, c = 3) => a + b + c\nf(1, c = 10)\n", 111);
}

#[test]
fn default_can_reference_global() {
    assert_int("g = 7\nf(a, b = g) => a + b\nf(1)\n", 8);
}

#[test]
fn too_many_positional_args_errors() {
    let err = assert_err("f(a) => a\nf(1, 2)\n", "at most");
    assert!(err.span.is_some());
}

#[test]
fn unknown_named_arg_errors() {
    let err = assert_err("f(a) => a\nf(nope = 1)\n", "unknown argument `nope`");
    assert!(err.span.is_some());
}

#[test]
fn missing_required_arg_errors() {
    let err = assert_err("f(a, b) => a\nf(1)\n", "missing argument `b`");
    assert!(err.span.is_some());
}

#[test]
fn duplicate_positional_and_named_arg_errors() {
    let err = assert_err("f(a, b) => a\nf(1, a = 5)\n", "duplicate argument `a`");
    assert!(err.span.is_some());
}

#[test]
fn duplicate_named_args_error() {
    assert_err("f(a) => a\nf(a = 1, a = 2)\n", "duplicate argument `a`");
}

#[test]
fn too_many_positional_checked_before_named() {
    // Both too-many-positional and unknown named arg present: the positional
    // overflow error wins (interpreter order).
    assert_err("f(a) => a\nf(1, 2, nope = 3)\n", "at most");
}

#[test]
fn error_span_points_at_call_site() {
    let err = assert_err("f(a) => a\nf(1, 2)\n", "at most");
    let span = err.span.unwrap();
    assert_eq!((span.line, span.column), (2, 0));
}

#[test]
fn calling_non_function_errors_with_span() {
    let err = assert_err("x = 5\nx(1)\n", "not callable");
    assert!(err.span.is_some());
}

#[test]
fn unknown_function_errors_with_span() {
    let err = assert_err("nope(1)\n", "unknown function `nope`");
    assert!(err.span.is_some());
}

// ──────────────────────────── recursion

#[test]
fn recursion_counts_down() {
    assert_int("f(n) => n <= 0 ? 0 : f(n - 1) + 1\nf(10)\n", 10);
}

#[test]
fn mutual_recursion() {
    let src = "is_even(n) => n == 0 ? 1 : is_odd(n - 1)\nis_odd(n) => n == 0 ? 0 : is_even(n - 1)\nis_even(10)\n";
    assert_int(src, 1);
}

#[test]
fn recursion_with_accumulator_default() {
    assert_int(
        "f(n, acc = 0) => n == 0 ? acc : f(n - 1, acc + n)\nf(10)\n",
        55,
    );
}

#[test]
fn infinite_recursion_hits_depth_guard() {
    // The IR VM is iterative (heap frames), so no big native stack needed.
    assert_err("f(n) => f(n + 1)\nf(0)\n", "maximum call depth");
}

// ──────────────────────────── control flow in bodies

#[test]
fn break_directly_in_function_body_is_an_error() {
    let err = assert_err("f() =>\n    break\nf()\n", "outside of a loop");
    assert!(err.span.is_some());
}

#[test]
fn break_inside_loop_in_function_is_caught_by_the_loop() {
    assert_int("f() =>\n    for i = 1 to 3\n        break\n    7\nf()\n", 7);
}

#[test]
fn continue_inside_function_body_is_fine_in_loop() {
    assert_int(
        "f() =>\n    total = 0\n    for i = 1 to 4\n        if i == 2\n            continue\n        total := total + i\n    total\nf()\n",
        8,
    );
}

// ──────────────────────────── tuples

#[test]
fn tuple_value_roundtrip() {
    assert_eq!(
        run_ir("t = [1, 2]\nt == [1, 2]\n").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        run_ir("t = [1, 2]\nt == [2, 1]\n").unwrap(),
        Value::Bool(false)
    );
}

#[test]
fn tuple_destructure() {
    assert_int("f() => [40, 2]\n[a, b] = f()\na + b\n", 42);
}

#[test]
fn nested_tuple_values_roundtrip() {
    assert_eq!(
        run_ir("t = [1, [2, 3]]\nt == [1, [2, 3]]\n").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        run_ir("[a, b] = [1, [2, 3]]\nb == [2, 3]\n").unwrap(),
        Value::Bool(true)
    );
}

#[test]
fn tuple_passed_as_argument() {
    assert_int("f(t) => 1\nf([1, 2])\n", 1);
}

#[test]
fn tuple_elements_destructure_individually() {
    assert_int("[a, b, c] = [10, 20, 30]\na + b + c\n", 60);
}

#[test]
fn destructure_arity_mismatch_too_few() {
    let err = assert_err(
        "f() => [1, 2]\n[a, b, c] = f()\n",
        "tuple pattern has 3 element(s) but the value has 2",
    );
    assert!(err.span.is_some());
}

#[test]
fn destructure_arity_mismatch_too_many() {
    let err = assert_err(
        "f() => [1, 2, 3]\n[a, b] = f()\n",
        "tuple pattern has 2 element(s) but the value has 3",
    );
    assert!(err.span.is_some());
}

#[test]
fn destructure_non_tuple_errors() {
    assert_err("[a, b] = 5\n", "cannot destructure");
}

#[test]
fn destructure_duplicate_target_errors() {
    assert_err("[a, a] = [1, 2]\n", "duplicate target `a`");
}

#[test]
fn destructure_into_existing_bindings() {
    assert_int("a = 0\nb = 0\n[a, b] = [7, 8]\na + b\n", 15);
}

#[test]
fn destructure_in_function_shadows_globals() {
    // `=` is define-in-current-scope in both backends: the function sees its
    // own locals, the script globals are untouched.
    assert_int(
        "g1 = 0\ng2 = 0\nf() =>\n    [g1, g2] = [7, 8]\n    g1 * 10 + g2\nf()\ng1\n",
        0,
    );
}

#[test]
fn tuple_returned_through_alias() {
    assert_int("f() => [40, 2]\ng = f\n[a, b] = g()\na + b\n", 42);
}

// ──────────────────────── interpreter parity battery (values & error messages)

#[test]
fn interpreter_parity_battery() {
    let cases: &[&str] = &[
        "f(x) => x * 2\nf(21)\n",
        "f(x) =>\n    y = x * 2\n    y + 1\nf(20)\n",
        "answer() => 42\nanswer()\n",
        "f(x) => x * 2\ng(x) => f(f(x)) + 1\ng(5)\n",
        "f() => 41\ny = f() + 1\ny\n",
        "add(a, b) => a + b\nalias = add\nalias(2, 3)\n",
        "g = 10\nf() => g * 2\nf()\n",
        "g = 1\nf() =>\n    g := 40\nf()\ng\n",
        "v = 100\nf(v) => v + 1\nf(1)\n",
        "v = 100\nf() =>\n    v = 1\n    v\nf()\nv\n",
        "f(a, b) => a - b\nf(b=10, a=1)\n",
        "f(a, b) => a - b\nf(1, b=10)\n",
        "f(a, b = 2) => a + b * 10\nf(1)\n",
        "f(a, b = 2) => a + b * 10\nf(1, 3)\n",
        "f(a, b = a * 2) => b\nf(7)\n",
        "f(a, b = 1, c = a + b) => c\nf(2)\n",
        "f(a, b = 1, c = a + b) => c\nf(2, 20)\n",
        "f(a = 1, b = 2) => a + b\nf()\n",
        "f(a, b = 100, c = 3) => a + b + c\nf(1, c = 10)\n",
        "g = 7\nf(a, b = g) => a + b\nf(1)\n",
        "f(n) => n <= 0 ? 0 : f(n - 1) + 1\nf(10)\n",
        "t = [1, 2]\nt == [1, 2]\n",
        "f() => [40, 2]\n[a, b] = f()\na + b\n",
        "[a, b] = [1, [2, 3]]\nb == [2, 3]\n",
        // error parity (messages)
        "f(a) => a\nf(1, 2)\n",
        "f(a) => a\nf(nope = 1)\n",
        "f(a, b) => a\nf(1)\n",
        "f(a, b) => a\nf(1, a = 5)\n",
        "f() =>\n    q = 99\n    0\ng() => q\nf()\ng()\n",
        "x = 5\nx(1)\n",
        "nope(1)\n",
        "[a, b] = 5\n",
        "f() => [1, 2, 3]\n[a, b] = f()\n",
        "f() => [1]\n[a, b] = f()\n",
    ];
    for (n, src) in cases.iter().enumerate() {
        let script =
            parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("case {n} parse {src:?}: {e}"));
        let interp = eval_script(&script);
        let ir = pyne::ir::eval_script_ir(&script);
        match (&interp, &ir) {
            (Ok(x), Ok(y)) => {
                assert_eq!(format!("{x:?}"), format!("{y:?}"), "case {n} {src:?}")
            }
            (Err(x), Err(y)) => {
                assert_eq!(x.message, y.message, "case {n} {src:?}");
                assert_eq!(x.span, y.span, "case {n} span diverges: {src:?}");
            }
            _ => panic!("case {n} diverges: {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
        }
    }
}
