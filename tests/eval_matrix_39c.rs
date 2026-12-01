// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 39c: the remaining `matrix.*` helpers and the eigen kernels.
//!
//! SoT: pynescript `builtins/matrix.py` — `avg_row`/`avg_col`,
//! `copy_row`/`copy_col`, `fill_row`/`fill_col`/`fill_diagonal`,
//! `min_*`/`max_*`, `mode_all`/`mode_row`/`mode_col`,
//! `reverse_rows`/`reverse_cols`, `sort_indices`, `eigenvalues`,
//! `eigenvectors`.
//!
//! Conventions under test: numeric aggregates skip `na`/non-numeric cells
//! (`avg_*` returns `0` when none), `mode_*` is `Counter.most_common(1)` with
//! first-seen tie-breaking, `sort_indices` puts `na` rows last, and the eigen
//! kernels keep only the real part (numpy's `.real`).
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
/// arrays/matrices element by element.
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
        Value::Float(f) => assert!((f - want).abs() < 1e-9, "expected {want}, got {f}"),
        Value::Int(i) => assert_eq!(*i as f64, want, "expected {want}, got int {i}"),
        other => panic!("expected float {want}, got {other:?}"),
    }
}

fn floats(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(items) => items
            .borrow()
            .iter()
            .map(|x| match x {
                Value::Int(i) => *i as f64,
                Value::Float(f) => *f,
                other => panic!("non-numeric array element {other:?}"),
            })
            .collect(),
        other => panic!("expected array, got {other:?}"),
    }
}

fn ints(v: &Value) -> Vec<i64> {
    match v {
        Value::Array(items) => items
            .borrow()
            .iter()
            .map(|x| match x {
                Value::Int(i) => *i,
                other => panic!("expected int array element, got {other:?}"),
            })
            .collect(),
        other => panic!("expected array, got {other:?}"),
    }
}

fn sorted(mut xs: Vec<f64>) -> Vec<f64> {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs
}

/// Compare the (order-insensitive) eigenvalues of `v` with `want`, allowing
/// the usual floating-point noise from the QR iteration.
fn assert_eigs(v: &Value, want: &[f64]) {
    let got = sorted(floats(v));
    assert_eq!(
        got.len(),
        want.len(),
        "eigenvalue count: {got:?} vs {want:?}"
    );
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g - w).abs() < 1e-8,
            "eigenvalue {g} is not within 1e-8 of {w} (got {got:?})"
        );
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

// ─────────────────────────── avg_row / avg_col ──────────────────────────

#[test]
fn avg_row_and_col_values() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    for (src, want) in [
        (format!("{m}matrix.avg_row(m, 0)"), 2.0),
        (format!("{m}matrix.avg_row(m, 1)"), 5.0),
        (format!("{m}matrix.avg_col(m, 0)"), 2.5),
        (format!("{m}matrix.avg_col(m, 1)"), 3.5),
        (format!("{m}matrix.avg_col(m, 2)"), 4.5),
    ] {
        assert_float(&check(&src), want);
    }
}

#[test]
fn avg_skips_na_and_objects() {
    // Row 0: 1, na, 3 -> 2; row 1: na, na, na -> 0.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 2, 3.0)
matrix.avg_row(m, 0)
";
    assert_float(&check(src), 2.0);
    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 2, 3.0)
matrix.avg_row(m, 1)
";
    assert_float(&check(src), 0.0);
    // Column 0: 1, na -> 1.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 0, na)
matrix.avg_col(m, 0)
";
    assert_float(&check(src), 1.0);
    // A string cell is skipped by the numeric average.
    let src = "\
var matrix<string> m = matrix.new<string>(1, 3, \"x\")
matrix.set(m, 0, 0, 2)
matrix.set(m, 0, 2, 4)
matrix.avg_row(m, 0)
";
    assert_float(&check(src), 3.0);
}

// ─────────────────────────── copy_row / copy_col ────────────────────────

#[test]
fn copy_row_and_col_values() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let row = check(&format!("{m}matrix.copy_row(m, 1)"));
    assert_eq!(floats(&row), vec![4.0, 5.0, 6.0]);
    let col = check(&format!("{m}matrix.copy_col(m, 2)"));
    assert_eq!(floats(&col), vec![3.0, 6.0]);
}

