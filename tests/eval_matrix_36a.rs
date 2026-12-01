// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 36a: the `matrix.*` structural predicates and reductions.
//!
//! SoT: pynescript `builtins/matrix.py` (`Matrix.is_diagonal`,
//! `is_antidiagonal`, `is_symmetric`, `is_antisymmetric`, `is_triangular`,
//! `is_binary`, `is_stochastic`, `variance`, `stdev`, `sum_all`, `avg_all`,
//! `min_all`, `max_all`, `sum_row`, `sum_col`).
//!
//! Conventions under test: the shape predicates are `false` for a non-square
//! matrix, `is_binary`/`is_stochastic` accept any shape (empty is vacuously
//! `true`), `variance`/`stdev` are the sample forms and return `na` below two
//! numeric cells, and `na` cells are skipped by the numeric reductions.
//!
//! Every value and error assertion runs through BOTH engines (interpreter
//! and IR).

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

fn is_na(v: &Value) -> bool {
    matches!(v, Value::Na) || matches!(v, Value::Float(f) if f.is_nan())
}

/// Structural equality that treats two `na`/NaN payloads as equal and compares
/// matrices cell by cell.
fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Value::Matrix(x), Value::Matrix(y)) => {
            let x = x.borrow();
            let y = y.borrow();
            x.rows() == y.rows()
                && x.cols() == y.cols()
                && (0..x.rows()).all(|r| (0..x.cols()).all(|c| value_eq(x.get(r, c), y.get(r, c))))
        }
        (Value::Series(_), _) | (_, Value::Series(_)) => false,
        _ => (is_na(a) && is_na(b)) || a == b,
    }
}

/// Both engines must agree on the value.
fn check(src: &str) -> Value {
    let a = run(src);
    let b = run_ir(src);
    assert!(
        value_eq(&a, &b),
        "engine divergence for {src:?}: {a:?} vs {b:?}"
    );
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

fn assert_na(v: &Value) {
    assert!(is_na(v), "expected na, got {v:?}");
}

fn assert_float(v: &Value, want: f64) {
    match v {
        Value::Float(f) => assert!((f - want).abs() < 1e-12, "expected {want}, got {f}"),
        Value::Int(i) => assert_eq!(*i as f64, want, "expected {want}, got int {i}"),
        other => panic!("expected float {want}, got {other:?}"),
    }
}

fn assert_bool(v: &Value, want: bool) {
    match v {
        Value::Bool(b) => assert_eq!(*b, want),
        other => panic!("expected bool {want}, got {other:?}"),
    }
}

/// Build a float matrix literal as Pine source (row-major cell list).
fn mat(name: &str, rows: usize, cols: usize, cells: &[f64]) -> String {
    assert_eq!(rows * cols, cells.len(), "cell list must fill the matrix");
    let mut src = format!("var matrix<float> {name} = matrix.new<float>({rows}, {cols}, 0.0)\n");
    for (i, v) in cells.iter().enumerate() {
        src.push_str(&format!(
            "matrix.set({name}, {}, {}, {v})\n",
            i / cols,
            i % cols
        ));
    }
    src
}

/// `pred` over a `rows x cols` float matrix.
fn check_pred(pred: &str, rows: usize, cols: usize, cells: &[f64], want: bool) {
    let src = format!("{}matrix.{pred}(m)", mat("m", rows, cols, cells));
    assert_bool(&check(&src), want);
}

// ─────────────────────────── is_diagonal ────────────────────────────────

#[test]
fn is_diagonal_true_and_false() {
    check_pred("is_diagonal", 2, 2, &[1.0, 0.0, 0.0, 2.0], true);
    check_pred("is_diagonal", 2, 2, &[1.0, 3.0, 0.0, 2.0], false);
    check_pred(
        "is_diagonal",
        3,
        3,
        &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.0],
        true,
    );
}

#[test]
fn is_diagonal_rejects_non_square_and_objects() {
    check_pred("is_diagonal", 2, 3, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], false);
    // `na` off the diagonal is allowed (PYNE `None`), a string is not.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 1, 2.0)
matrix.is_diagonal(m)
";
    assert_bool(&check(src), true);
    let src = "\
var matrix<string> m = matrix.new<string>(2, 2, \"x\")
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 1, 2.0)
matrix.is_diagonal(m)
";
    assert_bool(&check(src), false);
}

// ─────────────────────────── is_antidiagonal ────────────────────────────

#[test]
fn is_antidiagonal_true_and_false() {
    check_pred("is_antidiagonal", 2, 2, &[0.0, 1.0, 2.0, 0.0], true);
    check_pred("is_antidiagonal", 2, 2, &[1.0, 1.0, 0.0, 0.0], false);
    check_pred(
        "is_antidiagonal",
        3,
        3,
        &[0.0, 0.0, 4.0, 0.0, 5.0, 0.0, 6.0, 0.0, 0.0],
        true,
    );
}

