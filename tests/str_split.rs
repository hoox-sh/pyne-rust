// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 22a: `str.split` (new), matching pynescript `builtins/strings.py`
//! (`_builtin_str_split`):
//!
//! - `na` source → `""` (soft path): `str.split(na)` → `[]`,
//!   `str.split(na, ',')` → `[""]`, `str.split(na, '')` → `[]`;
//! - no separator (or `na` separator) → split on runs of whitespace
//!   (leading/trailing stripped), like Python `str.split()`;
//! - empty separator → split into code points (Python forbids
//!   `"".split("")`; Pine splits into characters);
//! - otherwise Python `str.split(sep)` semantics: consecutive or
//!   leading/trailing separators yield empty strings;
//! - non-string arguments coerce via Python `str()` (never an error);
//! - named arguments bind through the shared mapper (`source`, `separator`;
//!   PYNE declares no `_KWARG_ORDER` for `str.split`, the names come from
//!   the handler signature / Pine reference).
//!
//! The result is an `array<string>` and works with `array.size` /
//! `array.get` / `array.join`.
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

fn assert_na(v: Value) {
    assert!(matches!(v, Value::Na), "expected na, got {v:?}");
}

fn strs(items: &[&str]) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        items
            .iter()
            .map(|s| Value::Str(std::rc::Rc::from((*s).to_string())))
            .collect(),
    )))
}

// ───────────────────── basic split

#[test]
fn split_basic() {
    assert_eq!(check("str.split('a,b,c', ',')\n"), strs(&["a", "b", "c"]));
}

#[test]
fn split_multi_char_separator() {
    assert_eq!(
        check("str.split('a--b--c', '--')\n"),
        strs(&["a", "b", "c"])
    );
}

#[test]
fn split_separator_not_found_returns_whole_source() {
    assert_eq!(check("str.split('abc', 'x')\n"), strs(&["abc"]));
}

#[test]
fn split_separator_longer_than_source() {
    assert_eq!(check("str.split('ab', 'abcdef')\n"), strs(&["ab"]));
}

#[test]
fn split_overlap_not_rescanned() {
    // Non-overlapping, left-to-right, like Python.
    assert_eq!(check("str.split('aaaa', 'aa')\n"), strs(&["", "", ""]));
    assert_eq!(check("str.split('aaa', 'aa')\n"), strs(&["", "a"]));
}

// ───────────────────── separator placement: empty fields

#[test]
fn split_leading_trailing_separators() {
    assert_eq!(
        check("str.split(',a,b,', ',')\n"),
        strs(&["", "a", "b", ""])
    );
}

#[test]
fn split_consecutive_separators() {
    assert_eq!(check("str.split('a,,b', ',')\n"), strs(&["a", "", "b"]));
    assert_eq!(
        check("str.split('a,,,b', ',')\n"),
        strs(&["a", "", "", "b"])
    );
}

#[test]
fn split_only_separators() {
    assert_eq!(check("str.split(',,,', ',')\n"), strs(&["", "", "", ""]));
}

// ───────────────────── empty separator → chars

#[test]
fn split_empty_separator_splits_chars() {
    assert_eq!(check("str.split('abc', '')\n"), strs(&["a", "b", "c"]));
}

#[test]
fn split_empty_separator_multibyte_chars() {
    // Code points, not bytes.
    assert_eq!(
        check("str.split('héllo', '')\n"),
        strs(&["h", "é", "l", "l", "o"])
    );
    assert_eq!(
        check("str.split('日本語', '')\n"),
        strs(&["日", "本", "語"])
    );
}

#[test]
fn split_empty_source_with_empty_separator_is_empty() {
    assert_eq!(check("str.split('', '')\n"), strs(&[]));
}

// ───────────────────── empty source

#[test]
fn split_empty_source_with_separator_yields_one_empty_field() {
    // Python: ''.split(',') == ['']
    assert_eq!(check("str.split('', ',')\n"), strs(&[""]));
}

#[test]
fn split_empty_source_without_separator_yields_empty() {
    // Python: ''.split() == []
    assert_eq!(check("str.split('')\n"), strs(&[]));
}

// ───────────────────── whitespace split (no separator / na separator)

#[test]
fn split_no_separator_collapses_whitespace_runs() {
    assert_eq!(check("str.split('a  b   c')\n"), strs(&["a", "b", "c"]));
    assert_eq!(check("str.split('  a b  ')\n"), strs(&["a", "b"]));
}

#[test]
fn split_no_separator_whitespace_only() {
    assert_eq!(check("str.split('   ')\n"), strs(&[]));
}

#[test]
fn split_na_separator_means_whitespace_split() {
    assert_eq!(check("str.split('a  b   c', na)\n"), strs(&["a", "b", "c"]));
    assert_eq!(check("str.split('   ', na)\n"), strs(&[]));
    assert_eq!(
        check("str.split('a  b', na)\n"),
        check("str.split('a  b')\n")
    );
}

#[test]
fn split_with_separator_keeps_spaces() {
    // With an explicit separator, spaces are ordinary characters.
    assert_eq!(check("str.split('a b  c', ',')\n"), strs(&["a b  c"]));
    assert_eq!(
        check("str.split('a b  c', ' ')\n"),
        strs(&["a", "b", "", "c"])
    );
}

// ───────────────────── na source

#[test]
fn split_na_source_with_separator_yields_one_empty_field() {
    // na → "" → ''.split(',') == ['']
    assert_eq!(check("str.split(na, ',')\n"), strs(&[""]));
}