#[test]
fn copy_row_and_col_are_snapshots() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
var array<float> r = matrix.copy_row(m, 0)
matrix.set(m, 0, 0, 9.0)
array.get(r, 0)
";
    assert_float(&check(src), 1.0);
}

#[test]
fn copy_row_and_col_bounds() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    check_err(
        &format!("{m}matrix.copy_row(m, 2)"),
        "row index 2 out of range",
    );
    check_err(
        &format!("{m}matrix.copy_col(m, -1)"),
        "column index -1 out of range",
    );
}

// ─────────────────────── fill_row / fill_col / diagonal ─────────────────

#[test]
fn fill_row_col_and_diagonal() {
    let src = "\
var matrix<float> m = matrix.new<float>(3, 3, 0.0)
matrix.fill_row(m, 1, 9.0)
matrix.get(m, 1, 0) + matrix.get(m, 1, 2)
";
    assert_float(&check(src), 18.0);
    let src = "\
var matrix<float> m = matrix.new<float>(3, 3, 0.0)
matrix.fill_col(m, 2, 7.0)
matrix.get(m, 0, 2) + matrix.get(m, 2, 2)
";
    assert_float(&check(src), 14.0);
    let src = "\
var matrix<float> m = matrix.new<float>(3, 3, 0.0)
matrix.fill_diagonal(m, 5.0)
matrix.get(m, 0, 0) + matrix.get(m, 1, 1) + matrix.get(m, 2, 2)
";
    assert_float(&check(src), 15.0);
    // Off-diagonal cells stay untouched.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 1.0)
matrix.fill_diagonal(m, 5.0)
matrix.get(m, 0, 1)
";
    assert_float(&check(src), 1.0);
}

#[test]
fn fill_diagonal_uses_the_shorter_side() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, 0.0)
matrix.fill_diagonal(m, 4.0)
matrix.get(m, 0, 0) + matrix.get(m, 1, 1)
";
    assert_float(&check(src), 8.0);
    // (2,2) is not on the diagonal of a 2x3 matrix.
    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, 0.0)
matrix.fill_diagonal(m, 4.0)
matrix.get(m, 1, 2)
";
    assert_float(&check(src), 0.0);
}

#[test]
fn fill_bounds_and_arity() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill_row(m, 2, 1.0)
";
    check_err(src, "row index 2 out of range");
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill_col(m, -1, 1.0)
";
    check_err(src, "column index -1 out of range");
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill_row(m, 0, 1.0, 0, 2)
";
    check_err(src, "matrix.fill_row takes exactly 3");
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill_diagonal(m)
";
    check_err(src, "matrix.fill_diagonal takes exactly 2");
}

// ─────────────────────── min/max_row and min/max_col ────────────────────

#[test]
fn min_max_row_and_col_values() {
    let m = mat("m", 2, 3, &[1.0, 5.0, 3.0, 4.0, 2.0, 6.0]);
    for (src, want) in [
        (format!("{m}matrix.max_row(m, 0)"), 5.0),
        (format!("{m}matrix.max_row(m, 1)"), 6.0),
        (format!("{m}matrix.min_row(m, 0)"), 1.0),
        (format!("{m}matrix.min_row(m, 1)"), 2.0),
        (format!("{m}matrix.max_col(m, 0)"), 4.0),
        (format!("{m}matrix.max_col(m, 1)"), 5.0),
        (format!("{m}matrix.max_col(m, 2)"), 6.0),
        (format!("{m}matrix.min_col(m, 0)"), 1.0),
        (format!("{m}matrix.min_col(m, 1)"), 2.0),
        (format!("{m}matrix.min_col(m, 2)"), 3.0),
    ] {
        assert_float(&check(&src), want);
    }
}

#[test]
fn min_max_return_na_without_numbers() {
    let src = "\
var matrix<float> m = matrix.new<float>(1, 2, na)
matrix.min_row(m, 0)
";
    assert_na(&check(src));
    let src = "\
var matrix<float> m = matrix.new<float>(2, 1, na)
matrix.max_col(m, 0)
";
    assert_na(&check(src));
}

#[test]
fn min_max_bounds() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    check_err(
        &format!("{m}matrix.max_row(m, 2)"),
        "row index 2 out of range",
    );
    check_err(
        &format!("{m}matrix.min_col(m, 3)"),
        "column index 3 out of range",
    );
}

