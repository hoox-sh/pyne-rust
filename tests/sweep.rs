// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 5b: `input.*` sweep overrides (Stage 1) and the sweep API (Stage 3).
//! Every override case runs on **both** engines and asserts parity.

use pyne::eval::{eval_bars_full_with_timeframe_and_options, EvalError, EvalOutput, Value};
use pyne::eval::{Bar, EvalOptions};
use pyne::ir::eval_bars_ir_with_timeframe_and_options;
use pyne::parser::parse;
use pyne::sweep::{InputScalar, SweepScalar, SweepSpec};

fn bars4() -> Vec<Bar> {
    [10.0, 20.0, 30.0, 40.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            Bar::new(
                c,
                c + 1.5,
                c - 1.5,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn opts(overrides: &[(&str, InputScalar)]) -> EvalOptions {
    EvalOptions {
        input_overrides: overrides
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        ..EvalOptions::default()
    }
}

fn run_both(
    src: &str,
    bars: &[Bar],
    overrides: &[(&str, InputScalar)],
) -> (Result<EvalOutput, EvalError>, Result<EvalOutput, EvalError>) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let o = opts(overrides);
    (
        eval_bars_full_with_timeframe_and_options(&script, bars, "D", &o),
        eval_bars_ir_with_timeframe_and_options(&script, bars, "D", &o),
    )
}

fn norm(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(norm).collect();
            format!("[{}]", inner.join(","))
        }
        other => format!("{other}"),
    }
}

fn both_ok(src: &str, overrides: &[(&str, InputScalar)]) -> (Vec<Value>, Vec<Value>) {
    let bars = bars4();
    let (i, r) = run_both(src, &bars, overrides);
    match (i, r) {
        (Ok(i), Ok(r)) => {
            let a: Vec<String> = i.values.iter().map(norm).collect();
            let b: Vec<String> = r.values.iter().map(norm).collect();
            assert_eq!(a, b, "engine parity mismatch for {src:?}");
            (i.values, r.values)
        }
        (a, b) => panic!("engine mismatch for {src:?}:\ninterp={a:?}\nir={b:?}"),
    }
}

fn both_err(src: &str, overrides: &[(&str, InputScalar)]) -> (String, String) {
    let bars = bars4();
    let (i, r) = run_both(src, &bars, overrides);
    match (i, r) {
        (Err(i), Err(r)) => (i.to_string(), r.to_string()),
        (a, b) => panic!("expected both engines to error for {src:?}:\ninterp={a:?}\nir={b:?}"),
    }
}

#[test]
fn override_beats_defval() {
    let (i, _) = both_ok(
        "input.int(14, \"Length\")\n",
        &[("Length", InputScalar::Int(9))],
    );
    assert_eq!(i, vec![Value::Int(9); 4]);
}

#[test]
fn no_override_is_byte_identical() {
    let (i, r) = both_ok("input.int(14, \"Length\")\n", &[]);
    assert_eq!(i, vec![Value::Int(14); 4]);
    assert_eq!(i, r);
}

#[test]
fn override_int_accepts_integral_float() {
    let (i, _) = both_ok(
        "input.int(14, \"Length\")\n",
        &[("Length", InputScalar::Float(9.0))],
    );
    assert_eq!(i, vec![Value::Int(9); 4]);
}

#[test]
fn override_float_coerces_int() {
    let (i, _) = both_ok(
        "input.float(0.5, \"Gain\")\n",
        &[("Gain", InputScalar::Int(3))],
    );
    assert_eq!(i, vec![Value::Float(3.0); 4]);
}

#[test]
fn override_bool_and_string() {
    let (i, _) = both_ok(
        "input.bool(false, \"Flag\")\n",
        &[("Flag", InputScalar::Bool(true))],
    );
    assert_eq!(i, vec![Value::Bool(true); 4]);
    let (i, _) = both_ok(
        "input.string(\"abc\", \"Name\")\n",
        &[("Name", InputScalar::Str("xyz".into()))],
    );
    assert_eq!(i, vec![Value::Str(std::rc::Rc::from("xyz")); 4]);
}

