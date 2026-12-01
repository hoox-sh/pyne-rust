// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5b: bytecode IR — lowering, verifier, VM, and interpreter parity.

use pyne::eval::{eval_script, Env, Value};
use pyne::ir::{eval_script_ir, verify, Instr, Module, Op, MAX_STACK};
use pyne::lexer::Span;
use pyne::parser::parse;
use std::fs;

fn run_ir(src: &str) -> Result<Value, pyne::eval::EvalError> {
    let script = parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse {src:?}: {e}"));
    eval_script_ir(&script)
}

fn parity(src: &str) -> (Value, Value) {
    let script = parse(&format!("{src}\n")).unwrap();
    (
        eval_script(&script).unwrap(),
        eval_script_ir(&script).unwrap(),
    )
}

fn assert_parity(src: &str) {
    let (a, b) = parity(src);
    assert_eq!(
        format!("{a:?}"),
        format!("{b:?}"),
        "parity mismatch for {src:?}"
    );
}

#[test]
fn interpreter_and_ir_agree_on_program_battery() {
    for src in [
        "x = 1",
        "x = 1\nx",
        "1 + 2 * 3 - 4 / 2",
        "'a' + 'b' + 'c'",
        "x = 3\ny = x * x\ny + 1",
        "x = 2\nx *= x\nx",
        "1 < 2 == true",
        "'abc' == 'abc'",
        "10 % 3 - 7 % 3",
        "true and false or true",
        "(true and false) or true",
        "not (1 < 2)",
        "-3 + -4",
        "0 - 0",
        "1.5 * 2.0",
        "7 / 2",
        "na == na",
        "na < 1",
        "not na",
        "na or na",
        "var v = 42\nv",
        "x = 10\ny = x - 4\ny - 1",
        "'a' + 1 + 'b'",
        "'x' * 3 + 'y'",
        "2 < 3 and 3 < 4",
        "false ? 1 : 2",
        "x = 5\nx += 1\nx *= 2\nx -= 3\nx /= 2\nx",
        "bar_index",
        "time",
    ] {
        assert_parity(src);
    }
}

fn assert_int(src: &str, expected: i64) {
    assert_eq!(run_ir(src).unwrap(), Value::Int(expected), "{src:?}");
}
fn assert_float(src: &str, expected: f64) {
    match run_ir(src).unwrap() {
        Value::Float(f) => assert!((f - expected).abs() < 1e-12, "{src:?}: {f} != {expected}"),
        other => panic!("{src:?}: expected float {expected}, got {other:?}"),
    }
}
fn assert_bool(src: &str, expected: bool) {
    assert_eq!(run_ir(src).unwrap(), Value::Bool(expected), "{src:?}");
}
fn assert_na(src: &str) {
    assert!(matches!(run_ir(src).unwrap(), Value::Na), "{src:?}");
}
fn assert_err(src: &str, needle: &str) -> pyne::eval::EvalError {
    match run_ir(src) {
        Ok(v) => panic!("{src:?}: expected error, got {v:?}"),
        Err(e) => {
            assert!(e.message.contains(needle), "expected {needle:?} in {e}");
            e
        }
    }
}

// ──────────────────────── constants & arithmetic

#[test]
fn const_int_float_bool_str_na() {
    assert_int("42", 42);
    assert_float("2.5", 2.5);
    assert_eq!(
        run_ir("\"abc\"").unwrap(),
        Value::Str(std::rc::Rc::from("abc"))
    );
    assert_eq!(run_ir("true").unwrap(), Value::Bool(true));
    assert_na("na");
}

#[test]
fn arithmetic_precedence_and_assoc() {
    assert_int("1 + 2 * 3", 7);
    assert_int("(1 + 2) * 3", 9);
    assert_int("10 - 4 - 3", 3);
    assert_int("100 / 10 / 2", 5);
    assert_float("7 / 2", 3.5);
}

#[test]
fn mixed_int_float_arithmetic() {
    assert_float("1 + 1.5", 2.5);
    assert_float("2 * 3.5", 7.0);
    assert_eq!(run_ir("1 + 1.5").unwrap(), Value::Float(2.5));
}

