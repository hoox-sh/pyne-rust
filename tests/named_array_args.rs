// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 20a: named arguments for the `array.*` builtin family.
//!
//! The parameter tables mirror PYNE's `_KWARG_ORDER` (arrays.py) with the
//! reference parameter names for the handlers not listed there. Named args
//! map onto positional slots; unknown/duplicate names and positional/named
//! collisions are hard errors with a span; positional behavior is unchanged.
//! Every case runs through BOTH engines (interpreter and IR) to pin parity.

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

/// Both engines must agree on the value.
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    assert_eq!(a, b, "engine divergence for {src:?}");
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

/// Both engines must reject with an error whose message contains `needle`;
/// spans must be present.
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

fn int_at(v: &Value, idx: i64) -> Value {
    match v {
        Value::Array(a) => a.borrow()[idx as usize].clone(),
        other => panic!("expected array, got {other:?}"),
    }
}

// ─────────────────────── named calls, every covered function

#[test]
fn new_named_size_and_initial() {
    let v = check("array.new<int>(size=3, initial_value=7)\n");
    for i in 0..3 {
        assert_eq!(int_at(&v, i), Value::Int(7), "slot {i}");
    }
}

#[test]
fn new_typed_named_initial() {
    // All typed constructors accept size=/initial_value=.
    assert_eq!(
        check("array.new_float(size=2, initial_value=1.5)\n"),
        Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
            Value::Float(1.5),
            Value::Float(1.5)
        ])))
    );
    let v = check("array.new_bool(size=2, initial_value=true)\n");
    assert_eq!(int_at(&v, 0), Value::Bool(true));
    assert_eq!(int_at(&v, 1), Value::Bool(true));
}

#[test]
fn size_get_set_named() {
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.size(id=a)\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.get(id=a, index=2)\n"),
        Value::Int(3)
    );
    assert_eq!(check("a = array.from(1, 2, 3)\narray.set(id=a, index=0, value=9)\narray.get(id=a, index=0)\n"), Value::Int(9));
}

#[test]
fn push_pop_named() {
    assert_eq!(
        check("a = array.from(1)\narray.push(id=a, value=2)\narray.get(id=a, index=1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        check("a = array.from(1, 2)\narray.pop(id=a)\n"),
        Value::Int(2)
    );
    assert_eq!(
        check("a = array.from(1)\narray.pop(id=a)\narray.size(id=a)\n"),
        Value::Int(0)
    );
}

#[test]
fn shift_unshift_insert_remove_named() {
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.shift(id=a)\n"),
        Value::Int(1)
    );
    assert_eq!(
        check("a = array.from(2, 3)\narray.unshift(id=a, value=1)\narray.get(id=a, index=0)\n"),
        Value::Int(1)
    );
    assert_eq!(
        check("a = array.from(1, 3)\narray.insert(id=a, index=1, value=2)\narray.get(id=a, index=1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.remove(id=a, index=1)\narray.get(id=a, index=1)\n"),
        Value::Int(3)
    );
}

#[test]
fn clear_copy_join_named() {
    assert_eq!(
        check("a = array.from(1, 2)\narray.clear(id=a)\narray.size(id=a)\n"),
        Value::Int(0)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\nb = array.copy(id=a)\narray.get(id=b, index=2)\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("a = array.from(\"x\", \"y\")\narray.join(id=a, separator=\"-\")\n"),
        Value::Str(std::rc::Rc::from("x-y".to_string()))
    );
    assert_eq!(
        check("a = array.from(\"x\", \"y\")\narray.join(id=a)\n"),
        Value::Str(std::rc::Rc::from("xy".to_string()))
    );
}

#[test]
fn numeric_reducers_named() {
    assert_eq!(
        check("a = array.from(1, 2, 3, 4)\narray.sum(id=a)\n"),
        Value::Float(10.0)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3, 4)\narray.avg(id=a)\n"),
        Value::Float(2.5)
    );
    assert_eq!(
        check("a = array.from(3, 1, 2)\narray.min(id=a)\n"),
        Value::Float(1.0)
    );
    assert_eq!(
        check("a = array.from(3, 1, 2)\narray.max(id=a)\n"),
        Value::Float(3.0)
    );
}

// ─────────────────────── order independence and mixed calls