#[test]
fn is_antidiagonal_ignores_objects_and_shape() {
    check_pred(
        "is_antidiagonal",
        2,
        3,
        &[0.0, 0.0, 1.0, 1.0, 0.0, 0.0],
        false,
    );
    // Only numeric non-zero cells off the anti-diagonal reject.
    let src = "\
var matrix<string> m = matrix.new<string>(2, 2, \"x\")
matrix.set(m, 0, 1, 0)
matrix.set(m, 1, 0, 0)
matrix.is_antidiagonal(m)
";
    assert_bool(&check(src), true);
}

// ─────────────────────────── is_symmetric ───────────────────────────────

#[test]
fn is_symmetric_true_and_false() {
    check_pred("is_symmetric", 2, 2, &[1.0, 2.0, 2.0, 3.0], true);
    check_pred("is_symmetric", 2, 2, &[1.0, 2.0, 3.0, 4.0], false);
    check_pred(
        "is_symmetric",
        3,
        3,
        &[1.0, 2.0, 3.0, 2.0, 4.0, 5.0, 3.0, 5.0, 6.0],
        true,
    );
    // Non-square is always false, even when the overlapping cells mirror.
    check_pred("is_symmetric", 2, 3, &[1.0, 2.0, 0.0, 2.0, 3.0, 0.0], false);
}

#[test]
fn is_symmetric_mirrors_na() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 1, 1.0)
matrix.set(m, 1, 0, 1.0)
matrix.is_symmetric(m)
";
    assert_bool(&check(src), true);
}

// ─────────────────────────── is_antisymmetric ───────────────────────────

#[test]
fn is_antisymmetric_true_and_false() {
    check_pred("is_antisymmetric", 2, 2, &[0.0, 1.0, -1.0, 0.0], true);
    check_pred("is_antisymmetric", 2, 2, &[0.0, 1.0, 1.0, 0.0], false);
    // A non-zero numeric diagonal rejects.
    check_pred("is_antisymmetric", 2, 2, &[1.0, 2.0, -2.0, 0.0], false);
    check_pred(
        "is_antisymmetric",
        3,
        3,
        &[0.0, 2.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        true,
    );
    check_pred(
        "is_antisymmetric",
        2,
        3,
        &[0.0, 1.0, 0.0, -1.0, 0.0, 0.0],
        false,
    );
}

#[test]
fn is_antisymmetric_allows_na_mirror_pairs() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.is_antisymmetric(m)
";
    assert_bool(&check(src), true);
}

// ─────────────────────────── is_triangular ──────────────────────────────

#[test]
fn is_triangular_upper_lower_and_neither() {
    check_pred("is_triangular", 2, 2, &[1.0, 2.0, 0.0, 3.0], true); // upper
    check_pred("is_triangular", 2, 2, &[1.0, 0.0, 2.0, 3.0], true); // lower
    check_pred("is_triangular", 2, 2, &[1.0, 0.0, 0.0, 3.0], true); // diagonal
    check_pred("is_triangular", 2, 2, &[1.0, 2.0, 3.0, 4.0], false);
    check_pred(
        "is_triangular",
        2,
        3,
        &[1.0, 2.0, 3.0, 0.0, 4.0, 5.0],
        false,
    );
}

// ─────────────────────────── is_binary ──────────────────────────────────

#[test]
fn is_binary_any_shape_and_empty() {
    check_pred("is_binary", 2, 2, &[0.0, 1.0, 1.0, 0.0], true);
    check_pred("is_binary", 2, 3, &[0.0, 1.0, 0.0, 1.0, 1.0, 0.0], true);
    check_pred("is_binary", 2, 2, &[0.0, 2.0, 1.0, 0.0], false);
    // Empty 0x0 is vacuously binary.
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.is_binary(m)
";
    assert_bool(&check(src), true);
    // `na` is not a number and rejects.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.is_binary(m)
";
    assert_bool(&check(src), false);
}

// ─────────────────────────── is_stochastic ──────────────────────────────

#[test]
fn is_stochastic_rows_and_shape() {
    check_pred("is_stochastic", 2, 2, &[0.5, 0.5, 0.25, 0.75], true);
    check_pred("is_stochastic", 2, 2, &[0.5, 0.5, 0.25, 0.5], false);
    check_pred("is_stochastic", 2, 2, &[1.5, -0.5, 0.0, 1.0], false);
    // Row-stochastic does not require a square matrix.
    check_pred("is_stochastic", 2, 3, &[0.2, 0.3, 0.5, 1.0, 0.0, 0.0], true);
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.is_stochastic(m)
";
    assert_bool(&check(src), true);
}