#[test]
fn division_and_modulo_by_zero_are_na() {
    assert_na("10 / 0");
    assert_na("1.0 / 0.0");
    assert_na("0 / 0");
    assert_na("10 % 0");
    assert_na("10.5 % 0");
}

#[test]
fn modulo_sign_follows_dividend() {
    assert_int("-7 % 3", -1);
    assert_int("7 % -3", 1);
    assert_int("-7 % -3", -1);
    assert_float("-10.5 % 3", -1.5);
}

#[test]
fn big_ints_stay_exact() {
    assert_eq!(
        run_ir("1234567890123 * 10").unwrap(),
        Value::Int(12345678901230)
    );
}

#[test]
fn int_overflow_errors() {
    assert_err("9223372036854775807 + 1", "overflow");
    assert_err("9223372036854775807 * 2", "overflow");
}

#[test]
fn bitwise_ops() {
    assert_int("1 & 3", 1);
    assert_int("1 | 3", 3);
    assert_int("5 ^ 3", 6);
    assert_int("1 << 4", 16);
    assert_int("1024 >> 2", 256);
}

#[test]
fn bitwise_rejects_floats() {
    assert_err("1.5 & 1", "integer");
    assert_err("~1.5", "requires an integer");
}

// ──────────────────────── unary

#[test]
fn unary_ops() {
    assert_int("-5", -5);
    assert_int("--5", 5);
    assert_float("-4.5", -4.5);
    assert_na("-na");
    assert_int("+5", 5);
    assert_int("~5", !5);
    assert_int("not 5", 0); // bool false → 0? no: `not` returns Bool
    assert_bool("not 5", false);
}

#[test]
fn unary_na_operand_is_na() {
    assert_na("not na");
    assert_na("~na");
}

#[test]
fn unary_type_errors() {
    assert_err("-\"x\"", "unary `-` requires a number");
    assert_err("+\"x\"", "unary `+` requires a number");
}

// ──────────────────────── comparisons

#[test]
fn comparisons() {
    assert_bool("1 < 2", true);
    assert_bool("2 <= 2", true);
    assert_bool("3 > 4", false);
    assert_bool("2 >= 3", false);
    assert_bool("1 == 1", true);
    assert_bool("1 != 2", true);
    assert_bool("1.0 == 1", true);
    assert_bool("0.0 == -0.0", true);
}

#[test]
fn chained_comparison() {
    assert_bool("1 < 2 < 3", true);
    assert_bool("3 < 2 < 4", false);
    assert_bool("1 < 2 < 2", false);
    assert_bool("1 <= 2 <= 3", true);
}

#[test]
fn comparisons_with_na_are_false() {
    for op in ["<", "<=", ">", ">=", "==", "!="] {
        assert_bool(&format!("na {op} 1"), false);
        assert_bool(&format!("1 {op} na"), false);
    }
}

#[test]
fn string_comparisons_lexicographic() {
    assert_bool("\"a\" < \"b\"", true);
    assert_bool("\"b\" < \"a\"", false);
    assert_bool("\"a\" == \"a\"", true);
}

// ──────────────────────── and/or short-circuit

#[test]
fn and_or_return_bool_never_operand() {
    assert_bool("1 and 2", true);
    assert_bool("0 or 0", false);
    assert_bool("'a' and ''", false);
    assert_bool("1 and true", true);
    assert_bool("0 and 1", false);
}

#[test]
fn short_circuit_skips_failing_rhs() {
    // LHS decisive → RHS (which would fail to compile if evaluated at runtime,
    // or error at load) is never run; in IR, undefined names in dead arms are fine.
    assert_bool("false and undefined_name == 1", false);
    assert_bool("true or undefined_name == 1", true);
}

#[test]
fn and_or_na_is_falsy() {
    assert_bool("true and na", false);
    assert_bool("na and false", false);
    assert_bool("na or false", false);
    assert_bool("na or true", true);
    assert_bool("na and na", false);
    assert_bool("na or na", false);
}

