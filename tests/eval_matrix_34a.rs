// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 34a: the `matrix` value and the first batch of `matrix.*` builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/matrix.py` (data structure) and
//! `matrix_evaluator.py` (dispatch). Implemented here: `matrix.new`, `get`,
//! `set`, `rows`, `columns`, `elements_count`, `sum` (aggregate + element-wise
//! add), `diff` (element-wise subtract), `mult` (matrix/vector/scalar),
//! `transpose`, `copy`, `fill`, `avg`, `min`, `max`, `is_zero`,
//! `is_identity`, `is_square`, `row`, `col`.
//!
//! Engine conventions kept from the `array.*` family: a non-matrix argument
//! (including `na`) is a spanned hard error where PYNE soft-returns `na`;
//! `na` cells are skipped by aggregates and count as zero in products.
//! `matrix.add`/`matrix.sub` do not exist in Pine v6 — the element-wise forms
//! are `matrix.sum(m1, m2)` / `matrix.diff(m1, m2)`.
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

/// Structural equality that treats two `na`/NaN payloads as equal (the
/// engine's general `Value::eq` deliberately does not) and compares matrices
/// cell by cell (distinct matrices never compare equal through `==`).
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

/// Both engines must agree on the value. (`na` never equals itself, so it is
/// compared structurally.)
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

// ───────────────────────────── construction ─────────────────────────────

#[test]
fn new_shape_and_elements_count() {
    assert_int(&check("matrix.rows(matrix.new<float>(2, 3, 0.0))"), 2);
    assert_int(&check("matrix.columns(matrix.new<float>(2, 3, 0.0))"), 3);
    assert_int(
        &check("matrix.elements_count(matrix.new<float>(2, 3, 0.0))"),
        6,
    );
}

#[test]
fn new_initial_value_is_stored() {
    assert_float(
        &check("matrix.get(matrix.new<float>(2, 2, 7.5), 1, 1)"),
        7.5,
    );
    assert_int(&check("matrix.get(matrix.new<int>(2, 2, 4), 0, 1)"), 4);
}

#[test]
fn new_without_initial_value_is_na() {
    assert_na(&check("matrix.get(matrix.new<float>(2, 2), 1, 1)"));
}

#[test]
fn new_zero_and_na_dimensions_are_empty() {
    assert_int(&check("matrix.rows(matrix.new<float>())"), 0);
    assert_int(&check("matrix.columns(matrix.new<float>())"), 0);
    // `na` dimension: soft 0x0 (PYNE recovery).
    assert_int(
        &check("int n = na\nmatrix.rows(matrix.new<float>(n, 2))"),
        0,
    );
}

#[test]
fn new_negative_dimension_errors() {
    check_err("matrix.new<float>(-1, 2)", "non-negative");
}

#[test]
fn new_over_the_cell_cap_errors_without_panicking() {
    // 2000 x 1001 = 2,002,000 cells > the 1,000,000 cap. Used to be a
    // `vec![..; rows * cols]` allocation; now a spanned error.
    check_err("matrix.new<float>(2000, 1001, 0.0)", "1000000");
    check_err("matrix.new<int>(2000, 1001, 0)", "1000000");
    // Exactly at the cap is still legal.
    let at_cap = check("matrix.rows(matrix.new<float>(1000, 1000, 0.0))");
    assert_int(&at_cap, 1000);
}

#[test]
fn display_is_matrix_shape() {
    match check("str.tostring(matrix.new<float>(2, 3))") {
        Value::Str(s) => assert_eq!(&*s, "matrix(2x3)"),
        other => panic!("expected string, got {other:?}"),
    }
}

// ─────────────────────────────── get / set ──────────────────────────────

#[test]
fn set_then_get_roundtrip() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 1, 3.5)
matrix.get(m, 0, 1)
";
    assert_float(&check(src), 3.5);
}

#[test]
fn matrix_has_reference_semantics() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
n = m
matrix.set(n, 1, 0, 7.0)
matrix.get(m, 1, 0)
";
    assert_float(&check(src), 7.0);
}

#[test]
fn na_index_get_is_na_and_set_is_noop() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, na, 0, 9.0)
matrix.get(m, na, 0)
";
    assert_na(&check(src));
}

#[test]
fn out_of_bounds_errors() {
    check_err("matrix.get(matrix.new<float>(2, 2), 2, 0)", "out of bounds");
    check_err(
        "matrix.get(matrix.new<float>(2, 2), 0, -1)",
        "out of bounds",
    );
    check_err(
        "matrix.set(matrix.new<float>(2, 2), 0, 2, 1.0)",
        "out of bounds",
    );
}

#[test]
fn non_matrix_argument_errors() {
    check_err("matrix.rows(5)", "expects a matrix");
    check_err("matrix<float> m = na\nmatrix.rows(m)", "expects a matrix");
}

// ─────────────────────────────── arithmetic ─────────────────────────────

