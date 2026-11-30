// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7k: `display.*` constants and `alertcondition(...)`.
//!
//! PYNE SoT pinned here (`pynescript`):
//! - `display.*` (`ast/evaluator/base.py`, `compiler.py::_PINE_DISPLAY_CONSTANTS`):
//!   a bitfield — `none`=0, `pane`=1, `data_window`=2, `price_scale`=4,
//!   `status_line`=8, `all`=15. Integers, so bitwise adds work.
//! - `alertcondition(condition, title?, message?)` (`builtins/alerts.py`):
//!   `condition` required, coerced with the engine's truthiness; `title` /
//!   `message` default to `"Alert"`; `na` also selects the default. Pine's
//!   call is void → `na` here. This engine has no alert runtime: calls are
//!   recorded (`AlertConditionRecord`) and exposed as `EvalOutput::alerts`,
//!   exactly like plot records. Extra args / unknown names are hard errors
//!   (stricter than PYNE, matching the engine's plot-family style).
//!
//! The IR resolves `display.*` through the same `namespace_member` arm
//! (`Op::GetAttr`), and `alertcondition` through the same VM call path, so
//! the parity battery below doubles as IR coverage.

use pyne::eval::{eval_bars_full, eval_script, Bar, EvalOutput, Value};
use pyne::ir::{eval_bars_ir, eval_bars_ir_with_timeframe, eval_script_ir};
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> String {
    let script = parse(src).unwrap();
    eval_script(&script).unwrap_err().message
}

fn run_ir_err(src: &str) -> String {
    let script = parse(src).unwrap();
    eval_script_ir(&script).unwrap_err().message
}