#[test]
fn chained_and_or() {
    assert_bool("1 and 2 and 3", true);
    assert_bool("1 and 0 and 3", false);
    assert_bool("0 or 0 or 3", true);
    assert_bool("0 or 0 or 0", false);
}

// ──────────────────────── ternary

#[test]
fn ternary() {
    assert_int("true ? 1 : 2", 1);
    assert_int("false ? 1 : 2", 2);
    assert_int("na ? 1 : 2", 2); // na is falsy
    assert_eq!(
        run_ir("1 > 0 ? 'a' : 'b'").unwrap(),
        Value::Str(std::rc::Rc::from("a"))
    );
}

#[test]
fn ternary_branches_are_lazy() {
    // else arm would fail to compile if both arms were evaluated eagerly
    assert_int("true ? 1 : undefined_name", 1);
    assert_int("false ? 1 : 7", 7);
}

// ──────────────────────── strings

#[test]
fn string_ops() {
    assert_eq!(
        run_ir("'a' + 'b'").unwrap(),
        Value::Str(std::rc::Rc::from("ab"))
    );
    assert_eq!(
        run_ir("'a' + 1").unwrap(),
        Value::Str(std::rc::Rc::from("a1"))
    );
    assert_eq!(
        run_ir("1 + 'a'").unwrap(),
        Value::Str(std::rc::Rc::from("1a"))
    );
    assert_eq!(
        run_ir("'ab' * 3").unwrap(),
        Value::Str(std::rc::Rc::from("ababab"))
    );
    assert_eq!(
        run_ir("'ab' * 0").unwrap(),
        Value::Str(std::rc::Rc::from(String::new()))
    );
    assert_eq!(
        run_ir("'ab' * -1").unwrap(),
        Value::Str(std::rc::Rc::from(String::new()))
    );
}

#[test]
fn string_sub_returns_na() {
    assert_na("'a' - 'b'");
}

// ──────────────────────── assignments & statements

#[test]
fn assign_readback() {
    assert_int("x = 41\nx + 1", 42);
    assert_int("x = 41\nx", 41);
}

#[test]
fn reassign_requires_definition() {
    let err = assert_err("y := 1", "not defined");
    assert_eq!(err.span.unwrap().line, 1);
}

#[test]
fn reassign_works() {
    assert_int("x = 1\nx := 41\nx", 41);
}

#[test]
fn augmented_assign() {
    assert_int("x = 1\nx += 2\nx", 3);
    assert_int("x = 10\nx -= 3\nx", 7);
    assert_int("x = 2\nx *= 3\nx", 6);
    assert_float("x = 7\nx /= 2\nx", 3.5);
    assert_int("x = 7\nx %= 3\nx", 1);
}

#[test]
fn augmented_assign_undefined_errors() {
    assert_err("nope += 1", "nope");
}

#[test]
fn var_and_varip_evaluate_as_plain_binds() {
    assert_int("var x = 5\nx", 5);
    assert_int("varip y = 6\ny", 6);
}

#[test]
fn assignment_value_is_expression() {
    // `y = (x = 2) + 1` is not valid pine; but `y = x = 2` chains via target name
    // is also not valid — just check the last-statement value path instead:
    assert_int("x = 2\ny = x\ny", 2);
}

#[test]
fn reuse_of_slot_is_consistent() {
    assert_int("a = 1\nb = 2\na + b", 3);
    assert_int("a = 1\na = a + 10\na", 11);
}

#[test]
fn statement_boundaries_do_not_leak_stack() {
    // many statements; final answer must be exact
    assert_int("x = 1\nx = x + 1\nx = x + 1\nx = x + 1\nx", 4);
}

#[test]
fn eval_script_ir_returns_na_for_empty_script() {
    let script = parse("").unwrap();
    assert!(matches!(eval_script_ir(&script).unwrap(), Value::Na));
}

#[test]
fn eval_script_ir_last_statement_value() {
    let script = parse("1 + 2\n3 + 4\n").unwrap();
    assert_eq!(eval_script_ir(&script).unwrap(), Value::Int(7));
}

