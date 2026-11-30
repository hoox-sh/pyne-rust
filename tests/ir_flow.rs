// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5c: IR control flow — if/elif/else, for/while, switch, once, break/continue,
//! block scoping, and interpreter parity for the control-flow subset.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run_ir(src: &str) -> Result<Value, EvalError> {
    let script =
        parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script)
}

fn assert_int(src: &str, expected: i64) {
    match run_ir(src).unwrap() {
        Value::Int(i) => assert_eq!(i, expected, "{src:?}"),
        other => panic!("{src:?}: expected int {expected}, got {other:?}"),
    }
}

fn assert_na(src: &str) {
    assert!(matches!(run_ir(src).unwrap(), Value::Na), "{src:?}");
}

fn assert_err(src: &str, needle: &str) -> EvalError {
    match run_ir(src) {
        Ok(v) => panic!("{src:?}: expected error, got {v:?}"),
        Err(e) => {
            assert!(e.message.contains(needle), "expected {needle:?} in {e}");
            e
        }
    }
}

// ──────────────────────────── if / elif / else

#[test]
fn if_statement_branches() {
    assert_int("if 1 > 0\n    10\nelse\n    20", 10);
    assert_int("if 1 < 0\n    10\nelse\n    20", 20);
}

#[test]
fn if_expression_value() {
    assert_int("x = if 1 > 0\n    10\nelse\n    20\nx", 10);
    assert_int("x = if 1 < 0\n    10\nelse\n    20\nx", 20);
}

#[test]
fn nested_if() {
    assert_int(
        "if 1 > 0\n    if 2 > 1\n        7\n    else\n        8\nelse\n    9",
        7,
    );
    assert_int(
        "if 1 > 0\n    if 1 > 2\n        7\n    else\n        8\nelse\n    9",
        8,
    );
}

#[test]
fn na_test_is_falsy() {
    assert_int("if na\n    1\nelse\n    2", 2);
}

#[test]
fn else_if_chains() {
    let src =
        "x = 5\nif x == 1\n    1\nelse if x == 2\n    2\nelse if x == 5\n    5\nelse\n    9\n";
    assert_int(src, 5);
    let src2 =
        "x = 7\nif x == 1\n    1\nelse if x == 2\n    2\nelse if x == 5\n    5\nelse\n    9\n";
    assert_int(src2, 9);
}

// ──────────────────────────── block scope

#[test]
fn block_locals_do_not_escape() {
    assert_err("if 1 > 0\n    y = 9\ny", "undefined name `y`");
}

#[test]
fn reassign_inside_block_reaches_outer() {
    assert_int("x = 1\nif 1 > 0\n    x := 99\nx", 99);
}

#[test]
fn block_shadowing_restores_outer_after() {
    assert_int("x = 1\nif 1 > 0\n    x = 99\nx", 1);
}

#[test]
fn loop_body_blocks_are_scoped() {
    assert_err("for i = 1 to 2\n    q = i\nq", "undefined name `q`");
}

// ──────────────────────────── for loops

#[test]
fn for_inclusive_range() {
    assert_int("for i = 1 to 3\n    i\n", 3);
}

#[test]
fn for_with_step() {
    assert_int("for i = 0 to 6 by 2\n    i\n", 6);
}

#[test]
fn for_negative_step() {
    assert_int("for i = 5 to 1 by -1\n    i\n", 1);
}

#[test]
fn for_implicit_downward() {
    // start > end with no step → step latches to -1
    assert_int("for i = 3 to 0\n    i\n", 0);
}

#[test]
fn for_zero_iterations_when_start_gt_end() {
    assert_int("for i = 5 to 1\n    i\n", 1); // no iterations → body never runs; value is the previous
}

#[test]
fn for_by_zero_runs_nothing() {
    assert_na("for i = 1 to 5 by 0\n    i\n");
}

#[test]
fn for_float_bounds() {
    match run_ir("for i = 0.5 to 2.5\n    i\n").unwrap() {
        Value::Float(f) => assert_eq!(f, 2.5),
        other => panic!("{other:?}"),
    }
}

#[test]
fn for_float_step() {
    // values beyond the start are integral floats; the bound variable is
    // re-normalized to Int when integral (matches the interpreter)
    assert_eq!(
        run_ir("for i = 0 to 1 by 0.25\n    i\n").unwrap(),
        Value::Int(1)
    );
}

#[test]
fn for_dynamic_end_reevaluated() {
    assert_int("n = 3\nfor i = 1 to n\n    n := n - 1\n    i\n", 2);
}

#[test]
fn for_loop_value_is_last_body_value() {
    assert_int("for i = 1 to 3\n    i * 10\n", 30);
}

