// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4c: functions (call/bind/defaults/scope) and tuple values + destructuring.

use pyne::eval::{eval_script, Value};
use pyne::parser::parse;

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

// ---------------------------------------------------------------- basics

#[test]
fn expression_body_returns_value() {
    assert_eq!(run("f(x) => x * 2\nf(21)\n"), Value::Int(42));
}

#[test]
fn block_body_returns_last_value() {
    assert_eq!(
        run("f(x) =>\n    y = x * 2\n    y + 1\nf(20)\n"),
        Value::Int(41)
    );
}

#[test]
fn block_body_assignment_value_is_returned() {
    assert_eq!(run("f() =>\n    x = 42\nf()\n"), Value::Int(42));
}

#[test]
fn zero_arg_function() {
    assert_eq!(run("answer() => 42\nanswer()\n"), Value::Int(42));
}

#[test]
fn nested_calls() {
    assert_eq!(
        run("f(x) => x * 2\ng(x) => f(f(x)) + 1\ng(5)\n"),
        Value::Int(21)
    );
}

#[test]
fn call_result_flows_into_expressions() {
    assert_eq!(run("f() => 41\ny = f() + 1\ny\n"), Value::Int(42));
}

#[test]
fn function_value_alias() {
    assert_eq!(
        run("add(a, b) => a + b\nalias = add\nalias(2, 3)\n"),
        Value::Int(5)
    );
}

#[test]
fn function_value_display_and_callable_check() {
    assert!(matches!(run("f() => 1\nf\n"), Value::Function(_)));
}

// ---------------------------------------------------------------- scoping

#[test]
fn function_sees_globals() {
    assert_eq!(run("g = 10\nf() => g * 2\nf()\n"), Value::Int(20));
}

#[test]
fn function_can_mutate_global_with_reassign() {
    assert_eq!(run("g = 1\nf() =>\n    g := 40\nf()\ng\n"), Value::Int(40));
}

