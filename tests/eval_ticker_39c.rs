// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 39c: the remaining `ticker.*` names.
//!
//! SoT: pynescript `builtins/ticker.py` — `ticker.new`, `ticker.modify`,
//! `ticker.inherit`, `ticker.standard`.
//!
//! The engine has no `TickerInfo` carrier, so session/adjustment metadata is
//! accepted and dropped; every call returns the symbol string PYNE's
//! `TickerInfo.__str__` would produce. `ticker.new` trims prefix/ticker and
//! joins them with `:`, one argument is the full-symbol shorthand, and `na`
//! reads as an omitted argument.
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

fn check_str(src: &str, want: &str) {
    for (engine, v) in [("interp", run(src)), ("ir", run_ir(src))] {
        match v {
            Value::Str(s) => assert_eq!(&*s, want, "{engine}: {src}"),
            other => panic!("{engine}: {src}: expected string {want:?}, got {other:?}"),
        }
    }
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

#[test]
fn ticker_new_builds_symbols() {
    check_str("ticker.new(\"NASDAQ\", \"AAPL\")", "NASDAQ:AAPL");
    check_str(
        "ticker.new(\"NASDAQ\", \"AAPL\", \"regular\", \"dividends\")",
        "NASDAQ:AAPL",
    );
    // One argument is the full-symbol shorthand.
    check_str("ticker.new(\"BTCUSD\")", "BTCUSD");
    check_str("ticker.new(\"NASDAQ:AAPL\")", "NASDAQ:AAPL");
    // Zero args is PYNE's empty TickerInfo.
    check_str("ticker.new()", "");
    // `na` is an omitted argument.
    check_str("ticker.new(na, \"AAPL\")", "AAPL");
    check_str("ticker.new(\"NASDAQ\", na)", "NASDAQ");
    // Prefix/ticker are trimmed.
    check_str("ticker.new(\"  NASDAQ  \", \"  AAPL  \")", "NASDAQ:AAPL");
    check_str("ticker.new(\"\", \"AAPL\")", "AAPL");
}

#[test]
fn ticker_modify_keeps_or_replaces_the_symbol() {
    check_str("ticker.modify(\"NASDAQ:AAPL\")", "NASDAQ:AAPL");
    check_str("ticker.modify(\"NASDAQ:AAPL\", \"MSFT\")", "MSFT");
    // `na` keeps the original; session/adjustment are accepted and dropped.
    check_str(
        "ticker.modify(\"NASDAQ:AAPL\", na, \"regular\")",
        "NASDAQ:AAPL",
    );
    // An empty string is a real replacement, not `na`.
    check_str("ticker.modify(\"NASDAQ:AAPL\", \"\")", "");
    // A TickerInfo-shaped string keeps its text.
    check_str("ticker.modify(ticker.heikinashi(\"AAPL\"))", "HA(AAPL)");
    // No trimming (PYNE does a plain str()).
    check_str("ticker.modify(\"  AAPL  \")", "  AAPL  ");
}

#[test]
fn ticker_inherit_uses_the_target_or_source() {
    check_str("ticker.inherit()", "");
    check_str("ticker.inherit(\"AAPL\")", "AAPL");
    check_str("ticker.inherit(\"NASDAQ:AAPL\", \"MSFT\")", "MSFT");
    // `na` target falls back to the source symbol.
    check_str("ticker.inherit(\"NASDAQ:AAPL\", na)", "NASDAQ:AAPL");
    check_str("ticker.inherit(ticker.heikinashi(\"AAPL\"))", "HA(AAPL)");
}

#[test]
fn ticker_standard_is_the_identity_symbol() {
    check_str("ticker.standard()", "");
    check_str("ticker.standard(\"AAPL\")", "AAPL");
    check_str("ticker.standard(na)", "");
    // No trimming, matching PYNE's plain str().
    check_str("ticker.standard(\"  AAPL  \")", "  AAPL  ");
}

#[test]
fn ticker_arity_errors() {
    check_err("ticker.new(1, 2, 3, 4, 5)", "ticker.new takes 0–4");
    check_err("ticker.modify()", "ticker.modify takes 1–4");
    check_err("ticker.inherit(1, 2, 3)", "ticker.inherit takes 0–2");
    check_err("ticker.standard(1, 2)", "ticker.standard takes 0–1");
}

#[test]
fn ticker_unknown_member_lists_the_new_names() {
    check_err(
        "ticker.unknown(\"AAPL\")",
        "unknown member `ticker.unknown`",
    );
    let err = run_err("ticker.unknown(\"AAPL\")");
    for name in ["inherit", "modify", "new", "standard"] {
        assert!(
            err.message.contains(name),
            "supported list should mention {name}: {}",
            err.message
        );
    }
}