#[test]
fn for_acc_breaks_at_limit() {
    assert_int(
        "x = 0\nfor i = 1 to 5\n    if i == 3\n        break\n    x := x + i\nx\n",
        3,
    );
}

#[test]
fn for_continue_skips_rest_of_body() {
    assert_int(
        "x = 0\nfor i = 1 to 4\n    if i == 2\n        continue\n    x := x + i\nx\n",
        8,
    );
}

#[test]
fn for_nested_break_inner_only() {
    assert_int(
        "c = 0\nfor i = 1 to 3\n    for j = 1 to 3\n        if j == 2\n            break\n        c := c + 1\nc\n",
        3,
    );
}

#[test]
fn for_nested_continue_inner_only() {
    assert_int(
        "c = 0\nfor i = 1 to 2\n    for j = 1 to 3\n        if j == 2\n            continue\n        c := c + 1\nc\n",
        4,
    );
}

#[test]
fn loop_counter_int_valued() {
    assert_eq!(run_ir("for i = 0 to 2\n    i\n").unwrap(), Value::Int(2));
}

// ──────────────────────────── while

#[test]
fn while_basic() {
    assert_int("i = 0\nwhile i < 3\n    i += 1\ni\n", 3);
}

#[test]
fn while_never_entered() {
    assert_na("while false\n    1\n");
}

#[test]
fn while_break() {
    assert_int(
        "i = 0\nwhile true\n    i += 1\n    if i == 3\n        break\ni\n",
        3,
    );
}

#[test]
fn while_loop_value_is_last_body_value() {
    assert_int("i = 0\nwhile i < 2\n    i += 1\ni\n", 2);
}

#[test]
fn while_continue() {
    assert_int("i = 0\nc = 0\nwhile i < 4\n    i += 1\n    if i == 2\n        continue\n    c := c + i\nc\n", 8);
}

// ──────────────────────────── break / continue errors

#[test]
fn break_outside_loop_errors_with_span() {
    let err = assert_err("break", "break outside of a loop");
    assert_eq!(err.span.unwrap().line, 1);
}

#[test]
fn continue_outside_loop_errors_with_span() {
    let err = assert_err("continue", "continue outside of a loop");
    assert_eq!(err.span.unwrap().line, 1);
}

#[test]
fn break_inside_switch_inside_loop_breaks_loop() {
    // break inside a switch arm targets the enclosing loop, not the switch
    assert_int("x = 0\nfor i = 1 to 3\n    switch i\n        2 =>\n            break\n        => x := x + 1\nx\n", 1);
}

// ──────────────────────────── switch

#[test]
fn switch_subject_match() {
    assert_int(
        "x = switch 2\n    1 => 100\n    2 => 200\n    => 300\nx",
        200,
    );
}

#[test]
fn switch_default_arm() {
    assert_int("x = switch 9\n    1 => 100\n    => 300\nx", 300);
}

#[test]
fn switch_no_match_yields_na() {
    assert_na("x = switch 9\n    1 => 100\n    2 => 200\nx");
}

#[test]
fn switch_no_subject_uses_conditions() {
    assert_int(
        "x = switch\n    1 > 5 => 100\n    1 < 5 => 200\n    => 300\nx\n",
        200,
    );
}

#[test]
fn switch_na_subject_matches_na_pattern() {
    assert_int("x = switch na\n    na => 111\n    1 => 222\nx\n", 111);
}

#[test]
fn switch_na_pattern_no_match_on_numbers() {
    assert_na("x = switch 1\n    na => 111\n    2 => 222\nx\n");
}

#[test]
fn switch_multi_value_arms() {
    assert_int("x = switch 2\n    1, 2 => 42\n    3 => 99\nx\n", 42);
    assert_int("x = switch 1\n    1, 2 => 42\n    3 => 99\nx\n", 42);
    assert_int("x = switch 3\n    1, 2 => 42\n    3 => 99\nx\n", 99);
}

#[test]
fn switch_arm_can_be_multistatement() {
    assert_int(
        "x = switch 2\n    1 =>\n        100\n        101\n    2 =>\n        200\n        250\nx\n",
        250,
    );
}

#[test]
fn switch_first_matching_arm_wins() {
    assert_eq!(
        run_ir("x = switch 1\n    1 => 'first'\n    1 => 'second'\nx\n").unwrap(),
        Value::Str(std::rc::Rc::from("first".to_string()))
    );
}

// ──────────────────────────── once

#[test]
fn once_fires_once_per_run() {
    assert_int(
        "x = 0\nfor i = 1 to 3\n    once\n        x := 10\n    x := x + 1\nx\n",
        13,
    );
}

