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
//! Three batches of builtins live here. 34a: construction, element access,
//! shape, arithmetic, transpose/copy/fill, aggregates, predicates, row/col.
//! 35a adds row/column mutation (`add_row`, `add_col`, `remove_row`,
//! `remove_col`, `swap_rows`, `swap_columns`), shape (`reshape`, `concat`,
//! `submatrix`, `reverse`, `sort`), statistics (`median`, `mode`, `trace`) and
//! the linear-algebra kernels (`det`, `inv`, `pinv`, `rank`, `kron`, `pow`).
//! 36a adds the structural predicates (`is_diagonal`, `is_antidiagonal`,
//! `is_symmetric`, `is_antisymmetric`, `is_triangular`, `is_binary`,
//! `is_stochastic`), the sample statistics (`variance`, `stdev`), the `_all`
//! aggregates (`sum_all`, `avg_all`, `min_all`, `max_all`) and the row/column
//! sums (`sum_row`, `sum_col`).
//!
//! Predicate conventions (PYNE `Matrix`): the diagonal/symmetry/triangular
//! predicates return `false` for a non-square matrix, while `is_binary` and
//! `is_stochastic` accept any shape (an empty matrix is vacuously both). A
//! numeric cell is an int/bool/float; a non-finite float is the engine's `na`
//! (see `cell_kind`), so it is treated like a `None` cell rather than like
//! Python's NaN. `variance`/`stdev` are the sample (n-1) forms and return `na`
//! below two numeric cells, matching `statistics.variance`/`stdev`.
//!
//! Slice 39c adds the remaining P3 helpers (`avg_*`, `copy_*`, `fill_*`,
//! `min_*`, `max_*`, `mode_*`, `reverse_*`, `sort_indices`) and the eigen
//! kernels.
//!
//! Eigen convention (documented divergence): PYNE calls numpy
//! (`np.linalg.eigvals`/`eig`) and keeps `.real`, so a complex conjugate pair
//! collapses to two equal real parts, and the real parts of a conjugate
//! eigenvector pair are identical. This port reproduces that behaviour with a
//! hand-rolled complex QR iteration (Hessenberg reduction + Wilkinson shift)
//! and a complex null-space solve; only the real part is returned. The
//! eigenvalues come back in deflation order, not numpy's LAPACK order, and a
//! repeated eigenvalue yields one valid eigenvector per occurrence rather than
//! an orthonormal basis — both are divergence-only, the values are still
//! eigenpairs.
//!
//! Linear-algebra convention: no external dependency (Cargo.toml is owned by
//! the maintainer), so the kernels are hand-rolled f64:
//! - `det` is LU with partial pivoting (0x0 → 1.0, like numpy);
//! - `inv` is Gauss-Jordan with partial pivoting; a pivot at or below
//!   `max|a| * 1e-14` is reported as singular (numpy raises `LinAlgError`);
//! - `pinv` is a one-sided Jacobi SVD with numpy's `rcond = 1e-15` cutoff;
//! - `rank` is row-echelon elimination with numpy's
//!   `max(m, n) * eps * max|a|` tolerance;
//! - `pow` is binary exponentiation, `kron` the Kronecker product.
//!
//! Non-numeric cells read as `0.0` in every kernel (PYNE `_as_float_grid`).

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
    // ── slice 35a: mutation, shape, statistics, linear algebra ──
    ("add_row", "matrix.add_row"),
    ("add_col", "matrix.add_col"),
    ("remove_row", "matrix.remove_row"),
    ("remove_col", "matrix.remove_col"),
    ("swap_rows", "matrix.swap_rows"),
    ("swap_columns", "matrix.swap_columns"),
    ("reshape", "matrix.reshape"),
    ("concat", "matrix.concat"),
    ("submatrix", "matrix.submatrix"),
    ("reverse", "matrix.reverse"),
    ("sort", "matrix.sort"),
    ("median", "matrix.median"),
    ("mode", "matrix.mode"),
    ("trace", "matrix.trace"),
    ("det", "matrix.det"),
    ("inv", "matrix.inv"),
    ("pinv", "matrix.pinv"),
    ("rank", "matrix.rank"),
    ("kron", "matrix.kron"),
    ("pow", "matrix.pow"),
    // ── slice 36a: structural predicates and reductions ────────────────
    ("is_diagonal", "matrix.is_diagonal"),
    ("is_antidiagonal", "matrix.is_antidiagonal"),
    ("is_symmetric", "matrix.is_symmetric"),
    ("is_antisymmetric", "matrix.is_antisymmetric"),
    ("is_triangular", "matrix.is_triangular"),
    ("is_binary", "matrix.is_binary"),
    ("is_stochastic", "matrix.is_stochastic"),
    ("sum_all", "matrix.sum_all"),
    ("avg_all", "matrix.avg_all"),
    ("min_all", "matrix.min_all"),
    ("max_all", "matrix.max_all"),
    ("sum_row", "matrix.sum_row"),
    ("sum_col", "matrix.sum_col"),
    ("variance", "matrix.variance"),
    ("stdev", "matrix.stdev"),
    // ── slice 39c: remaining P3 helpers and eigen kernels ──────────────
    ("avg_col", "matrix.avg_col"),
    ("avg_row", "matrix.avg_row"),
    ("copy_col", "matrix.copy_col"),
    ("copy_row", "matrix.copy_row"),
    ("fill_col", "matrix.fill_col"),
    ("fill_diagonal", "matrix.fill_diagonal"),
    ("fill_row", "matrix.fill_row"),
    ("max_col", "matrix.max_col"),
    ("max_row", "matrix.max_row"),
    ("min_col", "matrix.min_col"),
    ("min_row", "matrix.min_row"),
    ("mode_all", "matrix.mode_all"),
    ("mode_col", "matrix.mode_col"),
    ("mode_row", "matrix.mode_row"),
    ("reverse_cols", "matrix.reverse_cols"),
    ("reverse_rows", "matrix.reverse_rows"),
    ("sort_indices", "matrix.sort_indices"),
    ("eigenvalues", "matrix.eigenvalues"),
    ("eigenvectors", "matrix.eigenvectors"),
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

/// Hard ceiling on the number of cells any matrix may hold. `matrix.new`
/// with attacker-sized dimensions used to abort the process inside
/// `vec![default; rows * cols]`; every construction path checks against
/// this cap instead.
const MAX_MATRIX_CELLS: usize = 1_000_000;