#[test]
fn is_stochastic_tolerance_and_na() {
    // |sum - 1| <= 1e-9 passes; 2e-9 fails.
    let src = "\
var matrix<float> m = matrix.new<float>(1, 2, 0.0)
matrix.set(m, 0, 0, 0.5)
matrix.set(m, 0, 1, 0.5000000005)
matrix.is_stochastic(m)
";
    assert_bool(&check(src), true);
    let src = "\
var matrix<float> m = matrix.new<float>(1, 2, 0.0)
matrix.set(m, 0, 0, 0.5)
matrix.set(m, 0, 1, 0.500000002)
matrix.is_stochastic(m)
";
    assert_bool(&check(src), false);
    let src = "\
var matrix<float> m = matrix.new<float>(1, 2, na)
matrix.set(m, 0, 0, 1.0)
matrix.is_stochastic(m)
";
    assert_bool(&check(src), false);
}

// ─────────────────────────── sum_all / avg_all ──────────────────────────

#[test]
fn all_aggregates_skip_na_and_empty() {
    let src = format!("{}matrix.sum_all(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), 10.0);
    let src = format!("{}matrix.avg_all(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), 2.5);
    let src = format!("{}matrix.min_all(m)", mat("m", 2, 2, &[4.0, 2.0, 3.0, 1.0]));
    assert_float(&check(&src), 1.0);
    let src = format!("{}matrix.max_all(m)", mat("m", 2, 2, &[4.0, 2.0, 3.0, 1.0]));
    assert_float(&check(&src), 4.0);
    // `na` cells are skipped.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 2.0)
matrix.set(m, 1, 1, 4.0)
matrix.sum_all(m)
";
    assert_float(&check(src), 6.0);
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 2.0)
matrix.set(m, 1, 1, 4.0)
matrix.avg_all(m)
";
    assert_float(&check(src), 3.0);
}

#[test]
fn all_aggregates_empty_matrix() {
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.sum_all(m)
";
    assert_float(&check(src), 0.0);
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.avg_all(m)
";
    assert_float(&check(src), 0.0);
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.min_all(m)
";
    assert_na(&check(src));
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.max_all(m)
";
    assert_na(&check(src));
}

// ─────────────────────────── variance / stdev ───────────────────────────

#[test]
fn variance_and_stdev_are_sample_forms() {
    let src = format!(
        "{}matrix.variance(m)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_float(&check(&src), 5.0 / 3.0);
    let src = format!("{}matrix.stdev(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), (5.0f64 / 3.0).sqrt());
    // `na` skipped: [1, 3] -> mean 2, sample variance 2.
    let src = "\
var matrix<float> m = matrix.new<float>(1, 3, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 2, 3.0)
matrix.variance(m)
";
    assert_float(&check(src), 2.0);
}

#[test]
fn variance_and_stdev_need_two_numeric_cells() {
    for stat in ["variance", "stdev"] {
        let src = format!("{}matrix.{stat}(m)", mat("m", 1, 1, &[7.0]));
        assert_na(&check(&src));
        let src = format!(
            "\
var matrix<float> m = matrix.new<float>()
matrix.{stat}(m)
"
        );
        assert_na(&check(&src));
    }
}

// ─────────────────────────── sum_row / sum_col ──────────────────────────

#[test]
fn sum_row_and_sum_col_values() {
    let src = format!(
        "{}matrix.sum_row(m, 1)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_float(&check(&src), 7.0);
    let src = format!(
        "{}matrix.sum_col(m, 0)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_float(&check(&src), 4.0);
    // `na` cells are skipped; an all-`na` line sums to 0.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 1, 3.0)
matrix.sum_row(m, 0)
";
    assert_float(&check(src), 1.0);
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.sum_col(m, 1)
";
    assert_float(&check(src), 0.0);
}

#[test]
fn reductions_work_in_method_form() {
    let src = format!("{}m.sum_row(0)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), 3.0);
    let src = format!("{}m.is_binary()", mat("m", 2, 2, &[0.0, 1.0, 1.0, 0.0]));
    assert_bool(&check(&src), true);
}

// ─────────────────────────── errors ─────────────────────────────────────

#[test]
fn predicates_and_reductions_reject_non_matrix() {
    for call in [
        "matrix.is_diagonal(1)",
        "matrix.is_stochastic(na)",
        "matrix.sum_all(1.0)",
        "matrix.variance(array.from(1.0))",
    ] {
        check_err(call, "expects a matrix");
    }
}

#[test]
fn reductions_reject_bad_arity() {
    check_err("matrix.is_binary()", "takes exactly 1 argument(s), got 0");
    check_err(
        "matrix.sum_all(matrix.new<float>(1, 1, 0.0), matrix.new<float>(1, 1, 0.0))",
        "takes exactly 1 argument(s), got 2",
    );
    check_err(
        "matrix.sum_row(matrix.new<float>(1, 1, 0.0))",
        "takes exactly 2 argument(s), got 1",
    );
}

#[test]
fn sum_row_and_sum_col_reject_bad_indices() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.sum_row(m, 5)"),
        "row index 5 out of range",
    );
    check_err(
        &format!("{m}matrix.sum_col(m, -1)"),
        "column index -1 out of range",
    );
    check_err(&format!("{m}matrix.sum_row(m, na)"), "must be int (got na)");
}