#[test]
fn override_color_passthrough() {
    let (i, _) = both_ok(
        "input.color(\"#ff0000\", \"Tint\")\n",
        &[("Tint", InputScalar::Color("#00ff00".into()))],
    );
    assert_eq!(i, vec![Value::Color(std::rc::Rc::from("#00ff00")); 4]);
}

#[test]
fn positional_title_is_a_key() {
    // title as the second positional argument (no kwargs at all)
    let (i, _) = both_ok(
        "input.float(0.25, \"Cut\")\n",
        &[("Cut", InputScalar::Float(0.9))],
    );
    assert_eq!(i, vec![Value::Float(0.9); 4]);
}

#[test]
fn override_supplies_missing_defval() {
    // No defval in the script at all; the override supplies it.
    let (i, _) = both_ok(
        "input.int(title=\"Length\")\n",
        &[("Length", InputScalar::Int(7))],
    );
    assert_eq!(i, vec![Value::Int(7); 4]);
}

#[test]
fn wrong_type_override_errors_like_a_bad_defval() {
    let (override_err, _) = both_err(
        "input.float(1.0, \"Gain\")\n",
        &[("Gain", InputScalar::Str("nope".into()))],
    );
    let (defval_err, _) = both_err("input.float(\"nope\", \"Gain\")\n", &[]);
    assert_eq!(
        override_err, defval_err,
        "override error must equal bad-defval error"
    );
}

#[test]
fn untitled_input_is_not_sweepable() {
    let (i, _) = both_ok(
        "input.int(14)\n",
        &[
            ("", InputScalar::Int(3)),
            ("Unrelated", InputScalar::Int(3)),
        ],
    );
    assert_eq!(i, vec![Value::Int(14); 4]);
}

#[test]
fn unrelated_override_keys_do_not_leak() {
    let (i, _) = both_ok(
        "input.int(14, \"Length\")\n",
        &[
            ("Other", InputScalar::Int(3)),
            ("length", InputScalar::Int(3)),
        ], // case-sensitive
    );
    assert_eq!(i, vec![Value::Int(14); 4]);
}

#[test]
fn override_flows_through_script() {
    // The overridden input drives downstream computation identically in both engines.
    let (i, _) = both_ok(
        "length = input.int(3, \"Length\")\nta.sma(close, length)\n",
        &[("Length", InputScalar::Int(2))],
    );
    assert_eq!(i.len(), 4);
}

// ─────────── Stage 3: sweep API ───────────

fn grid(title: &str, values: Vec<InputScalar>) -> Vec<(String, Vec<InputScalar>)> {
    vec![(title.to_string(), values)]
}

#[test]
fn sweep_rows_are_deterministic_and_ordered() {
    let script = parse("input.int(1, \"A\") + input.int(10, \"B\")\n").unwrap();
    let bars = bars4();
    let spec = SweepSpec {
        grid: vec![
            (
                "A".to_string(),
                vec![InputScalar::Int(1), InputScalar::Int(2)],
            ),
            (
                "B".to_string(),
                vec![
                    InputScalar::Int(10),
                    InputScalar::Int(20),
                    InputScalar::Int(30),
                ],
            ),
        ],
    };
    let rows = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
    let keys: Vec<(i64, i64)> = rows
        .iter()
        .map(|r| {
            let a = match &r.params[0].1 {
                InputScalar::Int(i) => *i,
                _ => panic!(),
            };
            let b = match &r.params[1].1 {
                InputScalar::Int(i) => *i,
                _ => panic!(),
            };
            (a, b)
        })
        .collect();
    assert_eq!(
        keys,
        vec![(1, 10), (1, 20), (1, 30), (2, 10), (2, 20), (2, 30)],
        "grid must expand lexicographically, last axis fastest"
    );
    for row in &rows {
        assert!(row.outcome.is_ok(), "row {:?} failed", row.params);
        let s = row.outcome.as_ref().unwrap();
        // value per bar = A + B
        let expect = match (&row.params[0].1, &row.params[1].1) {
            (InputScalar::Int(a), InputScalar::Int(b)) => (*a + *b) as f64,
            _ => unreachable!(),
        };
        assert_eq!(s.values.len(), 4);
        assert!(s
            .values
            .iter()
            .all(|v| matches!(v, SweepScalar::Num(f) if *f == expect)));
    }
}