#[test]
fn once_with_false_test_never_fires() {
    assert_int("x = 0\nonce false\n    x := 1\nx\n", 0);
}

#[test]
fn once_with_true_test_fires() {
    assert_int("x = 0\nonce true\n    x := 42\nx\n", 42);
}

#[test]
fn once_statement_fires() {
    assert_int("x = 0\nonce\n    x := 42\nx\n", 42);
}

// ──────────────────────────── runtime := check

#[test]
fn reassign_undefined_errors_at_runtime() {
    let err = assert_err("x := 1", "cannot assign to `x`: not defined");
    assert_eq!(err.span.unwrap().line, 1);
}

#[test]
fn reassign_undefined_in_dead_branch_is_ok() {
    assert_int("if false\n    x := 1\n99\n", 99);
}

#[test]
fn reassign_undefined_in_live_branch_errors() {
    assert_err("if true\n    x := 1\n", "cannot assign to `x`");
}

#[test]
fn augmented_undefined_errors() {
    assert_err("x += 1", "cannot assign to `x`");
}

// ──────────────────────────── loops and guard

#[test]
fn for_guard_trips_at_a_million() {
    let err = assert_err(
        "x = 0\nfor i = 0 to 2000000000\n    x += 1\nx",
        "loop exceeded",
    );
    assert!(err.span.is_some());
}

#[test]
fn while_guard_trips_at_a_million() {
    let err = assert_err("i = 0\nwhile true\n    i += 1\n", "while loop exceeded");
    assert!(err.span.is_some());
}

// ──────────────────────────── parity battery

#[test]
fn interpreter_ir_parity_battery() {
    const CASES: &[&str] = &[
        "for i = 1 to 5\n    i\n",
        "for i = 0 to 10 by 3\n    i\n",
        "for i = 10 to 0 by -2\n    i\n",
        "for i = 0 to 2 by 0\n    i\n",
        "n = 2\nfor i = 1 to n\n    n := n + 1\n    i\n",
        "x = 0\nfor i = 1 to 4\n    x += i\nx\n",
        "x = 0\nfor i = 1 to 4\n    if i == 3\n        break\n    x += i\nx\n",
        "x = 0\nfor i = 1 to 4\n    if i == 2\n        continue\n    x += i\nx\n",
        "i = 0\nwhile i < 4\n    i += 1\ni\n",
        "i = 5\nwhile i > 0\n    i -= 2\ni\n",
        "if 1 > 0\n    1\nelse\n    2\n",
        "if 1 < 0\n    1\nelse\n    2\n",
        "x = if 1 > 0\n    10\nelse\n    20\nx\n",
        "if 1 > 2\n    1\nelse if 2 > 1\n    2\nelse\n    3\n",
        "x = switch 2\n    1 => 10\n    2 => 20\n    => 30\nx\n",
        "x = switch 9\n    1 => 10\n    2 => 20\nx\n",
        "x = switch\n    1 == 1 => 10\n    2 == 2 => 20\nx\n",
        "x = switch\n    false => 10\n    true => 20\nx\n",
        "x = switch na\n    na => 42\n    1 => 99\nx\n",
        "x = 0\nfor i = 1 to 3\n    once\n        x := 10\n    x := x + 1\nx\n",
        "x = 0\nonce\n    x := 42\nx\n",
        "for i = 1 to 2\n    if i == 1\n        j = 100\n    j\n",
        "for i = 1 to 2\n    q = i * 2\nq\n",
        "for i = 1 to 2\n    i\nfor j = 1 to 2\n    j\n",
        "c = 0\nfor i = 1 to 2\n    for j = 1 to 2\n        c := c + 1\nc\n",
        "while true\n    break\n42\n",
        "for i = 1 to 3\n    if i == 2\n        break\n    i\n",
        "2 > 1 ? 1 : 0",
        "true and false",
        "1 + 2 * 3",
        "'a' < 'b'",
        "x = 1\nx += 5\nx *= 2\nx\n",
    ];
    for (n, src) in CASES.iter().enumerate() {
        let script =
            parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("case {n} parse {src:?}: {e}"));
        let a = eval_script(&script);
        let b = pyne::ir::eval_script_ir(&script);
        match (&a, &b) {
            (Ok(x), Ok(y)) => assert_eq!(format!("{x:?}"), format!("{y:?}"), "case {n} {src:?}"),
            (Err(x), Err(y)) => {
                assert_eq!(x.message, y.message, "case {n} {src:?}");
                assert_eq!(x.span, y.span, "case {n} span diverges: {src:?}");
            }
            _ => panic!("case {n} diverges: {src:?}\ninterp: {a:?}\nir: {b:?}"),
        }
    }
    eprintln!("parity battery: {} cases OK", CASES.len());
}
