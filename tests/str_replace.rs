// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 21a: `str.replace_all` (new) and `str.replace` (SoT alignment),
//! matching pynescript `builtins/strings.py` (`_builtin_str_replace_all` /
//! `_builtin_str_replace` / `_replace_nth` / `_coerce_str_arg`):
//!
//! - `na` propagates only when *all three* of source/target/replacement are
//!   `na`; otherwise `na` coerces to `""` (never an error);
//! - non-string arguments coerce via Python `str()` semantics (bool →
//!   `True`/`False`, int/float → their decimal form);
//! - empty `target` inserts at every boundary (`str.replace_all`, Python
//!   semantics) or at `occurrence` (`str.replace`, 0-based, `0..=len`;
//!   `occurrence > len` or `< 0` leaves the source unchanged);
//! - named arguments bind through the shared mapper (`source`, `target`,
//!   `replacement`, `occurrence`), PYNE `_KWARG_ORDER`.
//!
//! Every `check`/`check_err` runs BOTH engines (interpreter and IR) and
//! asserts agreement; errors must carry a span.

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

/// Both engines must agree on the value. `na != na` under `Value::eq`, so
/// compare kind-wise for the na case.
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    match (&a, &b) {
        (Value::Na, Value::Na) => {}
        _ => assert_eq!(a, b, "engine divergence for {src:?}"),
    }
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

fn assert_str(v: Value, expected: &str) {
    assert_eq!(v, Value::Str(std::rc::Rc::from(expected.to_string())));
}

fn assert_na(v: Value) {
    assert!(matches!(v, Value::Na), "expected na, got {v:?}");
}

// ───────────────────── str.replace_all: happy path

#[test]
fn replace_all_basic() {
    assert_str(check("str.replace_all('aaa', 'a', 'x')\n"), "xxx");
    assert_str(check("str.replace_all('a-b-c', '-', ' + ')\n"), "a + b + c");
}

#[test]
fn replace_all_no_match_returns_source() {
    assert_str(check("str.replace_all('abc', 'zzz', 'x')\n"), "abc");
}

#[test]
fn replace_all_overlapping_target_matches_non_overlapping() {
    // Python/Rust replace: left-to-right, non-overlapping.
    assert_str(check("str.replace_all('aaaa', 'aa', 'b')\n"), "bb");
    assert_str(check("str.replace_all('aaaa', 'aaa', 'b')\n"), "ba");
}

#[test]
fn replace_all_replacement_may_contain_target() {
    // Replacement is never re-scanned.
    assert_str(check("str.replace_all('aa', 'a', 'aa')\n"), "aaaa");
}

#[test]
fn replace_all_empty_target_inserts_at_every_boundary() {
    assert_str(check("str.replace_all('abc', '', '-')\n"), "-a-b-c-");
    assert_str(check("str.replace_all('a', '', 'xy')\n"), "xyaxy");
    assert_str(check("str.replace_all('', '', 'x')\n"), "x");
}

#[test]
fn replace_all_empty_target_multibyte() {
    // Boundaries are code-point boundaries, not byte offsets.
    assert_str(check("str.replace_all('héllo', '', '-')\n"), "-h-é-l-l-o-");
    assert_str(check("str.replace_all('日本語', '', '-')\n"), "-日-本-語-");
}

#[test]
fn replace_all_empty_target_match() {
    // Empty target matches everywhere but the target is empty string itself.
    assert_str(check("str.replace_all('aaa', '', 'b')\n"), "bababab");
}

// ───────────────────── str.replace_all: na handling (SoT)

#[test]
fn replace_all_all_na_is_na() {
    assert_na(check("str.replace_all(na, na, na)\n"));
}

#[test]
fn replace_all_na_source_only_coerces_to_empty() {
    assert_str(check("str.replace_all(na, 'a', 'x')\n"), "");
}

#[test]
fn replace_all_na_target_only_is_empty_target() {
    // na target → "" → boundary inserts (PYNE literal_eval agrees).
    assert_str(check("str.replace_all('abc', na, 'x')\n"), "xaxbxcx");
}