impl Matrix {
    /// Fallible constructor: rejects dimensions whose cell count overflows
    /// `usize` or exceeds [`MAX_MATRIX_CELLS`].
    fn try_new(rows: usize, cols: usize, default: Value) -> Result<Self, String> {
        let cells = rows.checked_mul(cols).ok_or_else(|| {
            format!("matrix is too large ({rows}x{cols}, exceeds {MAX_MATRIX_CELLS} cells)")
        })?;
        if cells > MAX_MATRIX_CELLS {
            return Err(format!(
                "matrix is too large ({rows}x{cols}, {cells} cells; limit is {MAX_MATRIX_CELLS})"
            ));
        }
        Ok(Self {
            rows,
            cols,
            data: vec![default; cells],
        })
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

    fn transpose(&self) -> Result<Self, String> {
        let mut out = Self::try_new(self.cols, self.rows, Value::Na)?;
        for r in 0..self.rows {
            for c in 0..self.cols {
                out.set(c, r, self.get(r, c).clone());
            }
        }
        Ok(out)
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

    /// NaN and `na` cells count as zero (behavior kept).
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

    // ── structural predicates (slice 36a) ───────────────────────────────

    /// Square and every off-diagonal cell is zero or `na`; any other object
    /// (string, array, …) off the diagonal is `false` (PYNE `is_diagonal`).
    fn is_diagonal(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        for r in 0..self.rows {
            for c in 0..self.cols {
                if r == c {
                    continue;
                }
                match cell_kind(self.get(r, c)) {
                    CellKind::Num(x) if x != 0.0 => return false,
                    CellKind::Other => return false,
                    _ => {}
                }
            }
        }
        true
    }

    /// Square and every cell off the anti-diagonal (`r + c == n - 1`) is zero
    /// or non-numeric (PYNE only rejects numeric non-zero cells here).
    fn is_antidiagonal(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        let n = self.rows;
        for r in 0..n {
            for c in 0..n {
                if r + c == n - 1 {
                    continue;
                }
                if let CellKind::Num(x) = cell_kind(self.get(r, c)) {
                    if x != 0.0 {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Square and mirrored cells are equal (PYNE `a != b`, so `na` mirrors
    /// `na` and `1` mirrors `1.0`).
    fn is_symmetric(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        for r in 0..self.rows {
            for c in r + 1..self.cols {
                if !cell_eq(self.get(r, c), self.get(c, r)) {
                    return false;
                }
            }
        }
        true
    }

    /// Square, zero numeric diagonal, and mirrored cells negated. A
    /// non-numeric mirror pair must compare equal (PYNE's fallback branch).
    fn is_antisymmetric(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        for r in 0..self.rows {
            for c in 0..self.cols {
                let a = self.get(r, c);
                if r == c {
                    if let CellKind::Num(x) = cell_kind(a) {
                        if x != 0.0 {
                            return false;
                        }
                    }
                    continue;
                }
                let b = self.get(c, r);
                match (cell_kind(a), cell_kind(b)) {
                    (CellKind::Num(x), CellKind::Num(y)) => {
                        if x != -y {
                            return false;
                        }
                    }
                    _ => {
                        if !cell_eq(a, b) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// Square and either upper- or lower-triangular (numeric non-zero cells
    /// only; PYNE `is_triangular`).
    fn is_triangular(&self) -> bool {
        if !self.is_square() {
            return false;
        }
        let mut upper = true;
        let mut lower = true;
        let n = self.rows;
        for r in 0..n {
            for c in 0..n {
                if let CellKind::Num(x) = cell_kind(self.get(r, c)) {
                    if x != 0.0 {
                        if r > c {
                            upper = false;
                        }
                        if r < c {
                            lower = false;
                        }
                    }
                }
            }
        }
        upper || lower
    }

    /// Every cell is the number `0` or `1`; any shape, empty is `true`
    /// (PYNE `is_binary`).
    fn is_binary(&self) -> bool {
        self.cells().all(|v| match cell_kind(v) {
            CellKind::Num(x) => x == 0.0 || x == 1.0,
            _ => false,
        })
    }

    /// Row-stochastic: every cell non-negative and every row sums to `1`
    /// within `1e-9`; any shape, empty is `true` (PYNE `is_stochastic`).
    fn is_stochastic(&self) -> bool {
        for r in 0..self.rows {
            let mut total = 0.0;
            for c in 0..self.cols {
                match cell_kind(self.get(r, c)) {
                    CellKind::Num(x) if x >= 0.0 => total += x,
                    _ => return false,
                }
            }
            if (total - 1.0).abs() > 1e-9 {
                return false;
            }
        }
        true
    }

    // ── row / column mutation (slice 35a) ───────────────────────────────

    /// Insert `row` at `index`, appending when `index` is `None` or past the
    /// end. A 0x0 matrix adopts `row.len()` columns (PYNE `Matrix.add_row`).
    fn add_row(&mut self, row: Vec<Value>, index: Option<i64>) -> Result<(), String> {
        if self.rows == 0 && self.cols == 0 {
            self.cols = row.len();
        } else if row.len() != self.cols {
            return Err(format!(
                "Row size {} != matrix columns {}",
                row.len(),
                self.cols
            ));
        }
        match index {
            Some(i) if i < 0 => return Err(format!("Row index {i} out of range")),
            Some(i) if (i as usize) < self.rows => {
                let at = i as usize * self.cols;
                let tail = self.data.split_off(at);
                self.data.extend(row);
                self.data.extend(tail);
            }
            _ => self.data.extend(row),
        }
        self.rows += 1;
        Ok(())
    }

    /// Insert `col` at `index`, appending when `index` is `None` or past the
    /// end. A 0x0 matrix becomes `col.len()`x1 (PYNE `Matrix.add_col`).
    fn add_col(&mut self, col: Vec<Value>, index: Option<i64>) -> Result<(), String> {
        if self.rows == 0 && self.cols == 0 {
            self.rows = col.len();
            self.cols = usize::from(!col.is_empty());
            self.data = col;
            return Ok(());
        }
        if col.len() != self.rows {
            return Err(format!(
                "Column size {} != matrix rows {}",
                col.len(),
                self.rows
            ));
        }
        let at = match index {
            Some(i) if i < 0 => return Err(format!("Column index {i} out of range")),
            Some(i) => (i as usize).min(self.cols),
            None => self.cols,
        };
        let cols = self.cols;
        let mut data = Vec::with_capacity(self.rows * (cols + 1));
        for (r, value) in col.into_iter().enumerate() {
            let start = r * cols;
            data.extend_from_slice(&self.data[start..start + at]);
            data.push(value);
            data.extend_from_slice(&self.data[start + at..start + cols]);
        }
        self.data = data;
        self.cols += 1;
        Ok(())
    }

    fn remove_row(&mut self, index: i64) -> Result<(), String> {
        if index < 0 || index as usize >= self.rows {
            return Err(format!("Row index {index} out of range"));
        }
        let at = index as usize * self.cols;
        self.data.drain(at..at + self.cols);
        self.rows -= 1;
        Ok(())
    }

    fn remove_col(&mut self, index: i64) -> Result<(), String> {
        if index < 0 || index as usize >= self.cols {
            return Err(format!("Column index {index} out of range"));
        }
        let col = index as usize;
        for r in (0..self.rows).rev() {
            self.data.remove(r * self.cols + col);
        }
        self.cols -= 1;
        Ok(())
    }

    fn swap_rows(&mut self, r1: i64, r2: i64) -> Result<(), String> {
        if r1 < 0 || r2 < 0 || r1 as usize >= self.rows || r2 as usize >= self.rows {
            return Err(format!("Row index out of range: {r1}, {r2}"));
        }
        let (a, b) = (r1 as usize * self.cols, r2 as usize * self.cols);
        for c in 0..self.cols {
            self.data.swap(a + c, b + c);
        }
        Ok(())
    }

    fn swap_cols(&mut self, c1: i64, c2: i64) -> Result<(), String> {
        if c1 < 0 || c2 < 0 || c1 as usize >= self.cols || c2 as usize >= self.cols {
            return Err(format!("Column index out of range: {c1}, {c2}"));
        }
        let (a, b) = (c1 as usize, c2 as usize);
        for r in 0..self.rows {
            self.data.swap(r * self.cols + a, r * self.cols + b);
        }
        Ok(())
    }

    /// Reverse element order: row order first, then each row (PYNE
    /// `matrix.reverse` — a 180° rotation of the grid).
    fn reverse(&mut self) {
        if self.cols == 0 {
            return;
        }
        for r in 0..self.rows / 2 {
            let (a, b) = (r * self.cols, (self.rows - 1 - r) * self.cols);
            for c in 0..self.cols {
                self.data.swap(a + c, b + c);
            }
        }
        for r in 0..self.rows {
            let start = r * self.cols;
            self.data[start..start + self.cols].reverse();
        }
    }

    /// Sort rows by the cell in `column`; `na` rows always sort last (PYNE
    /// `matrix.sort`), `reverse` flips the non-`na` order.
    fn sort_rows(&mut self, column: usize, reverse: bool, field: Option<&Value>) {
        if self.rows == 0 || self.cols == 0 {
            return;
        }
        let cols = self.cols;
        let mut rows: Vec<Vec<Value>> = (0..self.rows)
            .map(|r| self.data[r * cols..(r + 1) * cols].to_vec())
            .collect();
        rows.sort_by(|a, b| {
            super::builtins::array_sort_cmp(&a[column], &b[column], field, reverse)
        });
        self.data = rows.into_iter().flatten().collect();
    }

    /// Half-open `[from_row, to_row) × [from_col, to_col)` copy.
    fn submatrix(
        &self,
        from_row: usize,
        to_row: usize,
        from_col: usize,
        to_col: usize,
    ) -> Result<Self, String> {
        let mut out = Self::try_new(to_row - from_row, to_col - from_col, Value::Na)?;
        for (i, r) in (from_row..to_row).enumerate() {
            for (j, c) in (from_col..to_col).enumerate() {
                out.set(i, j, self.get(r, c).clone());
            }
        }
        Ok(out)
    }

    /// Same cells, new shape (row-major order preserved).
    fn reshape(&self, rows: usize, cols: usize) -> Result<Self, String> {
        if rows.saturating_mul(cols) != self.elements_count() {
            return Err(format!(
                "Cannot reshape {} elements to {rows}x{cols}",
                self.elements_count()
            ));
        }
        let mut out = Self::try_new(rows, cols, Value::Na)?;
        out.data = self.data.clone();
        Ok(out)
    }

    /// `axis == 0` stacks rows (column counts must match); `axis == 1`
    /// stacks columns (row counts must match). The dispatch rejects other
    /// axes rather than silently treating them as columns.
    fn concat(&self, other: &Self, axis: i64) -> Result<Self, String> {
        if axis == 0 {
            if self.cols != other.cols {
                return Err("Column count must match for row concatenation".into());
            }
            let mut out = Self::try_new(self.rows + other.rows, self.cols, Value::Na)?;
            out.data = self.data.clone();
            out.data.extend(other.data.iter().cloned());
            Ok(out)
        } else {
            if self.rows != other.rows {
                return Err("Row count must match for column concatenation".into());
            }
            let mut out = Self::try_new(self.rows, self.cols + other.cols, Value::Na)?;
            for r in 0..self.rows {
                for c in 0..self.cols {
                    out.set(r, c, self.get(r, c).clone());
                }
                for c in 0..other.cols {
                    out.set(r, self.cols + c, other.get(r, c).clone());
                }
            }
            Ok(out)
        }
    }

    fn median(&self) -> Option<f64> {
        let mut vals: Vec<f64> = numeric_cells(self).collect();
        if vals.is_empty() {
            return None;
        }
        vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = vals.len();
        Some(if n % 2 == 1 {
            vals[n / 2]
        } else {
            (vals[n / 2 - 1] + vals[n / 2]) / 2.0
        })
    }

    /// Most common cell, first-seen winning ties (PYNE `Counter.most_common`).
    fn mode(&self) -> Value {
        mode_values(self.cells())
    }

    /// Most common cell in one row (PYNE `mode_row`).
    fn mode_row(&self, index: usize) -> Value {
        mode_values((0..self.cols).map(|c| self.get(index, c)))
    }

    /// Most common cell in one column (PYNE `mode_col`).
    fn mode_col(&self, index: usize) -> Value {
        mode_values((0..self.rows).map(|r| self.get(r, index)))
    }

    fn trace(&self) -> f64 {
        (0..self.rows.min(self.cols))
            .filter_map(|i| cell_f64(self.get(i, i)))
            .sum()
    }

    // ── reductions (slice 36a) ──────────────────────────────────────────

    /// Sum of every numeric cell; `0.0` when there is none (PYNE `sum_all`).
    fn sum_all(&self) -> f64 {
        numeric_cells(self).sum()
    }

    /// Mean of every numeric cell; `0.0` when there is none (PYNE `avg_all`).
    fn avg_all(&self) -> f64 {
        let (sum, count) = numeric_cells(self).fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
        if count == 0 {
            0.0
        } else {
            sum / count as f64
        }
    }

    /// Smallest numeric cell, `None` when there is none (PYNE `min_all`).
    fn min_all(&self) -> Option<f64> {
        numeric_cells(self).reduce(f64::min)
    }

    /// Largest numeric cell, `None` when there is none (PYNE `max_all`).
    fn max_all(&self) -> Option<f64> {
        numeric_cells(self).reduce(f64::max)
    }

    /// Sample variance (`n - 1` denominator); `None` below two numeric cells
    /// (PYNE `statistics.variance`).
    fn variance(&self) -> Option<f64> {
        let vals: Vec<f64> = numeric_cells(self).collect();
        if vals.len() < 2 {
            return None;
        }
        let n = vals.len() as f64;
        let mean = vals.iter().sum::<f64>() / n;
        let ss: f64 = vals.iter().map(|x| (x - mean) * (x - mean)).sum();
        Some(ss / (n - 1.0))
    }

    /// Sample standard deviation; `None` below two numeric cells (PYNE
    /// `statistics.stdev`).
    fn stdev(&self) -> Option<f64> {
        self.variance().map(f64::sqrt)
    }

    /// Sum of the numeric cells in one row (PYNE `sum_row`).
    fn sum_row(&self, index: usize) -> f64 {
        (0..self.cols)
            .filter_map(|c| cell_f64(self.get(index, c)))
            .sum()
    }

    /// Sum of the numeric cells in one column (PYNE `sum_col`).
    fn sum_col(&self, index: usize) -> f64 {
        (0..self.rows)
            .filter_map(|r| cell_f64(self.get(r, index)))
            .sum()
    }

    // ── row / column copies and per-line aggregates (slice 39c) ─────────

    /// Copy one row as an owned vector (PYNE `copy_row`).
    fn copy_row(&self, index: usize) -> Vec<Value> {
        (0..self.cols).map(|c| self.get(index, c).clone()).collect()
    }

    /// Copy one column as an owned vector (PYNE `copy_col`).
    fn copy_col(&self, index: usize) -> Vec<Value> {
        (0..self.rows).map(|r| self.get(r, index).clone()).collect()
    }

    /// Mean of the numeric cells in one row; `0.0` when there is none
    /// (PYNE `avg_row`).
    fn avg_row(&self, index: usize) -> f64 {
        let (sum, count) = (0..self.cols)
            .filter_map(|c| cell_f64(self.get(index, c)))
            .fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
        if count == 0 {
            0.0
        } else {
            sum / count as f64
        }
    }

    /// Mean of the numeric cells in one column; `0.0` when there is none
    /// (PYNE `avg_col`).
    fn avg_col(&self, index: usize) -> f64 {
        let (sum, count) = (0..self.rows)
            .filter_map(|r| cell_f64(self.get(r, index)))
            .fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
        if count == 0 {
            0.0
        } else {
            sum / count as f64
        }
    }

    /// Smallest numeric cell in one row; `None` when there is none
    /// (PYNE `min_row`).
    fn min_row(&self, index: usize) -> Option<f64> {
        (0..self.cols)
            .filter_map(|c| cell_f64(self.get(index, c)))
            .reduce(f64::min)
    }

    /// Smallest numeric cell in one column; `None` when there is none
    /// (PYNE `min_col`).
    fn min_col(&self, index: usize) -> Option<f64> {
        (0..self.rows)
            .filter_map(|r| cell_f64(self.get(r, index)))
            .reduce(f64::min)
    }

    /// Largest numeric cell in one row; `None` when there is none
    /// (PYNE `max_row`).
    fn max_row(&self, index: usize) -> Option<f64> {
        (0..self.cols)
            .filter_map(|c| cell_f64(self.get(index, c)))
            .reduce(f64::max)
    }

    /// Largest numeric cell in one column; `None` when there is none
    /// (PYNE `max_col`).
    fn max_col(&self, index: usize) -> Option<f64> {
        (0..self.rows)
            .filter_map(|r| cell_f64(self.get(r, index)))
            .reduce(f64::max)
    }

    /// Overwrite one row in place (PYNE `fill_row`).
    fn fill_row(&mut self, index: usize, value: Value) {
        for c in 0..self.cols {
            self.set(index, c, value.clone());
        }
    }

    /// Overwrite one column in place (PYNE `fill_col`).
    fn fill_col(&mut self, index: usize, value: Value) {
        for r in 0..self.rows {
            self.set(r, index, value.clone());
        }
    }

    /// Overwrite the main diagonal in place (PYNE `fill_diagonal`).
    fn fill_diagonal(&mut self, value: Value) {
        for i in 0..self.rows.min(self.cols) {
            self.set(i, i, value.clone());
        }
    }

    /// Reverse row order in place (PYNE `reverse_rows`).
    fn reverse_rows(&mut self) {
        for r in 0..self.rows / 2 {
            let (a, b) = (r * self.cols, (self.rows - 1 - r) * self.cols);
            for c in 0..self.cols {
                self.data.swap(a + c, b + c);
            }
        }
    }

    /// Reverse each row's element order in place (PYNE `reverse_cols`).
    fn reverse_cols(&mut self) {
        if self.cols == 0 {
            return;
        }
        for r in 0..self.rows {
            let start = r * self.cols;
            self.data[start..start + self.cols].reverse();
        }
    }

    /// Row indices in the order `matrix.sort` would put the rows; `na` rows
    /// last and stable (PYNE `sort_indices`).
    fn sort_indices(&self, column: usize, reverse: bool, field: Option<&Value>) -> Vec<i64> {
        if self.rows == 0 || self.cols == 0 {
            return Vec::new();
        }
        let mut idx: Vec<i64> = (0..self.rows as i64).collect();
        idx.sort_by(|&a, &b| {
            super::builtins::array_sort_cmp(
                self.get(a as usize, column),
                self.get(b as usize, column),
                field,
                reverse,
            )
        });
        idx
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

/// Three-way cell classification for the structural predicates, matching
/// PYNE's `isinstance(v, (int, float))` / `v is None` / "other object" split.
/// A non-finite float is the engine's `na` (`cell_f64` rejects it), so it
/// classifies as `Na`, consistent with `is_zero`.
enum CellKind {
    Num(f64),
    Na,
    Other,
}

fn cell_kind(v: &Value) -> CellKind {
    match cell_f64(v) {
        Some(x) => CellKind::Num(x),
        None if super::builtins::is_na_value(v) => CellKind::Na,
        None => CellKind::Other,
    }
}

/// Integer/`na` index argument (PYNE `_expect_int`: fractional floats truncate toward zero).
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

fn new_matrix(rows: usize, cols: usize, default: Value) -> Result<Value, String> {
    Ok(Value::Matrix(Rc::new(RefCell::new(Matrix::try_new(
        rows, cols, default,
    )?))))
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
    let mut out = Matrix::try_new(ar, ac, Value::Na).map_err(|msg| EvalError::at(span, msg))?;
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

/// Cell equality for `matrix.mode`: `na` groups (PYNE stores `None` cells and
/// `Counter` treats them as one key) and numbers compare by value, so `1` and
/// `1.0` are the same key like Python's `Counter` (the engine's `Value::eq`
/// keeps the types apart).
fn cell_eq(a: &Value, b: &Value) -> bool {
    if super::builtins::is_na_value(a) && super::builtins::is_na_value(b) {
        return true;
    }
    match (cell_num(a), cell_num(b)) {
        (Some(CellNum::I(x)), Some(CellNum::I(y))) => x == y,
        (Some(x), Some(y)) => x.f() == y.f(),
        (None, None) => a == b,
        _ => false,
    }
}

/// Most common cell over an arbitrary cell iterator, first-seen winning ties
/// (PYNE `Counter.most_common(1)`); `na` when the iterator is empty.
fn mode_values<'a, I>(cells: I) -> Value
where
    I: IntoIterator<Item = &'a Value>,
{
    let mut counts: Vec<(Value, usize)> = Vec::new();
    for cell in cells {
        match counts.iter_mut().find(|(v, _)| cell_eq(v, cell)) {
            Some((_, n)) => *n += 1,
            None => counts.push((cell.clone(), 1)),
        }
    }
    let mut best: Option<&(Value, usize)> = None;
    for entry in &counts {
        if best.is_none_or(|b| entry.1 > b.1) {
            best = Some(entry);
        }
    }
    best.map(|(v, _)| v.clone()).unwrap_or(Value::Na)
}

// ── linear-algebra kernels (slice 35a) ─────────────────────────────────

/// Dense f64 view; non-numeric cells read as `0.0` (PYNE `_as_float_grid`).
fn float_grid(m: &Matrix) -> Vec<Vec<f64>> {
    (0..m.rows())
        .map(|r| {
            (0..m.cols())
                .map(|c| cell_f64(m.get(r, c)).unwrap_or(0.0))
                .collect()
        })
        .collect()
}

fn from_grid(grid: Vec<Vec<f64>>) -> Result<Matrix, String> {
    let rows = grid.len();
    let cols = if rows == 0 { 0 } else { grid[0].len() };
    let mut out = Matrix::try_new(rows, cols, Value::Na)?;
    for (r, row) in grid.into_iter().enumerate() {
        for (c, x) in row.into_iter().enumerate() {
            out.set(r, c, Value::Float(x));
        }
    }
    Ok(out)
}

fn identity_grid(n: usize) -> Vec<Vec<f64>> {
    (0..n)
        .map(|r| (0..n).map(|c| if r == c { 1.0 } else { 0.0 }).collect())
        .collect()
}

fn matmul_grid(a: &[Vec<f64>], b: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = b.len();
    let p = if n == 0 { 0 } else { b[0].len() };
    let mut out = vec![vec![0.0; p]; a.len()];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            let mut sum = 0.0;
            for k in 0..n {
                sum += a[i][k] * b[k][j];
            }
            *cell = sum;
        }
    }
    out
}

/// LU determinant with partial pivoting; 0x0 → 1.0 (numpy convention).
#[allow(clippy::needless_range_loop)] // two-row elimination needs both indices
fn det_grid(mut a: Vec<Vec<f64>>) -> f64 {
    let n = a.len();
    if n == 0 {
        return 1.0;
    }
    let mut det = 1.0;
    for i in 0..n {
        let mut pivot = i;
        for r in i + 1..n {
            if a[r][i].abs() > a[pivot][i].abs() {
                pivot = r;
            }
        }
        if a[pivot][i] == 0.0 {
            return 0.0;
        }
        if pivot != i {
            a.swap(pivot, i);
            det = -det;
        }
        det *= a[i][i];
        for r in i + 1..n {
            let factor = a[r][i] / a[i][i];
            if factor != 0.0 {
                for c in i..n {
                    a[r][c] -= factor * a[i][c];
                }
            }
        }
    }
    det
}

/// Gauss-Jordan inverse with partial pivoting; `None` when singular.
#[allow(clippy::needless_range_loop)] // row/row elimination keeps the index math legible
fn inv_grid(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    if n == 0 {
        return Some(Vec::new());
    }
    let mut aug: Vec<Vec<f64>> = (0..n)
        .map(|r| {
            let mut row = a[r].clone();
            row.extend((0..n).map(|c| if r == c { 1.0 } else { 0.0 }));
            row
        })
        .collect();
    let max_abs = a
        .iter()
        .flatten()
        .fold(0.0f64, |scale, x| scale.max(x.abs()));
    let tol = (max_abs * 1e-14).max(f64::MIN_POSITIVE);
    let width = 2 * n;
    for i in 0..n {
        let mut pivot = i;
        for r in i + 1..n {
            if aug[r][i].abs() > aug[pivot][i].abs() {
                pivot = r;
            }
        }
        if aug[pivot][i].abs() <= tol {
            return None;
        }
        aug.swap(pivot, i);
        let lead = aug[i][i];
        for cell in aug[i].iter_mut() {
            *cell /= lead;
        }
        for r in 0..n {
            if r == i {
                continue;
            }
            let factor = aug[r][i];
            if factor != 0.0 {
                for c in 0..width {
                    aug[r][c] -= factor * aug[i][c];
                }
            }
        }
    }
    Some(aug.into_iter().map(|row| row[n..].to_vec()).collect())
}

/// Moore-Penrose pseudoinverse via one-sided Jacobi SVD.
///
/// Rotates the columns of `A` until pairwise orthogonal; the column norms are
/// the singular values, the accumulated rotations give `V`, and `A V` gives
/// `Σ U`. Singular values at or below `1e-15 * σmax` are dropped (numpy's
/// default `rcond`), which is what makes rank-deficient input work.
fn pinv_grid(a: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let m = a.len();
    let n = if m == 0 { 0 } else { a[0].len() };
    if m == 0 || n == 0 {
        return Vec::new();
    }
    let mut u = a.to_vec();
    let mut v = identity_grid(n);
    for _ in 0..60 {
        let mut off = 0.0f64;
        for p in 0..n.saturating_sub(1) {
            for q in p + 1..n {
                let (mut alpha, mut beta, mut gamma) = (0.0f64, 0.0f64, 0.0f64);
                for row in &u {
                    alpha += row[p] * row[p];
                    beta += row[q] * row[q];
                    gamma += row[p] * row[q];
                }
                off += gamma * gamma;
                if gamma == 0.0 || gamma.abs() <= 1e-16 * (alpha * beta).sqrt() {
                    continue;
                }
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = if zeta >= 0.0 {
                    1.0 / (zeta + (1.0 + zeta * zeta).sqrt())
                } else {
                    -1.0 / (-zeta + (1.0 + zeta * zeta).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for row in u.iter_mut() {
                    let (up, uq) = (row[p], row[q]);
                    row[p] = c * up - s * uq;
                    row[q] = s * up + c * uq;
                }
                for row in v.iter_mut() {
                    let (vp, vq) = (row[p], row[q]);
                    row[p] = c * vp - s * vq;
                    row[q] = s * vp + c * vq;
                }
            }
        }
        if off <= 1e-30 {
            break;
        }
    }
    let sigma: Vec<f64> = (0..n)
        .map(|j| (0..m).map(|r| u[r][j] * u[r][j]).sum::<f64>().sqrt())
        .collect();
    let sigma_max = sigma.iter().cloned().fold(0.0f64, f64::max);
    let cutoff = sigma_max * 1e-15;
    let mut out = vec![vec![0.0; m]; n];
    for k in 0..n {
        if sigma[k] <= cutoff {
            continue;
        }
        let scale = 1.0 / (sigma[k] * sigma[k]);
        for (i, row) in out.iter_mut().enumerate() {
            let vik = v[i][k] * scale;
            for (j, cell) in row.iter_mut().enumerate() {
                *cell += vik * u[j][k];
            }
        }
    }
    out
}

/// Row-echelon rank with numpy's `max(m, n) * eps * max|a|` tolerance.
#[allow(clippy::needless_range_loop)] // row/row elimination keeps the index math legible
fn rank_grid(mut a: Vec<Vec<f64>>, rows: usize, cols: usize) -> usize {
    if rows == 0 || cols == 0 {
        return 0;
    }
    let max_abs = a
        .iter()
        .flatten()
        .fold(0.0f64, |scale, x| scale.max(x.abs()));
    if max_abs == 0.0 {
        return 0;
    }
    let tol = max_abs * rows.max(cols) as f64 * f64::EPSILON;
    let mut rank = 0;
    let mut pivot_row = 0;
    for col in 0..cols {
        let mut pivot = pivot_row;
        for r in pivot_row + 1..rows {
            if a[r][col].abs() > a[pivot][col].abs() {
                pivot = r;
            }
        }
        if a[pivot][col].abs() <= tol {
            continue;
        }
        a.swap(pivot, pivot_row);
        let lead = a[pivot_row][col];
        for r in 0..rows {
            if r == pivot_row {
                continue;
            }
            let factor = a[r][col] / lead;
            if factor != 0.0 {
                for c in col..cols {
                    a[r][c] -= factor * a[pivot_row][c];
                }
            }
        }
        rank += 1;
        pivot_row += 1;
        if pivot_row == rows {
            break;
        }
    }
    rank
}

/// Binary exponentiation on a square grid; `n == 0` is the identity.
fn pow_grid(a: &[Vec<f64>], n: u64) -> Vec<Vec<f64>> {
    let mut result = identity_grid(a.len());
    let mut base = a.to_vec();
    let mut e = n;
    while e > 0 {
        if e & 1 == 1 {
            result = matmul_grid(&result, &base);
        }
        e >>= 1;
        if e > 0 {
            base = matmul_grid(&base, &base);
        }
    }
    result
}

/// Kronecker product; empty operands keep their zero dimension.
fn kron_grid(a: &Matrix, b: &Matrix) -> Result<Matrix, String> {
    let (ar, ac) = (a.rows(), a.cols());
    let (br, bc) = (b.rows(), b.cols());
    let rows = ar.checked_mul(br).ok_or_else(|| {
        format!("matrix is too large ({ar}x{br} rows exceeds {MAX_MATRIX_CELLS} cells)")
    })?;
    let cols = ac.checked_mul(bc).ok_or_else(|| {
        format!("matrix is too large ({ac}x{bc} cols exceeds {MAX_MATRIX_CELLS} cells)")
    })?;
    let mut out = Matrix::try_new(rows, cols, Value::Na)?;
    for i in 0..ar {
        for j in 0..ac {
            let x = cell_f64(a.get(i, j)).unwrap_or(0.0);
            for k in 0..br {
                for l in 0..bc {
                    let y = cell_f64(b.get(k, l)).unwrap_or(0.0);
                    out.set(i * br + k, j * bc + l, Value::Float(x * y));
                }
            }
        }
    }
    Ok(out)
}

// ── eigenvalues / eigenvectors (slice 39c) ─────────────────────────────
//
// PYNE defers to numpy and keeps `.real`; a faithful port therefore needs a
// complex eigensolver. Everything below is hand-rolled f64 complex arithmetic
// (no external dependency): Hessenberg reduction, complex Givens QR with a
// Wilkinson shift, and a null-space solve for the vectors. Only the real part
// reaches Pine.

#[derive(Clone, Copy, Debug)]
struct Cpx {
    re: f64,
    im: f64,
}

impl Cpx {
    const ZERO: Self = Self { re: 0.0, im: 0.0 };
    const ONE: Self = Self { re: 1.0, im: 0.0 };

    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }

    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }

    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }

    fn scale(self, k: f64) -> Self {
        Self::new(self.re * k, self.im * k)
    }

    fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    fn abs2(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    fn abs(self) -> f64 {
        self.abs2().sqrt()
    }

    fn div(self, o: Self) -> Self {
        let d = o.abs2();
        if d == 0.0 {
            return Self::ZERO;
        }
        Self::new(
            (self.re * o.re + self.im * o.im) / d,
            (self.im * o.re - self.re * o.im) / d,
        )
    }

    fn sqrt(self) -> Self {
        if self.im == 0.0 {
            return if self.re >= 0.0 {
                Self::new(self.re.sqrt(), 0.0)
            } else {
                Self::new(0.0, (-self.re).sqrt())
            };
        }
        let r = self.abs();
        let re = ((r + self.re) / 2.0).sqrt();
        let im = ((r - self.re) / 2.0).sqrt().copysign(self.im);
        Self::new(re, im)
    }
}

fn cpx_identity(n: usize) -> Vec<Vec<Cpx>> {
    (0..n)
        .map(|r| {
            (0..n)
                .map(|c| if r == c { Cpx::ONE } else { Cpx::ZERO })
                .collect()
        })
        .collect()
}

/// Complex Givens rotation zeroing `b`: `G = [[c, s], [-conj(s), c]]` with
/// `c` real, so `G [a, b]^T = [r, 0]^T`.
fn givens(a: Cpx, b: Cpx) -> (f64, Cpx) {
    if b.abs2() == 0.0 {
        return (1.0, Cpx::ZERO);
    }
    if a.abs2() == 0.0 {
        return (0.0, Cpx::ONE);
    }
    let t = (a.abs2() + b.abs2()).sqrt();
    let c = a.abs() / t;
    let s = a.mul(b.conj()).scale(1.0 / (a.abs() * t));
    (c, s)
}

/// Left-multiply rows `i-1, i` by `G` over `[from, to)`.
#[allow(clippy::needless_range_loop)] // the rotation reads both rows at once
fn apply_left(m: &mut [Vec<Cpx>], i: usize, c: f64, s: Cpx, from: usize, to: usize) {
    for k in from..to {
        let a = m[i - 1][k];
        let b = m[i][k];
        m[i - 1][k] = a.scale(c).add(s.mul(b));
        m[i][k] = a.mul(s.conj()).scale(-1.0).add(b.scale(c));
    }
}

/// Right-multiply columns `i-1, i` by `G^H` over `[from, to)`.
#[allow(clippy::needless_range_loop)] // the rotation reads both columns at once
fn apply_right(m: &mut [Vec<Cpx>], i: usize, c: f64, s: Cpx, from: usize, to: usize) {
    for k in from..to {
        let a = m[k][i - 1];
        let b = m[k][i];
        m[k][i - 1] = a.scale(c).add(s.conj().mul(b));
        m[k][i] = a.mul(s).scale(-1.0).add(b.scale(c));
    }
}

/// Similarity-reduce to upper Hessenberg (`A = G A G^H` per rotation).
fn to_hessenberg(h: &mut [Vec<Cpx>], n: usize) {
    for j in 0..n {
        for i in (j + 2..n).rev() {
            let (c, s) = givens(h[i - 1][j], h[i][j]);
            if s.abs2() == 0.0 {
                continue;
            }
            apply_left(h, i, c, s, j, n);
            apply_right(h, i, c, s, 0, n);
        }
    }
}

/// One shifted complex QR step on the leading `n x n` block:
/// `H <- R Q + shift * I` where `Q R = H - shift * I`.
fn qr_step(h: &mut [Vec<Cpx>], n: usize, shift: Cpx) {
    let mut r = vec![vec![Cpx::ZERO; n]; n];
    for i in 0..n {
        for j in 0..n {
            r[i][j] = h[i][j];
        }
        r[i][i] = r[i][i].sub(shift);
    }
    let mut q = cpx_identity(n);
    for j in 0..n {
        for i in (j + 1..n).rev() {
            let (c, s) = givens(r[i - 1][j], r[i][j]);
            if s.abs2() == 0.0 {
                continue;
            }
            apply_left(&mut r, i, c, s, j, n);
            apply_right(&mut q, i, c, s, 0, n);
        }
    }
    for i in 0..n {
        for j in 0..n {
            let mut sum = Cpx::ZERO;
            for k in 0..n {
                sum = sum.add(r[i][k].mul(q[k][j]));
            }
            h[i][j] = sum;
        }
        h[i][i] = h[i][i].add(shift);
    }
}

/// Eigenvalues of the trailing 2x2 block of an `m x m` Hessenberg matrix.
fn trailing_pair(h: &[Vec<Cpx>], m: usize) -> (Cpx, Cpx) {
    let a = h[m - 2][m - 2];
    let b = h[m - 2][m - 1];
    let c = h[m - 1][m - 2];
    let d = h[m - 1][m - 1];
    let tr = a.add(d);
    let det = a.mul(d).sub(b.mul(c));
    let disc = tr.mul(tr).sub(det.scale(4.0)).sqrt();
    (tr.add(disc).scale(0.5), tr.sub(disc).scale(0.5))
}

/// Wilkinson shift: the trailing-2x2 eigenvalue closer to the bottom-right
/// entry.
fn wilkinson_shift(h: &[Vec<Cpx>], m: usize) -> Cpx {
    let (l1, l2) = trailing_pair(h, m);
    let d = h[m - 1][m - 1];
    if l1.sub(d).abs() <= l2.sub(d).abs() {
        l1
    } else {
        l2
    }
}

fn eigenvalues_cpx(a: &[Vec<f64>]) -> Vec<Cpx> {
    let n = a.len();
    if n == 0 {
        return Vec::new();
    }
    let mut h: Vec<Vec<Cpx>> = a
        .iter()
        .map(|row| row.iter().map(|&x| Cpx::new(x, 0.0)).collect())
        .collect();
    to_hessenberg(&mut h, n);
    let mut eig = vec![Cpx::ZERO; n];
    let mut m = n;
    let mut iter = 0usize;
    let max_iter = 2000 + 200 * n;
    while m > 1 {
        let scale = h[m - 2][m - 2].abs() + h[m - 1][m - 1].abs();
        let tol = 1e-14 * scale.max(1e-300);
        if h[m - 1][m - 2].abs() <= tol {
            eig[m - 1] = h[m - 1][m - 1];
            m -= 1;
            iter = 0;
            continue;
        }
        if iter >= max_iter {
            // Non-convergence fallback: keep the trailing 2x2 eigenpairs.
            let (l1, l2) = trailing_pair(&h, m);
            eig[m - 1] = l1;
            eig[m - 2] = l2;
            m -= 2;
            iter = 0;
            continue;
        }
        let shift = wilkinson_shift(&h, m);
        qr_step(&mut h, m, shift);
        iter += 1;
    }
    if m == 1 {
        eig[0] = h[0][0];
    }
    eig
}

/// A unit eigenvector for `lambda`, found by row-reducing `A - lambda I`.
/// The free variable is set to one and back-substituted; the result is then
/// unit-normalised with its largest component made real (LAPACK's phase
/// convention, which keeps conjugate pairs' real parts aligned).
#[allow(clippy::needless_range_loop)] // pivot search/elimination are index-driven
fn eigenvector_cpx(a: &[Vec<f64>], lambda: Cpx) -> Vec<Cpx> {
    let n = a.len();
    let mut m: Vec<Vec<Cpx>> = a
        .iter()
        .enumerate()
        .map(|(i, row)| {
            row.iter()
                .enumerate()
                .map(|(j, &x)| {
                    let v = Cpx::new(x, 0.0);
                    if i == j {
                        v.sub(lambda)
                    } else {
                        v
                    }
                })
                .collect()
        })
        .collect();
    let max_abs = m.iter().flatten().fold(0.0f64, |acc, x| acc.max(x.abs()));
    let tol = 1e-12 * max_abs.max(1.0);
    let mut pivot_cols = Vec::new();
    let mut row = 0usize;
    for col in 0..n {
        let mut piv = row;
        let mut best = 0.0;
        for r in row..n {
            let v = m[r][col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best <= tol {
            continue;
        }
        m.swap(row, piv);
        let lead = m[row][col];
        for r in row + 1..n {
            let factor = m[r][col].div(lead);
            if factor.abs2() != 0.0 {
                for k in col..n {
                    m[r][k] = m[r][k].sub(factor.mul(m[row][k]));
                }
            }
        }
        pivot_cols.push(col);
        row += 1;
        if row == n {
            break;
        }
    }

    let mut is_pivot = vec![false; n];
    for &c in &pivot_cols {
        is_pivot[c] = true;
    }
    let mut v = vec![Cpx::ZERO; n];
    let free = match (0..n).find(|&c| !is_pivot[c]) {
        Some(f) => f,
        None => return v,
    };
    v[free] = Cpx::ONE;
    for (r, &col) in pivot_cols.iter().enumerate().rev() {
        let mut sum = Cpx::ZERO;
        for k in 0..n {
            if k != col {
                sum = sum.add(m[r][k].mul(v[k]));
            }
        }
        v[col] = Cpx::ZERO.sub(sum).div(m[r][col]);
    }

    let norm = v.iter().map(|x| x.abs2()).sum::<f64>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x = x.scale(1.0 / norm);
        }
        let big_abs = v.iter().fold(0.0f64, |acc, x| acc.max(x.abs()));
        if big_abs > 0.0 {
            // LAPACK makes the largest component real; on a near-tie keep the
            // first component so conjugate pairs stay aligned (a 1-ulp
            // magnitude difference must not flip the phase).
            let threshold = big_abs * (1.0 - 1e-12);
            let big = v.iter().position(|x| x.abs() >= threshold).unwrap_or(0);
            let phase = v[big].conj().scale(1.0 / v[big].abs());
            for x in &mut v {
                *x = x.mul(phase);
            }
        }
    }
    v
}

/// Eigenvectors as columns of an `n x n` real grid (PYNE `np.real(vecs)`).
fn eigenvectors_grid(a: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = a.len();
    if n == 0 {
        return Vec::new();
    }
    let eig = eigenvalues_cpx(a);
    let mut grid = vec![vec![0.0; n]; n];
    for (j, &lambda) in eig.iter().enumerate() {
        let v = eigenvector_cpx(a, lambda);
        for (i, x) in v.iter().enumerate() {
            grid[i][j] = x.re;
        }
    }
    grid
}

/// Integer argument that PYNE's `_expect_int` rejects `na` for (indices in
/// mutation/linear-algebra calls, as opposed to the soft accessors).
fn required_int(v: &Value, what: &str, span: Span) -> Result<i64, EvalError> {
    int_arg(v, what, span)?
        .ok_or_else(|| EvalError::at(span, format!("{what} must be int (got na)")))
}

/// Optional index: absent or `na` falls back to `default` (PYNE's
/// `x if len > i and x is not None else default`).
fn optional_int(v: Option<&Value>, default: i64, what: &str, span: Span) -> Result<i64, EvalError> {
    match v {
        None => Ok(default),
        Some(v) => Ok(int_arg(v, what, span)?.unwrap_or(default)),
    }
}

fn array_arg(v: &Value, what: &str, span: Span) -> Result<Vec<Value>, EvalError> {
    match v {
        Value::Array(items) => Ok(items.borrow().clone()),
        other => Err(EvalError::at(
            span,
            format!("{what}: expected an array, got {}", super::type_name(other)),
        )),
    }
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
                return new_matrix(0, 0, Value::Na).map_err(|msg| EvalError::at(span, msg));
            }
            let rows = int_arg(&args[0], "matrix.new rows", span)?;
            let cols = int_arg(&args[1], "matrix.new columns", span)?;
            let (rows, cols) = match (rows, cols) {
                (Some(r), Some(c)) => (r, c),
                // na dimensions → empty matrix (PYNE soft recovery).
                _ => {
                    return new_matrix(0, 0, Value::Na).map_err(|msg| EvalError::at(span, msg));
                }
            };
            if rows < 0 || cols < 0 {
                return Err(EvalError::at(
                    span,
                    format!("matrix.new: rows and columns must be non-negative, got {rows}x{cols}"),
                ));
            }
            let default = args.get(2).cloned().unwrap_or(Value::Na);
            new_matrix(rows as usize, cols as usize, default)
                .map_err(|msg| EvalError::at(span, msg))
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
                let total = m.borrow().sum_all();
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
                    let mut out = Matrix::try_new(m.rows(), other.cols(), Value::Na)
                        .map_err(|msg| EvalError::at(span, msg))?;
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
                    let mut out = Matrix::try_new(m.rows(), m.cols(), Value::Na)
                        .map_err(|msg| EvalError::at(span, msg))?;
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
            let out = m
                .borrow()
                .transpose()
                .map_err(|msg| EvalError::at(span, msg))?;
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
            // PYNE: no numeric cells → 0 (not na).
            Ok(Value::Float(m.borrow().avg_all()))
        }
        "min" | "max" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let pick = if member == "min" {
                m.borrow().min_all()
            } else {
                m.borrow().max_all()
            };
            Ok(match pick {
                Some(x) => Value::Float(x),
                None => Value::Na,
            })
        }
        "sum_all" | "avg_all" | "min_all" | "max_all" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let m = m.borrow();
            Ok(match member {
                "sum_all" => Value::Float(m.sum_all()),
                "avg_all" => Value::Float(m.avg_all()),
                "min_all" => m.min_all().map_or(Value::Na, Value::Float),
                _ => m.max_all().map_or(Value::Na, Value::Float),
            })
        }
        "variance" | "stdev" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let m = m.borrow();
            let stat = if member == "variance" {
                m.variance()
            } else {
                m.stdev()
            };
            Ok(stat.map_or(Value::Na, Value::Float))
        }
        "sum_row" | "sum_col" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 2, 2, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let index = required_int(&args[1], &format!("{what} index"), span)?;
            let m = m.borrow();
            let (len, label) = if member == "sum_row" {
                (m.rows(), "row")
            } else {
                (m.cols(), "column")
            };
            if index < 0 || index as usize >= len {
                return Err(EvalError::at(
                    span,
                    format!("{what}: {label} index {index} out of range ({label}s {len})"),
                ));
            }
            let total = if member == "sum_row" {
                m.sum_row(index as usize)
            } else {
                m.sum_col(index as usize)
            };
            Ok(Value::Float(total))
        }
        // ── slice 39c: row / column helpers ────────────────────────────
        "copy_row" | "copy_col" | "avg_row" | "avg_col" | "min_row" | "min_col" | "max_row"
        | "max_col" | "mode_row" | "mode_col" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 2, 2, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let index = required_int(&args[1], &format!("{what} index"), span)?;
            let m = m.borrow();
            let (len, label) = if member.ends_with("_row") {
                (m.rows(), "row")
            } else {
                (m.cols(), "column")
            };
            if index < 0 || index as usize >= len {
                return Err(EvalError::at(
                    span,
                    format!("{what}: {label} index {index} out of range ({label}s {len})"),
                ));
            }
            let i = index as usize;
            Ok(match member {
                "copy_row" => Value::Array(Rc::new(RefCell::new(m.copy_row(i)))),
                "copy_col" => Value::Array(Rc::new(RefCell::new(m.copy_col(i)))),
                "avg_row" => Value::Float(m.avg_row(i)),
                "avg_col" => Value::Float(m.avg_col(i)),
                "min_row" => m.min_row(i).map_or(Value::Na, Value::Float),
                "min_col" => m.min_col(i).map_or(Value::Na, Value::Float),
                "max_row" => m.max_row(i).map_or(Value::Na, Value::Float),
                "max_col" => m.max_col(i).map_or(Value::Na, Value::Float),
                "mode_row" => m.mode_row(i),
                _ => m.mode_col(i),
            })
        }
        "fill_row" | "fill_col" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 3, 3, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let index = required_int(&args[1], &format!("{what} index"), span)?;
            let value = args[2].clone();
            let mut m = m.borrow_mut();
            let (len, label) = if member == "fill_row" {
                (m.rows(), "row")
            } else {
                (m.cols(), "column")
            };
            if index < 0 || index as usize >= len {
                return Err(EvalError::at(
                    span,
                    format!("{what}: {label} index {index} out of range ({label}s {len})"),
                ));
            }
            if member == "fill_row" {
                m.fill_row(index as usize, value);
            } else {
                m.fill_col(index as usize, value);
            }
            Ok(Value::Na)
        }
        "fill_diagonal" => {
            arity("matrix.fill_diagonal", args, 2, 2, span)?;
            let m = expect_matrix(&args[0], "matrix.fill_diagonal", span)?;
            let value = args[1].clone();
            m.borrow_mut().fill_diagonal(value);
            Ok(Value::Na)
        }
        "reverse_rows" | "reverse_cols" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let mut m = m.borrow_mut();
            if member == "reverse_rows" {
                m.reverse_rows();
            } else {
                m.reverse_cols();
            }
            Ok(Value::Na)
        }
        "sort_indices" => {
            arity("matrix.sort_indices", args, 1, 4, span)?;
            let m = expect_matrix(&args[0], "matrix.sort_indices", span)?;
            let column = optional_int(args.get(1), 0, "matrix.sort_indices column", span)?;
            let reverse = args
                .get(2)
                .is_some_and(super::builtins::array_is_descending);
            let field = args.get(3).cloned();
            let m = m.borrow();
            if m.rows() > 0 && (column < 0 || column as usize >= m.cols()) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "matrix.sort_indices: column index {column} out of range (columns {})",
                        m.cols()
                    ),
                ));
            }
            let idx = m.sort_indices(column.max(0) as usize, reverse, field.as_ref());
            let out: Vec<Value> = idx.into_iter().map(Value::Int).collect();
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
        // ── slice 36a: predicates and reductions ────────────────────────
        "is_zero" | "is_identity" | "is_square" | "is_diagonal" | "is_antidiagonal"
        | "is_symmetric" | "is_antisymmetric" | "is_triangular" | "is_binary" | "is_stochastic" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            let m = m.borrow();
            let b = match member {
                "is_zero" => m.is_zero(),
                "is_identity" => m.is_identity(),
                "is_square" => m.is_square(),
                "is_diagonal" => m.is_diagonal(),
                "is_antidiagonal" => m.is_antidiagonal(),
                "is_symmetric" => m.is_symmetric(),
                "is_antisymmetric" => m.is_antisymmetric(),
                "is_triangular" => m.is_triangular(),
                "is_binary" => m.is_binary(),
                _ => m.is_stochastic(),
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
        // ── slice 35a: row / column mutation ────────────────────────────
        "add_row" => {
            arity("matrix.add_row", args, 1, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.add_row", span)?;
            let (index, data): (Option<i64>, Option<Vec<Value>>) = match args.len() {
                1 => (None, None),
                2 => match &args[1] {
                    Value::Array(items) => (None, Some(items.borrow().clone())),
                    other => (Some(required_int(other, "matrix.add_row row", span)?), None),
                },
                _ => (
                    Some(required_int(&args[1], "matrix.add_row row", span)?),
                    Some(array_arg(&args[2], "matrix.add_row", span)?),
                ),
            };
            let mut m = m.borrow_mut();
            let row = data.unwrap_or_else(|| vec![Value::Na; m.cols()]);
            m.add_row(row, index)
                .map_err(|e| EvalError::at(span, format!("matrix.add_row: {e}")))?;
            Ok(Value::Na)
        }
        "add_col" => {
            arity("matrix.add_col", args, 1, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.add_col", span)?;
            let (index, data): (Option<i64>, Option<Vec<Value>>) = match args.len() {
                1 => (None, None),
                2 => match &args[1] {
                    Value::Array(items) => (None, Some(items.borrow().clone())),
                    other => (
                        Some(required_int(other, "matrix.add_col column", span)?),
                        None,
                    ),
                },
                _ => (
                    Some(required_int(&args[1], "matrix.add_col column", span)?),
                    Some(array_arg(&args[2], "matrix.add_col", span)?),
                ),
            };
            let mut m = m.borrow_mut();
            let col = data.unwrap_or_else(|| vec![Value::Na; m.rows()]);
            m.add_col(col, index)
                .map_err(|e| EvalError::at(span, format!("matrix.add_col: {e}")))?;
            Ok(Value::Na)
        }
        "remove_row" => {
            arity("matrix.remove_row", args, 2, 2, span)?;
            let m = expect_matrix(&args[0], "matrix.remove_row", span)?;
            let index = required_int(&args[1], "matrix.remove_row index", span)?;
            m.borrow_mut()
                .remove_row(index)
                .map_err(|e| EvalError::at(span, format!("matrix.remove_row: {e}")))?;
            Ok(Value::Na)
        }
        "remove_col" => {
            arity("matrix.remove_col", args, 2, 2, span)?;
            let m = expect_matrix(&args[0], "matrix.remove_col", span)?;
            let index = required_int(&args[1], "matrix.remove_col index", span)?;
            m.borrow_mut()
                .remove_col(index)
                .map_err(|e| EvalError::at(span, format!("matrix.remove_col: {e}")))?;
            Ok(Value::Na)
        }
        "swap_rows" => {
            arity("matrix.swap_rows", args, 3, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.swap_rows", span)?;
            let r1 = required_int(&args[1], "matrix.swap_rows row1", span)?;
            let r2 = required_int(&args[2], "matrix.swap_rows row2", span)?;
            m.borrow_mut()
                .swap_rows(r1, r2)
                .map_err(|e| EvalError::at(span, format!("matrix.swap_rows: {e}")))?;
            Ok(Value::Na)
        }
        "swap_columns" => {
            arity("matrix.swap_columns", args, 3, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.swap_columns", span)?;
            let c1 = required_int(&args[1], "matrix.swap_columns col1", span)?;
            let c2 = required_int(&args[2], "matrix.swap_columns col2", span)?;
            m.borrow_mut()
                .swap_cols(c1, c2)
                .map_err(|e| EvalError::at(span, format!("matrix.swap_columns: {e}")))?;
            Ok(Value::Na)
        }
        // ── slice 35a: shape ────────────────────────────────────────────
        "reshape" => {
            arity("matrix.reshape", args, 3, 3, span)?;
            let m = expect_matrix(&args[0], "matrix.reshape", span)?;
            let rows = required_int(&args[1], "matrix.reshape rows", span)?;
            let cols = required_int(&args[2], "matrix.reshape columns", span)?;
            if rows < 0 || cols < 0 {
                return Err(EvalError::at(
                    span,
                    format!(
                        "matrix.reshape: rows and columns must be non-negative, got {rows}x{cols}"
                    ),
                ));
            }
            let out = m
                .borrow()
                .reshape(rows as usize, cols as usize)
                .map_err(|e| EvalError::at(span, format!("matrix.reshape: {e}")))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "concat" => {
            arity("matrix.concat", args, 2, 3, span)?;
            let a = expect_matrix(&args[0], "matrix.concat", span)?;
            let b = expect_matrix(&args[1], "matrix.concat", span)?;
            let axis = match args.get(2) {
                None => 0,
                Some(v) => required_int(v, "matrix.concat axis", span)?,
            };
            if axis != 0 && axis != 1 {
                return Err(EvalError::at(
                    span,
                    format!("matrix.concat: axis must be 0 (rows) or 1 (columns), got {axis}"),
                ));
            }
            let out = a
                .borrow()
                .concat(&b.borrow(), axis)
                .map_err(|e| EvalError::at(span, format!("matrix.concat: {e}")))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "submatrix" => {
            arity("matrix.submatrix", args, 1, 5, span)?;
            let m = expect_matrix(&args[0], "matrix.submatrix", span)?;
            let m = m.borrow();
            let from_row = optional_int(args.get(1), 0, "matrix.submatrix from_row", span)?;
            let to_row = optional_int(
                args.get(2),
                m.rows() as i64,
                "matrix.submatrix to_row",
                span,
            )?;
            let from_col = optional_int(args.get(3), 0, "matrix.submatrix from_col", span)?;
            let to_col = optional_int(
                args.get(4),
                m.cols() as i64,
                "matrix.submatrix to_col",
                span,
            )?;
            let (rows, cols) = (m.rows() as i64, m.cols() as i64);
            if !(0 <= from_row && from_row <= to_row && to_row <= rows) {
                return Err(EvalError::at(
                    span,
                    format!("matrix.submatrix: invalid row range {from_row}:{to_row}"),
                ));
            }
            if !(0 <= from_col && from_col <= to_col && to_col <= cols) {
                return Err(EvalError::at(
                    span,
                    format!("matrix.submatrix: invalid column range {from_col}:{to_col}"),
                ));
            }
            let out = m
                .submatrix(
                    from_row as usize,
                    to_row as usize,
                    from_col as usize,
                    to_col as usize,
                )
                .map_err(|msg| EvalError::at(span, format!("matrix.submatrix: {msg}")))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "reverse" => {
            arity("matrix.reverse", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.reverse", span)?;
            m.borrow_mut().reverse();
            Ok(Value::Na)
        }
        "sort" => {
            arity("matrix.sort", args, 1, 4, span)?;
            let m = expect_matrix(&args[0], "matrix.sort", span)?;
            let column = optional_int(args.get(1), 0, "matrix.sort column", span)?;
            let reverse = args
                .get(2)
                .is_some_and(super::builtins::array_is_descending);
            let field = args.get(3).cloned();
            let mut m = m.borrow_mut();
            if m.rows() > 0 && (column < 0 || column as usize >= m.cols()) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "matrix.sort: column index {column} out of range (columns {})",
                        m.cols()
                    ),
                ));
            }
            m.sort_rows(column.max(0) as usize, reverse, field.as_ref());
            Ok(Value::Na)
        }
        // ── slice 35a: statistics ───────────────────────────────────────
        "median" => {
            arity("matrix.median", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.median", span)?;
            Ok(match m.borrow().median() {
                Some(x) => Value::Float(x),
                None => Value::Na,
            })
        }
        "mode" | "mode_all" => {
            let what = format!("matrix.{member}");
            arity(&what, args, 1, 1, span)?;
            let m = expect_matrix(&args[0], &what, span)?;
            Ok(m.borrow().mode())
        }
        "trace" => {
            arity("matrix.trace", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.trace", span)?;
            Ok(Value::Float(m.borrow().trace()))
        }
        // ── slice 35a: linear algebra ───────────────────────────────────
        "det" => {
            arity("matrix.det", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.det", span)?;
            let m = m.borrow();
            if !m.is_square() {
                return Err(EvalError::at(span, "matrix.det requires a square matrix"));
            }
            Ok(Value::Float(det_grid(float_grid(&m))))
        }
        "inv" => {
            arity("matrix.inv", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.inv", span)?;
            let m = m.borrow();
            if !m.is_square() {
                return Err(EvalError::at(span, "matrix.inv requires a square matrix"));
            }
            let out = inv_grid(&float_grid(&m)).ok_or_else(|| {
                EvalError::at(span, "matrix.inv: matrix is singular (not invertible)")
            })?;
            let out = from_grid(out).map_err(|msg| EvalError::at(span, msg))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "pinv" => {
            arity("matrix.pinv", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.pinv", span)?;
            let m = m.borrow();
            // The pseudoinverse is n x m; an empty operand keeps both dims.
            if m.rows() == 0 || m.cols() == 0 {
                let out = Matrix::try_new(m.cols(), m.rows(), Value::Na)
                    .map_err(|msg| EvalError::at(span, msg))?;
                return Ok(Value::Matrix(Rc::new(RefCell::new(out))));
            }
            let out = pinv_grid(&float_grid(&m));
            let out = from_grid(out).map_err(|msg| EvalError::at(span, msg))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "rank" => {
            arity("matrix.rank", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.rank", span)?;
            let m = m.borrow();
            let rank = rank_grid(float_grid(&m), m.rows(), m.cols());
            Ok(Value::Int(rank as i64))
        }
        "kron" => {
            arity("matrix.kron", args, 2, 2, span)?;
            let a = expect_matrix(&args[0], "matrix.kron", span)?;
            let b = expect_matrix(&args[1], "matrix.kron", span)?;
            let out =
                kron_grid(&a.borrow(), &b.borrow()).map_err(|msg| EvalError::at(span, msg))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        "pow" => {
            arity("matrix.pow", args, 2, 2, span)?;
            let m = expect_matrix(&args[0], "matrix.pow", span)?;
            let n = required_int(&args[1], "matrix.pow exponent", span)?;
            if n < 0 {
                return Err(EvalError::at(
                    span,
                    "matrix.pow exponent must be non-negative",
                ));
            }
            let m = m.borrow();
            if !m.is_square() {
                return Err(EvalError::at(span, "matrix.pow requires a square matrix"));
            }
            let out = pow_grid(&float_grid(&m), n as u64);
            let out = from_grid(out).map_err(|msg| EvalError::at(span, msg))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        // ── slice 39c: eigen kernels ────────────────────────────────────
        "eigenvalues" => {
            arity("matrix.eigenvalues", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.eigenvalues", span)?;
            let m = m.borrow();
            if !m.is_square() {
                return Err(EvalError::at(
                    span,
                    "matrix.eigenvalues requires a square matrix",
                ));
            }
            let out: Vec<Value> = eigenvalues_cpx(&float_grid(&m))
                .into_iter()
                .map(|z| Value::Float(z.re))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
        "eigenvectors" => {
            arity("matrix.eigenvectors", args, 1, 1, span)?;
            let m = expect_matrix(&args[0], "matrix.eigenvectors", span)?;
            let m = m.borrow();
            if !m.is_square() {
                return Err(EvalError::at(
                    span,
                    "matrix.eigenvectors requires a square matrix",
                ));
            }
            let grid = eigenvectors_grid(&float_grid(&m));
            let out = from_grid(grid).map_err(|msg| EvalError::at(span, msg))?;
            Ok(Value::Matrix(Rc::new(RefCell::new(out))))
        }
        other => Err(EvalError::at(
            span,
            format!("unknown matrix builtin `matrix.{other}`"),
        )),
    }
}
