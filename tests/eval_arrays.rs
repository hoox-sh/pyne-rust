// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4f: arrays, subscripts, for-in, collection annotations, copy semantics.

use pyne::eval::{eval_script, Value};
use pyne::parser::parse;

fn assert_na(v: Value) {
    assert!(matches!(v, Value::Na), "expected na, got {v:?}");
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

fn arr(items: Vec<Value>) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(items)))
}

// ─────────────────────────────────────────────── construction

#[test]
fn new_empty_array() {
    assert_eq!(run("x = array.new<int>()\narray.size(x)\n"), Value::Int(0));
}

#[test]
fn new_with_size_fills_na() {
    assert_eq!(run("x = array.new<int>(3)\narray.size(x)\n"), Value::Int(3));
    assert_na(run("x = array.new<int>(2)\narray.get(x, 0)\n"));
    assert_na(run("x = array.new<int>(2)\narray.get(x, 1)\n"));
}

#[test]
fn new_with_size_and_fill() {
    assert_eq!(
        run("x = array.new<float>(2, 9.5)\narray.get(x, 0)\n"),
        Value::Float(9.5)
    );
    assert_eq!(
        run("x = array.new<float>(2, 9.5)\narray.get(x, 1)\n"),
        Value::Float(9.5)
    );
}