#[test]
fn replace_all_na_replacement_only_deletes_matches() {
    assert_str(check("str.replace_all('abc', 'b', na)\n"), "ac");
}

#[test]
fn replace_all_two_na_still_not_na() {
    // Only all-three-na yields na; two na still coerce to "".
    assert_str(check("str.replace_all(na, na, 'x')\n"), "x");
    assert_str(check("str.replace_all(na, 'a', na)\n"), "");
}

// ───────────────────── str.replace_all: coercion

#[test]
fn replace_all_int_arguments() {
    assert_str(check("str.replace_all(12345, '2', 'x')\n"), "1x345");
    assert_str(check("str.replace_all(111, 1, 2)\n"), "222");
    assert_str(check("str.replace_all('2a2', 2, 3)\n"), "3a3");
}

#[test]
fn replace_all_float_arguments() {
    assert_str(check("str.replace_all(2.5, '2', 'x')\n"), "x.5");
    assert_str(check("str.replace_all('2.5', 2.5, 'x')\n"), "x");
}

#[test]
fn replace_all_bool_arguments_python_spelling() {
    // Python str(True) == "True" (this is the SoT coercion, not "true").
    assert_str(check("str.replace_all(true, 'True', 'x')\n"), "x");
    assert_str(check("str.replace_all(true, 'e', 'E')\n"), "TruE");
    assert_str(check("str.replace_all(false, 'false', 'F')\n"), "False");
}

#[test]
fn replace_all_color_argument() {
    // Color stringifies to its hex literal.
    assert_str(check("str.replace_all(#ff0000, '#', 's')\n"), "sff0000");
}

// ───────────────────── str.replace_all: named arguments

#[test]
fn replace_all_named_arguments() {
    assert_str(
        check("str.replace_all(source='a-b-c', target='-', replacement='+')\n"),
        "a+b+c",
    );
}

#[test]
fn replace_all_named_arguments_permuted() {
    assert_str(
        check("str.replace_all(replacement='+', target='-', source='a-b')\n"),
        "a+b",
    );
}

#[test]
fn replace_all_named_mixed_positional_and_named() {
    assert_str(
        check("str.replace_all('a-b', replacement='+', target='-')\n"),
        "a+b",
    );
}

#[test]
fn replace_all_named_001_style() {
    // The shape used by 001 (StringEvaluation): named args, called on a
    // function parameter inside a function body.
    let src = "f(_s) => str.replace_all(source=_s, target=' ', replacement='')\n\
               f('a b  c')\n";
    assert_str(check(src), "abc");
}

#[test]
fn replace_all_named_missing_required_is_an_error() {
    check_err(
        "str.replace_all(source='a', target='b')\n",
        "missing required argument `replacement`",
    );
}

#[test]
fn replace_all_named_unknown_name_lists_allowed() {
    check_err(
        "str.replace_all(source='a', target='b', replacement='c', count=1)\n",
        "unknown named argument `count`",
    );
}

#[test]
fn replace_all_named_occurrence_is_not_a_parameter() {
    // occurrence exists on str.replace, not str.replace_all.
    check_err(
        "str.replace_all(source='a', target='b', replacement='c', occurrence=0)\n",
        "unknown named argument `occurrence`",
    );
}

#[test]
fn replace_all_named_positional_collision_is_an_error() {
    check_err(
        "str.replace_all('src', source='other', target='t', replacement='r')\n",
        "already supplied positionally",
    );
}

// ───────────────────── str.replace_all: arity errors carry spans

#[test]
fn replace_all_wrong_arity_is_an_error_with_span() {
    check_err("str.replace_all('a', 'b')\n", "exactly 3");
    check_err("str.replace_all('a', 'b', 'c', 'd')\n", "exactly 3");
    check_err("str.replace_all()\n", "exactly 3");
}

// ───────────────────── str.replace: SoT behaviour