// ──────────────────────── na semantics

#[test]
fn na_arithmetic_propagates() {
    assert_na("na + 1");
    assert_na("1 + na");
    assert_na("na * 1");
    assert_na("na - na");
}

#[test]
fn na_comparisons_are_false() {
    assert_bool("na == na", false);
    assert_bool("na != na", false);
    assert_bool("na < 1", false);
}

// ──────────────────────── unsupported nodes (named, spanned)

#[test]
fn calls_are_supported_in_5d() {
    assert_eq!(run_ir("f(x) => x * 2\nf(21)\n").unwrap(), Value::Int(42));
    let err = assert_err("f(1)", "unknown function `f`");
    assert!(err.span.is_some());
}

#[test]
fn tuples_are_supported_in_5d() {
    assert_eq!(run_ir("[a, b] = [40, 2]\na + b\n").unwrap(), Value::Int(42));
}

#[test]
fn member_access_on_tracked_scalar_is_na() {
    // Slice 25a: unknown member on a built-in scalar receiver is `na`
    // (PYNE soft-fail), not an error.
    assert!(matches!(run_ir("x = 1\nx.y").unwrap(), Value::Na));
}

#[test]
fn subscripts_are_unsupported() {
    assert_err("var x = \"s\"\nx[0]", "subscript");
}

#[test]
fn control_flow_supported_now() {
    // slice 5c: these all evaluate now
    assert_int("if 1\n    2\nelse\n    3", 2);
    assert_err("break", "break outside of a loop");
    assert_err("continue", "continue outside of a loop");
    // slice 5e: for-in is supported
    assert_int("for i in [1, 2]\n    i", 2);
}

#[test]
fn function_decls_are_supported_in_5d() {
    assert!(matches!(run_ir("f(x) => x\n").unwrap(), Value::Function(_)));
    assert_eq!(run_ir("f(x) => x + 1\nf(41)\n").unwrap(), Value::Int(42));
}

#[test]
fn export_statement_records_export() {
    // 5g: `export x = 1` is supported: the statement evaluates and the name
    // is recorded for the run's export list (interpreter parity).
    assert_eq!(run_ir("export x = 1\nx\n").unwrap(), Value::Int(1));
}

#[test]
fn export_type_is_supported_in_scalar_compiler() {
    // `export type` records the export and still binds the type (interpreter parity).
    let src = "export type T\n    float x\n";
    let script = parse(src).unwrap();
    let v = pyne::ir::eval_script_ir(&script).unwrap();
    assert!(matches!(v, Value::Type(_)), "{v:?}");
}

// ──────────────────────── undefined names

#[test]
fn undefined_name_errors_with_span() {
    let err = assert_err("undefined_thing + 1", "undefined name `undefined_thing`");
    assert_eq!(err.span.unwrap().line, 1);
    assert_eq!(err.span.unwrap().column, 0);
}

#[test]
fn undefined_name_in_dead_branch_is_ok() {
    assert_bool("false and undefined_thing == 1", false);
    assert_bool("true or undefined_thing == 1", true);
}

// ──────────────────────── verifier

fn sp() -> Span {
    Span {
        start: 0,
        end: 1,
        line: 1,
        column: 0,
    }
}

fn module(code: Vec<Instr>, n_slots: u16) -> Module {
    Module {
        consts: vec![Value::Na, Value::Int(1)],
        strings: vec!["nope".to_string()],
        spans: vec![sp()],
        site_ta: vec![0],
        site_series: vec![0],
        code,
        functions: vec![],
        types: vec![],
        enums: vec![],
        methods: vec![],
        call_sites: vec![],
        globals: vec![],
        n_globals: 0,
        n_slots,
        imports: vec![],
    }
}

fn ins(span: u32, op: Op) -> Instr {
    Instr {
        op,
        a: 0,
        b: 0,
        c: 0,
        span,
    }
}

#[test]
fn verifier_rejects_stack_underflow() {
    let m = module(vec![ins(0, Op::Pop)], 0);
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("underflow"), "{err}");
}