#[test]
fn split_na_source_without_separator_yields_empty() {
    // na → "" → ''.split() == []
    assert_eq!(check("str.split(na)\n"), strs(&[]));
}

#[test]
fn split_na_source_with_na_separator() {
    assert_eq!(check("str.split(na, na)\n"), strs(&[]));
}

#[test]
fn split_na_source_with_empty_separator() {
    assert_eq!(check("str.split(na, '')\n"), strs(&[]));
}

// ───────────────────── coercion of non-string arguments

#[test]
fn split_coerces_int_source() {
    assert_eq!(check("str.split(123, '2')\n"), strs(&["1", "3"]));
}

#[test]
fn split_coerces_float_source() {
    assert_eq!(check("str.split(2.5, '.')\n"), strs(&["2", "5"]));
}

#[test]
fn split_coerces_bool_source_python_spelling() {
    assert_eq!(check("str.split(true, 'e')\n"), strs(&["Tru", ""]));
    assert_eq!(check("str.split(false, 'a')\n"), strs(&["F", "lse"]));
}

#[test]
fn split_coerces_int_separator() {
    assert_eq!(check("str.split('a2b2c', 2)\n"), strs(&["a", "b", "c"]));
}

#[test]
fn split_coerces_bool_separator() {
    assert_eq!(check("str.split('aTrueb', true)\n"), strs(&["a", "b"]));
}

#[test]
fn split_coerces_float_separator() {
    assert_eq!(check("str.split('a2.5b', 2.5)\n"), strs(&["a", "b"]));
}

#[test]
fn split_color_source() {
    // Color stringifies to its hex literal.
    assert_eq!(check("str.split(#ff0000, 'f')\n"), strs(&["#", "", "0000"]));
}

// ───────────────────── the result is a real array<string>

#[test]
fn split_result_works_with_array_size_and_get() {
    assert_eq!(
        check("array.size(str.split('a,b,c', ','))\n"),
        Value::Int(3)
    );
    assert_eq!(
        check("array.get(str.split('a,b,c', ','), 0)\n"),
        Value::Str(std::rc::Rc::from("a".to_string()))
    );
    assert_eq!(
        check("array.get(str.split('a,b,c', ','), 2)\n"),
        Value::Str(std::rc::Rc::from("c".to_string()))
    );
}

#[test]
fn split_result_out_of_range_index_is_na() {
    assert_na(check("array.get(str.split('a,b', ','), 5)\n"));
}

#[test]
fn split_result_works_with_array_join() {
    assert_eq!(
        check("array.join(str.split('a,b,c', ','), '-')\n"),
        Value::Str(std::rc::Rc::from("a-b-c".to_string()))
    );
    // array.join defaults the separator to "".
    assert_eq!(
        check("array.join(str.split('a,b,c', ','))\n"),
        Value::Str(std::rc::Rc::from("abc".to_string()))
    );
}

#[test]
fn split_result_roundtrip_through_push() {
    let src = "x = str.split('a,b', ',')\narray.push(x, 'c')\narray.join(x, '+')\n";
    assert_eq!(
        check(src),
        Value::Str(std::rc::Rc::from("a+b+c".to_string()))
    );
}

// ───────────────────── named arguments

#[test]
fn split_named_arguments() {
    assert_eq!(
        check("str.split(source='a,b,c', separator=',')\n"),
        strs(&["a", "b", "c"])
    );
}

#[test]
fn split_named_arguments_permuted() {
    assert_eq!(
        check("str.split(separator=',', source='a,b')\n"),
        strs(&["a", "b"])
    );
}

#[test]
fn split_named_mixed_positional_and_named() {
    assert_eq!(
        check("str.split('a,b', separator=',')\n"),
        strs(&["a", "b"])
    );
}

#[test]
fn split_named_omitted_separator_means_whitespace_split() {
    assert_eq!(
        check("str.split(source='a  b   c')\n"),
        strs(&["a", "b", "c"])
    );
}

#[test]
fn split_named_001_style_inside_function() {
    // The shape used by 001 (MathComplexEvaluate via StringEvaluation):
    // named args, called on a function parameter inside a function body.
    let src = "f(_s) => str.split(source=_s, separator=',')\n\
               array.join(f('complex a, 0, 0'), '|')\n";
    // Fields keep the spaces after the separators; split is not whitespace-trimming.
    assert_eq!(
        check(src),
        Value::Str(std::rc::Rc::from("complex a| 0| 0".to_string()))
    );
}

#[test]
fn split_named_missing_source_is_an_error() {
    check_err(
        "str.split(separator=',')\n",
        "missing required argument `source`",
    );
}

#[test]
fn split_named_unknown_name_lists_allowed() {
    check_err(
        "str.split(source='a,b', sep=',')\n",
        "unknown named argument `sep`",
    );
}

#[test]
fn split_named_replacement_is_not_a_parameter() {
    // replacement exists on str.replace/str.replace_all, not str.split.
    check_err(
        "str.split(source='a,b', separator=',', replacement='x')\n",
        "unknown named argument `replacement`",
    );
}

#[test]
fn split_named_positional_collision_is_an_error() {
    check_err(
        "str.split('a,b', source='c,d', separator=',')\n",
        "already supplied positionally",
    );
}

// ───────────────────── arity errors carry spans

#[test]
fn split_wrong_arity_is_an_error_with_span() {
    check_err("str.split()\n", "1–2");
    check_err("str.split('a,b', ',', 'x')\n", "1–2");
}
