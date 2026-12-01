// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 41a: `for [key, value] in map` in the interpreter and the IR VM.
//!
//! PYNE 0.7.6 (`statements.py::visit_ForIn`) iterates a map as
//! `list(iterable.data.items())`: `(key, value)` pairs in insertion order,
//! snapshotted at entry. This engine matches that for the pair form. A
//! single-name target over a map is an explicit hard error (PYNE would bind a
//! Python tuple; `Value` has no tuple), and non-array/map iterables stay hard
//! errors (existing engine convention).
//!
//! Every value and error assertion runs through BOTH backends; errors must
//! agree on message and span.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn parse_src(src: &str) -> pyne::ast::Script {
    parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"))
}

fn run_both(src: &str) -> (Result<Value, EvalError>, Result<Value, EvalError>) {
    let script = parse_src(src);
    (eval_script(&script), pyne::ir::eval_script_ir(&script))
}

/// Run through both backends, assert identical rendering, and return it.
fn check(src: &str) -> String {
    let (interp, ir) = run_both(src);
    match (interp, ir) {
        (Ok(a), Ok(b)) => {
            let (a, b) = (a.to_string(), b.to_string());
            assert_eq!(a, b, "value diverges for {src:?}");
            a
        }
        (Err(a), Err(b)) => panic!(
            "both backends failed for {src:?}: interp={} ir={}",
            a.message, b.message
        ),
        (a, b) => panic!("backend divergence for {src:?}: interp={a:?} ir={b:?}"),
    }
}

/// Run an expected-error case and assert both backends report the same
/// message and span, and that the message names `needle`.
fn check_err(src: &str, needle: &str) -> EvalError {
    let (interp, ir) = run_both(src);
    match (interp, ir) {
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
            assert!(
                a.message.contains(needle),
                "expected {needle:?} in {:?} for {src:?}",
                a.message
            );
            assert!(a.span.is_some(), "error must carry a span for {src:?}");
            a
        }
        (Ok(a), Ok(b)) => panic!("expected errors for {src:?}: interp={a:?} ir={b:?}"),
        (a, b) => panic!("backend divergence for {src:?}: interp={a:?} ir={b:?}"),
    }
}