#[test]
fn verifier_rejects_jump_out_of_range() {
    let m = module(
        vec![Instr {
            op: Op::Jump,
            a: 9,
            b: 0,
            c: 0,
            span: 0,
        }],
        0,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("jump target"), "{err}");
}

#[test]
fn verifier_rejects_missing_span() {
    let m = module(
        vec![Instr {
            op: Op::Pop,
            a: 0,
            b: 0,
            c: 0,
            span: u32::MAX,
        }],
        0,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("no source span"), "{err}");
}

#[test]
fn verifier_rejects_const_out_of_range() {
    let m = module(
        vec![Instr {
            op: Op::Const(42),
            a: 42,
            b: 0,
            c: 0,
            span: 0,
        }],
        0,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("const index"), "{err}");
}

#[test]
fn verifier_rejects_slot_out_of_range() {
    let m = module(
        vec![Instr {
            op: Op::Load(3),
            a: 3,
            b: 0,
            c: 0,
            span: 0,
        }],
        1,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("slot"), "{err}");
}

#[test]
fn verifier_rejects_loadnamed_out_of_range() {
    let m = module(
        vec![Instr {
            op: Op::LoadNamed(9),
            a: 9,
            b: 0,
            c: 0,
            span: 0,
        }],
        0,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("string index"), "{err}");
}

#[test]
fn verifier_rejects_stack_overflow() {
    // MAX_STACK pushes without pops: depth 1025 > 1024
    let mut code = Vec::with_capacity(MAX_STACK + 2);
    for _ in 0..(MAX_STACK + 1) {
        code.push(Instr {
            op: Op::Const(1),
            a: 1,
            b: 0,
            c: 0,
            span: 0,
        });
    }
    code.push(Instr {
        op: Op::Halt,
        a: 0,
        b: 0,
        c: 0,
        span: 0,
    });
    let m = module(code, 0);
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("stack overflow"), "{err}");
}

#[test]
fn verifier_rejects_inconsistent_stack_depth_at_join() {
    // 0: Const(1)        depth 1
    // 1: JumpIfFalse(4)  pops -> depth 0; target 4 entered at depth 0
    // 2: Const(1)        depth 1
    // 3: Jump(4)         depth 1 → target 4 entered at depth 1  ← mismatch
    // 4: Halt
    let m = module(
        vec![
            Instr {
                op: Op::Const(1),
                a: 1,
                b: 0,
                c: 0,
                span: 0,
            },
            Instr {
                op: Op::JumpIfFalse,
                a: 4,
                b: 0,
                c: 0,
                span: 0,
            },
            Instr {
                op: Op::Const(1),
                a: 1,
                b: 0,
                c: 0,
                span: 0,
            },
            Instr {
                op: Op::Jump,
                a: 4,
                b: 0,
                c: 0,
                span: 0,
            },
            Instr {
                op: Op::Halt,
                a: 0,
                b: 0,
                c: 0,
                span: 0,
            },
        ],
        0,
    );
    let err = verify(&m).unwrap_err();
    assert!(err.message.contains("inconsistent stack depth"), "{err}");
}

#[test]
fn verifier_accepts_jump_to_end() {
    let m = module(
        vec![
            Instr {
                op: Op::Const(1),
                a: 1,
                b: 0,
                c: 0,
                span: 0,
            },
            Instr {
                op: Op::Jump,
                a: 2,
                b: 0,
                c: 0,
                span: 0,
            },
        ],
        0,
    );
    verify(&m).expect("jump to end is legal");
}

// ──────────────────────── negative control: tampered IR must mis-execute

#[test]
fn tampered_opcode_changes_result() {
    let script = parse("1 + 2\n").unwrap();
    let good = eval_script_ir(&script).unwrap();
    assert_eq!(good, Value::Int(3));
    // compile a second time and patch Add -> Sub in the code
    let mut bad = pyne::ir::eval_script_ir; // silence unused
    let _ = &mut bad;
    let module = lower_and_patch();
    let out = pyne::ir::run(&module).unwrap();
    assert_eq!(out, Value::Int(-1)); // 1 - 2 = -1, not 3
}

