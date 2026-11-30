// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 25a: user-defined `method` declarations on built-in receiver types
//! (string/int/float/bool/color/array), dispatched on the receiver's type.
//!
//! Rules under test (see `src/eval/methods.rs` for the authoritative spec):
//! - typed `self` wins over untyped `self`; exact match beats int→float
//!   widening (2) which beats untyped (1); last declaration wins ties;
//! - a method declared only on a *different* built-in type is a hard error
//!   naming the receiver type (span attached); UDT receivers keep the
//!   historic fall-through (field lookup, then `no field or method`);
//! - a name with no declared method anywhere is a soft `na` on scalar
//!   receivers (PYNE behavior — this is what lets `op.add(l, r)` inside a
//!   library whose `op` is a string parameter evaluate instead of raising);
//! - `array.<attr>` builtins (`copy`) win over user methods; a user `copy`
//!   method on an array is shadowed by the builtin;
//! - calling `na` is `na`, never an error.
//!
//! Every case runs through both the interpreter and the IR VM.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn both(src: &str) -> (Result<Value, EvalError>, Result<Value, EvalError>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    (eval_script(&script), pyne::ir::eval_script_ir(&script))
}

fn assert_val(src: &str, expected: Value) {
    let (i, ir) = both(src);
    let i = i.unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let ir = ir.unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    if matches!(expected, Value::Na) {
        // Na never equals anything, not even itself — compare by shape.
        assert!(
            matches!(i, Value::Na),
            "interp {src:?}: expected na, got {i:?}"
        );
        assert!(
            matches!(ir, Value::Na),
            "ir {src:?}: expected na, got {ir:?}"
        );
        return;
    }
    assert_eq!(i, expected, "interp {src:?}");
    assert_eq!(ir, expected, "ir {src:?}");
}