#[test]
fn sweep_matches_sequential_eval() {
    let script = parse("len = input.int(3, \"L\")\nta.sma(close, len)\n").unwrap();
    let bars = bars4();
    let spec = SweepSpec {
        grid: grid(
            "L",
            vec![
                InputScalar::Int(1),
                InputScalar::Int(2),
                InputScalar::Int(3),
            ],
        ),
    };
    let rows = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
    for row in &rows {
        let len = match &row.params[0].1 {
            InputScalar::Int(i) => *i,
            _ => panic!(),
        };
        let o = EvalOptions {
            input_overrides: [("L".to_string(), InputScalar::Int(len))]
                .into_iter()
                .collect(),
            ..EvalOptions::default()
        };
        let direct = eval_bars_ir_with_timeframe_and_options(&script, &bars, "D", &o).unwrap();
        let s = row.outcome.as_ref().unwrap();
        assert_eq!(s.values.len(), direct.values.len());
        for (sv, dv) in s.values.iter().zip(direct.values.iter()) {
            let d = match (sv, dv) {
                (SweepScalar::Num(a), Value::Float(b)) => (a - b).abs(),
                (SweepScalar::Num(a), Value::Int(b)) => (a - *b as f64).abs(),
                (SweepScalar::Na, Value::Na) => 0.0,
                _ => panic!("mismatch {sv:?} vs {dv:?}"),
            };
            assert!(
                d < 1e-12,
                "sweep value diverged from direct eval: {sv:?} vs {dv:?}"
            );
        }
    }
}

#[test]
fn sweep_cell_failure_does_not_abort_grid() {
    let script = parse("input.int(1, \"A\")\n").unwrap();
    let bars = bars4();
    // A bool override into input.int passes through unchanged on this engine
    // (documented defval passthrough); use an input.float with a string to force an error in the middle cell.
    let spec = SweepSpec {
        grid: vec![(
            "A".to_string(),
            vec![
                InputScalar::Float(1.0),
                InputScalar::Str("nope".into()),
                InputScalar::Float(3.0),
            ],
        )],
    };
    let script2 = parse("input.float(1.0, \"A\")\n").unwrap();
    let _ = script;
    let rows = pyne::sweep::sweep_ir(&script2, &bars, &spec, "D", &EvalOptions::default());
    assert_eq!(rows.len(), 3);
    assert!(rows[0].outcome.is_ok());
    assert!(rows[1].outcome.is_err(), "bad cell must error, not abort");
    assert!(rows[2].outcome.is_ok());
}

#[test]
fn sweep_empty_grid_yields_one_baseline_row() {
    // Cartesian product of zero axes = one empty cell (baseline run).
    let script = parse("1\n").unwrap();
    let bars = bars4();
    let rows = pyne::sweep::sweep_ir(
        &script,
        &bars,
        &SweepSpec::default(),
        "D",
        &EvalOptions::default(),
    );
    assert_eq!(rows.len(), 1);
    assert!(rows[0].params.is_empty());
    assert!(rows[0].outcome.is_ok());
}

#[test]
fn sweep_axis_with_no_values_yields_no_rows() {
    let script = parse("input.int(1, \"A\")\n").unwrap();
    let bars = bars4();
    let spec = SweepSpec {
        grid: vec![("A".to_string(), vec![])],
    };
    let rows = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
    assert!(rows.is_empty());
}

#[test]
fn strategy_summary_is_populated() {
    let src = "strategy(\"t\", initial_capital=10000)\nfast = ta.sma(close, 2)\nslow = ta.sma(close, 3)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n";
    let script = parse(src).unwrap();
    let bars = bars4();
    let spec = SweepSpec {
        grid: grid("X", vec![InputScalar::Int(1)]),
    };
    let rows = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
    let summary = rows[0].outcome.as_ref().unwrap();
    assert_eq!(summary.values.len(), bars.len());
    let strat = summary
        .strategy
        .as_ref()
        .expect("strategy script must yield a strategy summary");
    assert_eq!(strat.equity_curve.len(), bars.len());
    assert!(strat.final_equity.is_finite());
}

// ─────────── Stage 4: parallel feature ───────────
#[cfg(feature = "parallel")]
mod parallel {
    use super::*;
    use pyne::sweep::sweep_ir_parallel;

