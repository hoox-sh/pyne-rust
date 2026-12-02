// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 35a: the second `matrix.*` batch — mutation, shape, statistics and
//! the hand-rolled linear-algebra kernels.
//!
//! SoT: pynescript `builtins/matrix.py` (`Matrix`) and `matrix_evaluator.py`
//! (dispatch). Implemented here: `add_row`, `add_col`, `remove_row`,
//! `remove_col`, `swap_rows`, `swap_columns`, `reshape`, `concat`,
//! `submatrix`, `reverse`, `sort`, `median`, `mode`, `trace`, `det`, `inv`,
//! `pinv`, `rank`, `kron`, `pow`.
//!
//! PYNE delegates `det`/`inv`/`pinv`/`eigen*`/`kron`/`pow`/`rank` to numpy;
//! this port is dependency-free, so those kernels are hand-rolled f64 with
//! the conventions documented in `src/eval/matrix.rs`. Engine convention kept
//! from 34a: a non-matrix argument (including `na`) is a spanned hard error.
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

fn assert_int(v: &Value, want: i64) {
    match v {
        Value::Int(i) => assert_eq!(*i, want),
        other => panic!("expected int {want}, got {other:?}"),
    }
}

fn assert_bool(v: &Value, want: bool) {
    match v {
        Value::Bool(b) => assert_eq!(*b, want),
        other => panic!("expected bool {want}, got {other:?}"),
    }
}

