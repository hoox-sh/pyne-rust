// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `matrix.*` — Pine's 2-D matrix value and its core builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/matrix.py` (the data structure)
//! and `matrix_evaluator.py` (the dispatch). A matrix is a rectangular
//! row-major grid of arbitrary [`Value`]s with reference semantics: cloning a
//! binding aliases the same matrix, and `matrix.set`/`matrix.fill` mutate it
//! in place. `matrix.copy` is the shallow escape hatch.
//!
//! Engine conventions (kept from the `array.*` family, documented divergence):
//! - a non-matrix argument — `na` included — is a spanned hard error, where
//!   PYNE soft-returns `na`;
//! - `na` cells (and `na`-valued floats) are skipped by the numeric
//!   aggregates (`sum`/`avg`/`min`/`max`) and count as zero in products,
//!   matching PYNE's `isinstance(x, int | float)` guards and its `x or 0`
//!   product cells;
//! - `matrix.new` with `na`/missing dimensions yields an empty 0x0 matrix
//!   (PYNE soft recovery); negative dimensions are a hard error;
//! - `matrix.add`/`matrix.sub` are **not** Pine v6 names. Element-wise
//!   addition/subtraction are the two-argument forms `matrix.sum(m1, m2)` /
//!   `matrix.diff(m1, m2)`; the one-argument `matrix.sum` is the aggregate.
//!
//! Only the first batch of builtins lives here (construction, element access,
//! shape, arithmetic, transpose/copy/fill, aggregates, predicates, row/col).
//! `matrix.add_row`, `matrix.det`, `matrix.eigenvalues`, … stay in the parity
//! manifest until a later slice.

use super::{EvalError, Slot, Value};
use crate::lexer::Span;
use std::cell::RefCell;
use std::rc::Rc;

/// Builtin members exposed under the `matrix` namespace, paired with their
/// `&'static str` dispatch tag. The order is the order of `call`'s match arms;
/// nothing depends on it otherwise.
pub(crate) const MEMBERS: &[(&str, &str)] = &[
    ("new", "matrix.new"),
    ("get", "matrix.get"),
    ("set", "matrix.set"),
    ("rows", "matrix.rows"),
    ("columns", "matrix.columns"),
    ("elements_count", "matrix.elements_count"),
    ("sum", "matrix.sum"),
    ("diff", "matrix.diff"),
    ("mult", "matrix.mult"),
    ("transpose", "matrix.transpose"),
    ("copy", "matrix.copy"),
    ("fill", "matrix.fill"),
    ("avg", "matrix.avg"),
    ("min", "matrix.min"),
    ("max", "matrix.max"),
    ("is_zero", "matrix.is_zero"),
    ("is_identity", "matrix.is_identity"),
    ("is_square", "matrix.is_square"),
    ("row", "matrix.row"),
    ("col", "matrix.col"),
];

/// Resolve a receiver member (`m.get`) to its builtin tag (`matrix.get`).
pub(crate) fn member_tag(attr: &str) -> Option<&'static str> {
    MEMBERS
        .iter()
        .find(|(name, _)| *name == attr)
        .map(|(_, tag)| *tag)
}

/// A Pine matrix: `rows × cols` cells stored row-major.
///
/// Reference semantics live in the `Rc<RefCell<_>>` wrapper carried by
/// `Value::Matrix`; this type is the plain storage and the pure kernels.
#[derive(Clone, Debug)]
pub struct Matrix {
    rows: usize,
    cols: usize,
    data: Vec<Value>,
}