#[test]
fn replace_default_replaces_first_only() {
    assert_str(check("str.replace('aaa', 'a', 'x')\n"), "xaa");
    assert_str(check("str.replace('aaa', 'a', 'x', 0)\n"), "xaa");
    assert_str(check("str.replace('aaa', 'a', 'x', 1)\n"), "axa");
    assert_str(check("str.replace('aaa', 'a', 'x', 2)\n"), "aax");
    assert_str(check("str.replace('aaa', 'a', 'x', 5)\n"), "aaa");
}

#[test]
fn replace_all_na_propagates_only_when_all_three_na() {
    assert_na(check("str.replace(na, na, na)\n"));
    assert_str(check("str.replace(na, 'a', 'x')\n"), "");
    assert_str(check("str.replace('abc', na, 'x')\n"), "xabc");
    assert_str(check("str.replace('abc', 'b', na)\n"), "ac");
}

#[test]
fn replace_na_occurrence_defaults_to_zero() {
    assert_str(check("str.replace('aaa', 'a', 'x', na)\n"), "xaa");
}

#[test]
fn replace_negative_occurrence_returns_source() {
    assert_str(check("str.replace('aaa', 'a', 'x', -1)\n"), "aaa");
}

#[test]
fn replace_empty_target_occurrence_boundaries() {
    assert_str(check("str.replace('ab', '', 'x', 0)\n"), "xab");
    assert_str(check("str.replace('ab', '', 'x', 1)\n"), "axb");
    assert_str(check("str.replace('ab', '', 'x', 2)\n"), "abx");
    // occurrence beyond the boundary count: source unchanged (SoT).
    assert_str(check("str.replace('ab', '', 'x', 3)\n"), "ab");
}

#[test]
fn replace_empty_target_multibyte_boundaries() {
    assert_str(check("str.replace('héllo', '', '-', 0)\n"), "-héllo");
    assert_str(check("str.replace('héllo', '', '-', 1)\n"), "h-éllo");
    assert_str(check("str.replace('héllo', '', '-', 2)\n"), "hé-llo");
    assert_str(check("str.replace('héllo', '', '-', 5)\n"), "héllo-");
    assert_str(check("str.replace('héllo', '', '-', 6)\n"), "héllo");
}

#[test]
fn replace_non_string_arguments_coerce() {
    assert_str(check("str.replace(123, '2', 'x')\n"), "1x3");
    // First occurrence only (replace_all would give "3a3").
    assert_str(check("str.replace('2a2', 2, 3)\n"), "3a2");
    assert_str(check("str.replace(true, 'True', 'x')\n"), "x");
}

// ───────────────────── str.replace: named arguments

#[test]
fn replace_named_arguments() {
    assert_str(
        check("str.replace(source='aaa', target='a', replacement='x')\n"),
        "xaa",
    );
    assert_str(
        check("str.replace(source='aaa', target='a', replacement='x', occurrence=2)\n"),
        "aax",
    );
    // occurrence named after others; permuted order works too.
    assert_str(
        check("str.replace(occurrence=1, replacement='x', target='a', source='aaa')\n"),
        "axa",
    );
}

#[test]
fn replace_named_mixed_positional_and_named() {
    assert_str(
        check("str.replace('aaa', replacement='x', target='a', occurrence=1)\n"),
        "axa",
    );
}

#[test]
fn replace_named_occurrence_type_error_has_span() {
    check_err(
        "str.replace(source='aaa', target='a', replacement='x', occurrence='first')\n",
        "expected an integer",
    );
}

#[test]
fn replace_na_occurrence_via_named_arg() {
    assert_str(
        check("str.replace(source='aaa', target='a', replacement='x', occurrence=na)\n"),
        "xaa",
    );
}

// ───────────────────── str.replace: arity errors carry spans

#[test]
fn replace_wrong_arity_is_an_error_with_span() {
    check_err("str.replace('a', 'b')\n", "3–4");
    check_err("str.replace('a', 'b', 'c', 'd', 'e')\n", "3–4");
}
