// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7a: script declaration builtins (`indicator`, `study` alias,
//! `strategy`, `library`) — PYNE `declarations.py` parity.
//!
//! PYNE behavior pinned here (probed from
//! `pynescript/ast/evaluator/builtins/declarations.py`):
//! - no required arguments; missing title records an empty title;
//! - arbitrary kwargs are accepted and recorded verbatim (unknown kwargs
//!   never error);
//! - positional sugar: title=arg0, `shorttitle`←arg1 (setdefault),
//!   `overlay`←bool(arg2) (setdefault), `precision`←int(arg3) if numeric;
//!   further positionals are ignored;
//! - `overlay` default: explicit kwarg (python-truthy) → `force_overlay`
//!   truthy → `strategy` gets true, everything else false;
//! - `study` is the v4 alias of `indicator` (records as `indicator`);
//! - the declaration is recorded once per run; identical re-declarations
//!   (every bar re-executes) are no-ops, a different one errors.

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run_full(src: &str) -> EvalOutput {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> String {
    let script = parse(src).unwrap();
    eval_bars_full(&script, &bars()).unwrap_err().message
}

fn norm_val(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(norm_val).collect();
            format!("[{}]", inner.join(","))
        }
        other => format!("{other}"),
    }
}

fn norm_out(o: &EvalOutput) -> String {
    let vals: Vec<String> = o.values.iter().map(norm_val).collect();
    format!(
        "values={:?} plots={:?} library={:?} exports={:?}",
        vals, o.plots, o.library, o.exports
    )
}