const MAP_AB: &str = "\
m = map.new<string, int>()
map.put(m, \"a\", 10)
map.put(m, \"b\", 20)
";

// ────────────────────────────── core iteration

#[test]
fn map_for_in_binds_key_and_value() {
    let src = format!("{MAP_AB}total = 0\nfor [k, v] in m\n    total += v\ntotal");
    assert_eq!(check(&src), "30");
}

#[test]
fn map_for_in_keys_are_bound_in_order() {
    let src = format!("{MAP_AB}s = \"\"\nfor [k, v] in m\n    s += k\ns");
    assert_eq!(check(&src), "ab");
}

#[test]
fn map_for_in_returns_last_body_value() {
    let src = format!("{MAP_AB}for [k, v] in m\n    v");
    assert_eq!(check(&src), "20");
}

#[test]
fn map_for_in_preserves_insertion_order() {
    let src = "\
m = map.new<string, int>()
map.put(m, \"c\", 30)
map.put(m, \"a\", 10)
map.put(m, \"b\", 20)
s = \"\"
for [k, v] in m
    s += k
s";
    assert_eq!(check(src), "cab");
}

#[test]
fn map_for_in_update_keeps_original_position() {
    // Python dict semantics: re-putting an existing key replaces the value but
    // keeps its slot, so iteration order stays `a`, `b`.
    let src = "\
m = map.new<string, int>()
map.put(m, \"a\", 10)
map.put(m, \"b\", 20)
map.put(m, \"a\", 30)
s = \"\"
for [k, v] in m
    s += k
s";
    assert_eq!(check(src), "ab");
}

#[test]
fn map_for_in_update_uses_latest_value() {
    let src = "\
m = map.new<string, int>()
map.put(m, \"a\", 10)
map.put(m, \"b\", 20)
map.put(m, \"a\", 30)
total = 0
for [k, v] in m
    total += v
total";
    assert_eq!(check(src), "50");
}

#[test]
fn map_for_in_numeric_keys_in_order() {
    let src = "\
m = map.new<int, int>()
map.put(m, 3, 30)
map.put(m, 1, 10)
map.put(m, 2, 20)
acc = 0
for [k, v] in m
    acc := acc * 10 + k
acc";
    assert_eq!(check(src), "312");
}

#[test]
fn map_for_in_nested_maps() {
    let src = "\
a = map.new<string, int>()
map.put(a, \"x\", 2)
b = map.new<string, int>()
map.put(b, \"y\", 3)
map.put(b, \"z\", 4)
s = 0
for [k1, v1] in a
    for [k2, v2] in b
        s += v1 * v2
s";
    assert_eq!(check(src), "14");
}

// ────────────────────────────── empty / na

#[test]
fn map_for_in_empty_map_zero_iterations() {
    let src = "m = map.new<string, int>()\nn = 0\nfor [k, v] in m\n    n += 1\nn";
    assert_eq!(check(src), "0");
}

#[test]
fn map_for_in_na_is_zero_iterations() {
    // `na` passes through the snapshot like it does for arrays.
    let src = "n = 0\nfor [k, v] in na\n    n += 1\nn";
    assert_eq!(check(src), "0");
}

// ────────────────────────────── break / continue

#[test]
fn map_for_in_break() {
    let src = "\
m = map.new<int, int>()
map.put(m, 1, 10)
map.put(m, 2, 20)
map.put(m, 3, 30)
s = 0
for [k, v] in m
    if k == 2
        break
    s += v
s";
    assert_eq!(check(src), "10");
}

#[test]
fn map_for_in_continue() {
    let src = "\
m = map.new<int, int>()
map.put(m, 1, 10)
map.put(m, 2, 20)
map.put(m, 3, 30)
s = 0
for [k, v] in m
    if k == 2
        continue
    s += v
s";
    assert_eq!(check(src), "40");
}

// ────────────────────────────── snapshot semantics

#[test]
fn map_for_in_snapshots_put_during_body() {
    // The entry added mid-loop must not be visited (PYNE `list(items)`).
    let src = "\
m = map.new<int, int>()
map.put(m, 1, 10)
map.put(m, 2, 20)
s = 0
for [k, v] in m
    if k == 1
        map.put(m, 3, 30)
    s += v
s";
    assert_eq!(check(src), "30");
}

#[test]
fn map_for_in_snapshots_remove_during_body() {
    // Removing the next entry mid-loop must not skip it: the snapshot still
    // holds both pairs.
    let src = "\
m = map.new<int, int>()
map.put(m, 1, 10)
map.put(m, 2, 20)
s = 0
for [k, v] in m
    if k == 1
        map.remove(m, 2)
    s += v
s";
    assert_eq!(check(src), "30");
}

// ────────────────────────────── errors

#[test]
fn map_for_in_bad_arity_errors() {
    check_err(
        "for [a, b, c] in map.new<string, int>()\n    a",
        "for-in destructuring target must be [index, value] names",
    );
}

#[test]
fn map_for_in_single_name_errors_even_when_empty() {
    check_err(
        "for x in map.new<string, int>()\n    x",
        "for-in over a map requires [key, value] destructuring",
    );
}

#[test]
fn map_for_in_single_name_errors_when_populated() {
    let src = format!("{MAP_AB}for x in m\n    x");
    check_err(
        &src,
        "for-in over a map requires [key, value] destructuring",
    );
}

#[test]
fn for_in_non_collection_still_errors() {
    check_err(
        "for [k, v] in 5\n    k",
        "for-in over int is not supported (expected an array or map)",
    );
    check_err(
        "for x in 5\n    x",
        "for-in over int is not supported (expected an array or map)",
    );
}

// ────────────────────────────── array regression

#[test]
fn array_for_in_destructuring_still_enumerates() {
    // Arrays keep `[index, value]`, not `[key, value]`.
    let src = "s = 0\nfor [i, v] in [10, 20, 30]\n    s += i + v\ns";
    assert_eq!(check(src), "63");
}

#[test]
fn array_for_in_single_name_still_works() {
    assert_eq!(check("for v in [1, 2]\n    v"), "2");
}
