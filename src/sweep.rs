// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 5b: parameter-sweep support.
//!
//! A sweep evaluates one script over a cartesian product of input overrides
//! and returns a `Send` row per cell. Overrides key on the input's `title`
//! (the positional `defval` companion slot), because Pine inputs have no
//! other stable user-facing key. Inputs without a `title` are **not**
//! sweepable and silently keep their `defval`.
//!
//! Override semantics: an override **replaces the defval** before coercion,
//! so every `input.*` knob (type coercion, `na` handling, error spans) behaves
//! exactly as if the script had been written with the override as its literal
//! defval. A wrong-typed override errors exactly like a wrong-typed defval.
//! No override → behaviour is byte-identical to a run without overrides.
//!
//! Row order is deterministic: the grid is expanded in lexicographic order of
//! axis declaration, last axis varying fastest, and `sweep_ir` /
//! `sweep_ir_parallel` both preserve that order regardless of thread interleaving.

use crate::eval::{EvalError, EvalOutput, Value};

/// One scalar override / grid axis value. Deliberately `Send + Sync` — never
/// carries an `Rc`, so a grid can cross threads freely.
#[derive(Clone, Debug, PartialEq)]
pub enum InputScalar {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// `#rrggbb` / `#rrggbbaa` literal text (same representation as `Value::Color`).
    Color(String),
}

impl InputScalar {
    /// The value this scalar maps to when used as a defval.
    pub(crate) fn to_value(&self) -> Value {
        match self {
            InputScalar::Int(i) => Value::Int(*i),
            InputScalar::Float(f) => Value::Float(*f),
            InputScalar::Bool(b) => Value::Bool(*b),
            InputScalar::Str(s) => Value::Str(std::rc::Rc::from(s.as_str())),
            InputScalar::Color(s) => Value::Color(std::rc::Rc::from(s.as_str())),
        }
    }
}

/// A per-bar output value, flattened to owned scalars so rows stay `Send`.
/// Non-numeric, non-string shapes (series, arrays, UDTs, …) collapse to [`SweepScalar::Other`].
#[derive(Clone, Debug, PartialEq)]
pub enum SweepScalar {
    Num(f64),
    Str(String),
    Bool(bool),
    Na,
    Other,
}

fn value_to_scalar(v: &Value) -> SweepScalar {
    match v {
        Value::Int(i) => SweepScalar::Num(*i as f64),
        Value::Float(f) => SweepScalar::Num(*f),
        Value::Bool(b) => SweepScalar::Bool(*b),
        Value::Str(s) => SweepScalar::Str(s.to_string()),
        Value::Na => SweepScalar::Na,
        _ => SweepScalar::Other,
    }
}

/// Strategy aggregates, flattened out of [`crate::eval::StrategyResult`].
/// Per-trade detail is intentionally dropped (trade ids are `Rc<str>` in the
/// engine); sweeps consume aggregates and the equity curve.
#[derive(Clone, Debug, PartialEq)]
pub struct StrategySummary {
    pub initial_capital: f64,
    pub net_profit: f64,
    pub gross_profit: f64,
    pub gross_loss: f64,
    pub open_profit: f64,
    pub final_equity: f64,
    pub closed_trades: usize,
    pub open_trades: usize,
    pub win_trades: usize,
    pub loss_trades: usize,
    pub equity_curve: Vec<f64>,
}

impl From<&crate::eval::StrategyResult> for StrategySummary {
    fn from(r: &crate::eval::StrategyResult) -> Self {
        StrategySummary {
            initial_capital: r.initial_capital,
            net_profit: r.net_profit,
            gross_profit: r.gross_profit,
            gross_loss: r.gross_loss,
            open_profit: r.open_profit,
            final_equity: r.final_equity,
            closed_trades: r.closed_trades,
            open_trades: r.open_trades,
            win_trades: r.win_trades,
            loss_trades: r.loss_trades,
            equity_curve: r.equity_curve.clone(),
        }
    }
}

/// What a sweep keeps from one run. Plot/line/label/table records are dropped
/// (they carry `Value` payloads); use a single run via `eval_bars_ir` when you
/// need them. `values` preserves the interpreter's per-bar value order
/// (one entry per bar — the statement value pushed per bar).
#[derive(Clone, Debug, PartialEq)]
pub struct SweepSummary {
    /// Per-bar statement values, one entry per bar (see `EvalOutput::values`).
    pub values: Vec<SweepScalar>,
    /// Number of plot-family records emitted (plots carry `Value` payloads and are dropped).
    pub plot_records: usize,
    /// Strategy aggregates, present iff the script declared `strategy(...)`.
    pub strategy: Option<StrategySummary>,
}