#[test]
fn caller_locals_not_visible() {
    // outer's local `q` must not leak into g's frame
    let err = run_err("f() =>\n    q = 99\n    0\ng() => q\nf()\ng()\n");
    assert!(err.message.contains("q"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn params_shadow_globals() {
    assert_eq!(run("v = 100\nf(v) => v + 1\nf(1)\n"), Value::Int(2));
}

#[test]
fn locals_shadow_globals_and_do_not_leak() {
    assert_eq!(
        run("v = 100\nf() =>\n    v = 1\n    v\nf()\nv\n"),
        Value::Int(100)
    );
}

#[test]
fn function_defined_inside_block_callable_inside_block() {
    assert_eq!(
        run("v = if true\n    helper(x) => x + 1\n    helper(9)\nelse\n    0\nv\n"),
        Value::Int(10)
    );
}

#[test]
fn function_defined_inside_block_not_visible_outside() {
    let err = run_err("if true\n    helper(x) => x + 1\nhelper(9)\n");
    assert!(err.message.contains("unknown function `helper`"), "{err}");
}

// ---------------------------------------------------------------- arguments

#[test]
fn named_args_any_order() {
    assert_eq!(run("f(a, b) => a - b\nf(b=10, a=1)\n"), Value::Int(-9));
}

#[test]
fn named_and_positional_mixed() {
    assert_eq!(run("f(a, b) => a - b\nf(1, b=10)\n"), Value::Int(-9));
}

#[test]
fn defaults_apply_when_omitted() {
    assert_eq!(run("f(a, b = 2) => a + b * 10\nf(1)\n"), Value::Int(21));
    assert_eq!(run("f(a, b = 2) => a + b * 10\nf(1, 3)\n"), Value::Int(31));
}

#[test]
fn default_references_earlier_param() {
    assert_eq!(run("f(a, b = a * 2) => b\nf(7)\n"), Value::Int(14));
}

#[test]
fn default_references_earlier_default() {
    assert_eq!(run("f(a, b = 1, c = a + b) => c\nf(2)\n"), Value::Int(3));
    assert_eq!(
        run("f(a, b = 1, c = a + b) => c\nf(2, 20)\n"),
        Value::Int(22)
    );
}

#[test]
fn all_defaults_omitted() {
    assert_eq!(run("f(a = 1, b = 2) => a + b\nf()\n"), Value::Int(3));
}

#[test]
fn named_arg_overrides_default_and_keeps_others() {
    assert_eq!(
        run("f(a, b = 100, c = 3) => a + b + c\nf(1, c = 10)\n"),
        Value::Int(111)
    );
}

#[test]
fn too_many_positional_args_errors() {
    let err = run_err("f(a) => a\nf(1, 2)\n");
    assert!(err.message.contains("at most"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn unknown_named_arg_errors() {
    let err = run_err("f(a) => a\nf(nope = 1)\n");
    assert!(err.message.contains("unknown argument `nope`"), "{err}");
}

#[test]
fn missing_required_arg_errors() {
    let err = run_err("f(a, b) => a\nf(1)\n");
    assert!(err.message.contains("missing argument `b`"), "{err}");
}

#[test]
fn duplicate_positional_and_named_arg_errors() {
    let err = run_err("f(a, b) => a\nf(1, a = 5)\n");
    assert!(err.message.contains("duplicate argument `a`"), "{err}");
}

#[test]
fn calling_non_function_errors_with_span() {
    let err = run_err("x = 5\nx(1)\n");
    assert!(err.message.contains("not callable"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn unknown_function_errors_with_span() {
    let err = run_err("nope(1)\n");
    assert!(err.message.contains("unknown function `nope`"), "{err}");
    assert!(err.span.is_some());
}

// ---------------------------------------------------------------- recursion

#[test]
fn recursion_counts_down() {
    assert_eq!(
        run("f(n) => n <= 0 ? 0 : f(n - 1) + 1\nf(10)\n"),
        Value::Int(10)
    );
}

#[test]
fn mutual_recursion() {
    let src = "is_even(n) => n == 0 ? 1 : is_odd(n - 1)\nis_odd(n) => n == 0 ? 0 : is_even(n - 1)\nis_even(10)\n";
    assert_eq!(run(src), Value::Int(1));
}

#[test]
fn infinite_recursion_hits_depth_guard() {
    // run on a big stack: 256 Pine frames still need several MB of native stack
    let handle = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| run_err("f(n) => f(n + 1)\nf(0)\n"))
        .expect("spawn recursion-test thread");
    let err = handle.join().expect("thread panicked");
    assert!(err.message.contains("maximum call depth"), "{err}");
}

#[test]
fn break_directly_in_function_body_is_an_error() {
    let err = run_err("f() =>\n    break\nf()\n");
    assert!(err.message.contains("outside of a loop"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn break_inside_loop_in_function_is_caught_by_the_loop() {
    assert_eq!(
        run("f() =>\n    for i = 1 to 3\n        break\n    7\nf()\n"),
        Value::Int(7)
    );
}

#[test]
fn continue_inside_function_body_is_fine_in_loop() {
    assert_eq!(run("f() =>\n    total = 0\n    for i = 1 to 4\n        if i == 2\n            continue\n        total := total + i\n    total\nf()\n"), Value::Int(8));
}

// ---------------------------------------------------------------- tuples

#[test]
fn tuple_value_roundtrip() {
    assert_eq!(run("t = [1, 2]\nt == [1, 2]\n"), Value::Bool(true));
    assert_eq!(run("t = [1, 2]\nt == [2, 1]\n"), Value::Bool(false));
}

#[test]
fn tuple_destructure() {
    assert_eq!(run("f() => [40, 2]\n[a, b] = f()\na + b\n"), Value::Int(42));
}

#[test]
fn nested_tuple_targets_rejected_at_parse() {
    assert!(parse("[a, [b, c]] = [1, [2, 3]]\n").is_err());
}

#[test]
fn nested_tuple_values_roundtrip() {
    assert_eq!(
        run("t = [1, [2, 3]]\nt == [1, [2, 3]]\n"),
        Value::Bool(true)
    );
    assert_eq!(
        run("[a, b] = [1, [2, 3]]\nb == [2, 3]\n"),
        Value::Bool(true)
    );
}

#[test]
fn destructure_arity_mismatch_errors() {
    let err = run_err("f() => [1, 2, 3]\n[a, b] = f()\n");
    assert!(err.message.contains("tuple pattern has 2"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn destructure_non_tuple_errors() {
    let err = run_err("[a, b] = 5\n");
    assert!(err.message.contains("cannot destructure"), "{err}");
}

#[test]
fn destructure_duplicate_target_errors() {
    let err = run_err("[a, a] = [1, 2]\n");
    assert!(err.message.contains("duplicate target"), "{err}");
}

#[test]
fn destructure_tuple_target_in_reassign() {
    assert_eq!(
        run("a = 0\nb = 0\n[a, b] = [7, 8]\na + b\n"),
        Value::Int(15)
    );
}

#[test]
fn tuple_reassign_rejected_at_parse() {
    // tuple := is rejected by the parser before evaluation
    assert!(parse("[a, b] := [1, 2]\n").is_err());
}

#[test]
fn reassign_destructure_binds_existing_bindings() {
    assert_eq!(
        run("a = 0\nb = 0\n[a, b] = [7, 8]\na * 10 + b\n"),
        Value::Int(78)
    );
}

#[test]
fn destructure_attribute_target_rejected_at_parse() {
    assert!(parse("[a, obj.b] = [1, 2]\n").is_err());
    assert!(parse("[a, b[0]] = [1, 2]\n").is_err());
}

#[test]
fn tuple_passed_as_argument() {
    assert_eq!(run("f(t) => 1\nf([1, 2])\n"), Value::Int(1));
}

#[test]
fn array_literal_subscript_reads_first_element() {
    // Pine: `[1, 2, 3]` is an array literal; subscripting is supported (slice 4f)
    assert_eq!(run("t = [1, 2]\nt[0]\n"), Value::Int(1));
}

#[test]
fn aug_assign_tuple_target_rejected_at_parse() {
    // the parser rejects tuple targets for augmented assignment outright
    assert!(parse("[a, b] += [1, 2]\n").is_err());
}

// ---------------------------------------------------------------- export registration

#[test]
fn export_function_registers_export() {
    // Slice 4j: `export` records the name instead of erroring.
    use pyne::eval::{eval_bars_full, Bar};
    let script = parse(
        "export f(x) => x
f(21)\n",
    )
    .unwrap();
    let out = eval_bars_full(&script, &[Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1)]).unwrap();
    assert_eq!(out.exports.len(), 1);
    assert_eq!(out.exports[0].name, "f");
    assert_eq!(out.exports[0].kind, pyne::eval::ExportKind::Function);
}

#[test]
fn method_declaration_registers() {
    // slice 4e: methods are valid declarations (dispatch tested in eval_udt.rs)
    assert!(matches!(
        run("type P\n    float x\nmethod double(self) => self.x * 2\np = P.new(3)\np.double()\n"),
        Value::Int(6)
    ));
}

// ---------------------------------------------------------------- misc

#[test]
fn default_can_reference_global() {
    assert_eq!(run("g = 7\nf(a, b = g) => a + b\nf(1)\n"), Value::Int(8));
}

#[test]
fn caller_locals_not_visible_in_callee() {
    let err = run_err("f() => x\ng() =>\n    x = 99\n    f()\ng()\n");
    assert!(err.message.contains("x"), "{err}");
}