impl Matrix {
    fn new(rows: usize, cols: usize, default: Value) -> Self {
        Self {
            rows,
            cols,
            data: vec![default; rows * cols],
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn elements_count(&self) -> usize {
        self.rows * self.cols
    }

    pub fn get(&self, row: usize, col: usize) -> &Value {
        &self.data[row * self.cols + col]
    }

    fn set(&mut self, row: usize, col: usize, value: Value) {
        self.data[row * self.cols + col] = value;
    }

    /// Row-major flat view (used by the aggregates).
    fn cells(&self) -> impl Iterator<Item = &Value> {
        self.data.iter()
    }

    fn copy(&self) -> Self {
        Self {
            rows: self.rows,
            cols: self.cols,
            data: self.data.clone(),
        }
    }

    fn transpose(&self) -> Self {
        let mut out = Self::new(self.cols, self.rows, Value::Na);
        for r in 0..self.rows {
            for c in 0..self.cols {
                out.set(c, r, self.get(r, c).clone());
            }
        }
        out
    }

    /// Half-open `[r0, r1) × [c0, c1)` region fill; bounds are caller-clamped.
    fn fill_region(&mut self, value: Value, r0: usize, r1: usize, c0: usize, c1: usize) {
        for r in r0..r1 {
            for c in c0..c1 {
                self.set(r, c, value.clone());
            }
        }
    }

    fn is_square(&self) -> bool {
        self.rows == self.cols
    }

    fn is_zero(&self) -> bool {
        self.cells().all(|v| match v {
            Value::Int(i) => *i == 0,
            Value::Bool(b) => !*b,
            Value::Float(f) => *f == 0.0 || f.is_nan(),
            Value::Na => true,
            _ => cell_f64(v) == Some(0.0),
        })
    }

    fn is_identity(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        for r in 0..self.rows {
            for c in 0..self.cols {
                let want = if r == c { 1.0 } else { 0.0 };
                if cell_f64(self.get(r, c)) != Some(want) {
                    return false;
                }
            }
        }
        true
    }
}

/// A numeric cell: ints/bools stay integral (`matrix.sum(m1, m2)` on two int
/// matrices stays int, like Python), floats stay float.
#[derive(Clone, Copy)]
enum CellNum {
    I(i64),
    F(f64),
}

impl CellNum {
    fn f(self) -> f64 {
        match self {
            CellNum::I(i) => i as f64,
            CellNum::F(f) => f,
        }
    }
}

/// A cell's numeric payload, or `None` for `na`/non-numeric. `na` floats
/// (NaN) are `None`, consistent with the engine's `na` handling.
fn cell_num(v: &Value) -> Option<CellNum> {
    match v {
        Value::Int(i) => Some(CellNum::I(*i)),
        Value::Bool(b) => Some(CellNum::I(*b as i64)),
        Value::Float(f) if f.is_finite() => Some(CellNum::F(*f)),
        Value::Float(_) => None,
        Value::Series(s) => match s.current_slot() {
            Slot::Int(i) => Some(CellNum::I(i)),
            Slot::Bool(b) => Some(CellNum::I(b as i64)),
            Slot::Float(f) if f.is_finite() => Some(CellNum::F(f)),
            _ => None,
        },
        _ => None,
    }
}

fn cell_f64(v: &Value) -> Option<f64> {
    cell_num(v).map(CellNum::f)
}

/// Integer/`na` index argument (PYNE `_expect_int`: fractional floats floor).
fn int_arg(v: &Value, what: &str, span: Span) -> Result<Option<i64>, EvalError> {
    match v {
        Value::Na => Ok(None),
        Value::Int(i) => Ok(Some(*i)),
        Value::Bool(b) => Ok(Some(*b as i64)),
        Value::Float(f) if f.is_finite() => Ok(Some(f.trunc() as i64)),
        Value::Float(_) => Ok(None),
        Value::Series(s) => match s.current_slot() {
            Slot::Na => Ok(None),
            Slot::Int(i) => Ok(Some(i)),
            Slot::Bool(b) => Ok(Some(b as i64)),
            Slot::Float(f) if f.is_finite() => Ok(Some(f.trunc() as i64)),
            Slot::Float(_) => Ok(None),
        },
        other => Err(EvalError::at(
            span,
            format!(
                "{what}: expected an integer, got {}",
                super::type_name(other)
            ),
        )),
    }
}

fn arity(what: &str, args: &[Value], min: usize, max: usize, span: Span) -> Result<(), EvalError> {
    let n = args.len();
    if n < min || n > max {
        let expected = if min == max {
            format!("exactly {min}")
        } else {
            format!("{min}–{max}")
        };
        return Err(EvalError::at(
            span,
            format!("{what} takes {expected} argument(s), got {n}"),
        ));
    }
    Ok(())
}

/// Hard-erroring matrix accessor (engine convention: `na` is not a matrix).
fn expect_matrix<'a>(
    v: &'a Value,
    what: &str,
    span: Span,
) -> Result<&'a Rc<RefCell<Matrix>>, EvalError> {
    match v {
        Value::Matrix(m) => Ok(m),
        other => Err(EvalError::at(
            span,
            format!("{what} expects a matrix, got {}", super::type_name(other)),
        )),
    }
}

