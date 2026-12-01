// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5e: IR arrays — construction, subscripts, for-in, builtins, and
//! interpreter parity for the array surface.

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

fn assert_na(src: &str) {
    assert!(matches!(run_ir(src).unwrap(), Value::Na), "{src:?}");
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

// ─────────────────────────── construction

#[test]
fn new_empty_array() {
    assert_int("x = array.new<int>()\narray.size(x)\n", 0);
}

#[test]
fn new_with_size_fills_na() {
    assert_int("x = array.new<int>(3)\narray.size(x)\n", 3);
    assert_na("x = array.new<int>(2)\narray.get(x, 0)\n");
    assert_na("x = array.new<int>(2)\narray.get(x, 1)\n");
}

#[test]
fn new_with_size_and_fill() {
    assert_eq!(
        run_ir("x = array.new<float>(2, 9.5)\narray.get(x, 1)\n").unwrap(),
        Value::Float(9.5)
    );
}

#[test]
fn new_with_fractional_size_truncates() {
    assert_int("x = array.new<int>(2.9)\narray.size(x)\n", 2);
}

#[test]
fn new_with_na_size_yields_empty_array() {
    // SoT `_builtin_array_new_empty`: a non-int size returns `[]`.
    for name in [
        "new_float",
        "new_int",
        "new_bool",
        "new_string",
        "new_color",
    ] {
        assert_int(&format!("x = array.{name}(na)\narray.size(x)\n"), 0);
        // `initial` is ignored when the size is na/0
        assert_int(&format!("x = array.{name}(na, 1)\narray.size(x)\n"), 0);
        assert_int(&format!("x = array.{name}(0, \"bad\")\narray.size(x)\n"), 0);
    }
    assert_int("x = array.new<int>(na)\narray.size(x)\n", 0);
    assert_int("x = array.new<int>(na, 5)\narray.size(x)\n", 0);
}

#[test]
fn new_negative_size_errors_with_span() {
    let err = assert_err("array.new<int>(-1)\n", "size must not be negative");
    assert!(err.span.is_some());
}

#[test]
fn new_too_many_args_errors() {
    assert_err("array.new<int>(1, 2, 3)\n", "at most 2 arguments");
}

#[test]
fn from_roundtrip() {
    assert_eq!(
        run_ir("array.from(1, 2, 3) == array.from(1, 2, 3)\n").unwrap(),
        Value::Bool(true)
    );
    assert_int("array.size(array.from())\n", 0);
}

#[test]
fn from_rejects_named_args() {
    assert_err("array.from(first = 1)\n", "does not accept named arguments");
}

// ─────────────────────────── subscript read

#[test]
fn subscript_read_in_bounds() {
    assert_int("x = array.from(10, 20, 30)\nx[0]\n", 10);
    assert_int("x = array.from(10, 20, 30)\nx[2]\n", 30);
}

#[test]
fn subscript_read_out_of_bounds_is_na() {
    assert_na("x = array.from(10, 20)\nx[2]\n");
    assert_na("x = array.from(10, 20)\nx[100]\n");
}

#[test]
fn subscript_negative_wraps() {
    assert_int("x = array.from(10, 20, 30)\nx[-1]\n", 30);
    assert_int("x = array.from(10, 20, 30)\nx[-3]\n", 10);
    assert_na("x = array.from(10, 20, 30)\nx[-4]\n");
}

#[test]
fn subscript_index_type_coercions() {
    assert_int("x = array.from(10, 20, 30)\nx[1.9]\n", 20);
    assert_int("x = array.from(10, 20, 30)\nx['1']\n", 20);
    assert_int("x = array.from(10, 20, 30)\nx[true]\n", 20);
    assert_na("x = array.from(10, 20, 30)\nx[na]\n");
}

#[test]
fn subscript_non_numeric_index_errors_with_span() {
    let err = assert_err("x = array.from(1, 2)\nx['one']\n", "index must be a number");
    assert!(err.span.is_some());
}

#[test]
fn subscript_on_non_array_errors_with_span() {
    let err = assert_err("var x = \"s\"\nx[0]\n", "subscripting string");
    assert!(err.span.is_some());
}

#[test]
fn subscript_on_na_errors() {
    let err = assert_err("x = na\nx[0]\n", "subscripting na");
    assert!(err.span.is_some());
}

#[test]
fn subscript_in_expression() {
    assert_int("x = array.from(10, 32)\nx[0] + x[1]\n", 42);
}

// ─────────────────────────── subscript write

#[test]
fn subscript_write_both_operators() {
    assert_int("x = array.from(1, 2, 3)\nx[0] = 99\nx[0]\n", 99);
    assert_int("x = array.from(1, 2, 3)\nx[0] := 99\nx[0]\n", 99);
}

#[test]
fn subscript_write_beyond_end_pads_with_na() {
    assert_int("x = array.from(1, 2)\nx[4] = 9\narray.size(x)\n", 5);
    assert_na("x = array.from(1, 2)\nx[4] = 9\nx[2]\n");
    assert_int("x = array.from(1, 2)\nx[4] = 9\nx[4]\n", 9);
}

#[test]
fn subscript_write_negative_wraps() {
    assert_int("x = array.from(1, 2, 3)\nx[-1] = 9\nx[2]\n", 9);
}

#[test]
fn subscript_write_too_negative_is_noop() {
    assert_int("x = array.from(1, 2)\nx[-10] = 9\narray.size(x)\n", 2);
    assert_int("x = array.from(1, 2)\nx[-10] = 9\nx[0]\n", 1);
}

#[test]
fn subscript_write_cap_errors() {
    let err = assert_err(
        "x = array.from(1)\nx[100000] = 1\n",
        "out of range (max 100000)",
    );
    assert_eq!(err.message, "subscript index out of range (max 100000)");
    assert_eq!(err.span.map(|s| (s.line, s.column)), Some((2, 0)));
}

#[test]
fn subscript_write_non_array_errors() {
    let err = assert_err("x = 'abc'\nx[0] = 'z'\n", "subscript assignment on string");
    assert!(err.span.is_some());
}

#[test]
fn subscript_write_visible_through_alias() {
    assert_int("x = array.from(1, 2)\ny = x\ny[0] = 99\nx[0]\n", 99);
}

#[test]
fn subscript_write_na_index_is_noop() {
    assert_int("x = array.from(1, 2)\nx[na] = 9\nx[0]\n", 1);
    assert_int("x = array.from(1, 2)\nx[na] = 9\narray.size(x)\n", 2);
}

#[test]
fn subscript_write_bool_index() {
    assert_int("x = array.from(1, 2)\nx[true] = 9\nx[1]\n", 9);
}

// ─────────────────────────── array builtins

#[test]
fn array_get_set_roundtrip() {
    assert_int("x = array.from(1, 2, 3)\narray.get(x, 1)\n", 2);
    assert_int(
        "x = array.from(1, 2, 3)\narray.set(x, 1, 20)\narray.get(x, 1)\n",
        20,
    );
    assert_int(
        "x = array.from(1, 2)\narray.set(x, 5, 9)\narray.size(x)\n",
        6,
    );
    assert_na("x = array.from(1, 2)\narray.set(x, 5, 9)\narray.get(x, 3)\n");
    assert_int(
        "x = array.from(1, 2)\narray.set(x, -1, 9)\narray.get(x, 1)\n",
        9,
    );
    assert_na("x = array.from(1, 2)\narray.get(x, 10)\n");
    assert_na("x = array.from(1, 2)\narray.get(x, -3)\n");
}

#[test]
fn push_returns_the_array() {
    assert_eq!(
        run_ir("str.tostring(array.push(array.from(1), 2))\n").unwrap(),
        Value::Str(std::rc::Rc::from("[1, 2]"))
    );
    assert_int("x = array.from(1, 2)\narray.push(x, 3)\narray.size(x)\n", 3);
}

#[test]
fn pop_roundtrip_and_empty_is_na() {
    assert_int("x = array.from(1, 2, 3)\narray.pop(x)\narray.pop(x)\n", 2);
    assert_na("x = array.new<int>()\narray.pop(x)\n");
}

#[test]
fn clear_empties() {
    assert_int(
        "x = array.from(1, 2, 3)\narray.clear(x)\narray.size(x)\n",
        0,
    );
}

#[test]
fn remove_returns_element_and_shrinks() {
    assert_int("x = array.from(1, 2, 3, 2)\narray.remove(x, 1)\n", 2);
    assert_int(
        "x = array.from(1, 2, 3, 2)\narray.remove(x, 1)\narray.size(x)\n",
        3,
    );
    assert_int(
        "x = array.from(1, 2, 3)\narray.remove(x, -1)\narray.size(x)\n",
        2,
    );
}

#[test]
fn remove_out_of_bounds_errors_with_span() {
    let err = assert_err(
        "x = array.from(1, 2)\narray.remove(x, 10)\n",
        "out of bounds",
    );
    assert!(err.span.is_some());
}

#[test]
fn remove_na_index_errors() {
    let err = assert_err(
        "x = array.from(1, 2)\narray.remove(x, na)\n",
        "index must be a number, not na",
    );
    assert!(err.span.is_some());
}

#[test]
fn insert_positions() {
    assert_int(
        "x = array.from(1, 3)\narray.insert(x, 1, 2)\narray.get(x, 1)\n",
        2,
    );
    assert_int(
        "x = array.from(1, 2)\narray.insert(x, 99, 9)\narray.get(x, 2)\n",
        9,
    );
    assert_int(
        "x = array.from(1, 2)\narray.insert(x, -1, 9)\narray.get(x, 1)\n",
        9,
    );
    assert_int(
        "x = array.from(1, 2)\narray.insert(x, -100, 9)\narray.get(x, 0)\n",
        9,
    );
}

#[test]
fn insert_returns_the_array() {
    assert_eq!(
        run_ir("str.tostring(array.insert(array.from(1, 2), 0, 9))\n").unwrap(),
        Value::Str(std::rc::Rc::from("[9, 1, 2]"))
    );
}

#[test]
fn sum_avg_min_max() {
    assert_eq!(
        run_ir("array.sum(array.from(1, 2, 3, 4))\n").unwrap(),
        Value::Float(10.0)
    );
    assert_eq!(
        run_ir("array.avg(array.from(1, 2, 3, 4))\n").unwrap(),
        Value::Float(2.5)
    );
    assert_eq!(
        run_ir("array.min(array.from(3, 1, 2))\n").unwrap(),
        Value::Float(1.0)
    );
    assert_eq!(
        run_ir("array.max(array.from(3, 1, 2))\n").unwrap(),
        Value::Float(3.0)
    );
    assert_eq!(
        run_ir("array.sum(array.from(1, na, 3))\n").unwrap(),
        Value::Float(4.0)
    );
    assert_eq!(
        run_ir("array.avg(array.from(1, na, 3))\n").unwrap(),
        Value::Float(2.0)
    );
    assert_na("array.min(array.from(na, na))\n");
    assert_na("array.sum(array.new<int>())\n");
    assert_eq!(
        run_ir("array.sum(array.from(true, true, false))\n").unwrap(),
        Value::Float(2.0)
    );
}

#[test]
fn array_builtins_reject_non_arrays() {
    for src in [
        "array.size(5)\n",
        "array.get('abc', 0)\n",
        "array.push(true, 1)\n",
        "array.remove(5, 0)\n",
        "array.sum(5)\n",
    ] {
        let err = assert_err(src, "expects an array");
        assert!(err.span.is_some());
    }
}

#[test]
fn array_copy_is_shallow_and_independent() {
    assert_int(
        "x = array.from(1, 2)\ny = array.copy(x)\narray.push(y, 3)\narray.size(x)\n",
        2,
    );
    assert_int(
        "x = array.from(1, 2)\ny = array.copy(x)\ny[0] := 99\nx[0]\n",
        1,
    );
    // shallow: the nested array is shared
    assert_int(
        "inner = array.from(1, 2)\nouter = array.from(inner)\nc = array.copy(outer)\narray.push(c[0], 99)\narray.size(inner)\n",
        3,
    );
}

#[test]
fn builtin_via_alias() {
    assert_int(
        "f = array.push\nx = array.from(1)\nf(x, 2)\narray.size(x)\n",
        2,
    );
    assert_int("size = array.size\nx = array.from(1, 2)\nsize(x)\n", 2);
}

#[test]
fn copy_method_syntax() {
    assert_int(
        "x = array.from(1, 2)\ny = x.copy()\narray.push(y, 3)\narray.size(x)\n",
        2,
    );
}

#[test]
fn array_set_cap_error() {
    let err = assert_err(
        "x = array.from(1)\narray.set(x, 100000, 1)\n",
        "array index out of range (max 100000)",
    );
    assert_eq!(err.message, "array index out of range (max 100000)");
    assert_eq!(err.span.map(|s| (s.line, s.column)), Some((2, 0)));
}

// ─────────────────────────── for … in

#[test]
fn for_in_iterates_in_order() {
    assert_int(
        "total = 0\nfor v in array.from(1, 2, 3, 4)\n    total := total + v\ntotal\n",
        10,
    );
}

#[test]
fn for_in_break_and_continue() {
    assert_int(
        "n = 0\nfor v in array.from(1, 2, 3, 4, 5)\n    if v == 3\n        continue\n    if v == 5\n        break\n    n := n + v\nn\n",
        7, // 1 + 2 + 4
    );
}

#[test]
fn for_in_nested_loops() {
    assert_int(
        "n = 0\nfor a in array.from(1, 2)\n    for b in array.from(10, 20)\n        n := n + a + b\nn\n",
        66,
    );
}

#[test]
fn for_in_snapshots_the_array() {
    assert_int(
        "x = array.from(1, 2, 3)\ncount = 0\nfor v in x\n    count := count + 1\n    array.push(x, 99)\ncount\n",
        3,
    );
}

#[test]
fn for_in_over_na_iterates_zero_times() {
    assert_int("count = 0\nfor v in na\n    count := count + 1\ncount\n", 0);
}

#[test]
fn for_in_over_non_array_errors_with_span() {
    let err = assert_err("for v in 5\n    v\n", "for-in over int");
    assert!(err.span.is_some());
}

#[test]
fn for_in_loop_variable_scoped() {
    let err = assert_err("for v in array.from(1)\n    x = v\nv\n", "v");
    assert!(err.message.contains("undefined name"), "{err}");
}

#[test]
fn for_in_value_is_last_body_value() {
    assert_int("x = for v in array.from(10, 20, 30)\n    v\nx\n", 30);
}

#[test]
fn for_in_zero_iterations_value_is_na() {
    assert_na("x = for v in array.from()\n    v\nx\n");
}

#[test]
fn for_in_over_function_result() {
    assert_int(
        "f() => array.from(3, 4)\ntotal = 0\nfor v in f()\n    total := total + v\ntotal\n",
        7,
    );
}

#[test]
fn for_in_destructuring_binds_index_and_value() {
    assert_int("for [a, b] in array.from(10, 20)\n    a * 10 + b\n", 30);
}

#[test]
fn for_in_body_local_does_not_leak() {
    assert_err(
        "for v in array.from(1)\n    secret = v * 2\nsecret\n",
        "secret",
    );
}

// ─────────────────────────── annotations

#[test]
fn qualifier_annotations_are_accepted_noop() {
    assert_int("series int x = 1\nx\n", 1);
    assert_eq!(
        run_ir("simple float y = 2.5\ny\n").unwrap(),
        Value::Float(2.5)
    );
    assert_eq!(
        run_ir("const string s = 'hi'\ns\n").unwrap(),
        Value::Str(std::rc::Rc::from("hi"))
    );
}

#[test]
fn collection_annotations_are_accepted() {
    assert_int("array<int> xs = array.from(1, 2)\narray.size(xs)\n", 2);
    assert_int("int[] xs = array.from(1)\nxs[0]\n", 1);
    assert_na("map<string, float> m = na\nm\n");
    assert_na("matrix<float> m = na\nm\n");
    assert_int(
        "array<array<int>> xx = array.from(array.from(1))\narr = array.get(xx, 0)\narr[0]\n",
        1,
    );
}

// ─────────────────────────── arrays as values

#[test]
fn array_equality_is_by_content() {
    assert_eq!(
        run_ir("array.from(1, 2) == array.from(1, 2)\n").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        run_ir("array.from(1, 2) == array.from(2, 1)\n").unwrap(),
        Value::Bool(false)
    );
}

#[test]
fn nested_arrays_roundtrip() {
    let src = "x = array.new<array<int>>()\ninner = array.from(1, 2)\narray.push(x, inner)\narr = array.get(x, 0)\narr[1]\n";
    assert_int(src, 2);
}

#[test]
fn array_passed_to_function_keeps_reference() {
    let src = "bump(a) =>\n    array.push(a, 99)\nx = array.from(1, 2)\nbump(x)\narray.size(x)\n";
    assert_int(src, 3);
}

#[test]
fn array_returned_from_function() {
    assert_int("f() => array.from(7, 8)\narray.get(f(), 1)\n", 8);
}

#[test]
fn array_displays_via_shared_builtin() {
    assert_eq!(
        run_ir("str.tostring(array.from(1, 2, 3))\n").unwrap(),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
}

#[test]
fn array_destructure_still_works() {
    assert_int("[a, b] = array.from(40, 2)\na + b\n", 42);
}

// ─────────────────────────── builtin dispatch / boundaries

#[test]
fn ta_builtins_evaluate_in_ir() {
    // 5g: ta.* is implemented via the shared kernels; a scalar input yields a
    // scalar result (na until the window fills is NaN-poisoned on na input).
    assert!(run_ir("ta.ema(1, 2)\n").is_ok());
}

#[test]
fn request_security_matches_interpreter() {
    // 5g: request.security returns an na series headless — same as the interpreter.
    let script = parse("request.security('AAPL', '1D', na)\n").unwrap();
    let ir = pyne::ir::eval_script_ir(&script);
    let interp = pyne::eval::eval_script(&script);
    assert_eq!(format!("{ir:?}"), format!("{interp:?}"));
}

#[test]
fn namespace_value_is_not_callable() {
    assert_err("array(1, 2)\n", "namespace");
}

#[test]
fn bare_nz_is_a_builtin() {
    assert_int("nz(na, 7)\n", 7);
    assert_eq!(run_ir("nz(5)\n").unwrap(), Value::Int(5));
}

#[test]
fn array_bounds_are_exact_in_errors() {
    let e = assert_err("x = array.from(1)\narray.set(x, 100000, 7)\n", "max 100000");
    assert_eq!(e.message, "array index out of range (max 100000)");
}

// ─────────────────────────── shift / unshift / join

#[test]
fn shift_removes_and_returns_first() {
    assert_eq!(
        run_ir("x = array.from(1, 2, 3)\narray.shift(x)\n").unwrap(),
        Value::Int(1)
    );
    assert_int(
        "x = array.from(1, 2, 3)\narray.shift(x)\narray.size(x)\n",
        2,
    );
    assert_int(
        "x = array.from(1, 2, 3)\narray.shift(x)\narray.shift(x)\narray.shift(x)\n",
        3,
    );
}

#[test]
fn shift_on_empty_returns_na() {
    assert_na("x = array.new<int>()\narray.shift(x)\n");
    assert_na("x = array.from(7)\narray.shift(x)\narray.shift(x)\n");
}

#[test]
fn shift_arity_and_type_errors() {
    assert_err("array.shift(array.from(1), 2)\n", "argument");
    assert_err("array.shift(5)\n", "expects an array");
}

#[test]
fn unshift_prepends_and_returns_array() {
    assert_eq!(
        run_ir("x = array.from(2, 3)\narray.unshift(x, 1)\narray.get(x, 0)\n").unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        run_ir("x = array.from(2, 3)\nstr.tostring(array.unshift(x, 1))\n").unwrap(),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
    assert_eq!(
        run_ir("x = array.new<int>()\narray.unshift(x, 9)\narray.get(x, 0)\n").unwrap(),
        Value::Int(9)
    );
}

#[test]
fn unshift_arity_and_type_errors() {
    assert_err("array.unshift(array.from(1))\n", "argument");
    assert_err("array.unshift(array.from(1), 2, 3)\n", "argument");
    assert_err("array.unshift(5, 1)\n", "expects an array");
}

#[test]
fn join_basic_forms() {
    assert_eq!(
        run_ir("array.join(array.from(1, 2, 3))\n").unwrap(),
        Value::Str(std::rc::Rc::from("123"))
    );
    assert_eq!(
        run_ir("array.join(array.from(\"a\", \"b\", \"c\"), \", \")\n").unwrap(),
        Value::Str(std::rc::Rc::from("a, b, c"))
    );
    assert_eq!(
        run_ir("array.join(array.new<int>(), \",\")\n").unwrap(),
        Value::Str(std::rc::Rc::from(String::new()))
    );
    assert_eq!(
        run_ir("array.join(array.from(na, 1), \",\")\n").unwrap(),
        Value::Str(std::rc::Rc::from(",1"))
    );
    assert_eq!(
        run_ir("array.join(array.from(1, 2), na)\n").unwrap(),
        Value::Str(std::rc::Rc::from("12"))
    );
    assert_eq!(
        run_ir("array.join(array.from(1, 2), 5)\n").unwrap(),
        Value::Str(std::rc::Rc::from("152"))
    );
}

#[test]
fn join_arity_and_type_errors() {
    assert_err("array.join(array.from(1), \",\", \"x\")\n", "argument");
    assert_err("array.join(5)\n", "expects an array");
}

// 013-style `queue_one` from DebugConsole: shift+push ring buffer, drained via join
#[test]
fn queue_013_shape() {
    let src = "queue(console_id, new_line) =>\n    array.shift(console_id)\n    array.push(console_id, new_line)\nconsole = array.from(\"a\", \"b\", \"c\")\nqueue(console, \"d\")\narray.join(console, \",\")\n";
    assert_eq!(run_ir(src).unwrap(), Value::Str(std::rc::Rc::from("b,c,d")));
}

#[test]
fn queue_one_013_shape() {
    // Mirrors DebugConsole's `queue_one`: a `var bool` one-shot guard per
    // call site (slice 13a per-call-site var state).
    let src = "queue_one(console_id, new_line) =>\n    var bool _repeat = true\n    if _repeat\n        array.shift(console_id)\n        array.push(console_id, new_line)\n        _repeat := false\nconsole = array.from(\"a\", \"b\", \"c\")\nqueue_one(console, \"x\")\nqueue_one(console, \"y\")\narray.join(console, \"|\")\n";
    assert_eq!(run_ir(src).unwrap(), Value::Str(std::rc::Rc::from("c|x|y")));
}

// ─────────────────────────── interpreter parity battery

#[test]
fn interpreter_parity_battery() {
    let cases: &[&str] = &[
        "x = array.from(1, 2, 3)\narray.size(x)\n",
        "x = array.new<int>(3)\narray.size(x)\n",
        "x = array.new<float>(2, 9.5)\narray.get(x, 0)\n",
        "array.new<int>(2.9)\n",
        "x = array.new<int>(na)\narray.size(x)\n",
        "x = array.new<int>(na, 5)\narray.size(x)\n",
        "x = array.new_float(na)\narray.size(x)\n",
        "x = array.new_float(na, \"bad\")\narray.size(x)\n",
        "x = array.new_int(na)\narray.size(x)\n",
        "x = array.new_bool(na)\narray.size(x)\n",
        "x = array.new_string(na)\narray.size(x)\n",
        "x = array.new_color(na)\narray.size(x)\n",
        "array.new<int>(na)\n",
        "x = array.from(1, 2, 3)\narray.push(x, 4)\narray.size(x)\n",
        "x = array.from(1, 2, 3)\narray.pop(x)\narray.pop(x)\n",
        "x = array.new<int>()\narray.pop(x)\n",
        "x = array.from(1, 2, 3)\narray.shift(x)\narray.size(x)\n",
        "x = array.from(1, 2, 3)\narray.shift(x)\narray.shift(x)\n",
        "x = array.new<int>()\narray.shift(x)\n",
        "x = array.from(2, 3)\narray.unshift(x, 1)\narray.get(x, 0)\n",
        "x = array.from(2, 3)\narray.unshift(x, 1)\narray.size(x)\n",
        "x = array.new<int>()\narray.unshift(x, na)\narray.get(x, 0)\n",
        "array.join(array.from(1, 2, 3))\n",
        "array.join(array.from(1, 2, 3), \"-\")\n",
        "array.join(array.from(na, 2), \",\")\n",
        "array.join(array.new<int>(), \",\")\n",
        "array.join(array.from(1, 2), 5)\n",
        "x = array.from(1, 2, 3)\narray.clear(x)\narray.size(x)\n",
        "x = array.from(1, 2, 3, 2)\narray.remove(x, 1)\n",
        "x = array.from(1, 2, 3)\narray.remove(x, -1)\narray.size(x)\n",
        "x = array.from(1, 3)\narray.insert(x, 1, 2)\narray.get(x, 1)\n",
        "x = array.from(1, 2)\narray.insert(x, 99, 9)\narray.get(x, 2)\n",
        "x = array.from(1, 2)\narray.insert(x, -1, 9)\narray.get(x, 1)\n",
        "x = array.from(1, 2)\narray.get(x, 5)\n",
        "x = array.from(1, 2)\narray.get(x, -3)\n",
        "x = array.from(1, 2)\narray.set(x, 5, 9)\narray.size(x)\n",
        "x = array.from(1, 2)\narray.set(x, -1, 9)\narray.get(x, 1)\n",
        "array.sum(array.from(1, 2, 3, 4))\n",
        "array.avg(array.from(1, na, 3))\n",
        "array.min(array.from(na, na))\n",
        "array.sum(array.new<int>())\n",
        "array.sum(array.from(true, true, false))\n",
        "array.from(1, 2) == array.from(1, 2)\n",
        "x = array.from(1, 2)\ny = x\ny[0] = 99\nx[0]\n",
        "x = array.from(1, 2)\ny = array.copy(x)\narray.push(y, 3)\narray.size(x)\n",
        "x = array.from(1, 2, 3)\nx[0]\n",
        "x = array.from(10, 20, 30)\nx[-1]\n",
        "x = array.from(10, 20, 30)\nx[-4]\n",
        "x = array.from(10, 20, 30)\nx[1.9]\n",
        "x = array.from(10, 20, 30)\nx['1']\n",
        "x = array.from(10, 20, 30)\nx[na]\n",
        "x = array.from(1, 2)\nx[4] = 9\nx[2]\n",
        "x = array.from(1, 2)\nx[4] = 9\nx[4]\n",
        "x = array.from(1, 2)\nx[-10] = 9\narray.size(x)\n",
        "x = array.from(1, 2)\nx[-1] = 9\nx[1]\n",
        "total = 0\nfor v in array.from(1, 2, 3, 4)\n    total := total + v\ntotal\n",
        "n = 0\nfor v in array.from(1, 2, 3, 4, 5)\n    if v == 3\n        continue\n    if v == 5\n        break\n    n := n + v\nn\n",
        "x = array.from(1, 2, 3)\ncount = 0\nfor v in x\n    count := count + 1\n    array.push(x, 99)\ncount\n",
        "count = 0\nfor v in na\n    count := count + 1\ncount\n",
        "x = for v in array.from(10, 20, 30)\n    v\nx\n",
        "f() => array.from(3, 4)\ntotal = 0\nfor v in f()\n    total := total + v\ntotal\n",
        "n = 0\nfor a in array.from(1, 2)\n    for b in array.from(10, 20)\n        n := n + a + b\nn\n",
        "[a, b] = array.from(40, 2)\na + b\n",
        "[a, b, c] = array.from(1, 2)\n",
        "x = array.from(1, 2)\nx[0] = 99\nx[0]\n",
        "f = array.push\ny = array.from(1)\nf(y, 2)\narray.size(y)\n",
        "total = 0\nfor v in array.from()\n    total := total + v\ntotal\n",
        // error parity
        "x = 5\nx[0]\n",
        "x = 'abc'\nx[0] = 'z'\n",
        "for v in 5\n    v\n",
        "array.size(5)\n",
        "array.remove(array.from(1, 2), 10)\n",
        "x = array.from(1)\nx[100000] = 1\n",
        "x = array.from(1)\narray.set(x, 100000, 1)\n",
        "array.new<int>(-1)\n",
        "array.remove(array.from(1, 2), na)\n",
        "array.shift(5)\n",
        "array.unshift(5, 1)\n",
        "array.join(5)\n",
        "array.shift(array.from(1), 2)\n",
        "array.unshift(array.from(1))\n",
        "array.join(array.from(1), \",\", \"x\")\n",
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

// ─────────────────────────── typed constructors (slice 7f)

#[test]
fn typed_new_defaults_and_fill() {
    // SoT: all typed fills default to na (`initial = args[1] if len(args) > 1 else None`)
    assert_na("x = array.new_float(2)\narray.get(x, 0)\n");
    assert_eq!(
        run_ir("x = array.new_float(2, 1.5)\narray.get(x, 1)\n").unwrap(),
        Value::Float(1.5)
    );
    assert_na("x = array.new_int(2)\narray.get(x, 0)\n");
    assert_na("x = array.new_bool(2)\narray.get(x, 0)\n");
    assert_na("x = array.new_string(2)\narray.get(x, 0)\n");
    // color → na default
    assert_na("x = array.new_color(2)\narray.get(x, 0)\n");
    // defaults size 0
    assert_int("x = array.new_float()\narray.size(x)\n", 0);
    assert_int("x = array.new_int()\narray.size(x)\n", 0);
    assert_int("x = array.new_bool()\narray.size(x)\n", 0);
    assert_int("x = array.new_string()\narray.size(x)\n", 0);
    assert_int("x = array.new_color()\narray.size(x)\n", 0);
}

#[test]
fn typed_new_fractional_size_truncates() {
    assert_int("x = array.new_float(2.9)\narray.size(x)\n", 2);
    assert_int("x = array.new_bool(2.9)\narray.size(x)\n", 2);
}

#[test]
fn typed_new_negative_size_errors() {
    for name in [
        "new_float",
        "new_int",
        "new_bool",
        "new_string",
        "new_color",
    ] {
        let err = assert_err(&format!("array.{name}(-1)\n"), "size must not be negative");
        assert!(err.span.is_some());
    }
}

#[test]
fn typed_new_wrong_initial_type_errors() {
    assert_err("array.new_float(1, \"x\")\n", "initial");
    assert_err("array.new_int(1, \"1\")\n", "initial");
    assert_err("array.new_bool(1, 1)\n", "initial");
    assert_err("array.new_string(1, 7)\n", "initial");
    assert_err("array.new_color(1, \"red\")\n", "initial");
}

#[test]
fn typed_new_unknown_members_still_error() {
    assert_err("array.new_foo()\n", "unknown member");
    assert_err("array.new_double()\n", "unknown member");
}

#[test]
fn typed_new_set_get_roundtrip() {
    let src = "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.get(x, 0)\n";
    assert_eq!(run_ir(src).unwrap(), Value::Float(1.5));
    let src = "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.get(x, 2)\n";
    assert_eq!(run_ir(src).unwrap(), Value::Float(0.0));
}

// ─────────────────────────── typed constructor interpreter parity

#[test]
fn typed_constructor_parity_battery() {
    let cases: &[&str] = &[
        "x = array.new_float()\narray.size(x)\n",
        "x = array.new_float(2)\narray.sum(x)\n", // na
        "x = array.new_float(3, 1.5)\narray.sum(x)\n",
        "x = array.new_int()\narray.size(x)\n",
        "x = array.new_int(3)\narray.sum(x)\n",
        "x = array.new_int(2, 7)\narray.sum(x)\n",
        "x = array.new_bool(2, true)\narray.size(x)\n",
        "x = array.new_string(2, \"a\")\narray.size(x)\n",
        "x = array.new_color(2)\narray.size(x)\n",
        "array.new_float(2.9)\n",
        "array.new_int(1, 2.9)\n",
        "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.get(x, 0)\n",
        "x = array.new_float(2, na)\narray.get(x, 0)\n",
        "x = array.newfloat(2, 1.5)\narray.get(x, 0)\n",
        "x = array.newint(2)\narray.get(x, 0)\n",
        // error-message parity (both engines must fail identically)
        "array.new_float(-1)\n",
        "array.new_string(1, 7)\n",
        "array.new_float(1, \"x\")\n",
        "array.new_foo()\n",
    ];
    for src in cases {
        let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
        let interp = pyne::eval::eval_script(&script);
        let ir = pyne::ir::eval_script_ir(&script);
        match (&interp, &ir) {
            (Ok(a), Ok(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "{src:?}"),
            (Err(a), Err(b)) => {
                assert_eq!(a.message, b.message, "error message diverges for {src:?}");
                assert_eq!(a.span, b.span, "error span diverges for {src:?}");
            }
            _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
        }
    }
}