    fn bars_n(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let t = i as f64;
                let c = 100.0 + (t * 0.07).sin() * 8.0 + t * 0.01;
                Bar::new(
                    c - 0.5,
                    c + 1.5,
                    c - 2.0,
                    c,
                    1000.0 + t,
                    (i as i64 + 1) * 60_000,
                )
            })
            .collect()
    }

    #[test]
    fn parallel_matches_sequential() {
        let script = parse(
            "strategy(\"t\", initial_capital=10000)\nfast_len = input.int(5, \"Fast\")\nslow_len = input.int(20, \"Slow\")\nfast = ta.sma(close, fast_len)\nslow = ta.sma(close, slow_len)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n",
        )
        .unwrap();
        let bars = bars_n(400);
        let spec = SweepSpec {
            grid: vec![
                (
                    "Fast".to_string(),
                    vec![InputScalar::Int(5), InputScalar::Int(10)],
                ),
                (
                    "Slow".to_string(),
                    vec![InputScalar::Int(20), InputScalar::Int(30)],
                ),
            ],
        };
        let seq = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &EvalOptions::default());
        let par = sweep_ir_parallel(&script, &bars, &spec, "D", &EvalOptions::default());
        assert_eq!(seq.len(), par.len());
        for (a, b) in seq.iter().zip(par.iter()) {
            assert_eq!(a.params, b.params, "row order must be deterministic");
            match (&a.outcome, &b.outcome) {
                (Ok(x), Ok(y)) => {
                    assert_eq!(x.values.len(), y.values.len());
                    assert_eq!(x.values, y.values);
                    match (&x.strategy, &y.strategy) {
                        (Some(xs), Some(ys)) => {
                            assert_eq!(xs.closed_trades, ys.closed_trades);
                            assert_eq!(xs.net_profit, ys.net_profit);
                            assert_eq!(xs.final_equity, ys.final_equity);
                        }
                        (None, None) => {}
                        _ => panic!("strategy presence mismatch"),
                    }
                }
                (Err(_), Err(_)) => {}
                _ => panic!("outcome kind mismatch for {:?}", a.params),
            }
        }
    }

    /// 100-cell grid × 10k bars × strategy workload, serial vs rayon.
    /// Run explicitly: `cargo test --features parallel --test sweep -- --ignored --nocapture parallel_scaling`
    #[test]
    #[ignore = "timing gate; run explicitly"]
    fn parallel_scaling_100x10k() {
        let script = parse(
            "strategy(\"t\", initial_capital=10000)\nfast_len = input.int(5, \"Fast\")\nslow_len = input.int(20, \"Slow\")\nfast = ta.sma(close, fast_len)\nslow = ta.sma(close, slow_len)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\nfast\n",
        )
        .unwrap();
        let bars = bars_n(10_000);
        let spec = SweepSpec {
            grid: vec![
                (
                    "Fast".to_string(),
                    (1..=10).map(|i| InputScalar::Int(i * 5)).collect(),
                ),
                (
                    "Slow".to_string(),
                    (1..=10).map(|i| InputScalar::Int(10 + i * 10)).collect(),
                ),
            ],
        };
        assert_eq!(spec.grid[0].1.len() * spec.grid[1].1.len(), 100);
        let opts = EvalOptions::default();

        let t = std::time::Instant::now();
        let seq = pyne::sweep::sweep_ir(&script, &bars, &spec, "D", &opts);
        let seq_t = t.elapsed();

        let t = std::time::Instant::now();
        let par = sweep_ir_parallel(&script, &bars, &spec, "D", &opts);
        let par_t = t.elapsed();

        assert_eq!(seq.len(), par.len());
        for (a, b) in seq.iter().zip(par.iter()) {
            assert_eq!(a.params, b.params);
            match (&a.outcome, &b.outcome) {
                (Ok(x), Ok(y)) => assert_eq!(x.values, y.values),
                (Err(_), Err(_)) => {}
                _ => panic!("outcome mismatch"),
            }
        }
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        eprintln!(
            "cores={cores} serial={seq_t:?} parallel={par_t:?} speedup={:.2}x",
            seq_t.as_secs_f64() / par_t.as_secs_f64()
        );
    }
}