impl From<&EvalOutput> for SweepSummary {
    fn from(o: &EvalOutput) -> Self {
        SweepSummary {
            values: o.values.iter().map(value_to_scalar).collect(),
            plot_records: o.plots.len(),
            strategy: o.strategy.as_ref().map(StrategySummary::from),
        }
    }
}

/// One grid cell's outcome. A failing cell never aborts the grid; the error
/// (with span) is captured per row.
#[derive(Debug)]
pub struct SweepRow {
    /// `(title, value)` pairs in axis declaration order.
    pub params: Vec<(String, InputScalar)>,
    pub outcome: Result<SweepSummary, EvalError>,
}

/// A sweep: one axis per overridden input, keyed by the input's `title`.
#[derive(Clone, Debug, Default)]
pub struct SweepSpec {
    /// `(title, values)`; the grid is the cartesian product, axes in
    /// declaration order, last axis varying fastest. Empty axes make an
    /// empty grid.
    pub grid: Vec<(String, Vec<InputScalar>)>,
}

impl SweepSpec {
    /// All grid cells in deterministic order (last axis fastest).
    pub fn cells(&self) -> Vec<Vec<(String, InputScalar)>> {
        let mut cells = vec![Vec::new()];
        for (name, values) in &self.grid {
            let mut next = Vec::with_capacity(cells.len() * values.len().max(1));
            if values.is_empty() {
                return Vec::new();
            }
            for cell in &cells {
                for v in values {
                    let mut c = cell.clone();
                    c.push((name.clone(), v.clone()));
                    next.push(c);
                }
            }
            cells = next;
        }
        cells
    }
}