#[test]
fn named_args_in_any_written_order() {
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.get(index=2, id=a)\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.set(value=7, index=0, id=a)\narray.get(id=a, index=0)\n"),
        Value::Int(7)
    );
    assert_eq!(
        check("a = array.from(\"x\", \"y\")\narray.join(separator=\"|\", id=a)\n"),
        Value::Str(std::rc::Rc::from("x|y".to_string()))
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.insert(value=9, id=a, index=0)\narray.get(id=a, index=0)\n"),
        Value::Int(9)
    );
}

#[test]
fn mixed_positional_and_named() {
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.get(a, index=2)\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.set(a, 0, value=9)\narray.get(a, index=0)\n"),
        Value::Int(9)
    );
    assert_eq!(
        check("a = array.from(1, 2)\narray.push(a, value=3)\narray.size(id=a)\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("a = array.from(\"a\", \"b\")\narray.join(a, separator=\":\")\n"),
        Value::Str(std::rc::Rc::from("a:b".to_string()))
    );
    assert_eq!(
        check("a = array.from(1, 3)\narray.insert(a, 1, value=2)\narray.get(a, index=1)\n"),
        Value::Int(2)
    );
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.remove(a, index=0)\narray.get(a, index=0)\n"),
        Value::Int(2)
    );
    assert_eq!(
        check("a = array.from(1, 2)\narray.unshift(a, value=0)\narray.get(a, index=0)\n"),
        Value::Int(0)
    );
}

#[test]
fn leading_optional_slot_padded_for_named_tail() {
    // `array.new(initial_value=…)` without `size`: the leading `size` slot is
    // padded with na; the callee applies the na-size rule and returns an
    // empty array (the positional `array.new<int>(na, 5)` behaves the same).
    let v = check("array.new<int>(initial_value=5)\narray.size(array.new<int>(initial_value=5))\n");
    assert_eq!(v, Value::Int(0));
    let v = check("x = array.new<int>(initial_value=5)\nx\n");
    assert_eq!(
        v,
        Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![])))
    );
}

#[test]
fn named_na_size_yields_empty_array() {
    // `size=na` behaves exactly like positional `na`: empty array,
    // `initial_value` ignored.
    for name in [
        "array.new_float",
        "array.new_int",
        "array.new_bool",
        "array.new_string",
        "array.new_color",
    ] {
        let v = check(&format!("{name}(size=na)\n"));
        assert_eq!(
            v,
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![]))),
            "{name}"
        );
        let v = check(&format!("{name}(size=na, initial_value=1)\n"));
        assert_eq!(
            v,
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![]))),
            "{name} with initial_value"
        );
    }
    let v = check("array.new(size=na)\n");
    assert_eq!(
        v,
        Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![])))
    );
}

// ─────────────────────── duplicates and collisions

#[test]
fn duplicate_named_args_error() {
    check_err(
        "a = array.from(1)\narray.get(id=a, id=a, index=0)\n",
        "already supplied",
    );
    check_err(
        "a = array.from(1, 2)\narray.get(a, index=0, index=1)\n",
        "already supplied",
    );
}

#[test]
fn positional_named_collision_errors() {
    check_err(
        "a = array.from(1, 2)\narray.get(a, 0, index=1)\n",
        "already supplied positionally",
    );
    check_err(
        "a = array.from(1, 2, 3)\narray.set(a, 0, 7, value=8)\n",
        "already supplied positionally",
    );
}

// ─────────────────────── unknown names

#[test]
fn unknown_named_arg_errors() {
    check_err(
        "a = array.from(1)\narray.get(id=a, index=0, ind=0)\n",
        "unknown named argument `ind`",
    );
    check_err(
        "a = array.from(1)\narray.size(id=a, ids=a)\n",
        "unknown named argument `ids`",
    );
    check_err(
        "a = array.from(1)\narray.join(id=a, separtor=\"-\")\n",
        "unknown named argument `separtor`",
    );
}

#[test]
fn unknown_named_arg_error_lists_allowed_and_spans() {
    let err = run_err("a = array.from(1)\narray.get(id=a, index=0, indx=1)\n");
    assert!(
        err.message.contains("allowed: id, index"),
        "{}",
        err.message
    );
    assert!(err.span.is_some());
}

#[test]
fn array_from_rejects_named_args() {
    check_err("array.from(first = 1)\n", "does not accept named arguments");
}

#[test]
fn non_array_builtins_still_reject_named_args() {
    check_err("math.abs(x=-1)\n", "does not accept named arguments");
}