fn assert_err(src: &str, needle: &str) {
    let (i, ir) = both(src);
    for (name, res) in [("interp", i), ("ir", ir)] {
        let err = match res {
            Ok(v) => panic!("{name} {src:?}: expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(
            err.message.contains(needle),
            "{name} {src:?}: expected {needle:?} in {err:?}"
        );
        assert!(
            err.span.is_some(),
            "{name} {src:?}: error must carry a span"
        );
    }
}

fn assert_na(src: &str) {
    assert_val(src, Value::Na);
}

// ─────────────────────────── typed receivers

#[test]
fn string_typed_method_dispatches() {
    assert_val(
        "method shout(string self) => self + \"!\"\ns = \"abc\"\ns.shout()",
        Value::Str(std::rc::Rc::from("abc!".to_string())),
    );
}

#[test]
fn int_typed_method_dispatches() {
    assert_val(
        "method twice(int self) => self * 2\nx = 21\nx.twice()",
        Value::Int(42),
    );
}

#[test]
fn float_typed_method_dispatches() {
    assert_val(
        "method half(float self) => self / 2\nx = 5.0\nx.half()",
        Value::Float(2.5),
    );
}

#[test]
fn bool_typed_method_dispatches() {
    assert_val(
        "method flip(bool self) => not self\nb = true\nb.flip()",
        Value::Bool(false),
    );
}

#[test]
fn color_typed_method_dispatches() {
    assert_val(
        "method tag(color self) => 7\nc = #ff0000\nc.tag()",
        Value::Int(7),
    );
}

#[test]
fn array_typed_method_dispatches_specialize() {
    assert_val(
        "method twenty(array<float> self) => array.size(self) * 10\na = array.new<float>()\narray.push(a, 1.0)\narray.push(a, 2.0)\na.twenty()",
        Value::Int(20),
    );
}

#[test]
fn array_typed_method_dispatches_subscript_annotation() {
    // `float[]` parses as Subscript(Name(float)) and binds as array.
    assert_val(
        "method first(float[] self) => array.get(self, 0)\na = array.new<float>()\narray.push(a, 9.0)\na.first()",
        Value::Float(9.0),
    );
}

// ─────────────────────────── precedence

#[test]
fn typed_beats_untyped_string() {
    assert_val(
        "method pick(self) => \"untyped\"\nmethod pick(string self) => \"typed\"\ns = \"x\"\ns.pick()",
        Value::Str(std::rc::Rc::from("typed".to_string())),
    );
}

#[test]
fn widened_float_beats_untyped_for_int_receiver() {
    assert_val(
        "method pick(self) => \"untyped\"\nmethod pick(float self) => \"widened\"\nx = 4\nx.pick()",
        Value::Str(std::rc::Rc::from("widened".to_string())),
    );
}

#[test]
fn exact_int_beats_widened_float_for_int_receiver() {
    assert_val(
        "method pick(int self) => \"int\"\nmethod pick(float self) => \"float\"\nx = 4\nx.pick()",
        Value::Str(std::rc::Rc::from("int".to_string())),
    );
}

#[test]
fn float_receiver_uses_float_method_not_int() {
    assert_val(
        "method pick(int self) => \"int\"\nmethod pick(float self) => \"float\"\nx = 4.5\nx.pick()",
        Value::Str(std::rc::Rc::from("float".to_string())),
    );
}

#[test]
fn int_receiver_widens_to_float_only_typed_method() {
    assert_val(
        "method halve(float self) => self / 2\nx = 7\nx.halve()",
        Value::Float(3.5),
    );
}

#[test]
fn float_receiver_does_not_narrow_to_int_method() {
    assert_err(
        "method bump(int self) => self + 1\nx = 2.5\nx.bump()",
        "no applicable method `bump` for `float` receiver",
    );
}

#[test]
fn color_receiver_prefers_color_method_over_string_method() {
    assert_val(
        "method cls(string self) => \"str\"\nmethod cls(color self) => \"color\"\nc = #ff0000\nc.cls()",
        Value::Str(std::rc::Rc::from("color".to_string())),
    );
}

#[test]
fn color_receiver_falls_back_to_string_method() {
    assert_val(
        "method cls(string self) => \"str\"\nc = #ff0000\nc.cls()",
        Value::Str(std::rc::Rc::from("str".to_string())),
    );
}

#[test]
fn bool_receiver_does_not_widen_to_int() {
    assert_err(
        "method bump(int self) => self + 1\nb = true\nb.bump()",
        "no applicable method `bump` for `bool` receiver",
    );
}

// ─────────────────────────── untyped self

#[test]
fn untyped_self_callable_on_string() {
    assert_val(
        "method tag(self) => \"tagged\"\ns = \"x\"\ns.tag()",
        Value::Str(std::rc::Rc::from("tagged".to_string())),
    );
}

#[test]
fn untyped_self_callable_on_int() {
    assert_val(
        "method tag(self) => \"tagged\"\nx = 1\nx.tag()",
        Value::Str(std::rc::Rc::from("tagged".to_string())),
    );
}

#[test]
fn untyped_self_callable_on_bool() {
    assert_val(
        "method tag(self) => \"tagged\"\nb = false\nb.tag()",
        Value::Str(std::rc::Rc::from("tagged".to_string())),
    );
}

#[test]
fn untyped_self_callable_on_array() {
    assert_val(
        "method len2(self) => 2\na = array.new<float>()\na.len2()",
        Value::Int(2),
    );
}

#[test]
fn untyped_self_with_args() {
    assert_val(
        "method add3(self, a, b) => a + b\ns = \"q\"\ns.add3(1, 2)",
        Value::Int(3),
    );
}

// ─────────────────────────── wrong built-in type: hard error

#[test]
fn int_receiver_string_method_errors_with_span() {
    assert_err(
        "method shout(string self) => self\nx = 5\nx.shout()",
        "no applicable method `shout` for `int` receiver",
    );
}

#[test]
fn string_receiver_int_method_errors() {
    assert_err(
        "method bump(int self) => self + 1\ns = \"x\"\ns.bump()",
        "no applicable method `bump` for `string` receiver",
    );
}

#[test]
fn array_receiver_int_method_errors() {
    assert_err(
        "method bump(int self) => self + 1\na = array.new<float>()\na.bump()",
        "no applicable method `bump` for `array` receiver",
    );
}

#[test]
fn string_receiver_array_method_errors() {
    assert_err(
        "method load(array self) => 1\ns = \"x\"\ns.load()",
        "no applicable method `load` for `string` receiver",
    );
}

#[test]
fn color_receiver_int_method_errors() {
    assert_err(
        "method bump(int self) => self + 1\nc = #ff0000\nc.bump()",
        "no applicable method `bump` for `color` receiver",
    );
}

// ───────────────── unknown names: soft `na` (PYNE; the 001 shape)

#[test]
fn totally_unknown_member_call_is_na() {
    assert_na("s = \"hello\"\ns.bogus(1, 2)");
}

#[test]
fn totally_unknown_bare_member_is_na() {
    assert_na("s = \"hello\"\ns.bogus");
}

#[test]
fn unknown_name_with_unrelated_method_declared_is_still_na() {
    assert_na("method bump(int self) => self + 1\ns = \"hello\"\ns.other()");
}

#[test]
fn unknown_member_on_array_still_errors() {
    assert_err(
        "a = array.new<float>()\na.bogus()",
        "no method or property `bogus` on array",
    );
}

#[test]
fn na_receiver_member_call_is_na() {
    assert_na("x = na\nx.whatever()");
}

#[test]
fn na_receiver_with_declared_typed_method_is_na() {
    // `na` carries no type to mismatch — soft `na`, never a hard error.
    assert_na("method shout(string self) => self\nx = na\nx.shout()");
}

// ───────────────── 001 shape: string param shadowing a library alias

#[test]
fn snippet_001_op_add_without_method_is_na() {
    // The StringEvaluation library shape: `op` is a *string parameter*
    // shadowing the import alias; `add` is a plain library export, never a
    // method — so `op.add(l, r)` resolves to `na` and the script runs on.
    let src = "eval2(string op, float l, float r) =>\n    switch op\n        \"+\" => op.add(l, r)\n        => 0.0\nresult = eval2(\"+\", 40.0, 2.0)\nresult";
    assert_na(src);
}

#[test]
fn snippet_001_op_add_with_method_dispatches() {
    let src = "method add(string self, float l, float r) => l + r\neval2(string op, float l, float r) =>\n    switch op\n        \"+\" => op.add(l, r)\n        => 0.0\nresult = eval2(\"+\", 40.0, 2.0)\nresult";
    assert_val(src, Value::Float(42.0));
}

// ───────────────── builtin array methods win over user methods

#[test]
fn array_copy_builtin_beats_user_method() {
    let src = "method copy(array self) => 42\na = array.new<float>()\narray.push(a, 1.5)\na.copy()";
    assert_val(
        src,
        Value::Array(std::rc::Rc::new(std::cell::RefCell::new(vec![
            Value::Float(1.5),
        ]))),
    );
}

#[test]
fn user_array_method_alongside_builtin_copy() {
    assert_val(
        "method dbl(array self) => array.size(self) * 2\na = array.new<float>()\narray.push(a, 1.0)\na.dbl()",
        Value::Int(2),
    );
}

// ───────────────── call mechanics

#[test]
fn named_args_on_scalar_method() {
    assert_val(
        "method add(string self, float a, float b) => a + b\ns = \"+\"\ns.add(b=2.0, a=1.0)",
        Value::Float(3.0),
    );
}

#[test]
fn mixed_positional_and_named_args() {
    assert_val(
        "method add(string self, float a, float b) => a + b\ns = \"+\"\ns.add(1.5, b=2.5)",
        Value::Float(4.0),
    );
}

#[test]
fn unbound_scalar_method_value_is_callable() {
    assert_val(
        "method shout(string self) => self + \"!\"\nf = \"dyn\".shout\nf()",
        Value::Str(std::rc::Rc::from("dyn!".to_string())),
    );
}

#[test]
fn method_mutates_through_receiver_value_copy_semantics() {
    // Receiver value semantics: a string receiver is copied by value, so a
    // method cannot mutate the binding — only UDTs share state.
    assert_val(
        "method grow(string self) => self + \"x\"\ns = \"a\"\ns.grow()\ns",
        Value::Str(std::rc::Rc::from("a".to_string())),
    );
}

// ───────────────── tracked scalar bindings are series receivers

#[test]
fn tracked_int_binding_method_dispatches_and_unwraps() {
    // `x = 4` is a tracked scalar (a one-bar series inside `eval_bars`), so
    // this exercises the Series receiver path with a scalar-typed `self`
    // (PYNE unwraps to the current slot).
    assert_val(
        "method twice(int self) => self * 2\nx = 4\nx.twice()",
        Value::Int(8),
    );
}

#[test]
fn tracked_float_binding_method_dispatches_and_unwraps() {
    assert_val(
        "method half(float self) => self / 2\nx = 9.0\nx.half()",
        Value::Float(4.5),
    );
}

#[test]
fn tracked_bool_binding_method_dispatches_and_unwraps() {
    assert_val(
        "method flip(bool self) => not self\nb = true\nb.flip()",
        Value::Bool(false),
    );
}

#[test]
fn tracked_binding_untyped_self_receives_series() {
    // Untyped `self` keeps the series, so history indexing works inside the
    // callee (scalar-typed `self` would receive the bare value instead).
    assert_val(
        "method first(self) => self[0]\nx = 7\nx.first()",
        Value::Int(7),
    );
}

#[test]
fn tracked_binding_int_method_beats_float() {
    assert_val(
        "method pick(int self) => \"int\"\nmethod pick(float self) => \"float\"\nx = 4\nx.pick()",
        Value::Str(std::rc::Rc::from("int".to_string())),
    );
}

#[test]
fn tracked_binding_unknown_member_is_na() {
    assert_na("x = 4\nx.bogus()");
}