#[test]
fn sum_aggregate() {
    assert_float(&check("matrix.sum(matrix.new<float>(2, 2, 2.0))"), 8.0);
    // ints/bools are numeric; `na` cells are skipped.
    assert_float(&check("matrix.sum(matrix.new<int>(2, 2, 3))"), 12.0);
}

#[test]
fn sum_two_matrices_is_element_wise() {
    let src = "\
var matrix<float> a = matrix.new<float>(2, 2, 1.0)
var matrix<float> b = matrix.new<float>(2, 2, 2.0)
s = matrix.sum(a, b)
matrix.get(s, 1, 1)
";
    assert_float(&check(src), 3.0);
    // int + int stays int (Python semantics).
    let src = "\
var matrix<int> a = matrix.new<int>(2, 2, 1)
var matrix<int> b = matrix.new<int>(2, 2, 2)
s = matrix.sum(a, b)
matrix.get(s, 0, 0)
";
    assert_int(&check(src), 3);
}

#[test]
fn sum_shape_mismatch_errors() {
    check_err(
        "matrix.sum(matrix.new<float>(2, 2), matrix.new<float>(2, 3))",
        "same shape",
    );
}

#[test]
fn diff_is_element_wise_subtract() {
    let src = "\
var matrix<float> a = matrix.new<float>(2, 2, 5.0)
var matrix<float> b = matrix.new<float>(2, 2, 2.0)
d = matrix.diff(a, b)
matrix.get(d, 0, 0)
";
    assert_float(&check(src), 3.0);
    check_err(
        "matrix.diff(matrix.new<float>(1, 2), matrix.new<float>(2, 1))",
        "same shape",
    );
}

#[test]
fn mult_by_scalar() {
    assert_float(
        &check("matrix.get(matrix.mult(matrix.new<float>(2, 2, 1.5), 2.0), 1, 1)"),
        3.0,
    );
}

#[test]
fn mult_by_matrix() {
    // [[1,2],[3,4]] * [[1,0],[0,1]] == [[1,2],[3,4]]
    let src = "\
var matrix<float> a = matrix.new<float>(2, 2, 0.0)
matrix.set(a, 0, 0, 1.0)
matrix.set(a, 0, 1, 2.0)
matrix.set(a, 1, 0, 3.0)
matrix.set(a, 1, 1, 4.0)
var matrix<float> i = matrix.new<float>(2, 2, 0.0)
matrix.set(i, 0, 0, 1.0)
matrix.set(i, 1, 1, 1.0)
p = matrix.mult(a, i)
matrix.get(p, 1, 0)
";
    assert_float(&check(src), 3.0);
}

#[test]
fn mult_by_vector() {
    // [[1,2],[3,4]] · [1,1] == [3, 7]
    let src = "\
var matrix<float> a = matrix.new<float>(2, 2, 0.0)
matrix.set(a, 0, 0, 1.0)
matrix.set(a, 0, 1, 2.0)
matrix.set(a, 1, 0, 3.0)
matrix.set(a, 1, 1, 4.0)
v = matrix.mult(a, array.from(1.0, 1.0))
v
";
    match check(src) {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items.len(), 2);
            assert_float(&items[0], 3.0);
            assert_float(&items[1], 7.0);
        }
        other => panic!("expected array, got {other:?}"),
    }
}

#[test]
fn mult_dimension_errors() {
    check_err(
        "matrix.mult(matrix.new<float>(2, 2), matrix.new<float>(3, 2))",
        "incompatible dimensions",
    );
    check_err(
        "matrix.mult(matrix.new<float>(2, 2), array.from(1.0))",
        "vector length",
    );
}

// ─────────────────────────── transpose / copy ───────────────────────────

#[test]
fn transpose_swaps_shape_and_cells() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, 0.0)
matrix.set(m, 0, 1, 5.0)
t = matrix.transpose(m)
t
";
    match check(src) {
        Value::Matrix(m) => {
            let m = m.borrow();
            assert_eq!(m.rows(), 3);
            assert_eq!(m.cols(), 2);
            assert_float(m.get(1, 0), 5.0);
            assert_float(m.get(0, 1), 0.0);
        }
        other => panic!("expected matrix, got {other:?}"),
    }
}

#[test]
fn copy_is_independent() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 1.0)
c = matrix.copy(m)
matrix.set(c, 0, 0, 9.0)
matrix.get(m, 0, 0)
";
    assert_float(&check(src), 1.0);
}

// ──────────────────────────────── fill ──────────────────────────────────

#[test]
fn fill_whole_matrix() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill(m, 4.0)
matrix.get(m, 1, 1)
";
    assert_float(&check(src), 4.0);
}

#[test]
fn fill_region_is_half_open_and_clamped() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill(m, 9.0, 0, 1, 1, 2)
m
";
    match check(src) {
        Value::Matrix(m) => {
            let m = m.borrow();
            assert_float(m.get(0, 1), 9.0);
            assert_float(m.get(0, 0), 0.0);
            assert_float(m.get(1, 1), 0.0);
        }
        other => panic!("expected matrix, got {other:?}"),
    }
    // Out-of-range edges clamp instead of erroring (PYNE `matrix.fill`).
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.fill(m, 9.0, -5, 99, 0, 99)
matrix.get(m, 1, 0)
";
    assert_float(&check(src), 9.0);
}