fn assert_ir_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "IR diverged for {src:?}"),
        (Err(a), Err(b)) => assert_eq!(a.message, b.message, "IR error diverged for {src:?}"),
        _ => panic!("IR diverges on success/error for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

// ─────────────── one inline script per declaration ───────────────

#[test]
fn indicator_records_declaration() {
    let out = run_full("indicator(\"My Indicator\")\n");
    let d = out.library.as_ref().expect("declaration recorded");
    assert_eq!(d.script_type, "indicator");
    assert_eq!(d.name, "My Indicator");
    assert!(!d.overlay, "indicator overlay defaults to false");
    assert!(d.options.is_empty());
}

#[test]
fn study_is_indicator_alias() {
    let out = run_full("study(\"My Study\")\n");
    let d = out.library.as_ref().expect("declaration recorded");
    assert_eq!(d.script_type, "indicator", "study() records as indicator");
    assert_eq!(d.name, "My Study");
    assert!(!d.overlay);
}

#[test]
fn strategy_records_declaration_overlay_default_true() {
    let out = run_full("strategy(\"My Strategy\")\n");
    let d = out.library.as_ref().expect("declaration recorded");
    assert_eq!(d.script_type, "strategy");
    assert_eq!(d.name, "My Strategy");
    assert!(d.overlay, "strategy overlay defaults to true");
}

#[test]
fn library_records_declaration() {
    let out = run_full("library(\"My Library\")\n");
    let d = out.library.as_ref().expect("declaration recorded");
    assert_eq!(d.script_type, "library");
    assert_eq!(d.name, "My Library");
    assert!(!d.overlay, "library overlay defaults to false");
}

// ─────────────── overlay default matrix ───────────────

#[test]
fn overlay_explicit_kwarg_wins_over_type_default() {
    let out = run_full("strategy(\"S\", overlay=false)\n");
    assert!(!out.library.as_ref().unwrap().overlay);
    let out = run_full("indicator(\"I\", overlay=true)\n");
    assert!(out.library.as_ref().unwrap().overlay);
}

#[test]
fn overlay_force_overlay_implies_true() {
    let out = run_full("indicator(\"I\", force_overlay=true)\n");
    assert!(out.library.as_ref().unwrap().overlay);
    // Explicit kwarg still wins over force_overlay.
    let out = run_full("indicator(\"I\", overlay=false, force_overlay=true)\n");
    assert!(!out.library.as_ref().unwrap().overlay);
}

#[test]
fn overlay_positional_third_arg() {
    let out = run_full("indicator(\"T\", \"Short\", true)\n");
    let d = out.library.as_ref().unwrap();
    assert!(d.overlay);
    assert_eq!(
        d.options,
        vec![
            (
                "shorttitle".to_string(),
                Value::Str(std::rc::Rc::from("Short".to_string()))
            ),
            ("overlay".to_string(), Value::Bool(true)),
        ]
    );
    // Python bool() semantics on the positional value.
    let out = run_full("indicator(\"T\", \"Short\", 0)\n");
    assert!(!out.library.as_ref().unwrap().overlay);
    let out = run_full("indicator(\"T\", \"Short\", 1)\n");
    assert!(out.library.as_ref().unwrap().overlay);
}

#[test]
fn positional_overlay_does_not_override_explicit_kwarg() {
    let out = run_full("indicator(\"T\", \"Short\", true, overlay=false)\n");
    let d = out.library.as_ref().unwrap();
    assert!(!d.overlay);
    assert_eq!(
        d.options
            .iter()
            .find(|(k, _)| k == "overlay")
            .map(|(_, v)| v),
        Some(&Value::Bool(false))
    );
}

// ─────────────── common kwargs, positional sugar ───────────────

#[test]
fn common_kwargs_recorded_verbatim() {
    let src = "indicator(\"T\", overlay=true, precision=3, max_bars_back=500, format=\"price\", scale=\"left\", max_lines_count=50, behind_chart=true, dynamic_requests=false)\n";
    let out = run_full(src);
    let d = out.library.as_ref().unwrap();
    let opt = |k: &str| {
        d.options
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(opt("overlay"), Some(Value::Bool(true)));
    assert_eq!(opt("precision"), Some(Value::Int(3)));
    assert_eq!(opt("max_bars_back"), Some(Value::Int(500)));
    assert_eq!(
        opt("format"),
        Some(Value::Str(std::rc::Rc::from("price".to_string())))
    );
    assert_eq!(
        opt("scale"),
        Some(Value::Str(std::rc::Rc::from("left".to_string())))
    );
    assert_eq!(opt("max_lines_count"), Some(Value::Int(50)));
    assert_eq!(opt("behind_chart"), Some(Value::Bool(true)));
    assert_eq!(opt("dynamic_requests"), Some(Value::Bool(false)));
}

#[test]
fn strategy_common_kwargs() {
    let out = run_full(
        "strategy(\"S\", pyramiding=3, commission_type=\"percent\", commission_value=0.1, slippage=2, process_orders_on_close=true, default_qty_type=\"fixed\", default_qty_value=100)\n",
    );
    let d = out.library.as_ref().unwrap();
    assert!(d.overlay, "strategy default overlay=true");
    let opt = |k: &str| {
        d.options
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(opt("pyramiding"), Some(Value::Int(3)));
    assert_eq!(
        opt("commission_type"),
        Some(Value::Str(std::rc::Rc::from("percent".to_string())))
    );
    assert_eq!(opt("slippage"), Some(Value::Int(2)));
}

#[test]
fn precision_positional_int_sugar() {
    let out = run_full("indicator(\"T\", \"Short\", true, 4)\n");
    let d = out.library.as_ref().unwrap();
    assert_eq!(
        d.options
            .iter()
            .find(|(k, _)| k == "precision")
            .map(|(_, v)| v.clone()),
        Some(Value::Int(4))
    );
    // Non-numeric positional arg 4 is ignored (PYNE: isinstance check).
    let out = run_full("indicator(\"T\", \"Short\", true, \"four\")\n");
    let d = out.library.as_ref().unwrap();
    assert!(!d.options.iter().any(|(k, _)| k == "precision"));
}

#[test]
fn shorttitle_kwarg_wins_over_positional() {
    let out = run_full("indicator(\"T\", \"PosShort\", shorttitle=\"KwShort\")\n");
    let d = out.library.as_ref().unwrap();
    assert_eq!(
        d.options
            .iter()
            .find(|(k, _)| k == "shorttitle")
            .map(|(_, v)| v.clone()),
        Some(Value::Str(std::rc::Rc::from("KwShort".to_string())))
    );
}

// ─────────────── unknown kwargs (PYNE: accepted verbatim) ───────────────

#[test]
fn unknown_kwargs_are_accepted_and_recorded() {
    let out = run_full("indicator(\"T\", totally_bogus_kwarg=123, another=\"x\")\n");
    let d = out.library.as_ref().unwrap();
    assert_eq!(
        d.options
            .iter()
            .find(|(k, _)| k == "totally_bogus_kwarg")
            .map(|(_, v)| v.clone()),
        Some(Value::Int(123))
    );
    assert_eq!(
        d.options
            .iter()
            .find(|(k, _)| k == "another")
            .map(|(_, v)| v.clone()),
        Some(Value::Str(std::rc::Rc::from("x".to_string())))
    );
}

// ─────────────── missing title (PYNE: legal, empty title) ───────────────

#[test]
fn missing_title_is_legal() {
    for (src, ty) in [
        ("indicator()\n", "indicator"),
        ("strategy()\n", "strategy"),
        ("library()\n", "library"),
        ("study()\n", "indicator"),
    ] {
        let out = run_full(src);
        let d = out.library.as_ref().expect("declaration recorded");
        assert_eq!(d.name, "", "{src}");
        assert_eq!(d.script_type, ty, "{src}");
    }
}

// ─────────────── once per run ───────────────

#[test]
fn declaration_recorded_once_across_bars() {
    // Runs on every bar; the recorded declaration must not change or error.
    let out = run_full("indicator(\"Stable\", overlay=true)\nplot(close)\n");
    assert_eq!(out.library.as_ref().unwrap().name, "Stable");
    assert_eq!(out.plots.len(), bars().len());
}

#[test]
fn conflicting_second_declaration_errors() {
    let err = run_err("indicator(\"a\")\nindicator(\"b\")\n");
    assert!(err.contains("only be declared once"), "{err}");
    let err = run_err("indicator(\"a\")\nstrategy(\"a\")\n");
    assert!(err.contains("only be declared once"), "{err}");
}

#[test]
fn redeclaring_same_declaration_is_fine() {
    // Byte-identical re-declaration on a later bar must not error.
    let out = run_full("indicator(\"same\", overlay=true)\n");
    assert_eq!(out.library.as_ref().unwrap().name, "same");
}

// ─────────────── result binding (documented divergence) ───────────────

#[test]
fn binding_declaration_result_yields_na() {
    // PYNE binds a ScriptDeclaration object; this port binds `na` (see
    // plots.rs module docs). Scripts that ignore the result are unaffected.
    let out = run_full("x = indicator(\"T\")\nx\n");
    assert!(out.values.iter().all(|v| matches!(v, Value::Na)));
}

// ─────────────── IR parity ───────────────

#[test]
fn ir_parity_declarations() {
    for src in [
        "indicator(\"My Indicator\")\n",
        "indicator(\"My Indicator\", \"Short\", true)\n",
        "indicator(\"T\", overlay=true, precision=3, bogus_kwarg=7)\n",
        "study(\"S\")\n",
        "strategy(\"S\")\n",
        "strategy(\"S\", pyramiding=2, overlay=false)\n",
        "library(\"L\", overlay=true)\n",
        "indicator()\n",
        "indicator(\"I\", force_overlay=true)\n",
        "strategy(\"S\", overlay=true)\nx = strategy(\"S2\")\n",
        "indicator(\"a\")\nindicator(\"b\")\n",
    ] {
        assert_ir_parity(src);
    }
}

// ─────────────── real set01-style script (declaration + plot + ta.sma) ──

#[test]
fn set01_style_script_runs() {
    let src = "//@version=6\n\
               indicator(\"EMA Cross\", overlay=true)\n\
               fast = ta.sma(close, 3)\n\
               slow = ta.sma(close, 6)\n\
               plot(fast, \"Fast\")\n\
               plot(slow, \"Slow\")\n";
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    // The slice's headline: this used to fail with
    // `unknown function 'indicator'`.
    let out = eval_bars(&script, &bars()).expect("eval_bars failed");
    assert_eq!(out.len(), bars().len());
    let full = eval_bars_full(&script, &bars()).expect("eval_bars_full failed");
    let d = full.library.as_ref().expect("declaration recorded");
    assert_eq!(d.script_type, "indicator");
    assert_eq!(d.name, "EMA Cross");
    assert!(d.overlay);
    assert_eq!(full.plots.len(), 2 * bars().len());
    // IR must agree on the same script.
    let ir = eval_bars_ir(&script, &bars()).expect("eval_bars_ir failed");
    assert_eq!(norm_out(&full), norm_out(&ir));
}

// ─────────────────── namespace constants in declaration kwargs (slice 7c) ───────────────────

#[test]
fn declaration_kwargs_resolve_namespace_constants() {
    let out = run_full(
        "strategy(\"S\", currency=currency.USD, format=format.price, color=color.red, \
default_qty_type=strategy.percent_of_equity, commission_type=strategy.commission.percent, \
oca_type=strategy.oca.cancel)\n",
    );
    let d = out.library.as_ref().expect("declaration recorded");
    let get = |k: &str| {
        d.options
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(get("currency"), Some(Value::Str(std::rc::Rc::from("USD"))));
    assert_eq!(get("format"), Some(Value::Str(std::rc::Rc::from("price"))));
    assert_eq!(
        get("color"),
        Some(Value::Color(std::rc::Rc::from("#f23645")))
    );
    assert_eq!(
        get("default_qty_type"),
        Some(Value::Str(std::rc::Rc::from("percent_of_equity")))
    );
    assert_eq!(
        get("commission_type"),
        Some(Value::Str(std::rc::Rc::from("percent")))
    );
    assert_eq!(
        get("oca_type"),
        Some(Value::Str(std::rc::Rc::from("cancel")))
    );
}

#[test]
fn declaration_with_constants_evaluates_in_ir() {
    assert_ir_parity(
        "strategy(\"S\", currency=currency.EUR, format=format.mintick, default_qty_type=strategy.percent_of_equity)\n",
    );
    assert_ir_parity(
        "indicator(\"I\", currency=currency.JPY, format=format.inherit, color=color.rgb(240, 54, 69, 20))\n",
    );
}