fn lower_and_patch() -> Module {
    let script = parse("1 + 2\n").unwrap();
    // Lower through the public path by re-running with a patched op:
    // compile normally, then flip the Add instruction to Sub.
    let module = pyne::ir::lower_script(&script).unwrap();
    verify(&module).unwrap();
    let mut m = module.clone();
    for ins in m.code.iter_mut() {
        if ins.op == Op::Add {
            ins.op = Op::Sub;
        }
    }
    m
}

// ──────────────────────── golden parity (interpreter vs IR)

fn load_goldens() -> Vec<(String, String, String)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/eval/scalar.tsv");
    let content = fs::read_to_string(path).expect("read scalar.tsv");
    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let id = parts.next().unwrap().to_string();
        let expr = parts.next().unwrap().to_string();
        let expected = parts.next().unwrap().to_string();
        out.push((id, expr, expected));
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                other => panic!("bad escape in golden TSV: {other:?}"),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn golden_parity_interp_vs_ir() {
    let cases = load_goldens();
    assert_eq!(cases.len(), 169, "expected 169 golden cases");
    let mut checked = 0usize;
    let mut skipped = 0usize;
    let mut failures = Vec::new();
    for (id, expr, expected) in &cases {
        if expected == "unsupported_by_pyne" {
            skipped += 1;
            continue;
        }
        let script = parse(&format!("{expr}\n")).unwrap_or_else(|e| panic!("{id}: parse {e}"));
        let interp = eval_script(&script);
        let ir = eval_script_ir(&script);
        let same = match (&interp, &ir) {
            (Ok(a), Ok(b)) => format!("{a:?}") == format!("{b:?}"),
            (Err(a), Err(b)) => a.message == b.message,
            _ => false,
        };
        if !same {
            failures.push(format!(
                "{id}: {expr}\n  interp: {interp:?}\n  ir:     {ir:?}"
            ));
        }
        // IR must also agree with the golden expectation, not just the interpreter
        if let Ok(v) = &ir {
            let ok = match (expected.as_str(), v) {
                ("na", Value::Na) => true,
                (e, Value::Bool(_)) if e.starts_with("unsupported_") => true,
                _ => match (expected.split_once(':'), v) {
                    (Some(("int", e)), Value::Int(i)) => e.parse::<i64>().unwrap() == *i,
                    (Some(("int", e)), Value::Bool(b)) => e.parse::<i64>().unwrap() == *b as i64,
                    (Some(("float", e)), Value::Float(f)) => e.parse::<f64>().unwrap() == *f,
                    (Some(("bool", e)), Value::Bool(b)) => e.parse::<bool>().unwrap() == *b,
                    (Some(("str", e)), Value::Str(s)) => unescape(e).as_str() == s.as_ref(),
                    (Some(("color", e)), Value::Color(c)) => e == c.as_ref(),
                    _ => false,
                },
            };
            assert!(ok, "{id}: golden mismatch: expected {expected}, got {v:?}");
        }
        checked += 1;
    }
    assert!(
        failures.is_empty(),
        "{} golden mismatch(es):\n{}",
        failures.len(),
        failures.join("\n---\n")
    );
    assert_eq!(checked + skipped, 169);
    eprintln!("golden parity: {checked} checked, {skipped} skipped");
}

#[test]
fn eval_expr_ir_matches_interpreter_on_subset() {
    for src in [
        "1 + 2 * 3",
        "'a' + 'b'",
        "true and false",
        "na == na",
        "7 % 3",
    ] {
        let script = parse(&format!("{src}\n")).unwrap();
        let mut env = Env::new();
        let expected = eval_script(&script).unwrap();
        let expr = match &script.body[0] {
            pyne::ast::Stmt::Expr(e) => &e.value,
            _ => panic!(),
        };
        let got = pyne::ir::eval_expr_ir(expr, &mut env).unwrap();
        assert_eq!(format!("{expected:?}"), format!("{got:?}"), "{src}");
    }
}