// ──────────────────────────── aggregates ────────────────────────────────

#[test]
fn avg_min_max_over_numeric_cells() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
matrix.set(m, 1, 0, 3.0)
matrix.set(m, 1, 1, 4.0)
matrix.avg(m)
";
    assert_float(&check(src), 2.5);

    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
matrix.set(m, 1, 0, 3.0)
matrix.set(m, 1, 1, 4.0)
matrix.min(m)
";
    assert_float(&check(src), 1.0);

    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
matrix.set(m, 1, 0, 3.0)
matrix.set(m, 1, 1, 4.0)
matrix.max(m)
";
    assert_float(&check(src), 4.0);
}

#[test]
fn aggregates_of_all_na_matrix() {
    // PYNE: avg of no numeric cells is 0; min/max are na.
    assert_float(&check("matrix.avg(matrix.new<float>(2, 2))"), 0.0);
    assert_na(&check("matrix.min(matrix.new<float>(2, 2))"));
    assert_na(&check("matrix.max(matrix.new<float>(2, 2))"));
}

// ──────────────────────────── predicates ────────────────────────────────

#[test]
fn is_square_and_is_zero() {
    assert_bool(&check("matrix.is_square(matrix.new<float>(2, 2))"), true);
    assert_bool(&check("matrix.is_square(matrix.new<float>(2, 3))"), false);
    assert_bool(&check("matrix.is_zero(matrix.new<float>(2, 2, 0.0))"), true);
    assert_bool(&check("matrix.is_zero(matrix.new<float>(2, 2))"), true);
    assert_bool(
        &check("matrix.is_zero(matrix.new<float>(2, 2, 1.0))"),
        false,
    );
}

#[test]
fn is_identity() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 1, 1.0)
matrix.is_identity(m)
";
    assert_bool(&check(src), true);

    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 1, 1, 1.0)
matrix.set(m, 0, 1, 1.0)
matrix.is_identity(m)
";
    assert_bool(&check(src), false);

    assert_bool(
        &check("matrix.is_identity(matrix.new<float>(2, 3, 0.0))"),
        false,
    );
}

// ─────────────────────────────── row / col ──────────────────────────────

#[test]
fn row_and_col_copy_cells() {
    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
matrix.set(m, 1, 0, 3.0)
matrix.set(m, 1, 1, 4.0)
matrix.row(m, 0)
";
    match check(src) {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items.len(), 2);
            assert_float(&items[0], 1.0);
            assert_float(&items[1], 2.0);
        }
        other => panic!("expected array, got {other:?}"),
    }

    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
matrix.set(m, 0, 0, 1.0)
matrix.set(m, 0, 1, 2.0)
matrix.set(m, 1, 0, 3.0)
matrix.set(m, 1, 1, 4.0)
matrix.col(m, 1)
";
    match check(src) {
        Value::Array(items) => {
            let items = items.borrow();
            assert_eq!(items.len(), 2);
            assert_float(&items[0], 2.0);
            assert_float(&items[1], 4.0);
        }
        other => panic!("expected array, got {other:?}"),
    }
}

#[test]
fn row_and_col_bounds_errors() {
    check_err("matrix.row(matrix.new<float>(2, 2), 2)", "out of range");
    check_err("matrix.col(matrix.new<float>(2, 2), -1)", "out of range");
}

// ───────────────────────────── method form ──────────────────────────────

#[test]
fn method_form_matches_namespace_form() {
    assert_int(&check("matrix.new<float>(2, 3).rows()"), 2);
    assert_int(&check("matrix.new<float>(2, 3).columns()"), 3);
    assert_int(&check("matrix.new<float>(2, 3).elements_count()"), 6);
    assert_float(
        &check("matrix.new<float>(2, 2, 1.0).mult(2.0).get(0, 0)"),
        2.0,
    );
    assert_bool(&check("matrix.new<float>(2, 2).is_square()"), true);

    let src = "\
var matrix<float> m = matrix.new<float>(2, 2, 0.0)
m.set(0, 1, 6.0)
m.get(0, 1)
";
    assert_float(&check(src), 6.0);

    let src = "\
var matrix<float> m = matrix.new<float>(2, 3, 1.0)
t = m.transpose()
t.rows()
";
    assert_int(&check(src), 3);
}

#[test]
fn unknown_matrix_member_errors() {
    check_err(
        "matrix.new<float>(2, 2).no_such_method()",
        "no method or property",
    );
}

// ───────────────────────────── equality ─────────────────────────────────

#[test]
fn matrix_equality_is_identity() {
    // Distinct matrices never compare equal (Python object identity).
    assert_bool(
        &check("matrix.new<float>(1, 1, 0.0) == matrix.new<float>(1, 1, 0.0)"),
        false,
    );
    let src = "\
m = matrix.new<float>(1, 1, 0.0)
m == m
";
    assert_bool(&check(src), true);
}