/// Run one cell: fresh module-free path — lowers inside `eval_bars_ir_with_timeframe_and_options`.
fn run_cell(
    module: Option<&crate::ir::Module>,
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Result<SweepSummary, EvalError> {
    let out = match module {
        // Reuse a pre-lowered module when the caller provides one.
        Some(m) => crate::ir::eval_bars_module(m, bars, timeframe, options)?,
        None => {
            crate::ir::eval_bars_ir_with_timeframe_and_options(script, bars, timeframe, options)?
        }
    };
    Ok(SweepSummary::from(&out))
}

fn options_for_cell(
    base: &crate::eval::EvalOptions,
    cell: &[(String, InputScalar)],
) -> crate::eval::EvalOptions {
    let mut opts = base.clone();
    opts.input_overrides = cell.iter().cloned().collect();
    opts
}

/// Sequential sweep over the grid. Lowers once; every cell reuses the
/// lowered module (per-run sessions are fresh by construction).
pub fn sweep_ir(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    spec: &SweepSpec,
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Vec<SweepRow> {
    let cells = spec.cells();
    let module = crate::ir::lower_script_bars(script).ok();
    cells
        .into_iter()
        .map(|cell| {
            let opts = options_for_cell(options, &cell);
            let outcome = run_cell(module.as_ref(), script, bars, timeframe, &opts);
            SweepRow {
                params: cell,
                outcome,
            }
        })
        .collect()
}

#[cfg(feature = "parallel")]
mod parallel {
    use super::*;

    /// Parallel sweep over the grid behind the `parallel` cargo feature.
    ///
    /// Cells are dynamically work-stolen across the rayon pool. Each worker
    /// lowers the script once (`map_init`) and reuses that module for every
    /// cell it runs; lowering is a small fraction of a cell, but this removes
    /// one redundant lowering per cell and matches the sequential path.
    /// Rows keep deterministic grid order (index-ordered collect).
    pub fn sweep_ir_parallel(
        script: &crate::ast::Script,
        bars: &[crate::eval::Bar],
        spec: &SweepSpec,
        timeframe: &str,
        options: &crate::eval::EvalOptions,
    ) -> Vec<SweepRow> {
        use rayon::prelude::*;

        let cells = spec.cells();
        // Dynamic work stealing beats static chunking for uneven cell costs.
        // `map_init` runs the init closure once per worker thread (not per
        // cell), so a thread's module is built and dropped on the same thread.
        cells
            .par_iter()
            .map_init(
                || crate::ir::lower_script_bars(script).ok(),
                |module, cell| {
                    let opts = options_for_cell(options, cell);
                    let outcome = run_cell(module.as_ref(), script, bars, timeframe, &opts);
                    SweepRow {
                        params: cell.clone(),
                        outcome,
                    }
                },
            )
            .collect()
    }
}

/// Compiled-backend sweep (phase 7b probe). Each cell gets the script
/// specialized with the cell's overrides (`input.*` → literal constants),
/// is lowered and compiled (Cranelift), and run through the tier-1 backend.
/// Falls back is *not* applied: a cell whose specialized module is not
/// tier-1 eligible yields an `Err` row (the caller decides what to do),
/// matching how `Auto`/`Compiled` behave; row order matches `sweep_ir`.
#[cfg(feature = "jit")]
pub fn sweep_ir_compiled(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    spec: &SweepSpec,
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Vec<SweepRow> {
    let cells = spec.cells();
    cells
        .into_iter()
        .map(|cell| {
            let outcome = (|| {
                let specialized = crate::specialize::specialize_inputs(script, &cell);
                let module = crate::ir::lower_script_bars(&specialized).map_err(EvalError::from)?;
                crate::ir::verify(&module).map_err(EvalError::from)?;
                let compiled = crate::jit::CompiledModule::compile(&module)?;
                let mut opts = options_for_cell(options, &cell);
                // The constants are baked in; overrides would double-apply.
                opts.input_overrides.clear();
                let out = compiled.run(bars, timeframe, &opts)?;
                Ok(SweepSummary::from(&out))
            })();
            SweepRow {
                params: cell,
                outcome,
            }
        })
        .collect()
}

#[cfg(all(feature = "jit", feature = "parallel"))]
mod compiled_parallel {
    //! Parallel compiled sweep: cells are independent (each specializes,
    //! lowers, compiles and runs its own module), so a plain `par_iter`
    //! with ordered collection matches `sweep_ir_parallel`'s contract:
    //! deterministic grid order, per-cell errors become `Err` rows.
    use super::*;

    pub fn sweep_ir_compiled_parallel(
        script: &crate::ast::Script,
        bars: &[crate::eval::Bar],
        spec: &SweepSpec,
        timeframe: &str,
        options: &crate::eval::EvalOptions,
    ) -> Vec<SweepRow> {
        use rayon::prelude::*;

        let cells = spec.cells();
        cells
            .par_iter()
            .map(|cell| {
                let outcome = (|| {
                    let specialized = crate::specialize::specialize_inputs(script, cell);
                    let module =
                        crate::ir::lower_script_bars(&specialized).map_err(EvalError::from)?;
                    crate::ir::verify(&module).map_err(EvalError::from)?;
                    let compiled = crate::jit::CompiledModule::compile(&module)?;
                    let mut opts = options_for_cell(options, cell);
                    opts.input_overrides.clear();
                    let out = compiled.run(bars, timeframe, &opts)?;
                    Ok(SweepSummary::from(&out))
                })();
                SweepRow {
                    params: cell.clone(),
                    outcome,
                }
            })
            .collect()
    }
}

#[cfg(all(feature = "jit", feature = "parallel"))]
pub use compiled_parallel::sweep_ir_compiled_parallel;

/// Compile the script **once** for the whole grid and run one instance per
/// cell, feeding the `input.*` values for that cell through the runtime
/// parameter block ([`crate::jit::CompiledModule::run_with_params`]) instead
/// of recompiling per cell.
///
/// Row-compatible with [`sweep_ir`]/[`sweep_ir_compiled`]: identical grid
/// order (last axis fastest); ineligible scripts — or cells with a non-numeric
/// axis (`Str`/`Color`) — produce `Err` rows and never abort the grid; the
/// caller picks the fallback (typically [`sweep_ir`]), mirroring
/// `Auto` vs `Compiled` semantics. Parameter slots follow axis declaration
/// order (slot *i* = `grid[i].0`). SMA windows are the only runtime-length
/// feature (`TaSmaDyn`); any `ta.sma` length is fine, `ta.ema`/`ta.rsi`
/// stay constant-length.
#[cfg(feature = "jit")]
pub fn sweep_ir_compiled_params(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    spec: &SweepSpec,
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Vec<SweepRow> {
    let axes: Vec<String> = spec.grid.iter().map(|(t, _)| t.clone()).collect();
    let specialized = crate::specialize::specialize_inputs_dynamic(script, &axes);
    let compiled = build_params_module(&specialized);
    let cells = spec.cells();
    match compiled {
        Err(e) => cells
            .into_iter()
            .map(|cell| SweepRow {
                params: cell,
                outcome: Err(EvalError {
                    message: e.message.clone(),
                    span: e.span,
                }),
            })
            .collect(),
        Ok(compiled) => cells
            .into_iter()
            .map(|cell| {
                let outcome = cell_params(&cell).and_then(|params| {
                    let out = compiled.run_with_params(bars, timeframe, options, &params)?;
                    Ok(SweepSummary::from(&out))
                });
                SweepRow {
                    params: cell,
                    outcome,
                }
            })
            .collect(),
    }
}

#[cfg(feature = "jit")]
fn build_params_module(
    specialized: &crate::ast::Script,
) -> Result<crate::jit::CompiledModule, EvalError> {
    let module = crate::ir::lower_script_bars(specialized).map_err(EvalError::from)?;
    crate::ir::verify(&module).map_err(EvalError::from)?;
    Ok(crate::jit::CompiledModule::compile(&module)?)
}

#[cfg(feature = "jit")]
fn cell_params(cell: &[(String, InputScalar)]) -> Result<Vec<f64>, EvalError> {
    cell.iter()
        .map(|(title, v)| match v {
            InputScalar::Int(i) => Ok(*i as f64),
            InputScalar::Float(f) => Ok(*f),
            InputScalar::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            other => Err(EvalError {
                message: format!(
                    "axis `{title}`: compiled parametrized sweeps support numeric axes only (got {other:?})"
                ),
                span: None,
            }),
        })
        .collect()
}

#[cfg(all(feature = "jit", feature = "parallel"))]
mod compiled_params_parallel {
    use super::*;

    /// Parallel variant of [`sweep_ir_compiled_params`]. The compiled module
    /// is not `Sync` (Cranelift internals), so **each rayon worker compiles
    /// its own copy once per sweep**, not once per cell; per-cell state lives
    /// entirely inside `run_with_params` (fresh `RunState` per call), so no
    /// synchronization is needed beyond that. Row order matches `sweep_ir`;
    /// row-compatible with [`sweep_ir_compiled_params`].
    pub fn sweep_ir_compiled_params_parallel(
        script: &crate::ast::Script,
        bars: &[crate::eval::Bar],
        spec: &SweepSpec,
        timeframe: &str,
        options: &crate::eval::EvalOptions,
    ) -> Vec<SweepRow> {
        use rayon::prelude::*;

        let axes: Vec<String> = spec.grid.iter().map(|(t, _)| t.clone()).collect();
        let specialized = crate::specialize::specialize_inputs_dynamic(script, &axes);
        let cells = spec.cells();
        // CompiledModule is not Sync (Cranelift internals), so each rayon
        // worker builds its own copy, once per sweep (not once per cell).
        // Cells are then independent: each run owns its `RunState`.
        cells
            .into_par_iter()
            .map_init(
                || super::build_params_module(&specialized),
                |module, cell| {
                    let outcome = super::cell_params(&cell).and_then(|params| {
                        let out = module
                            .as_ref()
                            .map_err(|e| EvalError {
                                message: e.message.clone(),
                                span: e.span,
                            })
                            .and_then(|m| m.run_with_params(bars, timeframe, options, &params))?;
                        Ok(SweepSummary::from(&out))
                    });
                    SweepRow {
                        params: cell,
                        outcome,
                    }
                },
            )
            .collect()
    }
}

#[cfg(all(feature = "jit", feature = "parallel"))]
pub use compiled_params_parallel::sweep_ir_compiled_params_parallel;

#[cfg(feature = "parallel")]
pub use parallel::sweep_ir_parallel;

// Sweep rows are plain data; a cell must be safe to ferry across threads.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    const fn assert_send<T: Send>() {}
    assert_send_sync::<InputScalar>();
    assert_send::<SweepScalar>();
    assert_send::<StrategySummary>();
    assert_send::<SweepSummary>();
    assert_send::<SweepRow>();
    assert_send::<SweepSpec>();
};