fn new_matrix(rows: usize, cols: usize, default: Value) -> Value {
    Value::Matrix(Rc::new(RefCell::new(Matrix::new(rows, cols, default))))
}

fn bounds(
    m: &Matrix,
    row: i64,
    col: i64,
    what: &str,
    span: Span,
) -> Result<(usize, usize), EvalError> {
    if row < 0 || col < 0 || row as usize >= m.rows() || col as usize >= m.cols() {
        return Err(EvalError::at(
            span,
            format!(
                "{what}: index out of bounds: [{row}][{col}] (shape {}x{})",
                m.rows(),
                m.cols()
            ),
        ));
    }
    Ok((row as usize, col as usize))
}

fn element_wise(
    a: &Rc<RefCell<Matrix>>,
    b: &Rc<RefCell<Matrix>>,
    sub: bool,
    what: &str,
    span: Span,
) -> Result<Value, EvalError> {
    let (ar, ac) = {
        let m = a.borrow();
        (m.rows(), m.cols())
    };
    let (br, bc) = {
        let m = b.borrow();
        (m.rows(), m.cols())
    };
    if ar != br || ac != bc {
        return Err(EvalError::at(
            span,
            format!("{what}: matrices must have the same shape ({ar}x{ac} vs {br}x{bc})"),
        ));
    }
    let ma = a.borrow();
    let mb = b.borrow();
    let mut out = Matrix::new(ar, ac, Value::Na);
    for r in 0..ar {
        for c in 0..ac {
            out.set(r, c, combine(ma.get(r, c), mb.get(r, c), sub, span)?);
        }
    }
    Ok(Value::Matrix(Rc::new(RefCell::new(out))))
}

fn combine(a: &Value, b: &Value, sub: bool, span: Span) -> Result<Value, EvalError> {
    match (cell_num(a), cell_num(b)) {
        (Some(CellNum::I(x)), Some(CellNum::I(y))) => {
            let z = if sub {
                x.checked_sub(y)
            } else {
                x.checked_add(y)
            };
            match z {
                Some(z) => Ok(Value::Int(z)),
                None => Err(EvalError::at(
                    span,
                    "integer overflow in matrix element-wise arithmetic",
                )),
            }
        }
        (Some(x), Some(y)) => Ok(Value::Float(if sub {
            x.f() - y.f()
        } else {
            x.f() + y.f()
        })),
        // PYNE `sum_matrices`/`diff`: a non-numeric pair becomes `na`.
        _ => Ok(Value::Na),
    }
}

fn scale_cell(cell: &Value, k: CellNum, span: Span) -> Result<Value, EvalError> {
    match (cell_num(cell), k) {
        (Some(CellNum::I(x)), CellNum::I(y)) => match x.checked_mul(y) {
            Some(z) => Ok(Value::Int(z)),
            None => Err(EvalError::at(
                span,
                "integer overflow in matrix scalar multiplication",
            )),
        },
        (Some(x), y) => Ok(Value::Float(x.f() * y.f())),
        // Non-numeric cells are copied through unchanged (PYNE).
        (None, _) => Ok(cell.clone()),
    }
}

fn numeric_cells(m: &Matrix) -> impl Iterator<Item = f64> + '_ {
    m.cells().filter_map(cell_f64)
}

fn check_fill_arity(args: &[Value], span: Span) -> Result<(), EvalError> {
    match args.len() {
        2 | 6 => Ok(()),
        n => Err(EvalError::at(
            span,
            format!("matrix.fill takes exactly 2 or 6 argument(s), got {n}"),
        )),
    }
}