#[test]
fn array_min_max_reject_nth_for_now() {
    // `nth` exists in the SoT but this engine does not implement
    // nth-order statistics yet; passing it is an unknown-arg error, not a
    // silent no-op.
    check_err(
        "a = array.from(1, 2)\narray.min(id=a, nth=1)\n",
        "unknown named argument `nth`",
    );
}

// ─────────────────────── missing required / excess positional

#[test]
fn missing_required_named_errors() {
    check_err(
        "a = array.from(1)\narray.get(id=a)\n",
        "missing required argument `index`",
    );
    check_err("array.get(index=0)\n", "missing required argument `id`");
    check_err(
        "a = array.from(1)\narray.set(a, index=0)\n",
        "missing required argument `value`",
    );
    check_err("array.push(value=1)\n", "missing required argument `id`");
    check_err(
        "a = array.from(1)\narray.insert(id=a, value=1)\n",
        "missing required argument `index`",
    );
}

#[test]
fn too_many_positional_still_errors() {
    // Positional-only calls keep the historical error verbatim.
    check_err("array.get(array.from(1), 0, 1)\n", "argument(s)");
    // Named-bearing calls route through the mapper's arity check.
    check_err(
        "array.get(array.from(1), 0, 1, index=2)\n",
        "at most 2 arguments",
    );
}

// ─────────────────────── wrong types (runtime coercers keep their spans)

#[test]
fn wrong_type_id_errors() {
    check_err("array.get(id=1, index=0)\n", "expects an array");
    check_err("array.size(id=2.5)\n", "expects an array");
    check_err("array.push(id=\"x\", value=1)\n", "expects an array");
}

#[test]
fn wrong_type_index_errors() {
    check_err(
        "a = array.from(1, 2)\narray.get(id=a, index=\"x\")\n",
        "index must be a number",
    );
    check_err(
        "a = array.from(1, 2)\narray.insert(id=a, index=\"x\", value=9)\n",
        "index must be a number",
    );
    check_err(
        "a = array.from(1, 2)\narray.remove(id=a, index=\"x\")\n",
        "index must be a number",
    );
}

#[test]
fn wrong_type_initial_value_errors() {
    check_err("array.new_int(size=1, initial_value=\"x\")\n", "initial");
    check_err("array.new_bool(size=1, initial_value=1)\n", "initial");
}

#[test]
fn fractional_size_truncates_like_positional() {
    assert_eq!(
        check("array.new<int>(size=2.9)\narray.size(array.new<int>(size=2.9))\n"),
        Value::Int(2)
    );
}

// ─────────────────────── 001/009-style snippets

/// 001 (MathComplexEvaluate): indexed access into arrays via named args,
/// the exact shape of its `array.get(id=_tokens, index=_i)` reads.
#[test]
fn snippet_001_named_get_in_loop() {
    let src = "tokens = array.from(10, 20, 30)\n\
               acc = array.new<int>()\n\
               for i = 0 to array.size(id=tokens) - 1\n\
               \x20   array.push(id=acc, value=array.get(id=tokens, index=i))\n\
               array.get(id=acc, index=2)\n";
    assert_eq!(check(src), Value::Int(30));
}

/// 009 (ArrayStatistics): `array.size(id=sample)` guarding a reduction, the
/// exact shape of its `pearsonr`.
#[test]
fn snippet_009_named_size_guard() {
    let src = "a = array.from(1.0, 2.0, 3.0, 4.0)\n\
               b = array.from(4.0, 3.0, 2.0, 1.0)\n\
               int sa = array.size(id=a)\n\
               int sb = array.size(id=b)\n\
               if sa > 0 and sb > 0\n\
               \x20   array.sum(id=a) + array.sum(id=b)\n";
    assert_eq!(check(src), Value::Float(10.0 + 10.0));
}

// ─────────────────────── named + positional parity on existing behavior

#[test]
fn positional_behavior_unchanged() {
    // Spot-check the pre-existing positional surface through both engines.
    assert_eq!(
        check("a = array.from(1, 2, 3)\narray.get(a, 2)\n"),
        Value::Int(3)
    );
    let v = check("array.new<float>(2, 9.5)\n");
    assert_eq!(int_at(&v, 0), Value::Float(9.5));
    check_err("array.new<int>(1, 2, 3)\n", "at most 2 arguments");
}