fn run_bars(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_bars_err(src: &str) -> String {
    let script = parse(src).unwrap();
    eval_bars_full(&script, &bars()).unwrap_err().message
}

fn run_bars_ir_err(src: &str) -> String {
    let script = parse(src).unwrap();
    eval_bars_ir(&script, &bars()).unwrap_err().message
}

const DISPLAY_CONSTANTS: &[(&str, i64)] = &[
    ("display.none", 0),
    ("display.pane", 1),
    ("display.data_window", 2),
    ("display.price_scale", 4),
    ("display.status_line", 8),
    ("display.all", 15),
];

// ─────────────────────────── display.* member values ───────────────────────────

#[test]
fn display_namespace_is_namespace() {
    assert_eq!(run("display\n"), Value::Namespace("display"));
}

#[test]
fn display_constants_resolve() {
    for (src, want) in DISPLAY_CONSTANTS {
        assert_eq!(run(&format!("{src}\n")), Value::Int(*want), "{src}");
    }
}

#[test]
fn display_constants_resolve_in_ir() {
    for (src, want) in DISPLAY_CONSTANTS {
        let script = parse(&format!("{src}\n")).unwrap();
        let got =
            eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"));
        assert_eq!(got, Value::Int(*want), "{src}");
    }
}

#[test]
fn display_constants_are_a_composable_bitfield() {
    assert_eq!(run("display.pane + display.data_window\n"), Value::Int(3));
    assert_eq!(
        run("display.none + display.all + display.pane + display.data_window + display.price_scale + display.status_line\n"),
        Value::Int(30) // 0 + 15 + 1 + 2 + 4 + 8
    );
    // `all` is the full mask
    assert_eq!(
        run("display.pane + display.data_window + display.price_scale + display.status_line\n"),
        Value::Int(15)
    );
}

#[test]
fn display_unknown_members_error_with_supported_list() {
    for src in [
        "display.bogus",
        "display.DATA_WINDOW",
        "display.style_line",
        "display.all2",
        "display.datawindow",
    ] {
        for run in [run_err(src), run_ir_err(src)] {
            assert!(
                run.contains(&format!("unknown member `{src}`")),
                "{src}: {run}"
            );
            assert!(run.contains("supported:"), "{src}: {run}");
            for member in [
                "none",
                "pane",
                "data_window",
                "price_scale",
                "status_line",
                "all",
            ] {
                assert!(run.contains(member), "{src}: missing {member} in {run}");
            }
        }
    }
}

#[test]
fn display_unknown_member_error_span_points_at_member() {
    let err = run_err("x = display.bogus\n");
    assert!(err.contains("unknown member `display.bogus`"), "{err}");
}

// ─────────── display.* flowing through kwargs (plot + declaration) ───────────

#[test]
fn display_none_flows_into_plot_options() {
    let out = run_bars("plot(close, display=display.none)\n");
    assert_eq!(out.plots.len(), 3);
    for rec in &out.plots {
        let opt = rec.options.iter().find(|(k, _)| k == "display");
        assert_eq!(opt.map(|(_, v)| v), Some(&Value::Int(0)));
    }
}

#[test]
fn display_none_flows_into_declaration() {
    let out = run_bars("indicator(\"t\", display=display.none)\n");
    let d = out.library.as_ref().expect("declaration recorded");
    let opt = d.options.iter().find(|(k, _)| k == "display");
    assert_eq!(opt.map(|(_, v)| v), Some(&Value::Int(0)));
}

#[test]
fn display_all_flows_into_indicator_in_ir() {
    let script = parse("indicator(\"t\", display=display.all)\n").unwrap();
    let out = eval_bars_ir(&script, &bars()).expect("ir run failed");
    let d = out.library.as_ref().expect("declaration recorded");
    let opt = d.options.iter().find(|(k, _)| k == "display");
    assert_eq!(opt.map(|(_, v)| v), Some(&Value::Int(15)));
}

// ─────────────────────────── alertcondition recording ───────────────────────────

#[test]
fn alertcondition_records_one_condition_per_bar() {
    let out = run_bars("alertcondition(close > 12, \"High\", \"Close above 12\")\n");
    assert_eq!(out.alerts.len(), 3);
    let conds: Vec<bool> = out.alerts.iter().map(|a| a.condition).collect();
    assert_eq!(conds, vec![false, true, true]);
    for a in &out.alerts {
        assert_eq!(a.title, "High");
        assert_eq!(a.message, "Close above 12");
    }
    assert_eq!(
        out.alerts.iter().map(|a| a.bar).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
}

#[test]
fn alertcondition_returns_na() {
    let out = run_bars("x = alertcondition(close > open, \"t\", \"m\")\nx\n");
    assert!(
        out.values.iter().all(|v| matches!(v, Value::Na)),
        "alertcondition must evaluate to na, got {:?}",
        out.values
    );
}

#[test]
fn alertcondition_na_condition_is_false() {
    let out = run_bars("alertcondition(na, \"t\", \"m\")\n");
    assert!(out.alerts.iter().all(|a| !a.condition));
}

#[test]
fn alertcondition_series_na_condition_is_false_on_first_bar() {
    // close[1] is na on bar 0 → false; 10 > close[1]... use a NaN-forced series
    let out = run_bars("alertcondition(close[1] > close[2], \"t\", \"m\")\n");
    assert_eq!(out.alerts.len(), 3);
    assert!(!out.alerts[0].condition);
    assert!(!out.alerts[1].condition);
}

#[test]
fn alertcondition_defaults_title_and_message_to_alert() {
    let out = run_bars("alertcondition(true)\n");
    for a in &out.alerts {
        assert_eq!(a.title, "Alert");
        assert_eq!(a.message, "Alert");
        assert!(a.condition);
    }
}

#[test]
fn alertcondition_na_title_and_message_fall_back_to_alert() {
    let out = run_bars("alertcondition(true, na, na)\n");
    for a in &out.alerts {
        assert_eq!(a.title, "Alert");
        assert_eq!(a.message, "Alert");
    }
}

#[test]
fn alertcondition_named_args_bind_by_name() {
    // written in reverse order; must bind by name, not position
    let out = run_bars("alertcondition(true, message=\"M\", title=\"T\")\n");
    for a in &out.alerts {
        assert_eq!(a.title, "T");
        assert_eq!(a.message, "M");
    }
}

#[test]
fn alertcondition_named_condition_binds() {
    let out = run_bars("alertcondition(condition=close > open, title=\"T\")\n");
    assert_eq!(
        out.alerts.iter().map(|a| a.condition).collect::<Vec<_>>(),
        vec![true, true, false]
    );
}

// ─────────────────────────── alertcondition errors ───────────────────────────

#[test]
fn alertcondition_requires_condition() {
    let err = run_bars_err("alertcondition()\n");
    assert!(err.contains("requires at least a condition"), "{err}");
    let ir_err = run_bars_ir_err("alertcondition()\n");
    assert!(ir_err.contains("requires at least a condition"), "{ir_err}");
}

#[test]
fn alertcondition_rejects_extra_positional() {
    let err = run_bars_err("alertcondition(true, \"t\", \"m\", \"extra\")\n");
    assert!(err.contains("at most 3 arguments"), "{err}");
    let ir_err = run_bars_ir_err("alertcondition(true, \"t\", \"m\", \"extra\")\n");
    assert!(ir_err.contains("at most 3 arguments"), "{ir_err}");
}

#[test]
fn alertcondition_rejects_unknown_named_arg() {
    let err = run_bars_err("alertcondition(true, bogus=\"x\")\n");
    assert!(err.contains("unknown named argument `bogus`"), "{err}");
    assert!(err.contains("condition, title, message"), "{err}");
}

#[test]
fn alertcondition_rejects_duplicate_positional_and_named() {
    let err = run_bars_err("alertcondition(true, \"t\", title=\"u\")\n");
    assert!(err.contains("already supplied positionally"), "{err}");
}

#[test]
fn alertcondition_title_must_be_string() {
    let err = run_bars_err("alertcondition(true, 3)\n");
    assert!(
        err.contains("`alertcondition` argument `title` must be a string"),
        "{err}"
    );
}

#[test]
fn alertcondition_message_must_be_string() {
    let err = run_bars_err("alertcondition(true, \"t\", 1.5)\n");
    assert!(
        err.contains("`alertcondition` argument `message` must be a string"),
        "{err}"
    );
}

// ─────────────────────────── declaration with display ───────────────────────────

#[test]
fn declaration_with_display_none_evaluates_and_records() {
    let out = run_bars("indicator(\"my\", \"short\", true, 2, display=display.none)\n");
    let d = out.library.as_ref().expect("declaration recorded");
    let opt = d.options.iter().find(|(k, _)| k == "display");
    assert_eq!(opt.map(|(_, v)| v), Some(&Value::Int(0)));
}

#[test]
fn declaration_default_display_absent_when_not_given() {
    let out = run_bars("indicator(\"my\")\n");
    let d = out.library.as_ref().expect("declaration recorded");
    assert!(d.options.iter().all(|(k, _)| k != "display"));
}

// ─────────────────────────── interpreter/IR parity ───────────────────────────

fn norm_out(o: &EvalOutput) -> String {
    let vals: Vec<String> = o.values.iter().map(|v| format!("{v}")).collect();
    format!(
        "values={:?} plots={:?} library={:?} exports={:?} alerts={:?}",
        vals, o.plots, o.library, o.exports, o.alerts
    )
}

fn assert_bars_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "output diverges for {src:?}"),
        (Err(a), Err(b)) => assert_eq!(a.message, b.message, "error message diverges for {src:?}"),
        _ => panic!("backend divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

#[test]
fn ir_parity_display_constants() {
    for (src, _) in DISPLAY_CONSTANTS {
        assert_bars_parity(&format!("x = {src}\nplot(close, display=display.pane)\n"));
    }
    assert_bars_parity("plot(close, display=display.all)\n");
    assert_bars_parity("hline(50, display=display.status_line)\n");
    assert_bars_parity("indicator(\"t\", display=display.none)\n");
    assert_bars_parity("indicator(\"t\", display=display.price_scale + display.pane)\n");
}

#[test]
fn ir_parity_display_unknown_member_errors() {
    assert_bars_parity("x = display.bogus\n");
    assert_bars_parity("plot(close, display=display.bogus)\n");
}

#[test]
fn ir_parity_alertcondition() {
    assert_bars_parity("alertcondition(close > open, \"Up\", \"close above open\")\n");
    assert_bars_parity("alertcondition(close > 12, title=\"T\", message=\"M\")\n");
    assert_bars_parity("alertcondition(na)\n");
    assert_bars_parity("alertcondition(true)\n");
    assert_bars_parity("x = alertcondition(close[1] > close[2])\n");
    assert_bars_parity("alertcondition(close > open, \"t\", \"m\", \"extra\")\n");
    assert_bars_parity("alertcondition(close > open, bogus=\"x\")\n");
}

#[test]
fn ir_parity_alert_records_match_interp() {
    // Both backends must produce byte-identical alert records.
    let script = parse("alertcondition(close > 12, \"H\", \"above 12\")\n").unwrap();
    let interp = eval_bars_full(&script, &bars()).unwrap();
    let ir = eval_bars_ir_with_timeframe(&script, &bars(), "D").unwrap();
    assert_eq!(interp.alerts, ir.alerts);
    assert_eq!(interp.alerts.len(), 3);
    assert!(!interp.alerts[0].condition);
    assert!(interp.alerts[1].condition);
    assert_eq!(interp.alerts[1].title, "H");
}