#[test]
fn new_with_fractional_size_truncates() {
    assert_eq!(
        run("x = array.new<int>(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
}

#[test]
fn new_with_negative_size_errors_with_span() {
    let err = run_err("array.new<int>(-1)\n");
    assert!(err.message.contains("must not be negative"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn from_builds_array() {
    assert_eq!(
        run("array.from(1, 2, 3)\n"),
        arr(vec![Value::Int(1), Value::Int(2), Value::Int(3)])
    );
    assert_eq!(run("array.from()\n"), arr(vec![]));
    assert_eq!(run("array.size(array.from(1, 2))\n"), Value::Int(2));
}

#[test]
fn tuple_literal_is_an_array() {
    assert_eq!(run("x = [1, 2, 3]\narray.size(x)\n"), Value::Int(3));
    assert_eq!(run("x = [1, 2, 3]\nx[1]\n"), Value::Int(2));
}

// ─────────────────────────────────────────────── subscripts

#[test]
fn subscript_read_in_bounds() {
    assert_eq!(run("x = array.from(10, 20, 30)\nx[0]\n"), Value::Int(10));
    assert_eq!(run("x = array.from(10, 20, 30)\nx[2]\n"), Value::Int(30));
}

#[test]
fn subscript_read_out_of_bounds_is_na() {
    assert_na(run("x = array.from(10, 20)\nx[2]\n"));
    assert_na(run("x = array.from(10, 20)\nx[100]\n"));
}

#[test]
fn subscript_negative_wraps() {
    assert_eq!(run("x = array.from(10, 20, 30)\nx[-1]\n"), Value::Int(30));
    assert_eq!(run("x = array.from(10, 20, 30)\nx[-3]\n"), Value::Int(10));
    assert_na(run("x = array.from(10, 20, 30)\nx[-4]\n"));
}

#[test]
fn subscript_index_types() {
    assert_eq!(run("x = array.from(10, 20, 30)\nx[1.9]\n"), Value::Int(20)); // truncated
    assert_eq!(run("x = array.from(10, 20, 30)\nx['1']\n"), Value::Int(20)); // numeric string
    assert_eq!(run("x = array.from(10, 20, 30)\nx[true]\n"), Value::Int(20)); // bool → 1
    assert_na(run("x = array.from(10, 20, 30)\nx[na]\n"));
}

#[test]
fn subscript_non_numeric_index_errors_with_span() {
    let err = run_err("x = array.from(1, 2)\nx['one']\n");
    assert!(err.message.contains("index must be a number"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn subscript_write_both_operators() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\nx[0] = 99\nx[0]\n"),
        Value::Int(99)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3)\nx[0] := 99\nx[0]\n"),
        Value::Int(99)
    );
}

#[test]
fn subscript_write_beyond_end_pads_with_na() {
    // PYNE: set beyond end extends the array with na
    assert_eq!(
        run("x = array.from(1, 2)\nx[4] = 9\narray.size(x)\n"),
        Value::Int(5)
    );
    assert_na(run("x = array.from(1, 2)\nx[4] = 9\nx[2]\n"));
    assert_eq!(run("x = array.from(1, 2)\nx[4] = 9\nx[4]\n"), Value::Int(9));
}

#[test]
fn subscript_write_negative_wraps() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\nx[-1] = 9\nx[2]\n"),
        Value::Int(9)
    );
}

#[test]
fn subscript_write_too_negative_is_noop() {
    assert_eq!(
        run("x = array.from(1, 2)\nx[-10] = 9\narray.size(x) + x[0]\n"),
        Value::Int(3)
    );
}

#[test]
fn subscript_write_visible_through_alias() {
    assert_eq!(
        run("x = array.from(1, 2)\ny = x\ny[0] = 99\nx[0]\n"),
        Value::Int(99)
    );
}

#[test]
fn subscript_on_non_array_errors_with_span() {
    let err = run_err("var x = \"s\"\nx[0]\n");
    assert!(err.message.contains("subscripting string"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn subscript_assignment_on_non_array_errors() {
    let err = run_err("x = 'abc'\nx[0] = 'z'\n");
    assert!(
        err.message.contains("subscript assignment on string"),
        "{err}"
    );
}

// ─────────────────────────────────────────────── arrays as values

#[test]
fn array_passed_to_function_keeps_reference() {
    let src = "bump(a) =>\n    array.push(a, 99)\nx = array.from(1, 2)\nbump(x)\narray.size(x)\n";
    assert_eq!(run(src), Value::Int(3));
}

#[test]
fn array_equality_is_by_content() {
    assert_eq!(
        run("array.from(1, 2) == array.from(1, 2)\n"),
        Value::Bool(true)
    );
    assert_eq!(
        run("array.from(1, 2) == array.from(2, 1)\n"),
        Value::Bool(false)
    );
    assert_eq!(run("x = array.from(1)\ny = x\nx == y\n"), Value::Bool(true));
}

#[test]
fn array_literal_displays() {
    assert_eq!(
        run("str.tostring(array.from(1, 2, 3))\n"),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
    assert_eq!(
        run("str.tostring(array.new<int>())\n"),
        Value::Str(std::rc::Rc::from("[]"))
    );
}

#[test]
fn nested_arrays() {
    let src = "x = array.new<array<int>>()\ninner = array.from(1, 2)\narray.push(x, inner)\ngot = array.get(x, 0)\ngot[1]\n";
    assert_eq!(run(src), Value::Int(2));
}

// ─────────────────────────────────────────────── array builtins

#[test]
fn push_returns_the_array() {
    assert_eq!(
        run("str.tostring(array.push(array.from(1), 2))\n"),
        Value::Str(std::rc::Rc::from("[1, 2]"))
    );
}

#[test]
fn pop_and_push_roundtrip() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.pop(x)\narray.pop(x)\n"),
        Value::Int(2)
    );
    assert_na(run("x = array.new<int>()\narray.pop(x)\n"));
}

#[test]
fn pop_then_size() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.pop(x)\narray.size(x)\n"),
        Value::Int(2)
    );
}

#[test]
fn clear_empties() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.clear(x)\narray.size(x)\n"),
        Value::Int(0)
    );
}

#[test]
fn remove_removes_index_and_returns_element() {
    assert_eq!(
        run("x = array.from(1, 2, 3, 2)\narray.remove(x, 1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3, 2)\narray.remove(x, 1)\narray.size(x)\n"),
        Value::Int(3)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.remove(x, -1)\narray.size(x)\n"),
        Value::Int(2)
    );
}

#[test]
fn remove_out_of_bounds_errors_with_span() {
    let err = run_err("x = array.from(1, 2)\narray.remove(x, 10)\n");
    assert!(err.message.contains("out of bounds"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn insert_inserts_and_returns_array() {
    assert_eq!(
        run("x = array.from(1, 3)\narray.insert(x, 1, 2)\narray.get(x, 1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.from(1, 2)\narray.insert(x, 99, 9)\narray.get(x, 2)\n"),
        Value::Int(9)
    ); // clamped to end
    assert_eq!(
        run("x = array.from(1, 2)\narray.insert(x, -1, 9)\narray.get(x, 1)\n"),
        Value::Int(9)
    ); // negative wraps
    assert_eq!(
        run("x = array.from(1, 2)\nstr.tostring(array.insert(x, 0, 0))\n"),
        Value::Str(std::rc::Rc::from("[0, 1, 2]"))
    );
}

// ─────────────────────────────────────────────── shift / unshift / join

#[test]
fn shift_removes_and_returns_first() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.shift(x)\n"),
        Value::Int(1)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.shift(x)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.shift(x)\narray.shift(x)\narray.shift(x)\n"),
        Value::Int(3)
    );
    assert_eq!(
        run("x = array.from(\"a\", \"b\")\narray.shift(x)\narray.get(x, 0)\n"),
        Value::Str(std::rc::Rc::from("b"))
    );
}

#[test]
fn shift_on_empty_returns_na() {
    assert_na(run("x = array.new<int>()\narray.shift(x)\n"));
    // shifting the last element then shifting again: second is na
    assert_na(run("x = array.from(7)\narray.shift(x)\narray.shift(x)\n"));
    // na elements shift out fine
    assert_na(run("x = array.from(na, na)\narray.shift(x)\n"));
    assert_eq!(
        run("x = array.from(na, 2)\narray.shift(x)\narray.get(x, 0)\n"),
        Value::Int(2)
    );
}

#[test]
fn shift_arity_and_type_errors() {
    let err = run_err("array.shift(array.from(1), 2)\n");
    assert!(err.message.contains("argument"), "{err}");
    let err = run_err("array.shift(5)\n");
    assert!(err.message.contains("expects an array"), "{err}");
}

#[test]
fn unshift_prepends_and_returns_array() {
    assert_eq!(
        run("x = array.from(2, 3)\narray.unshift(x, 1)\narray.get(x, 0)\n"),
        Value::Int(1)
    );
    assert_eq!(
        run("x = array.from(2, 3)\nstr.tostring(array.unshift(x, 1))\n"),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
    // empty array
    assert_eq!(
        run("x = array.new<int>()\narray.unshift(x, 9)\narray.get(x, 0)\n"),
        Value::Int(9)
    );
    // successive unshifts preserve reverse insertion order
    assert_eq!(
        run("x = array.from(3)\narray.unshift(x, 2)\narray.unshift(x, 1)\nstr.tostring(x)\n"),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
    // na element can be prepended and reads back as na
    assert_na(run(
        "x = array.from(1)\narray.unshift(x, na)\narray.get(x, 0)\n",
    ));
}

#[test]
fn unshift_arity_and_type_errors() {
    let err = run_err("array.unshift(array.from(1))\n");
    assert!(err.message.contains("argument"), "{err}");
    let err = run_err("array.unshift(array.from(1), 2, 3)\n");
    assert!(err.message.contains("argument"), "{err}");
    let err = run_err("array.unshift(5, 1)\n");
    assert!(err.message.contains("expects an array"), "{err}");
}

#[test]
fn shift_unshift_roundtrip_restores_order() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.unshift(x, array.shift(x))\nstr.tostring(x)\n"),
        Value::Str(std::rc::Rc::from("[1, 2, 3]"))
    );
}

#[test]
fn join_defaults_to_empty_separator() {
    assert_eq!(
        run("array.join(array.from(1, 2, 3))\n"),
        Value::Str(std::rc::Rc::from("123"))
    );
    assert_eq!(
        run("array.join(array.from(\"a\", \"b\"))\n"),
        Value::Str(std::rc::Rc::from("ab"))
    );
}

#[test]
fn join_with_separator() {
    assert_eq!(
        run("array.join(array.from(\"a\", \"b\", \"c\"), \", \")\n"),
        Value::Str(std::rc::Rc::from("a, b, c"))
    );
    assert_eq!(
        run("array.join(array.from(1, 2, 3), \"-\")\n"),
        Value::Str(std::rc::Rc::from("1-2-3"))
    );
    // newline separator, as in the DebugConsole library (013)
    assert_eq!(
        run("array.join(array.from(\"a\", \"b\"), \"\\n\")\n"),
        Value::Str(std::rc::Rc::from("a\nb"))
    );
}

#[test]
fn join_empty_array_is_empty_string() {
    assert_eq!(
        run("array.join(array.new<int>(), \",\")\n"),
        Value::Str(std::rc::Rc::from(String::new()))
    );
    assert_eq!(
        run("array.join(array.from())\n"),
        Value::Str(std::rc::Rc::from(String::new()))
    );
}

#[test]
fn join_na_elements_become_empty() {
    assert_eq!(
        run("x = array.new<int>(2)\narray.join(x, \",\")\n"),
        Value::Str(std::rc::Rc::from(","))
    );
    assert_eq!(
        run("array.join(array.from(\"a\", na, \"b\"), \"-\")\n"),
        Value::Str(std::rc::Rc::from("a--b"))
    );
}

#[test]
fn join_na_separator_defaults_to_empty() {
    assert_eq!(
        run("array.join(array.from(1, 2), na)\n"),
        Value::Str(std::rc::Rc::from("12"))
    );
}

#[test]
fn join_non_string_separator_is_stringified() {
    assert_eq!(
        run("array.join(array.from(1, 2), 5)\n"),
        Value::Str(std::rc::Rc::from("152"))
    );
    assert_eq!(
        run("array.join(array.from(1, 2), true)\n"),
        Value::Str(std::rc::Rc::from("1True2"))
    );
}

#[test]
fn join_mixed_element_types() {
    assert_eq!(
        run("array.join(array.from(1, \"a\", true), \"|\")\n"),
        Value::Str(std::rc::Rc::from("1|a|True"))
    );
    assert_eq!(
        run("array.join(array.from(1.5, 2.0), \"|\")\n"),
        Value::Str(std::rc::Rc::from("1.5|2.0"))
    );
}

#[test]
fn join_arity_and_type_errors() {
    let err = run_err("array.join()\n");
    assert!(err.message.contains("argument"), "{err}");
    let err = run_err("array.join(array.from(1), \",\", \"extra\")\n");
    assert!(err.message.contains("argument"), "{err}");
    let err = run_err("array.join(5)\n");
    assert!(err.message.contains("expects an array"), "{err}");
}

#[test]
fn join_method_call_still_unknown() {
    // arrays only expose `.copy()` as a method; everything else is a namespaced call
    let err = run_err("x = array.from(1)\nx.join(\",\")\n");
    assert!(
        err.message
            .contains("no method or property `join` on array"),
        "{err}"
    );
}

// 013-style `queue_one` from DebugConsole: shift+push ring buffer, drained via join
#[test]
fn queue_013_shape() {
    let src = "queue(console_id, new_line) =>\n    array.shift(console_id)\n    array.push(console_id, new_line)\nconsole = array.from(\"a\", \"b\", \"c\")\nqueue(console, \"d\")\narray.join(console, \",\")\n";
    assert_eq!(run(src), Value::Str(std::rc::Rc::from("b,c,d")));
}

#[test]
fn queue_one_013_shape() {
    // Mirrors DebugConsole's `queue_one`: a `var bool` one-shot guard per
    // call site (slice 13a per-call-site var state).
    let src = "queue_one(console_id, new_line) =>\n    var bool _repeat = true\n    if _repeat\n        array.shift(console_id)\n        array.push(console_id, new_line)\n        _repeat := false\nconsole = array.from(\"a\", \"b\", \"c\")\nqueue_one(console, \"x\")\nqueue_one(console, \"y\")\narray.join(console, \"|\")\n";
    assert_eq!(run(src), Value::Str(std::rc::Rc::from("c|x|y")));
}

#[test]
fn array_get_set_builtins() {
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.get(x, 1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.from(1, 2, 3)\narray.set(x, 1, 20)\narray.get(x, 1)\n"),
        Value::Int(20)
    );
    assert_eq!(
        run("x = array.from(1, 2)\narray.set(x, 5, 9)\narray.size(x)\n"),
        Value::Int(6)
    ); // pads with na
    assert_na(run(
        "x = array.from(1, 2)\narray.set(x, 5, 9)\narray.get(x, 3)\n",
    ));
    assert_eq!(
        run("x = array.from(1, 2)\narray.set(x, -1, 9)\narray.get(x, 1)\n"),
        Value::Int(9)
    );
}

#[test]
fn array_get_oob_is_na() {
    assert_na(run("x = array.from(1, 2)\narray.get(x, 10)\n"));
    assert_na(run("x = array.from(1, 2)\narray.get(x, -3)\n"));
}

#[test]
fn array_sum_avg_min_max() {
    assert_eq!(
        run("array.sum(array.from(1, 2, 3, 4))\n"),
        Value::Float(10.0)
    );
    assert_eq!(
        run("array.avg(array.from(1, 2, 3, 4))\n"),
        Value::Float(2.5)
    );
    assert_eq!(run("array.min(array.from(3, 1, 2))\n"), Value::Float(1.0));
    assert_eq!(run("array.max(array.from(3, 1, 2))\n"), Value::Float(3.0));
    assert_eq!(run("array.sum(array.from(1, na, 3))\n"), Value::Float(4.0));
    assert_eq!(run("array.avg(array.from(1, na, 3))\n"), Value::Float(2.0));
    assert_na(run("array.min(array.from(na, na))\n"));
    assert_na(run("array.sum(array.new<int>())\n"));
    assert_na(run("array.avg(array.new<int>())\n"));
    assert_na(run("array.min(array.new<int>())\n"));
    assert_eq!(
        run("array.sum(array.from(true, true, false))\n"),
        Value::Float(2.0)
    );
}

#[test]
fn array_builtins_reject_non_arrays() {
    for src in [
        "array.size(5)\n",
        "array.get('abc', 0)\n",
        "array.push(true, 1)\n",
    ] {
        let err = run_err(src);
        assert!(err.message.contains("expects an array"), "{src:?}: {err}");
    }
}

#[test]
fn array_copy_is_shallow_and_independent() {
    assert_eq!(
        run("x = array.from(1, 2)\ny = array.copy(x)\narray.push(y, 3)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.from(1, 2)\ny = array.copy(x)\ny[0] := 99\nx[0]\n"),
        Value::Int(1)
    );
    // shallow: inner arrays are shared
    let src = "inner = array.from(1, 2)\nouter = array.from(inner)\ncopy = array.copy(outer)\narray.push(copy[0], 99)\narray.size(inner)\n";
    assert_eq!(run(src), Value::Int(3));
}

#[test]
fn array_copy_method_syntax() {
    assert_eq!(
        run("x = array.from(1, 2)\ny = x.copy()\narray.push(y, 3)\narray.size(x)\n"),
        Value::Int(2)
    );
}

// ─────────────────────────────────────────────── for … in

#[test]
fn for_in_iterates_in_order() {
    assert_eq!(
        run("total = 0\nfor v in array.from(1, 2, 3, 4)\n    total := total + v\ntotal\n"),
        Value::Int(10)
    );
}

#[test]
fn for_in_break_and_continue() {
    assert_eq!(
        run("n = 0\nfor v in array.from(1, 2, 3, 4, 5)\n    if v == 3\n        continue\n    if v == 5\n        break\n    n := n + v\nn\n"),
        Value::Int(7) // 1 + 2 + 4
    );
}

#[test]
fn for_in_nested_loops() {
    assert_eq!(
        run("n = 0\nfor a in array.from(1, 2)\n    for b in array.from(10, 20)\n        n := n + a + b\nn\n"),
        Value::Int(66) // (11+21) + (12+22)
    );
}

#[test]
fn for_in_snapshots_the_array() {
    // push during iteration must not extend the loop
    assert_eq!(
        run("x = array.from(1, 2, 3)\ncount = 0\nfor v in x\n    count := count + 1\n    array.push(x, 99)\ncount\n"),
        Value::Int(3)
    );
}

#[test]
fn for_in_over_na_iterates_zero_times() {
    assert_eq!(
        run("count = 0\nfor v in na\n    count := count + 1\ncount\n"),
        Value::Int(0)
    );
}

#[test]
fn for_in_over_non_array_errors_with_span() {
    let err = run_err("for v in 5\n    v\n");
    assert!(err.message.contains("for-in over int"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn for_in_loop_variable_scoped() {
    let err = run_err("for v in array.from(1)\n    x = v\nv\n");
    assert!(err.message.contains("v"), "{err}");
}

#[test]
fn for_in_tuple_destructure_target_errors() {
    let err = run_err("for [a, b] in array.from(1, 2)\n    a\n");
    assert!(err.message.contains("simple name"), "{err}");
}

#[test]
fn for_in_value_is_last_body_value() {
    assert_eq!(
        run("x = for v in array.from(10, 20, 30)\n    v\nx\n"),
        Value::Int(30)
    );
}

// ─────────────────────────────────────────────── qualifiers & collection annotations

#[test]
fn qualifier_annotations_are_accepted_noop() {
    assert_eq!(run("series int x = 1\nx\n"), Value::Int(1));
    assert_eq!(run("simple float y = 2.5\ny\n"), Value::Float(2.5));
    assert_eq!(
        run("const string s = 'hi'\ns\n"),
        Value::Str(std::rc::Rc::from("hi"))
    );
    assert_eq!(run("input bool b = true\nb\n"), Value::Bool(true));
}

#[test]
fn collection_annotations_are_accepted() {
    assert_eq!(
        run("array<int> xs = array.from(1, 2)\narray.size(xs)\n"),
        Value::Int(2)
    );
    assert_eq!(run("int[] xs = array.from(1)\nxs[0]\n"), Value::Int(1));
    assert_na(run("map<string, float> m = na\nm\n"));
    assert_na(run("matrix<float> m = na\nm\n"));
    assert_eq!(
        run("array<array<int>> xx = array.from(array.from(1))\narr = array.get(xx, 0)\narr[0]\n"),
        Value::Int(1)
    );
}

// ─────────────────────────────────────────────── UDT copy

#[test]
fn udt_copy_clones_instance() {
    let src = "type P\n    float x\np = P.new(1)\nq = p.copy()\nq.x := 99\np.x\n";
    assert_eq!(run(src), Value::Int(1));
}

#[test]
fn udt_copy_preserves_type() {
    let src = "type P\n    float x\np = P.new(7)\nq = p.copy()\nq.x\n";
    assert_eq!(run(src), Value::Int(7));
}

#[test]
fn nested_udt_copy_is_shallow() {
    let src = "type Inner\n    float v\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(5))\nc = o.copy()\nc.inner.v := 99\no.inner.v\n";
    assert_eq!(run(src), Value::Int(99)); // shared nested reference, like arrays
}

// ─────────────────────────────────────────────── display / parity

#[test]
fn array_in_string_context() {
    assert_eq!(
        run("'x=' + str.tostring(array.from(1, 2))\n"),
        Value::Str(std::rc::Rc::from("x=[1, 2]"))
    );
}

#[test]
fn array_na_propagates_through_arithmetic() {
    assert_na(run("x = array.from(1)\nx + 1\n"));
}

#[test]
fn subscript_write_cap_errors() {
    let err = run_err("x = array.from(1)\nx[100000] = 1\n");
    assert_eq!(err.message, "subscript index out of range (max 100000)");
    assert_eq!(err.span.map(|s| (s.line, s.column)), Some((2, 0)));
}

#[test]
fn array_set_cap_errors() {
    let err = run_err("x = array.from(1)\narray.set(x, 100000, 1)\n");
    assert_eq!(err.message, "array index out of range (max 100000)");
    assert_eq!(err.span.map(|s| (s.line, s.column)), Some((2, 0)));
}

// ──────────────────────── typed constructors (slice 7f)

#[test]
fn new_float_defaults_empty_and_fill() {
    assert_eq!(run("x = array.new_float()\narray.size(x)\n"), Value::Int(0));
    assert_eq!(
        run("x = array.new_float(3)\narray.size(x)\n"),
        Value::Int(3)
    );
    // default initial is na (SoT: all typed fills default to na)
    assert_na(run("x = array.new_float(2)\narray.get(x, 0)\n"));
    assert_na(run("x = array.new_float(2)\narray.get(x, 1)\n"));
    assert_eq!(
        run("x = array.new_float(3, 1.5)\narray.get(x, 2)\n"),
        Value::Float(1.5)
    );
    // int initial coerces to float
    assert_eq!(
        run("x = array.new_float(2, 7)\narray.get(x, 0)\n"),
        Value::Float(7.0)
    );
}

#[test]
fn new_int_defaults_empty_and_fill() {
    assert_eq!(run("x = array.new_int()\narray.size(x)\n"), Value::Int(0));
    assert_eq!(run("x = array.new_int(3)\narray.size(x)\n"), Value::Int(3));
    // default initial is na (SoT: all typed fills default to na)
    assert_na(run("x = array.new_int(3)\narray.get(x, 0)\n"));
    assert_eq!(
        run("x = array.new_int(2, 7)\narray.get(x, 1)\n"),
        Value::Int(7)
    );
    // integral float truncates for int initial
    assert_eq!(
        run("x = array.new_int(1, 7.9)\narray.get(x, 0)\n"),
        Value::Int(7)
    );
}

#[test]
fn new_bool_defaults_empty_and_fill() {
    assert_eq!(run("x = array.new_bool()\narray.size(x)\n"), Value::Int(0));
    assert_eq!(run("x = array.new_bool(3)\narray.size(x)\n"), Value::Int(3));
    // default initial is na (SoT: all typed fills default to na)
    assert_na(run("x = array.new_bool(3)\narray.get(x, 0)\n"));
    assert_eq!(
        run("x = array.new_bool(2, true)\narray.get(x, 1)\n"),
        Value::Bool(true)
    );
}

#[test]
fn new_string_defaults_empty_and_fill() {
    assert_eq!(
        run("x = array.new_string()\narray.size(x)\n"),
        Value::Int(0)
    );
    assert_eq!(
        run("x = array.new_string(3)\narray.size(x)\n"),
        Value::Int(3)
    );
    // default initial is na (SoT: all typed fills default to na)
    assert_na(run("x = array.new_string(2)\narray.get(x, 0)\n"));
    assert_eq!(
        run("x = array.new_string(2, \"abc\")\narray.get(x, 1)\n"),
        Value::Str(std::rc::Rc::from("abc".to_string()))
    );
}

#[test]
fn new_color_defaults_empty_and_fill() {
    assert_eq!(run("x = array.new_color()\narray.size(x)\n"), Value::Int(0));
    assert_eq!(
        run("x = array.new_color(3)\narray.size(x)\n"),
        Value::Int(3)
    );
    // default initial is na (SoT: all typed fills default to na)
    assert_na(run("x = array.new_color(3)\narray.get(x, 0)\n"));
    assert_eq!(
        run("x = array.new_color(1, color.red)\narray.get(x, 0)\n"),
        Value::Color(std::rc::Rc::from("#f23645".to_string()))
    );
}

#[test]
fn typed_constructors_na_initial_is_na() {
    for src in [
        "x = array.new_float(2, na)\narray.get(x, 0)\n",
        "x = array.new_int(2, na)\narray.get(x, 0)\n",
        "x = array.new_bool(2, na)\narray.get(x, 0)\n",
        "x = array.new_string(2, na)\narray.get(x, 0)\n",
        "x = array.new_color(2, na)\narray.get(x, 0)\n",
    ] {
        assert_na(run(src));
    }
}

#[test]
fn typed_constructors_fractional_size_truncates() {
    assert_eq!(
        run("x = array.new_float(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.new_int(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.new_bool(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.new_string(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
    assert_eq!(
        run("x = array.new_color(2.9)\narray.size(x)\n"),
        Value::Int(2)
    );
    // integral float size is fine
    assert_eq!(
        run("x = array.new_float(2.0)\narray.size(x)\n"),
        Value::Int(2)
    );
}

#[test]
fn typed_constructors_negative_size_errors() {
    for name in [
        "new_float",
        "new_int",
        "new_bool",
        "new_string",
        "new_color",
    ] {
        let err = run_err(&format!("array.{name}(-1)\n"));
        assert!(
            err.message.contains("size must not be negative"),
            "{name}: {err}"
        );
        assert!(err.span.is_some());
    }
}

#[test]
fn typed_constructors_wrong_initial_type_errors() {
    // float rejects strings
    let err = run_err("array.new_float(1, \"x\")\n");
    assert!(err.message.contains("initial"), "{err}");
    // int rejects strings
    let err = run_err("array.new_int(1, \"1\")\n");
    assert!(err.message.contains("initial"), "{err}");
    // string rejects numbers
    let err = run_err("array.new_string(1, 7)\n");
    assert!(err.message.contains("initial"), "{err}");
    // bool rejects int
    let err = run_err("array.new_bool(1, 1)\n");
    assert!(err.message.contains("initial"), "{err}");
    // color rejects strings
    let err = run_err("array.new_color(1, \"red\")\n");
    assert!(err.message.contains("initial"), "{err}");
    // float rejects array initial
    let err = run_err("array.new_float(1, array.from(1))\n");
    assert!(err.message.contains("initial"), "{err}");
}

#[test]
fn typed_constructors_bool_to_number_rules() {
    // bool → int / float initial is allowed (numeric context, as int_arg)
    assert_eq!(
        run("x = array.new_int(1, true)\narray.get(x, 0)\n"),
        Value::Int(1)
    );
    assert_eq!(
        run("x = array.new_float(1, true)\narray.get(x, 0)\n"),
        Value::Float(1.0)
    );
    // int → bool is not
    let err = run_err("array.new_bool(1, 1)\n");
    assert!(err.message.contains("initial"), "{err}");
}

#[test]
fn typed_constructors_na_size_yields_empty_array() {
    // SoT (PYNE `_builtin_array_new_empty`): a non-int size (here: na)
    // returns `[]`; `initial` is ignored.
    for name in [
        "new_float",
        "new_int",
        "new_bool",
        "new_string",
        "new_color",
    ] {
        assert_eq!(
            run(&format!("x = array.{name}(na)\narray.size(x)\n")),
            Value::Int(0),
            "{name}"
        );
        // `initial` is ignored (not validated) when the size is na,
        // even if it has the wrong type for the element kind.
        assert_eq!(
            run(&format!(
                "x = array.{name}(na, \"not the right type\")\narray.size(x)\n"
            )),
            Value::Int(0),
            "{name} na-size with initial"
        );
        // …and likewise when the size is 0
        assert_eq!(
            run(&format!(
                "x = array.{name}(0, \"not the right type\")\narray.size(x)\n"
            )),
            Value::Int(0),
            "{name} zero size with initial"
        );
    }
    // untyped constructor follows the same rule
    assert_eq!(
        run("x = array.new<int>(na)\narray.size(x)\n"),
        Value::Int(0)
    );
    assert_eq!(
        run("x = array.new<int>(na, 5)\narray.size(x)\n"),
        Value::Int(0)
    );
    // CamelCase aliases share the path
    assert_eq!(
        run("x = array.newfloat(na)\narray.size(x)\n"),
        Value::Int(0)
    );
}

#[test]
fn na_size_001_style_snippet() {
    // The 001 corpus failure mode (MathComplexEvaluate.pinescript):
    // `=> array.new_float(na)` as the default arm of a switch.
    let src = "f(op) =>\n    switch op\n        \"+\" => array.new_float(2, 1.0)\n        => array.new_float(na)\nr = f(\"%\")\narray.size(r)\n";
    assert_eq!(run(src), Value::Int(0));
}

#[test]
fn typed_constructors_camelcase_aliases() {
    assert_eq!(
        run("x = array.newfloat(2, 1.5)\narray.get(x, 0)\n"),
        Value::Float(1.5)
    );
    assert_eq!(
        run("x = array.newint(2, 7)\narray.get(x, 0)\n"),
        Value::Int(7)
    );
    assert_eq!(
        run("x = array.newbool(2, true)\narray.get(x, 0)\n"),
        Value::Bool(true)
    );
    assert_eq!(
        run("x = array.newstring(2, \"a\")\narray.get(x, 0)\n"),
        Value::Str(std::rc::Rc::from("a".to_string()))
    );
    assert_eq!(
        run("x = array.newcolor(1, color.red)\narray.get(x, 0)\n"),
        Value::Color(std::rc::Rc::from("#f23645".to_string()))
    );
}

#[test]
fn unknown_array_new_members_still_error() {
    for src in [
        "array.new_foo()\n",
        "array.new_double()\n",
        "array.new_label()\n",
        "array.new_table()\n",
    ] {
        let err = run_err(src);
        assert!(err.message.contains("unknown member"), "{src}: {err}");
    }
}

#[test]
fn typed_constructor_set_get_roundtrip() {
    let src = "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.set(x, 4, 2.5)\narray.get(x, 0)\n";
    assert_eq!(run(src), Value::Float(1.5));
    let src2 = "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.set(x, 4, 2.5)\narray.get(x, 4)\n";
    assert_eq!(run(src2), Value::Float(2.5));
    // untouched middle element keeps the initial fill
    let src3 = "x = array.new_float(5, 0.0)\narray.set(x, 0, 1.5)\narray.get(x, 2)\n";
    assert_eq!(run(src3), Value::Float(0.0));
}