/// Dispatch a `matrix.*` builtin. `member` is the tag without the `matrix.`
/// prefix (`get`, `new`, …).
pub(crate) fn call(member: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    match member {
        "new" => {
            arity("matrix.new", args, 0, 3, span)?;
            // Zero/one-arg forms are `matrix.new<T>()` with soft recovery.
            if args.len() < 2 {
                return Ok(new_matrix(0, 0, Value::Na));
            }
            let rows = int_arg(&args[0], "matrix.new rows", span)?;
            let cols = int_arg(&args[1], "matrix.new columns", span)?;
            let (rows, cols) = match (rows, cols) {
                (Some(r), Some(c)) => (r, c),
                // na dimensions → empty matrix (PYNE soft recovery).
                _ => return Ok(new_matrix(0, 0, Value::Na)),
            };
            if rows < 0 || cols < 0 {
                return Err(EvalError::at(
                    span,
                    format!("matrix.new: rows and columns must be non-negative, got {rows}x{cols}"),
                ));
            }
            let default = args.get(2).cloned().unwrap_or(Value::Na);
            Ok(new_matrix(rows as usize, cols as usize, default))
        }
        "get" => {
            arity("matrix.get", args, 3, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.get", span)?;
            let row = int_arg(&args[1], "matrix.get row", span)?;
            let col = int_arg(&args[2], "matrix.get column", span)?;
            let (row, col) = match (row, col) {
                (Some(r), Some(c)) => (r, c),
                _ => return Ok(Value::Na),
            };
            let m = m.borrow();
            let (row, col) = bounds(&m, row, col, "matrix.get", span)?;
            Ok(m.get(row, col).clone())
        }
        "set" => {
            arity("matrix.set", args, 4, 4, span)?;
            let m = expect_matrix(&args[0], "matrix.set", span)?;
            let row = int_arg(&args[1], "matrix.set row", span)?;
            let col = int_arg(&args[2], "matrix.set column", span)?;
            let (row, col) = match (row, col) {
                (Some(r), Some(c)) => (r, c),
                // na index → no-op (PYNE).
                _ => return Ok(Value::Na),
            };
            let value = args[3].clone();
            let mut m = m.borrow_mut();
            let (row, col) = bounds(&m, row, col, "matrix.set", span)?;
            m.set(row, col, value);
            Ok(Value::Na)
        }
        "rows" | "columns" | "elements_count" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let m = m.borrow();
            let n = match member {
                "rows" => m.rows(),
                "columns" => m.cols(),
                _ => m.elements_count(),
            };
            Ok(Value::Int(n as i64))
        }
        "sum" => {
            arity("matrix.sum", args, 1, 2, span)?;
            if args.len() == 1 {
                let m = expect_matrix(&args[0], "matrix.sum", span)?;
                let total: f64 = numeric_cells(&m.borrow()).sum();
                return Ok(Value::Float(total));
            }
            let a = expect_matrix(&args[0], "matrix.sum", span)?;
            let b = expect_matrix(&args[1], "matrix.sum", span)?;
            element_wise(a, b, false, "matrix.sum", span)
        }
        "diff" => {
            arity("matrix.diff", args, 2, 2, span)?;
            let a = expect_matrix(&args[0], "matrix.diff", span)?;
            let b = expect_matrix(&args[1], "matrix.diff", span)?;
            element_wise(a, b, true, "matrix.diff", span)
        }
        "mult" => {
            arity("matrix.mult", args, 2, 2, span)?;
            let m = expect_matrix(&args[0], "matrix.mult", span)?;
            match &args[1] {
                Value::Matrix(other) => {
                    let m = m.borrow();
                    let other = other.borrow();
                    if m.cols() != other.rows() {
                        return Err(EvalError::at(
                            span,
                            format!(
                                "matrix.mult: incompatible dimensions for multiplication ({}x{} * {}x{})",
                                m.rows(),
                                m.cols(),
                                other.rows(),
                                other.cols()
                            ),
                        ));
                    }
                    let mut out = Matrix::new(m.rows(), other.cols(), Value::Na);
                    for i in 0..m.rows() {
                        for j in 0..other.cols() {
                            let mut sum = 0.0;
                            for k in 0..m.cols() {
                                sum += cell_f64(m.get(i, k)).unwrap_or(0.0)
                                    * cell_f64(other.get(k, j)).unwrap_or(0.0);
                            }
                            out.set(i, j, Value::Float(sum));
                        }
                    }
                    Ok(Value::Matrix(Rc::new(RefCell::new(out))))
                }
                Value::Array(vector) => {
                    let m = m.borrow();
                    let vector = vector.borrow();
                    if vector.len() != m.cols() {
                        return Err(EvalError::at(
                            span,
                            format!(
                                "matrix.mult: vector length must match matrix columns ({} vs {})",
                                vector.len(),
                                m.cols()
                            ),
                        ));
                    }
                    let mut out = Vec::with_capacity(m.rows());
                    for i in 0..m.rows() {
                        let mut sum = 0.0;
                        for j in 0..m.cols() {
                            let x = cell_f64(&vector[j]).ok_or_else(|| {
                                EvalError::at(
                                    span,
                                    format!(
                                        "matrix.mult: vector element {j} is not a number (got {})",
                                        super::type_name(&vector[j])
                                    ),
                                )
                            })?;
                            sum += cell_f64(m.get(i, j)).unwrap_or(0.0) * x;
                        }
                        out.push(Value::Float(sum));
                    }
                    Ok(Value::Array(Rc::new(RefCell::new(out))))
                }
                scalar if cell_num(scalar).is_some() => {
                    let k = cell_num(scalar).expect("guarded above");
                    let m = m.borrow();
                    let mut out = Matrix::new(m.rows(), m.cols(), Value::Na);
                    for i in 0..m.rows() {
                        for j in 0..m.cols() {
                            out.set(i, j, scale_cell(m.get(i, j), k, span)?);
                        }
                    }
                    Ok(Value::Matrix(Rc::new(RefCell::new(out))))
                }
                other => Err(EvalError::at(
                    span,
                    format!(
                        "matrix.mult: second argument must be a matrix, array, or number, got {}",
                        super::type_name(other)
                    ),
                )),
            }
        }
        "transpose" => {
            arity("matrix.transpose", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.transpose", span)?;
            let out = m.borrow().transpose();
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "copy" => {
            arity("matrix.copy", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.copy", span)?;
            let out = m.borrow().copy();
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "fill" => {
            check_fill_arity(args, span)?;
            let m = expect_matrix(&args[0], "matrix.fill", span)?;
            let value = args[1].clone();
            let mut m = m.borrow_mut();
            let (r0, r1, c0, c1) = if args.len() == 2 {
                (0, m.rows(), 0, m.cols())
            } else {
                let rows = m.rows() as i64;
                let cols = m.cols() as i64;
                let from_row = int_arg(&args[2], "matrix.fill from_row", span)?.unwrap_or(0);
                let to_row = int_arg(&args[3], "matrix.fill to_row", span)?.unwrap_or(rows);
                let from_col = int_arg(&args[4], "matrix.fill from_column", span)?.unwrap_or(0);
                let to_col = int_arg(&args[5], "matrix.fill to_column", span)?.unwrap_or(cols);
                (
                    from_row.clamp(0, rows) as usize,
                    to_row.clamp(0, rows) as usize,
                    from_col.clamp(0, cols) as usize,
                    to_col.clamp(0, cols) as usize,
                )
            };
            m.fill_region(value, r0, r1, c0, c1);
            Ok(Value::Na)
        }
        "avg" => {
            arity("matrix.avg", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.avg", span)?;
            let (sum, count) =
                numeric_cells(&m.borrow()).fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
            // PYNE: no numeric cells → 0 (not na).
            Ok(Value::Float(if count == 0 {
                0.0
            } else {
                sum / count as f64
            }))
        }
        "min" | "max" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let pick: Option<f64> = if member == "min" {
                numeric_cells(&m.borrow()).reduce(f64::min)
            } else {
                numeric_cells(&m.borrow()).reduce(f64::max)
            };
            Ok(match pick {
                Some(x) => Value::Float(x),
                None => Value::Na,
            })
        }
        "is_zero" | "is_identity" | "is_square" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let m = m.borrow();
            let b = match member {
                "is_zero" => m.is_zero(),
                "is_identity" => m.is_identity(),
                _ => m.is_square(),
            };
            Ok(Value::Bool(b))
        }
        "row" | "col" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 2, 2, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let index = int_arg(&args[1], &format!("{what} index"), span)?;
            let index = match index {
                Some(i) => i,
                _ => return Ok(Value::Na),
            };
            let m = m.borrow();
            let cells = if member == "row" {
                if index < 0 || index as usize >= m.rows() {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "matrix.row: row index {index} out of range (rows {})",
                            m.rows()
                        ),
                    ));
                }
                (0..m.cols())
                    .map(|c| m.get(index as usize, c).clone())
                    .collect()
            } else {
                if index < 0 || index as usize >= m.cols() {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "matrix.col: column index {index} out of range (columns {})",
                            m.cols()
                        ),
                    ));
                }
                (0..m.rows())
                    .map(|r| m.get(r, index as usize).clone())
                    .collect()
            };
            Ok(Value::Array(Rc::new(RefCell::new(cells))))
        }
        other => Err(EvalError::at(
            span,
            format!("unknown matrix builtin `matrix.{other}`"),
        )),
    }
}
