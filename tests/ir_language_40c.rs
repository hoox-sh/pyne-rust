// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 40c — IR language gaps: `enum` declarations, `export type`, and
//! `for [index, value] in array` destructuring.
//!
//! The interpreter is the contract: every case runs through both backends and
//! the resulting value (or error message + span) must match. Export cases use
//! the bar driver so the run's export list is observable.

use pyne::eval::{eval_bars_full, eval_script, Bar, EvalError, EvalOutput, Value};
use pyne::parser::parse;

fn parse_src(src: &str) -> pyne::ast::Script {
    parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"))
}

fn run_both(src: &str) -> (Result<Value, EvalError>, Result<Value, EvalError>) {
    let script = parse_src(src);
    (eval_script(&script), pyne::ir::eval_script_ir(&script))
}

/// Run `src` through both backends, assert identical success values, and
/// return the shared value (rendered with `Display`).
fn assert_parity(src: &str) -> String {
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
/// message and span.
fn assert_error_parity(src: &str) -> EvalError {
    let (interp, ir) = run_both(src);
    match (interp, ir) {
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
            a
        }
        (Ok(a), Ok(b)) => panic!("expected errors for {src:?}: interp={a:?} ir={b:?}"),
        (a, b) => panic!("backend divergence for {src:?}: interp={a:?} ir={b:?}"),
    }
}

fn bars() -> Vec<Bar> {
    vec![Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000)]
}

fn run_bars_both(src: &str) -> (EvalOutput, EvalOutput) {
    let script = parse_src(src);
    let bars = bars();
    let interp = eval_bars_full(&script, &bars)
        .unwrap_or_else(|e| panic!("interpreter failed for {src:?}: {e}"));
    let ir = pyne::ir::eval_bars_ir(&script, &bars)
        .unwrap_or_else(|e| panic!("IR failed for {src:?}: {e}"));
    (interp, ir)
}

fn assert_bars_parity(src: &str) -> EvalOutput {
    let (interp, ir) = run_bars_both(src);
    let ivals: Vec<String> = interp.values.iter().map(ToString::to_string).collect();
    let rvals: Vec<String> = ir.values.iter().map(ToString::to_string).collect();
    assert_eq!(ivals, rvals, "values diverge for {src:?}");
    assert_eq!(interp.plots, ir.plots, "plots diverge for {src:?}");
    assert_eq!(interp.exports, ir.exports, "exports diverge for {src:?}");
    ir
}

// ────────────────────────────── enum declarations

#[test]
fn enum_symbolic_members_match() {
    // PYNE: a member with no value is the symbolic string `Enum.Member`.
    let src = "enum Direction\n    Up\n    Down\nDirection.Up == \"Direction.Up\"";
    assert_eq!(assert_parity(src), "true");
}

#[test]
fn enum_member_access_and_equality_match() {
    let src = "enum Direction\n    Up\n    Down\nd = Direction.Up\nd == Direction.Up";
    assert_eq!(assert_parity(src), "true");
}

#[test]
fn enum_valued_members_match() {
    let src = "enum E\n    A = 1\n    B = 2\nE.A + E.B";
    assert_eq!(assert_parity(src), "3");
}

#[test]
fn enum_member_expression_is_evaluated_at_declaration() {
    let src = "enum E\n    A = 2 * 3\n    B = 10 - 4\nE.A * E.B";
    assert_eq!(assert_parity(src), "36");
}

#[test]
fn enum_mixed_members_match() {
    let src = "enum E\n    A = 7\n    B\nE.A + 1";
    assert_eq!(assert_parity(src), "8");
}

#[test]
fn enum_export_records_type_kind() {
    use pyne::eval::ExportKind;
    let out = assert_bars_parity("export enum E\n    A = 1\n    B\nE.A");
    assert_eq!(out.exports.len(), 1);
    assert_eq!(out.exports[0].name, "E");
    assert_eq!(out.exports[0].kind, ExportKind::Type);
}

// ────────────────────────────── export type

#[test]
fn export_type_value_and_exports_match() {
    use pyne::eval::ExportKind;
    let src = "export type Point\n    float x\n    float y\np = Point.new(2, 3)\np.x * 10 + p.y";
    let out = assert_bars_parity(src);
    assert_eq!(out.values[0].to_string(), "23");
    assert_eq!(out.exports.len(), 1);
    assert_eq!(out.exports[0].name, "Point");
    assert_eq!(out.exports[0].kind, ExportKind::Type);
}

#[test]
fn export_type_without_construction_binds_type() {
    // The declaration itself is the last statement, so the run value is the
    // type object; both backends must render it identically.
    let out = assert_bars_parity("export type T\n    float x\n");
    assert_eq!(out.values[0].to_string(), "<type T>");
}

// ────────────────────────────── for-in destructuring

#[test]
fn for_in_index_value_destructuring_matches() {
    let src = "s = 0\nfor [i, v] in [10, 20, 30]\n    s += i + v\ns";
    assert_eq!(assert_parity(src), "63");
}

#[test]
fn for_in_destructuring_continue_matches() {
    let src = "s = 0\nfor [i, v] in [5, 6, 7]\n    if i == 1\n        continue\n    s += v\ns";
    assert_eq!(assert_parity(src), "12");
}

#[test]
fn for_in_destructuring_break_matches() {
    let src = "s = 0\nfor [i, v] in [5, 6, 7]\n    if i == 2\n        break\n    s += v\ns";
    assert_eq!(assert_parity(src), "11");
}

#[test]
fn for_in_destructuring_over_na_is_zero_iterations() {
    let src = "s = 0\nfor [i, v] in na\n    s += 1\ns";
    assert_eq!(assert_parity(src), "0");
}

#[test]
fn for_in_single_name_still_works() {
    let src = "for v in [1, 2]\n    v";
    assert_eq!(assert_parity(src), "2");
}

#[test]
fn for_in_non_array_error_matches() {
    let err = assert_error_parity("for [i, v] in 5\n    i");
    assert!(
        err.message.contains("for-in over int is not supported"),
        "{err}"
    );
}

#[test]
fn for_in_bad_tuple_arity_error_matches() {
    let err = assert_error_parity("for [a, b, c] in [1, 2]\n    a");
    assert!(
        err.message
            .contains("for-in destructuring target must be [index, value] names"),
        "{err}"
    );
}