/// Matrix shape and cell-by-cell float comparison with a tolerance.
fn assert_matrix_approx(v: &Value, want: &[&[f64]]) {
    let Value::Matrix(m) = v else {
        panic!("expected matrix, got {v:?}");
    };
    let m = m.borrow();
    assert_eq!(m.rows(), want.len(), "row count: {m:?}");
    assert_eq!(
        m.cols(),
        want.first().map_or(0, |r| r.len()),
        "column count: {m:?}"
    );
    for (r, row) in want.iter().enumerate() {
        assert_eq!(row.len(), m.cols(), "row {r} width: {m:?}");
        for (c, expected) in row.iter().enumerate() {
            let cell = m.get(r, c);
            let got = match cell {
                Value::Float(f) => *f,
                Value::Int(i) => *i as f64,
                other => panic!("expected number at [{r}][{c}], got {other:?}"),
            };
            assert!(
                (got - expected).abs() < 1e-9,
                "cell [{r}][{c}]: expected {expected}, got {got} (matrix {m:?})"
            );
        }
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

/// Build an int matrix literal as Pine source.
fn imat(name: &str, rows: usize, cols: usize, cells: &[i64]) -> String {
    assert_eq!(rows * cols, cells.len(), "cell list must fill the matrix");
    let mut src = format!("var matrix<int> {name} = matrix.new<int>({rows}, {cols}, 0)\n");
    for (i, v) in cells.iter().enumerate() {
        src.push_str(&format!(
            "matrix.set({name}, {}, {}, {v})\n",
            i / cols,
            i % cols
        ));
    }
    src
}

fn check_mat(src: &str, want: &[&[f64]]) {
    let value = check(src);
    assert_matrix_approx(&value, want);
}

// ─────────────────────────── row / column mutation ──────────────────────

#[test]
fn add_row_appends_na_row() {
    let src = format!(
        "{}matrix.add_row(m)\nmatrix.rows(m)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_int(&check(&src), 3);
    let src = format!(
        "{}matrix.add_row(m)\nmatrix.get(m, 2, 0)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_na(&check(&src));
}

#[test]
fn add_row_with_array_copies_cells() {
    let src = format!(
        "{}matrix.add_row(m, array.from(9.0, 8.0))\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0], &[3.0, 4.0], &[9.0, 8.0]]);
}

#[test]
fn add_row_at_index_inserts() {
    let src = format!(
        "{}matrix.add_row(m, 1, array.from(9.0, 9.0))\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0], &[9.0, 9.0], &[3.0, 4.0]]);
}

#[test]
fn add_row_on_empty_matrix_adopts_columns() {
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.add_row(m, array.from(1.0, 2.0, 3.0))
m
";
    check_mat(src, &[&[1.0, 2.0, 3.0]]);
    // One-argument form on 0x0 appends an empty row (PYNE: 1x0).
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.add_row(m)
matrix.rows(m)
";
    assert_int(&check(src), 1);
}

#[test]
fn add_row_size_and_index_errors() {
    let src = format!(
        "{}matrix.add_row(m, array.from(1.0))",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_err(&src, "Row size 1 != matrix columns 2");
    let src = format!(
        "{}matrix.add_row(m, -1)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_err(&src, "Row index -1 out of range");
    let src = format!(
        "{}matrix.add_row(m, 0, 5)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_err(&src, "expected an array");
}

#[test]
fn add_col_appends_and_inserts() {
    let src = format!(
        "{}matrix.add_col(m, array.from(7.0, 8.0))\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0, 7.0], &[3.0, 4.0, 8.0]]);

    let src = format!(
        "{}matrix.add_col(m, 0, array.from(7.0, 8.0))\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[7.0, 1.0, 2.0], &[8.0, 3.0, 4.0]]);

    // One-argument form appends a column of `na`.
    let src = format!(
        "{}matrix.add_col(m)\nmatrix.columns(m)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_int(&check(&src), 3);
}

#[test]
fn add_col_on_empty_matrix_is_column_vector() {
    let src = "\
var matrix<float> m = matrix.new<float>()
matrix.add_col(m, array.from(1.0, 2.0, 3.0))
m
";
    check_mat(src, &[&[1.0], &[2.0], &[3.0]]);
}

#[test]
fn add_col_size_error() {
    let src = format!(
        "{}matrix.add_col(m, array.from(1.0))",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_err(&src, "Column size 1 != matrix rows 2");
}

#[test]
fn remove_row_and_col_shift() {
    let src = format!(
        "{}matrix.remove_row(m, 0)\nm",
        mat("m", 3, 2, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(&src, &[&[3.0, 4.0], &[5.0, 6.0]]);

    let src = format!(
        "{}matrix.remove_col(m, 1)\nm",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(&src, &[&[1.0, 3.0], &[4.0, 6.0]]);
}

#[test]
fn remove_out_of_range_errors() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.remove_row(m, 2)"),
        "Row index 2 out of range",
    );
    check_err(
        &format!("{m}matrix.remove_col(m, -1)"),
        "Column index -1 out of range",
    );
    check_err(
        &format!("{m}matrix.remove_row(m, na)"),
        "must be int (got na)",
    );
}

#[test]
fn swap_rows_and_columns() {
    let src = format!(
        "{}matrix.swap_rows(m, 0, 1)\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[3.0, 4.0], &[1.0, 2.0]]);

    let src = format!(
        "{}matrix.swap_columns(m, 0, 1)\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[2.0, 1.0], &[4.0, 3.0]]);
}

#[test]
fn swap_out_of_range_errors() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.swap_rows(m, 0, 2)"),
        "Row index out of range",
    );
    check_err(
        &format!("{m}matrix.swap_columns(m, 0, 2)"),
        "Column index out of range",
    );
}

// ──────────────────────────────── shape ─────────────────────────────────

#[test]
fn reverse_rotates_the_grid() {
    let src = format!(
        "{}matrix.reverse(m)\nm",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(&src, &[&[6.0, 5.0, 4.0], &[3.0, 2.0, 1.0]]);
}

#[test]
fn reshape_preserves_row_major_order() {
    let src = format!(
        "{}matrix.reshape(m, 3, 2)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(&src, &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0]]);
}

#[test]
fn reshape_errors() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(&format!("{m}matrix.reshape(m, 3, 2)"), "Cannot reshape 4");
    check_err(&format!("{m}matrix.reshape(m, -1, 2)"), "non-negative");
}

#[test]
fn concat_rows_and_columns() {
    let src = format!(
        "{}{}matrix.concat(a, b)",
        mat("a", 1, 2, &[1.0, 2.0]),
        mat("b", 1, 2, &[3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0], &[3.0, 4.0]]);

    let src = format!(
        "{}{}matrix.concat(a, b, 1)",
        mat("a", 1, 2, &[1.0, 2.0]),
        mat("b", 1, 2, &[3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0, 3.0, 4.0]]);
}

#[test]
fn concat_errors() {
    let src = format!(
        "{}{}matrix.concat(a, b)",
        mat("a", 1, 2, &[1.0, 2.0]),
        mat("b", 1, 3, &[3.0, 4.0, 5.0])
    );
    check_err(&src, "Column count must match");

    let src = format!(
        "{}{}matrix.concat(a, b, 1)",
        mat("a", 1, 2, &[1.0, 2.0]),
        mat("b", 2, 2, &[3.0, 4.0, 5.0, 6.0])
    );
    check_err(&src, "Row count must match");

    let src = format!(
        "{}{}matrix.concat(a, b, 2)",
        mat("a", 1, 2, &[1.0, 2.0]),
        mat("b", 1, 2, &[3.0, 4.0])
    );
    check_err(&src, "axis must be 0");
}

#[test]
fn submatrix_defaults_and_slice() {
    // No bounds → copy of the whole matrix.
    let src = format!(
        "{}matrix.submatrix(m)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[1.0, 2.0], &[3.0, 4.0]]);

    let src = format!(
        "{}matrix.submatrix(m, 1, 3, 0, 2)",
        mat("m", 3, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0])
    );
    check_mat(&src, &[&[4.0, 5.0], &[7.0, 8.0]]);

    // `na` bounds fall back to the defaults.
    let src = format!(
        "{}matrix.submatrix(m, na, na, 1, na)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(&src, &[&[2.0, 3.0], &[5.0, 6.0]]);
}

#[test]
fn submatrix_invalid_range_errors() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.submatrix(m, 1, 0)"),
        "invalid row range",
    );
    check_err(
        &format!("{m}matrix.submatrix(m, 0, 2, 1, 3)"),
        "invalid column range",
    );
}

#[test]
fn sort_ascending_descending_and_na_last() {
    let src = format!(
        "{}matrix.sort(m, 0)\nm",
        mat("m", 3, 2, &[3.0, 30.0, 1.0, 10.0, 2.0, 20.0])
    );
    check_mat(&src, &[&[1.0, 10.0], &[2.0, 20.0], &[3.0, 30.0]]);

    let src = format!(
        "{}matrix.sort(m, 0, -1)\nm",
        mat("m", 3, 2, &[3.0, 30.0, 1.0, 10.0, 2.0, 20.0])
    );
    check_mat(&src, &[&[3.0, 30.0], &[2.0, 20.0], &[1.0, 10.0]]);

    // `na` rows stay last in both directions.
    for order in ["", ", -1"] {
        let src = format!(
            "{}matrix.set(m, 1, 0, na)\nmatrix.sort(m, 0{order})\nm",
            mat("m", 3, 2, &[3.0, 30.0, 1.0, 10.0, 2.0, 20.0])
        );
        let value = check(&src);
        let Value::Matrix(m) = &value else {
            panic!("expected matrix, got {value:?}");
        };
        let m = m.borrow();
        assert!(is_na(m.get(2, 0)), "na row must sort last: {m:?}");
    }
}

#[test]
fn sort_by_other_column_and_errors() {
    let src = format!(
        "{}matrix.sort(m, 1, \"descending\")\nm",
        mat("m", 2, 2, &[1.0, 10.0, 2.0, 20.0])
    );
    check_mat(&src, &[&[2.0, 20.0], &[1.0, 10.0]]);

    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.sort(m, 5)"),
        "column index 5 out of range",
    );
}

#[test]
fn mutation_and_sort_work_as_receiver_methods() {
    let src = format!(
        "{}m.add_row(array.from(9.0, 9.0))\nm.sort(0, -1)\nm",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    check_mat(&src, &[&[9.0, 9.0], &[3.0, 4.0], &[1.0, 2.0]]);
}

// ────────────────────────────── statistics ──────────────────────────────

#[test]
fn median_odd_even_and_empty() {
    let src = format!("{}matrix.median(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), 2.5);

    let src = format!(
        "{}matrix.median(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    assert_float(&check(&src), 3.5);

    // No numeric cells → na.
    assert_na(&check("matrix.median(matrix.new<float>(2, 2))"));
}

#[test]
fn mode_returns_most_common_cell() {
    let src = format!("{}matrix.mode(m)", imat("m", 2, 2, &[1, 2, 2, 3]));
    assert_int(&check(&src), 2);
    // `1` and `1.0` are the same key (Python Counter numeric equality).
    let src = format!("{}matrix.mode(m)", mat("m", 2, 2, &[1.0, 1.0, 2.0, 3.0]));
    assert_float(&check(&src), 1.0);
    assert_na(&check("matrix.mode(matrix.new<float>())"));
}

#[test]
fn trace_sums_the_diagonal() {
    let src = format!("{}matrix.trace(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), 5.0);

    // Rectangular: min(rows, columns) diagonal cells.
    let src = format!(
        "{}matrix.trace(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    assert_float(&check(&src), 6.0);

    // `na` diagonal cells are skipped.
    let src = format!(
        "{}matrix.set(m, 1, 1, na)\nmatrix.trace(m)",
        mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0])
    );
    assert_float(&check(&src), 1.0);
}

// ──────────────────────────── linear algebra ────────────────────────────

#[test]
fn det_known_answers() {
    let src = format!("{}matrix.det(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_float(&check(&src), -2.0);

    let src = format!(
        "{}matrix.det(m)",
        mat("m", 3, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0])
    );
    assert_float(&check(&src), -3.0);

    // 0x0 determinant is 1 (numpy convention).
    assert_float(&check("matrix.det(matrix.new<float>())"), 1.0);
    // Singular → 0.
    let src = format!("{}matrix.det(m)", mat("m", 2, 2, &[1.0, 2.0, 2.0, 4.0]));
    assert_float(&check(&src), 0.0);
}

#[test]
fn det_requires_square() {
    let src = format!(
        "{}matrix.det(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_err(&src, "requires a square matrix");
    check_err("matrix.det(5)", "expects a matrix");
}

#[test]
fn inv_known_answer_and_singular() {
    let src = format!("{}matrix.inv(m)", mat("m", 2, 2, &[4.0, 7.0, 2.0, 6.0]));
    check_mat(&src, &[&[0.6, -0.7], &[-0.2, 0.4]]);

    let src = format!("{}matrix.inv(m)", mat("m", 2, 2, &[1.0, 2.0, 2.0, 4.0]));
    check_err(&src, "singular");

    let src = format!(
        "{}matrix.inv(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_err(&src, "requires a square matrix");
}

#[test]
fn pinv_inverse_rank_deficient_and_rectangular() {
    // Invertible square: pinv == inv.
    let src = format!("{}matrix.pinv(m)", mat("m", 2, 2, &[4.0, 7.0, 2.0, 6.0]));
    check_mat(&src, &[&[0.6, -0.7], &[-0.2, 0.4]]);

    // Rank 1: A = u u^T with u = [1, 2]; pinv = A / 25.
    let src = format!("{}matrix.pinv(m)", mat("m", 2, 2, &[1.0, 2.0, 2.0, 4.0]));
    check_mat(&src, &[&[0.04, 0.08], &[0.08, 0.16]]);

    // Tall 2x3 full row rank: pinv = A^T (A A^T)^-1.
    let src = format!(
        "{}matrix.pinv(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    check_mat(
        &src,
        &[
            &[-17.0 / 18.0, 4.0 / 9.0],
            &[-1.0 / 9.0, 1.0 / 9.0],
            &[13.0 / 18.0, -2.0 / 9.0],
        ],
    );

    // Empty matrices keep the n x m pseudoinverse shape.
    let src = "matrix.pinv(matrix.new<float>())";
    assert_matrix_approx(&check(src), &[]);
    assert_int(
        &check("matrix.rows(matrix.pinv(matrix.new<float>(2, 0)))"),
        0,
    );
    assert_int(
        &check("matrix.columns(matrix.pinv(matrix.new<float>(2, 0)))"),
        2,
    );
}

#[test]
fn rank_known_answers() {
    let src = format!("{}matrix.rank(m)", mat("m", 2, 2, &[1.0, 2.0, 2.0, 4.0]));
    assert_int(&check(&src), 1);
    let src = format!("{}matrix.rank(m)", mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]));
    assert_int(&check(&src), 2);
    let src = format!(
        "{}matrix.rank(m)",
        mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    assert_int(&check(&src), 2);
    assert_int(&check("matrix.rank(matrix.new<float>(2, 2, 0.0))"), 0);
    assert_int(&check("matrix.rank(matrix.new<float>())"), 0);
}

#[test]
fn kron_known_answer() {
    let src = format!(
        "{}{}matrix.kron(a, b)",
        mat("a", 2, 2, &[1.0, 2.0, 3.0, 4.0]),
        mat("b", 2, 2, &[0.0, 5.0, 6.0, 7.0])
    );
    check_mat(
        &src,
        &[
            &[0.0, 5.0, 0.0, 10.0],
            &[6.0, 7.0, 12.0, 14.0],
            &[0.0, 15.0, 0.0, 20.0],
            &[18.0, 21.0, 24.0, 28.0],
        ],
    );
}

#[test]
fn kron_over_the_cell_cap_errors_without_panicking() {
    // 1000x1000 kron 1000x1000 = 1e12 cells; inputs sit exactly at the cap.
    // Must fail with the spanned "too large" error, not a capacity-overflow abort.
    let src = "matrix.kron(matrix.new<float>(1000, 1000, 0.0), matrix.new<float>(1000, 1000, 0.0))";
    check_err(src, "too large");
}

#[test]
fn pow_identity_square_and_errors() {
    let src = format!("{}matrix.pow(m, 0)", mat("m", 2, 2, &[1.0, 1.0, 0.0, 1.0]));
    check_mat(&src, &[&[1.0, 0.0], &[0.0, 1.0]]);

    let src = format!("{}matrix.pow(m, 3)", mat("m", 2, 2, &[1.0, 1.0, 0.0, 1.0]));
    check_mat(&src, &[&[1.0, 3.0], &[0.0, 1.0]]);

    let m = mat("m", 2, 2, &[1.0, 1.0, 0.0, 1.0]);
    check_err(&format!("{m}matrix.pow(m, -1)"), "non-negative");
    let rect = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    check_err(
        &format!("{rect}matrix.pow(m, 2)"),
        "requires a square matrix",
    );
}

#[test]
fn new_builtins_reject_non_matrix_receivers() {
    for call in [
        "matrix.add_row(5)",
        "matrix.remove_row(5, 0)",
        "matrix.reshape(5, 1, 1)",
        "matrix.reverse(5)",
        "matrix.median(5)",
        "matrix.rank(5)",
        "matrix.pow(5, 2)",
        "matrix.kron(5, 5)",
        "matrix.trace(5)",
        "matrix.inv(5)",
        "matrix.pinv(5)",
        "matrix.submatrix(5)",
        "matrix.concat(5, 5)",
        "matrix.swap_rows(5, 0, 1)",
        "matrix.swap_columns(5, 0, 1)",
        "matrix.remove_col(5, 0)",
        "matrix.add_col(5)",
        "matrix.sort(5)",
    ] {
        check_err(call, "expects a matrix");
    }
}

#[test]
fn arity_errors_are_spanned() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.add_row(m, 0, array.from(1.0, 2.0), 1)"),
        "argument",
    );
    check_err(&format!("{m}matrix.concat(m)"), "argument");
    check_err(&format!("{m}matrix.det(m, m)"), "argument");
}

// ────────────────────── round-trip sanity (both engines) ────────────────

#[test]
fn inv_times_a_is_identity_for_both_engines() {
    let src = format!(
        "{}{}matrix.mult(a, matrix.inv(a))",
        mat(
            "a",
            3,
            3,
            &[2.0, -1.0, 0.0, -1.0, 2.0, -1.0, 0.0, -1.0, 2.0]
        ),
        ""
    );
    let value = check(&src);
    assert_matrix_approx(
        &value,
        &[&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.0], &[0.0, 0.0, 1.0]],
    );
}

#[test]
fn pinv_satisfies_the_penrose_projection_identity() {
    // A * pinv(A) * A == A for a tall full-rank matrix.
    let src = format!(
        "{}{}matrix.mult(matrix.mult(a, matrix.pinv(a)), a)",
        mat("a", 3, 2, &[1.0, 2.0, 3.0, 4.0, 5.0, 7.0]),
        ""
    );
    check_mat(&src, &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 7.0]]);

    // Diagonal case is exact and easy to read.
    let src = format!("{}matrix.pinv(m)", mat("m", 2, 2, &[2.0, 0.0, 0.0, 3.0]));
    check_mat(&src, &[&[0.5, 0.0], &[0.0, 1.0 / 3.0]]);
}

#[test]
fn det_of_pow_matches_det_power() {
    let src = format!(
        "{}matrix.det(matrix.pow(a, 2))",
        mat("a", 2, 2, &[2.0, 1.0, 1.0, 3.0])
    );
    // det(A) = 5, det(A^2) = 25.
    assert_float(&check(&src), 25.0);
}

#[test]
fn sort_preserves_other_columns_and_bool_order() {
    let src = format!(
        "{}matrix.sort(m, 0, true)\nm",
        mat("m", 3, 2, &[1.0, 10.0, 3.0, 30.0, 2.0, 20.0])
    );
    check_mat(&src, &[&[3.0, 30.0], &[2.0, 20.0], &[1.0, 10.0]]);
    assert_bool(
        &check("matrix.is_square(matrix.pinv(matrix.new<float>(2, 3)))"),
        false,
    );
}