// ─────────────────── mode_all / mode_row / mode_col ─────────────────────

#[test]
fn mode_all_row_and_col() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 2.0, 2.0, 3.0, 2.0]);
    assert_float(&check(&format!("{m}matrix.mode_all(m)")), 2.0);
    assert_float(&check(&format!("{m}matrix.mode(m)")), 2.0);
    assert_float(&check(&format!("{m}matrix.mode_row(m, 0)")), 2.0);
    assert_float(&check(&format!("{m}matrix.mode_row(m, 1)")), 2.0);
    // Column 0 is [1, 2] — a tie, so the first-seen 1 wins.
    assert_float(&check(&format!("{m}matrix.mode_col(m, 0)")), 1.0);
    assert_float(&check(&format!("{m}matrix.mode_col(m, 1)")), 2.0);
    assert_float(&check(&format!("{m}matrix.mode_col(m, 2)")), 2.0);
}

#[test]
fn mode_first_seen_wins_ties() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    assert_float(&check(&format!("{m}matrix.mode_all(m)")), 1.0);
    assert_float(&check(&format!("{m}matrix.mode_row(m, 0)")), 1.0);
    assert_float(&check(&format!("{m}matrix.mode_col(m, 0)")), 1.0);
}

#[test]
fn mode_groups_na_cells() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.mode_all(m)
";
    assert_na(&check(src));
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, na)
matrix.set(m, 0, 0, 1.0)
matrix.mode_col(m, 1)
";
    assert_na(&check(src));
}

// ─────────────────────── reverse_rows / reverse_cols ────────────────────

#[test]
fn reverse_rows_and_cols() {
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let src = format!("{m}matrix.reverse_rows(m)\nmatrix.row(m, 0)");
    assert_eq!(floats(&check(&src)), vec![4.0, 5.0, 6.0]);
    let src = format!("{m}matrix.reverse_cols(m)\nmatrix.row(m, 0)");
    assert_eq!(floats(&check(&src)), vec![3.0, 2.0, 1.0]);
    // Both return na.
    assert_na(&check(&format!("{m}matrix.reverse_rows(m)")));
    assert_na(&check(&format!("{m}matrix.reverse_cols(m)")));
}

// ─────────────────────────── sort_indices ───────────────────────────────

#[test]
fn sort_indices_ascending_and_descending() {
    let m = mat("m", 3, 2, &[3.0, 9.0, 1.0, 8.0, 2.0, 7.0]);
    assert_eq!(
        ints(&check(&format!("{m}matrix.sort_indices(m)"))),
        vec![1, 2, 0]
    );
    assert_eq!(
        ints(&check(&format!(
            "{m}matrix.sort_indices(m, 0, \"descending\")"
        ))),
        vec![0, 2, 1]
    );
    // Sort by the second column (9, 8, 7) descending.
    assert_eq!(
        ints(&check(&format!(
            "{m}matrix.sort_indices(m, 1, \"descending\")"
        ))),
        vec![0, 1, 2]
    );
}

#[test]
fn sort_indices_puts_na_last() {
    let src = "\
var matrix<float> m = matrix.new<float>(3, 1, na)
matrix.set(m, 0, 0, 2.0)
matrix.set(m, 2, 0, 1.0)
matrix.sort_indices(m)
";
    assert_eq!(ints(&check(src)), vec![2, 0, 1]);
    // Descending still keeps the na row last.
    let src = "\
var matrix<float> m = matrix.new<float>(3, 1, na)
matrix.set(m, 0, 0, 2.0)
matrix.set(m, 2, 0, 1.0)
matrix.sort_indices(m, 0, \"descending\")
";
    assert_eq!(ints(&check(src)), vec![0, 2, 1]);
}

#[test]
fn sort_indices_empty_and_errors() {
    let src = "\
var matrix<float> m = matrix.new<float>(0, 0, 0.0)
matrix.sort_indices(m)
";
    assert!(ints(&check(src)).is_empty());
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(
        &format!("{m}matrix.sort_indices(m, 2)"),
        "column index 2 out of range",
    );
    check_err(
        &format!("{m}matrix.sort_indices(m, 0, \"ascending\", 0, 1)"),
        "matrix.sort_indices takes 1–4",
    );
}

// ─────────────────────────── eigenvalues ────────────────────────────────

#[test]
fn eigenvalues_diagonal_and_symmetric() {
    let m = mat("m", 3, 3, &[1.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 3.0]);
    assert_eigs(
        &check(&format!("{m}matrix.eigenvalues(m)")),
        &[1.0, 2.0, 3.0],
    );
    let m = mat("m", 2, 2, &[2.0, 1.0, 1.0, 2.0]);
    assert_eigs(&check(&format!("{m}matrix.eigenvalues(m)")), &[1.0, 3.0]);
}

#[test]
fn eigenvalues_real_nonsymmetric() {
    // trace 7, determinant 10 -> {2, 5}.
    let m = mat("m", 2, 2, &[4.0, 1.0, 2.0, 3.0]);
    assert_eigs(&check(&format!("{m}matrix.eigenvalues(m)")), &[2.0, 5.0]);
    // A 3x3 upper-triangular matrix exposes its diagonal.
    let m = mat("m", 3, 3, &[2.0, 7.0, 1.0, 0.0, -1.0, 4.0, 0.0, 0.0, 3.0]);
    assert_eigs(
        &check(&format!("{m}matrix.eigenvalues(m)")),
        &[-1.0, 2.0, 3.0],
    );
    // Companion matrix of (x-1)(x-2)(x-3) = x^3 - 6x^2 + 11x - 6: a dense,
    // non-symmetric 3x3 that exercises Hessenberg + shifted QR convergence.
    let m = mat("m", 3, 3, &[0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 6.0, -11.0, 6.0]);
    assert_eigs(
        &check(&format!("{m}matrix.eigenvalues(m)")),
        &[1.0, 2.0, 3.0],
    );
}

#[test]
fn eigenvalues_complex_pair_keeps_real_parts() {
    // [[0, -1], [1, 0]] has eigenvalues ±i; PYNE keeps `.real`, so both are 0.
    let m = mat("m", 2, 2, &[0.0, -1.0, 1.0, 0.0]);
    let vals = floats(&check(&format!("{m}matrix.eigenvalues(m)")));
    assert_eq!(vals.len(), 2);
    for v in vals {
        assert!(v.abs() < 1e-9, "real part should be 0, got {v}");
    }
}

#[test]
fn eigenvalues_edge_cases_and_errors() {
    let m = mat("m", 1, 1, &[7.0]);
    assert_eigs(&check(&format!("{m}matrix.eigenvalues(m)")), &[7.0]);
    let src = "\
var matrix<float> m = matrix.new<float>(0, 0, 0.0)
matrix.eigenvalues(m)
";
    assert!(floats(&check(src)).is_empty());
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    check_err(
        &format!("{m}matrix.eigenvalues(m)"),
        "requires a square matrix",
    );
}

// ─────────────────────────── eigenvectors ───────────────────────────────

fn matrix_value(v: &Value) -> (usize, usize, Vec<Vec<f64>>) {
    match v {
        Value::Matrix(m) => {
            let m = m.borrow();
            let grid = (0..m.rows())
                .map(|r| {
                    (0..m.cols())
                        .map(|c| match m.get(r, c) {
                            Value::Float(f) => *f,
                            Value::Int(i) => *i as f64,
                            other => panic!("non-numeric matrix cell {other:?}"),
                        })
                        .collect()
                })
                .collect();
            (m.rows(), m.cols(), grid)
        }
        other => panic!("expected matrix, got {other:?}"),
    }
}

#[test]
fn eigenvectors_diagonal_are_identity() {
    let m = mat("m", 2, 2, &[1.0, 0.0, 0.0, 2.0]);
    let (rows, cols, grid) = matrix_value(&check(&format!("{m}matrix.eigenvectors(m)")));
    assert_eq!((rows, cols), (2, 2));
    assert!((grid[0][0] - 1.0).abs() < 1e-9);
    assert!(grid[1][0].abs() < 1e-9);
    assert!(grid[0][1].abs() < 1e-9);
    assert!((grid[1][1] - 1.0).abs() < 1e-9);
}

#[test]
fn eigenvectors_symmetric_are_orthonormal_eigenpairs() {
    let cells = [2.0, 1.0, 0.0, 1.0, 2.0, 1.0, 0.0, 1.0, 2.0];
    let m = mat("m", 3, 3, &cells);
    let vals = floats(&check(&format!("{m}matrix.eigenvalues(m)")));
    let (rows, cols, v) = matrix_value(&check(&format!("{m}matrix.eigenvectors(m)")));
    assert_eq!((rows, cols), (3, 3));
    // A v_j = lambda_j v_j (the columns line up with the eigenvalue order).
    for j in 0..3 {
        for i in 0..3 {
            let av: f64 = (0..3).map(|k| cells[i * 3 + k] * v[k][j]).sum();
            assert!(
                (av - vals[j] * v[i][j]).abs() < 1e-8,
                "column {j} is not an eigenpair: {av} vs {}",
                vals[j] * v[i][j]
            );
        }
    }
    // Symmetric eigenvectors are orthonormal.
    for a in 0..3 {
        for b in 0..3 {
            let dot: f64 = (0..3).map(|k| v[k][a] * v[k][b]).sum();
            let want = if a == b { 1.0 } else { 0.0 };
            assert!(
                (dot - want).abs() < 1e-8,
                "V^T V[{a}][{b}] = {dot}, want {want}"
            );
        }
    }
}

#[test]
fn eigenvectors_nonsymmetric_are_eigenpairs() {
    // Same companion matrix: real eigenvalues 1, 2, 3.
    let cells = [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 6.0, -11.0, 6.0];
    let m = mat("m", 3, 3, &cells);
    let vals = floats(&check(&format!("{m}matrix.eigenvalues(m)")));
    let (rows, cols, v) = matrix_value(&check(&format!("{m}matrix.eigenvectors(m)")));
    assert_eq!((rows, cols), (3, 3));
    for j in 0..3 {
        for i in 0..3 {
            let av: f64 = (0..3).map(|k| cells[i * 3 + k] * v[k][j]).sum();
            assert!(
                (av - vals[j] * v[i][j]).abs() < 1e-7,
                "column {j} is not an eigenpair: {av} vs {}",
                vals[j] * v[i][j]
            );
        }
    }
}

#[test]
fn eigenvectors_complex_pair_real_parts() {
    // For [[0, -1], [1, 0]] the conjugate pair's real parts are identical:
    // each column is [1/sqrt(2), 0].
    let m = mat("m", 2, 2, &[0.0, -1.0, 1.0, 0.0]);
    let (rows, cols, grid) = matrix_value(&check(&format!("{m}matrix.eigenvectors(m)")));
    assert_eq!((rows, cols), (2, 2));
    for (j, top) in grid[0].iter().enumerate() {
        let bottom = grid[1][j];
        assert!(
            (top.abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-8,
            "column {j} real part row 0 = {top}"
        );
        assert!(bottom.abs() < 1e-8, "column {j} real part row 1 = {bottom}");
    }
}

#[test]
fn eigenvectors_edge_cases_and_errors() {
    let m = mat("m", 1, 1, &[7.0]);
    let (rows, cols, grid) = matrix_value(&check(&format!("{m}matrix.eigenvectors(m)")));
    assert_eq!((rows, cols), (1, 1));
    assert!((grid[0][0] - 1.0).abs() < 1e-9);
    let src = "\
var matrix<float> m = matrix.new<float>(0, 0, 0.0)
matrix.eigenvectors(m)
";
    let (rows, cols, _) = matrix_value(&check(src));
    assert_eq!((rows, cols), (0, 0));
    let m = mat("m", 2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    check_err(
        &format!("{m}matrix.eigenvectors(m)"),
        "requires a square matrix",
    );
}

// ─────────────────────── arity / receiver errors ────────────────────────

#[test]
fn arity_and_non_matrix_errors() {
    let m = mat("m", 2, 2, &[1.0, 2.0, 3.0, 4.0]);
    check_err(&format!("{m}matrix.avg_row(m)"), "takes exactly 2");
    check_err(&format!("{m}matrix.mode_all(m, 1)"), "takes exactly 1");
    check_err(&format!("{m}matrix.eigenvalues(m, 1)"), "takes exactly 1");
    check_err("matrix.avg_row(1, 0)", "expects a matrix");
    // Receiver form resolves to the same tags.
    let src = format!("{m}var matrix<float> n = m.copy()\nn.avg_row(0)");
    assert_float(&check(&src), 1.5);
    let src = format!("{m}var matrix<float> n = m.copy()\nn.eigenvalues()");
    assert_eq!(sorted(floats(&check(&src))).len(), 2);
}
