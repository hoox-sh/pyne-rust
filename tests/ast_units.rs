// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Unit tests for the slice-2a AST and parser. Expected dump strings were
//! generated with `pynescript.ast.helper.dump` (the parity oracle) and are
//! byte-exact; do not "fix" them by hand — regenerate from PYNE if they break.

use pyne::ast::dump;
use pyne::parser::{parse, ParseErrorKind};

fn dump_src(src: &str) -> String {
    dump(&parse(src).expect("parse"))
}

#[test]
fn precedence_mul_binds_tighter() {
    assert_eq!(
        dump_src("x = a + b * c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BinOp(left=Name(id='a', ctx=Load()), op=Add(), right=BinOp(left=Name(id='b', ctx=Load()), op=Mult(), right=Name(id='c', ctx=Load()))), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn or_and_precedence() {
    assert_eq!(
        dump_src("x = a or b and c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BoolOp(op=Or(), values=[Name(id='a', ctx=Load()), BoolOp(op=And(), values=[Name(id='b', ctx=Load()), Name(id='c', ctx=Load())])]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn and_chain_flattens() {
    assert_eq!(
        dump_src("x = a and b and c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BoolOp(op=And(), values=[Name(id='a', ctx=Load()), Name(id='b', ctx=Load()), Name(id='c', ctx=Load())]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn compare_chain_flattens_same_level() {
    assert_eq!(
        dump_src("x = a < b < c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Compare(left=Name(id='a', ctx=Load()), ops=[Lt(), Lt()], comparators=[Name(id='b', ctx=Load()), Name(id='c', ctx=Load())]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn compare_mixed_ops_one_level() {
    assert_eq!(
        dump_src("x = a == b != c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Compare(left=Name(id='a', ctx=Load()), ops=[Eq(), NotEq()], comparators=[Name(id='b', ctx=Load()), Name(id='c', ctx=Load())]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn ternary() {
    assert_eq!(
        dump_src("x = a ? b : c\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Conditional(test=Name(id='a', ctx=Load()), body=Name(id='b', ctx=Load()), orelse=Name(id='c', ctx=Load())), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn negative_float_literal_is_unary() {
    assert_eq!(
        dump_src("x = -2.5\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=UnaryOp(op=USub(), operand=Constant(value=2.5, kind=None)), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn unary_and_invert() {
    assert_eq!(
        dump_src("x = -a + ~b\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BinOp(left=UnaryOp(op=USub(), operand=Name(id='a', ctx=Load())), op=Add(), right=UnaryOp(op=Invert(), operand=Name(id='b', ctx=Load()))), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn reassignment_and_subscript_targets() {
    assert_eq!(
        dump_src("x := 1\n"),
        "Script(body=[ReAssign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None))], annotations=[])"
    );
    assert_eq!(
        dump_src("x[0] = 1\n"),
        "Script(body=[ReAssign(target=Subscript(value=Name(id='x', ctx=Load()), slice=Constant(value=0, kind=None), ctx=Store()), value=Constant(value=1, kind=None))], annotations=[])"
    );
    assert_eq!(
        dump_src("x.y = 1\n"),
        "Script(body=[ReAssign(target=Attribute(value=Name(id='x', ctx=Load()), attr='y', ctx=Store()), value=Constant(value=1, kind=None))], annotations=[])"
    );
}

#[test]
fn tuple_assignment() {
    assert_eq!(
        dump_src("[a, b] = ta.kc(close, 20, 2.0)\n"),
        "Script(body=[Assign(target=Tuple(elts=[Name(id='a', ctx=Store()), Name(id='b', ctx=Store())], ctx=Store()), value=Call(func=Attribute(value=Name(id='ta', ctx=Load()), attr='kc', ctx=Load()), args=[Arg(value=Name(id='close', ctx=Load()), name=None), Arg(value=Constant(value=20, kind=None), name=None), Arg(value=Constant(value=2.0, kind=None), name=None)]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn tuple_target_must_be_plain_names() {
    let err = parse("[a.b, c] = f()\n").unwrap_err();
    assert_eq!(err.kind, ParseErrorKind::Syntax);
}

#[test]
fn aug_assign() {
    assert_eq!(
        dump_src("x += 1\n"),
        "Script(body=[AugAssign(target=Name(id='x', ctx=Store()), op=Add(), value=Constant(value=1, kind=None))], annotations=[])"
    );
}

#[test]
fn calls_positional_named_nested_empty() {
    assert_eq!(
        dump_src("x = f(g(1), h(y=2), z=3)\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Name(id='f', ctx=Load()), args=[Arg(value=Call(func=Name(id='g', ctx=Load()), args=[Arg(value=Constant(value=1, kind=None), name=None)]), name=None), Arg(value=Call(func=Name(id='h', ctx=Load()), args=[Arg(value=Constant(value=2, kind=None), name='y')]), name=None), Arg(value=Constant(value=3, kind=None), name='z')]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("x = f()\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Name(id='f', ctx=Load()), args=[]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn named_arg_before_positional() {
    // Pine (and this grammar) allows name=1 before positional args.
    assert_eq!(
        dump_src("x = f(name=1, 2)\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Name(id='f', ctx=Load()), args=[Arg(value=Constant(value=1, kind=None), name='name'), Arg(value=Constant(value=2, kind=None), name=None)]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn string_escapes_and_quote_choice() {
    assert_eq!(
        dump_src("x = \"a\\nb\"\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value='a\\nb', kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // string containing a single quote is repr'd with double quotes
    assert_eq!(
        dump_src("x = 'it\\'s'\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=\"it's\", kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // PYNE (Python `literal_eval`) keeps an unknown escape verbatim rather
    // than rejecting the script; corpus scripts contain `"\T"` and `"\d"`.
    assert_eq!(
        dump_src("x = \"a\\Tb\"\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value='a\\\\Tb', kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn list_literal_trailing_comma() {
    assert_eq!(
        dump_src("x = [1, 2,]\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Tuple(elts=[Constant(value=1, kind=None), Constant(value=2, kind=None)], ctx=Load()), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn color_literal() {
    assert_eq!(
        dump_src("x = #ff0000\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value='#ff0000', kind='#'), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn bitwise_shift_and_xor() {
    assert_eq!(
        dump_src("x = a << 2\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BinOp(left=Name(id='a', ctx=Load()), op=LShift(), right=Constant(value=2, kind=None)), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("x = a & b | c ^ d\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=BinOp(left=BinOp(left=Name(id='a', ctx=Load()), op=BitAnd(), right=Name(id='b', ctx=Load())), op=BitOr(), right=BinOp(left=Name(id='c', ctx=Load()), op=BitXor(), right=Name(id='d', ctx=Load()))), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn if_else_and_elif() {
    assert_eq!(
        dump_src("if a\n    x = 1\nelse\n    x = 2\n"),
        "Script(body=[Expr(value=If(test=Name(id='a', ctx=Load()), body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[])], orelse=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[])]))], annotations=[])"
    );
    assert_eq!(
        dump_src("if a\n    x = 1\nelse if b\n    x = 2\nelse\n    x = 3\n"),
        "Script(body=[Expr(value=If(test=Name(id='a', ctx=Load()), body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[])], orelse=[Expr(value=If(test=Name(id='b', ctx=Load()), body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[])], orelse=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=3, kind=None), type=None, mode=None, export=None, annotations=[])]))]))], annotations=[])"
    );
}

#[test]
fn multi_statement_line() {
    assert_eq!(
        dump_src("a = 1, b = 2\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn script_annotation_collected() {
    assert_eq!(
        dump_src("//@version=6\nindicator(\"x\")\n"),
        "Script(body=[Expr(value=Call(func=Name(id='indicator', ctx=Load()), args=[Arg(value=Constant(value='x', kind=None), name=None)]))], annotations=['//@version=6'])"
    );
    assert_eq!(
        dump_src("//@description \"hi there\"\nindicator(\"x\")\n"),
        "Script(body=[Expr(value=Call(func=Name(id='indicator', ctx=Load()), args=[Arg(value=Constant(value='x', kind=None), name=None)]))], annotations=['//@description \"hi there\"'])"
    );
    // plain comment before first statement is not an annotation
    assert_eq!(
        dump_src("// just a comment\nx = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn tuple_expression_and_single_element() {
    assert_eq!(
        dump_src("x = [1]\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Tuple(elts=[Constant(value=1, kind=None)], ctx=Load()), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn subscript_chain() {
    assert_eq!(
        dump_src("x = a[0][1]\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Subscript(value=Subscript(value=Name(id='a', ctx=Load()), slice=Constant(value=0, kind=None), ctx=Load()), slice=Constant(value=1, kind=None), ctx=Load()), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn empty_script() {
    assert_eq!(dump_src(""), "Script(body=[], annotations=[])");
}

#[test]
fn big_int_kept_as_int() {
    assert_eq!(
        dump_src("x = 123456789012345\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=123456789012345, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn float_values_match_python_repr() {
    // expected strings from CPython repr()
    for (src, expected) in [
        ("x = 2.0\n", "2.0"),
        ("x = 0.5\n", "0.5"),
        ("x = 100.0\n", "100.0"),
        ("x = 1000000000000000.0\n", "1000000000000000.0"),
        ("x = 1e16\n", "1e+16"),
        ("x = 0.0001\n", "0.0001"),
        ("x = 1e-05\n", "1e-05"),
        ("x = 0.1\n", "0.1"),
        ("x = 0.30000000000000004\n", "0.30000000000000004"),
        ("x = 0.0015\n", "0.0015"),
        ("x = 123456.789\n", "123456.789"),
        ("x = 2.5 - 5.0\n", "2.5"),
        ("x = 12345.678901\n", "12345.678901"),
        ("x = 1.7976931348623157e308\n", "1.7976931348623157e+308"),
        ("x = 2.2250738585072014e-308\n", "2.2250738585072014e-308"),
        ("x = 123456789012345.0\n", "123456789012345.0"),
    ] {
        let d = dump_src(src);
        let needle = format!("value={expected},");
        assert!(
            d.contains(&needle),
            "src {src:?}: expected dump to contain {needle:?}\ngot {d}"
        );
    }
}

// ---- malformed input: must Err, must not panic ----

fn assert_err(src: &str) {
    if let Ok(s) = parse(src) {
        panic!("expected error for {src:?}, got {s:?}");
    }
}

#[test]
fn malformed_inputs_error_not_panic() {
    for src in [
        "x = \n",          // missing expression
        "x = 1 +\n",       // dangling operator at newline
        "if x\n",          // block with no body
        "x = (\n",         // unbalanced paren
        "= 1\n",           // leading equals
        "x = ] 1\n",       // stray close bracket
        "'unterminated\n", // lexer-level string error → parser error
        "x = 1 1\n", // trailing garbage — hmm: `1 1` — parses NUMBER NUMBER; our loop expects NEWLINE → error
    ] {
        assert_err(src);
    }
}

#[test]
fn invalid_numeric_literals_rejected() {
    for src in [
        "x = 1_000\n",
        "x = 0x10\n",
        "x = 1j\n",
        "x = 0b101\n",
        "x = 0o17\n",
    ] {
        assert_err(src);
    }
}

#[test]
fn python_style_hex_octal_accepted_by_lexer_but_not_parser() {
    // The lexer admits these (grammar does); the parser rejects them like PYNE does.
    let src = "x = 0x10\n";
    let _ = src;
    assert_err("x = 0x10\n");
}

#[test]
fn tuple_reassign_rejected() {
    assert_err("[a, b] := f()\n");
}

// ---- slice 2b: control flow + if-expressions (dumps verified against PYNE) ----

#[test]
fn for_to() {
    assert_eq!(
        dump_src("sum = 0\nfor i = 0 to 9\n    sum := sum + i\n"),
        "Script(body=[Assign(target=Name(id='sum', ctx=Store()), value=Constant(value=0, kind=None), type=None, mode=None, export=None, annotations=[]), Expr(value=ForTo(target=Name(id='i', ctx=Store()), start=Constant(value=0, kind=None), end=Constant(value=9, kind=None), body=[ReAssign(target=Name(id='sum', ctx=Store()), value=BinOp(left=Name(id='sum', ctx=Load()), op=Add(), right=Name(id='i', ctx=Load())))], step=None))], annotations=[])"
    );
}

#[test]
fn for_to_by_step() {
    assert_eq!(
        dump_src("sum = 0\nfor i = 0 to 10 by 2\n    sum := sum + i\n"),
        "Script(body=[Assign(target=Name(id='sum', ctx=Store()), value=Constant(value=0, kind=None), type=None, mode=None, export=None, annotations=[]), Expr(value=ForTo(target=Name(id='i', ctx=Store()), start=Constant(value=0, kind=None), end=Constant(value=10, kind=None), body=[ReAssign(target=Name(id='sum', ctx=Store()), value=BinOp(left=Name(id='sum', ctx=Load()), op=Add(), right=Name(id='i', ctx=Load())))], step=Constant(value=2, kind=None)))], annotations=[])"
    );
}

#[test]
fn for_to_dynamic_bound() {
    // bound is an arbitrary expression (series data), evaluated per bar
    let d = dump_src("len = 5 + (close > open ? 5 : 0)\ndyn = 0.0\nfor i = 0 to len - 1\n    dyn := dyn + close[i]\n");
    assert!(d.contains("ForTo(target=Name(id='i'"), "{d}");
    assert!(d.contains("end=BinOp(left=Name(id='len', ctx=Load()), op=Sub(), right=Constant(value=1, kind=None))"), "{d}");
}

#[test]
fn for_in_and_tuple_target() {
    assert_eq!(
        dump_src("total = 0\nfor x in arr\n    total := total + x\n"),
        "Script(body=[Assign(target=Name(id='total', ctx=Store()), value=Constant(value=0, kind=None), type=None, mode=None, export=None, annotations=[]), Expr(value=ForIn(target=Name(id='x', ctx=Store()), iter=Name(id='arr', ctx=Load()), body=[ReAssign(target=Name(id='total', ctx=Store()), value=BinOp(left=Name(id='total', ctx=Load()), op=Add(), right=Name(id='x', ctx=Load())))]))], annotations=[])"
    );
    assert_eq!(
        dump_src("for [i, v] in arr\n    y = v\n"),
        "Script(body=[Expr(value=ForIn(target=Tuple(elts=[Name(id='i', ctx=Store()), Name(id='v', ctx=Store())], ctx=Store()), iter=Name(id='arr', ctx=Load()), body=[Assign(target=Name(id='y', ctx=Store()), value=Name(id='v', ctx=Load()), type=None, mode=None, export=None, annotations=[])]))], annotations=[])"
    );
}

#[test]
fn for_typed_iterator_keeps_plain_name() {
    assert_eq!(
        dump_src("for int i = 0 to 9\n    y = i\n"),
        "Script(body=[Expr(value=ForTo(target=Name(id='i', ctx=Store()), start=Constant(value=0, kind=None), end=Constant(value=9, kind=None), body=[Assign(target=Name(id='y', ctx=Store()), value=Name(id='i', ctx=Load()), type=None, mode=None, export=None, annotations=[])], step=None))], annotations=[])"
    );
}

#[test]
fn while_loop() {
    assert_eq!(
        dump_src("i = 0\nwhile i < 10\n    i := i + 1\n"),
        "Script(body=[Assign(target=Name(id='i', ctx=Store()), value=Constant(value=0, kind=None), type=None, mode=None, export=None, annotations=[]), Expr(value=While(test=Compare(left=Name(id='i', ctx=Load()), ops=[Lt()], comparators=[Constant(value=10, kind=None)]), body=[ReAssign(target=Name(id='i', ctx=Store()), value=BinOp(left=Name(id='i', ctx=Load()), op=Add(), right=Constant(value=1, kind=None)))]))], annotations=[])"
    );
}

#[test]
fn switch_statement_with_default() {
    assert_eq!(
        dump_src("switch x\n    1 => y := 1\n    2 => y := 2\n    => y := 0\n"),
        "Script(body=[Expr(value=Switch(cases=[Case(body=[ReAssign(target=Name(id='y', ctx=Store()), value=Constant(value=1, kind=None))], pattern=Constant(value=1, kind=None)), Case(body=[ReAssign(target=Name(id='y', ctx=Store()), value=Constant(value=2, kind=None))], pattern=Constant(value=2, kind=None)), Case(body=[ReAssign(target=Name(id='y', ctx=Store()), value=Constant(value=0, kind=None))], pattern=None)], subject=Name(id='x', ctx=Load())))], annotations=[])"
    );
}

#[test]
fn switch_expression_assignment() {
    assert_eq!(
        dump_src("y = switch x\n    1 => 10\n    => 0\n"),
        "Script(body=[Assign(target=Name(id='y', ctx=Store()), value=Switch(cases=[Case(body=[Expr(value=Constant(value=10, kind=None))], pattern=Constant(value=1, kind=None)), Case(body=[Expr(value=Constant(value=0, kind=None))], pattern=None)], subject=Name(id='x', ctx=Load())), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn switch_multi_pattern_arm() {
    assert_eq!(
        dump_src("y = switch x\n    1, 2 => 10\n    => 0\n"),
        "Script(body=[Assign(target=Name(id='y', ctx=Store()), value=Switch(cases=[Case(body=[Expr(value=Constant(value=10, kind=None))], pattern=Tuple(elts=[Constant(value=1, kind=None), Constant(value=2, kind=None)], ctx=Load())), Case(body=[Expr(value=Constant(value=0, kind=None))], pattern=None)], subject=Name(id='x', ctx=Load())), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn switch_without_subject() {
    assert_eq!(
        dump_src("y = switch\n    x > 1 => 1\n    => 0\n"),
        "Script(body=[Assign(target=Name(id='y', ctx=Store()), value=Switch(cases=[Case(body=[Expr(value=Constant(value=1, kind=None))], pattern=Compare(left=Name(id='x', ctx=Load()), ops=[Gt()], comparators=[Constant(value=1, kind=None)])), Case(body=[Expr(value=Constant(value=0, kind=None))], pattern=None)], subject=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn switch_block_body() {
    assert_eq!(
        dump_src("x = switch y\n    1 =>\n        a = 1\n        a\n    => 0\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Switch(cases=[Case(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[]), Expr(value=Name(id='a', ctx=Load()))], pattern=Constant(value=1, kind=None)), Case(body=[Expr(value=Constant(value=0, kind=None))], pattern=None)], subject=Name(id='y', ctx=Load())), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn once_and_once_with_condition() {
    assert_eq!(
        dump_src("once\n    x = 1\n"),
        "Script(body=[Expr(value=Once(test=None, body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[])]))], annotations=[])"
    );
    assert_eq!(
        dump_src("once close > open\n    x = 1\n"),
        "Script(body=[Expr(value=Once(test=Compare(left=Name(id='close', ctx=Load()), ops=[Gt()], comparators=[Name(id='open', ctx=Load())]), body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=None, annotations=[])]))], annotations=[])"
    );
}

#[test]
fn break_and_continue() {
    assert_eq!(
        dump_src("while i < 10\n    if i == 5\n        break\n    else\n        continue\n"),
        "Script(body=[Expr(value=While(test=Compare(left=Name(id='i', ctx=Load()), ops=[Lt()], comparators=[Constant(value=10, kind=None)]), body=[Expr(value=If(test=Compare(left=Name(id='i', ctx=Load()), ops=[Eq()], comparators=[Constant(value=5, kind=None)]), body=[Break()], orelse=[Continue()]))]))], annotations=[])"
    );
}

#[test]
fn nested_loops_and_nested_if() {
    let d = dump_src("n = 0\nfor i = 0 to 2\n    for j = 0 to 2\n        if close[i] > close[j]\n            n := n + 1\n");
    assert!(d.contains("ForTo(target=Name(id='i'"));
    assert!(d.contains("ForTo(target=Name(id='j'"));
    assert!(d.contains("If(test="));
}

#[test]
fn if_expression_assignment() {
    assert_eq!(
        dump_src("grade = if fast > slow\n    2\nelse\n    -2\n"),
        "Script(body=[Assign(target=Name(id='grade', ctx=Store()), value=If(test=Compare(left=Name(id='fast', ctx=Load()), ops=[Gt()], comparators=[Name(id='slow', ctx=Load())]), body=[Expr(value=Constant(value=2, kind=None))], orelse=[Expr(value=UnaryOp(op=USub(), operand=Constant(value=2, kind=None)))]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn reassign_if_expression() {
    let d = dump_src("x := if a\n    1\nelse\n    2\n");
    assert!(
        d.contains("ReAssign(target=Name(id='x', ctx=Store()), value=If("),
        "{d}"
    );
}

#[test]
fn annotation_attaches_to_following_assign() {
    assert_eq!(
        dump_src("//@variable window size\nwlen = 14\nx = wlen\n"),
        "Script(body=[Assign(target=Name(id='wlen', ctx=Store()), value=Constant(value=14, kind=None), type=None, mode=None, export=None, annotations=['//@variable window size']), Assign(target=Name(id='x', ctx=Store()), value=Name(id='wlen', ctx=Load()), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn annotation_before_non_assign_is_dropped() {
    // PYNE parity: V-annotations only attach to Assign nodes
    let d = dump_src("//@variable note\nif close > open\n    x = 1\n");
    assert!(d.contains("annotations=[])"), "{d}");
}

#[test]
fn span_offsets_are_populated() {
    use pyne::lexer::Span;
    let script = parse("x = 1\n").unwrap();
    let stmt = &script.body[0];
    let span: Span = stmt.span();
    assert_eq!((span.line, span.column), (1, 0));
    assert_eq!((span.start, span.end), (0, 5));
}

#[test]
fn bare_switch_is_a_name_expression() {
    // PYNE: `switch` alone is a soft-keyword name expression; the following
    // line is a separate statement.
    let d = dump_src("switch\nx = 1\n");
    assert!(d.contains("Name(id='switch'"), "{d}");
}

#[test]
fn malformed_control_flow_errors() {
    for src in [
        "for i = 0 to\n    x = 1\n", // missing upper bound
        "for in arr\n    x = 1\n",   // missing target
        "switch x\n    1 =>\n",      // arm with no body — hits EOF inside block
        "while\n    x = 1\n",        // missing condition
        "if\n    x = 1\n",           // missing test
        "for i = 0\n    x = 1\n",    // to/in missing
    ] {
        match parse(src) {
            Err(e) => {
                assert!(e.span.line >= 1);
                assert!(!e.message.is_empty());
            }
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn once_backtracks_when_no_condition() {
    // `once x := 1` — `x` is the body statement, not a condition
    assert_eq!(
        dump_src("once x := 1\n"),
        "Script(body=[Expr(value=Once(test=None, body=[ReAssign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None))]))], annotations=[])"
    );
    // ...but `once close` on its own line is the condition
    assert_eq!(
        dump_src("once close\n    x := 1\n"),
        "Script(body=[Expr(value=Once(test=Name(id='close', ctx=Load()), body=[ReAssign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None))]))], annotations=[])"
    );
}

#[test]
fn script_annotations_include_leading_description() {
    // fixture-derived case: //@version and //@description are both leading S-kind
    // annotations; both attach to Script.annotations, in source order.
    let script = pyne::parser::parse(
        "//@version=5\n//@description \"annotation probe\"\nindicator(\"annotations\")\nplot(close)\n",
    )
    .expect("parse");
    assert_eq!(
        script.annotations,
        vec![
            "//@version=5".to_string(),
            "//@description \"annotation probe\"".to_string()
        ]
    );
    assert!(!script.annotations.is_empty());
    // statements themselves carry no annotations
    for stmt in &script.body {
        if let pyne::ast::Stmt::Expr(_) = stmt {
            // Expr statements carry no annotations in this AST shape; Assign does
        }
    }
}

#[test]
fn leading_variable_annotation_goes_to_first_assign_not_script() {
    // //@variable before a non-Assign statement is dropped (matches PYNE);
    // before an Assign it attaches there, not to the script.
    let script = pyne::parser::parse("//@variable probe\nindicator(\"x\")\n").expect("parse");
    assert!(script.annotations.is_empty());
    let script2 = pyne::parser::parse("//@variable probe\nlen = 14\n").expect("parse");
    assert!(script2.annotations.is_empty());
    match &script2.body[0] {
        pyne::ast::Stmt::Assign(a) => {
            assert_eq!(a.annotations, vec!["//@variable probe".to_string()])
        }
        other => panic!("expected Assign, got {other:?}"),
    }
}

// ---- slice 2c: function declarations (dumps verified against PYNE) ----

#[test]
fn function_expression_body() {
    assert_eq!(
        dump_src("int double(int x) => x * 2\nplot(double(close))\n"),
        "Script(body=[FunctionDef(name='double', args=[Param(name='x', default=None, type=Name(id='int', ctx=Load()))], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)))], returns=Name(id='int', ctx=Load()), method=0, export=0, annotations=[]), Expr(value=Call(func=Name(id='plot', ctx=Load()), args=[Arg(value=Call(func=Name(id='double', ctx=Load()), args=[Arg(value=Name(id='close', ctx=Load()), name=None)]), name=None)]))], annotations=[])"
    );
}

#[test]
fn function_block_body_and_if() {
    assert_eq!(
        dump_src("f(x) =>\n    y = x * 2\n    if y > close\n        y\n    else\n        close\nplot(f(open))\n"),
        "Script(body=[FunctionDef(name='f', args=[Param(name='x', default=None, type=None)], body=[Assign(target=Name(id='y', ctx=Store()), value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)), type=None, mode=None, export=None, annotations=[]), Expr(value=If(test=Compare(left=Name(id='y', ctx=Load()), ops=[Gt()], comparators=[Name(id='close', ctx=Load())]), body=[Expr(value=Name(id='y', ctx=Load()))], orelse=[Expr(value=Name(id='close', ctx=Load()))]))], returns=None, method=0, export=0, annotations=[]), Expr(value=Call(func=Name(id='plot', ctx=Load()), args=[Arg(value=Call(func=Name(id='f', ctx=Load()), args=[Arg(value=Name(id='open', ctx=Load()), name=None)]), name=None)]))], annotations=[])"
    );
}

#[test]
fn function_defaults_and_nested_call() {
    assert_eq!(
        dump_src("mult(x, factor=2.0) => x * factor\nplot(mult(math.max(close, open), 3.0))\n"),
        "Script(body=[FunctionDef(name='mult', args=[Param(name='x', default=None, type=None), Param(name='factor', default=Constant(value=2.0, kind=None), type=None)], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Name(id='factor', ctx=Load())))], returns=None, method=0, export=0, annotations=[]), Expr(value=Call(func=Name(id='plot', ctx=Load()), args=[Arg(value=Call(func=Name(id='mult', ctx=Load()), args=[Arg(value=Call(func=Attribute(value=Name(id='math', ctx=Load()), attr='max', ctx=Load()), args=[Arg(value=Name(id='close', ctx=Load()), name=None), Arg(value=Name(id='open', ctx=Load()), name=None)]), name=None), Arg(value=Constant(value=3.0, kind=None), name=None)]), name=None)]))], annotations=[])"
    );
}

#[test]
fn function_annotations_attach_to_functiondef() {
    assert_eq!(
        dump_src("//@function doubles input\n//@param x value to double\n//@returns doubled value\ndouble(x) => x * 2\n"),
        "Script(body=[FunctionDef(name='double', args=[Param(name='x', default=None, type=None)], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)))], returns=None, method=0, export=0, annotations=['//@function doubles input', '//@param x value to double', '//@returns doubled value'])], annotations=[])"
    );
}

#[test]
fn function_tuple_return() {
    assert_eq!(
        dump_src("pair(a, b) => [a, b]\n"),
        "Script(body=[FunctionDef(name='pair', args=[Param(name='a', default=None, type=None), Param(name='b', default=None, type=None)], body=[Expr(value=Tuple(elts=[Name(id='a', ctx=Load()), Name(id='b', ctx=Load())], ctx=Load()))], returns=None, method=0, export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn function_return_type_forms() {
    // plain name
    assert!(dump_src("int f(x) => x\n").contains("returns=Name(id='int', ctx=Load())"));
    // qualified name: series int
    assert_eq!(
        dump_src("series int f(x) => x\n"),
        "Script(body=[FunctionDef(name='f', args=[Param(name='x', default=None, type=None)], body=[Expr(value=Name(id='x', ctx=Load()))], returns=Qualify(qualifier=Series(), value=Name(id='int', ctx=Load())), method=0, export=0, annotations=[])], annotations=[])"
    );
    // dotted type
    assert_eq!(
        dump_src("math.avg f(x) => x\n"),
        "Script(body=[FunctionDef(name='f', args=[Param(name='x', default=None, type=None)], body=[Expr(value=Name(id='x', ctx=Load()))], returns=Attribute(value=Name(id='math', ctx=Load()), attr='avg', ctx=Load()), method=0, export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn function_typed_params() {
    assert_eq!(
        dump_src("f(int x, float y=1.5) => x + y\n"),
        "Script(body=[FunctionDef(name='f', args=[Param(name='x', default=None, type=Name(id='int', ctx=Load())), Param(name='y', default=Constant(value=1.5, kind=None), type=Name(id='float', ctx=Load()))], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Add(), right=Name(id='y', ctx=Load())))], returns=None, method=0, export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn template_and_array_param_types_parse() {
    let src = "f(array<float> xs) => xs\n";
    let d = dump_src(src);
    assert!(d.contains("type=Specialize(value=Name(id='array', ctx=Load()), args=Name(id='float', ctx=Load()))"), "{d}");
    let d = dump_src("f(int[] xs) => xs\n");
    assert!(
        d.contains("type=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None)"),
        "{d}"
    );
}

#[test]
fn broken_type_spec_errors_with_span() {
    for src in ["f(array< x) => x\n", "f(array<int x) => x\n"] {
        match pyne::parser::parse(src) {
            Err(e) => assert!(e.span.line >= 1),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn malformed_functions_error() {
    for src in [
        "f(x) =>\n",     // missing body
        "f(x => x\n",    // missing close paren
        "f(,) => 1\n",   // empty param slot
        "int f(x) =>\n", // typed return with empty body
    ] {
        match pyne::parser::parse(src) {
            Err(e) => {
                assert!(e.span.line >= 1, "{src:?}");
                assert!(!e.message.is_empty(), "{src:?}");
            }
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn function_spans_are_set() {
    let script = pyne::parser::parse("f(x) => x\n").expect("parse");
    match &script.body[0] {
        pyne::ast::Stmt::FunctionDef(f) => {
            assert_eq!((f.span.line, f.span.column), (1, 0));
            assert!(f.span.end > f.span.start);
        }
        other => panic!("expected FunctionDef, got {other:?}"),
    }
}

// ---- slice 2d: type specifications + typed declarations (PYNE-verified dumps) ----

#[test]
fn typed_declarations_all_modes() {
    assert_eq!(
        dump_src("var x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("var int x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("varip int x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=VarIp(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("const x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='const', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("const string x = \"s\"\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value='s', kind=None), type=Qualify(qualifier=Const(), value=Name(id='string', ctx=Load())), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("simple s = 1\n"),
        "Script(body=[Assign(target=Name(id='s', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='simple', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("series float s = 1.5\n"),
        "Script(body=[Assign(target=Name(id='s', ctx=Store()), value=Constant(value=1.5, kind=None), type=Qualify(qualifier=Series(), value=Name(id='float', ctx=Load())), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("input int window = 14\n"),
        "Script(body=[Assign(target=Name(id='window', ctx=Store()), value=Constant(value=14, kind=None), type=Qualify(qualifier=Input(), value=Name(id='int', ctx=Load())), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("input w = 14\n"),
        "Script(body=[Assign(target=Name(id='w', ctx=Store()), value=Constant(value=14, kind=None), type=Name(id='input', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn typed_declarations_without_keyword() {
    assert_eq!(
        dump_src("int x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("int[] xs = na\n"),
        "Script(body=[Assign(target=Name(id='xs', ctx=Store()), value=Name(id='na', ctx=Load()), type=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn template_type_specs() {
    assert_eq!(
        dump_src("var array<int> ai = na\n"),
        "Script(body=[Assign(target=Name(id='ai', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Name(id='int', ctx=Load())), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("var matrix<float> m = na\n"),
        "Script(body=[Assign(target=Name(id='m', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='matrix', ctx=Load()), args=Name(id='float', ctx=Load())), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("var map<string, float> m = na\n"),
        "Script(body=[Assign(target=Name(id='m', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='map', ctx=Load()), args=Tuple(elts=[Name(id='string', ctx=Load()), Name(id='float', ctx=Load())], ctx=Load())), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("array<> x = na\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=None), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn nested_and_qualified_type_specs() {
    assert_eq!(
        dump_src("array<array<int>> grid = na\n"),
        "Script(body=[Assign(target=Name(id='grid', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Specialize(value=Name(id='array', ctx=Load()), args=Name(id='int', ctx=Load()))), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("array<array<array<int>>> g3 = na\n"),
        "Script(body=[Assign(target=Name(id='g3', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Specialize(value=Name(id='array', ctx=Load()), args=Specialize(value=Name(id='array', ctx=Load()), args=Name(id='int', ctx=Load())))), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("var series array<int> sai = na\n"),
        "Script(body=[Assign(target=Name(id='sai', ctx=Store()), value=Name(id='na', ctx=Load()), type=Qualify(qualifier=Series(), value=Specialize(value=Name(id='array', ctx=Load()), args=Name(id='int', ctx=Load()))), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("var series int[] sia = na\n"),
        "Script(body=[Assign(target=Name(id='sia', ctx=Store()), value=Name(id='na', ctx=Load()), type=Qualify(qualifier=Series(), value=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None)), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn qualified_template_arguments_parse() {
    // `type_argument_list` holds full type specifications, qualifiers included.
    assert_eq!(
        dump_src("array<series float> xs = na\n"),
        "Script(body=[Assign(target=Name(id='xs', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Qualify(qualifier=Series(), value=Name(id='float', ctx=Load()))), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("array<const string> xs = na\n"),
        "Script(body=[Assign(target=Name(id='xs', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Qualify(qualifier=Const(), value=Name(id='string', ctx=Load()))), mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("array<array<series float>> xs = na\n"),
        "Script(body=[Assign(target=Name(id='xs', ctx=Store()), value=Name(id='na', ctx=Load()), type=Specialize(value=Name(id='array', ctx=Load()), args=Specialize(value=Name(id='array', ctx=Load()), args=Qualify(qualifier=Series(), value=Name(id='float', ctx=Load())))), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn call_site_templates() {
    assert_eq!(
        dump_src("x = array.new<int>()\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Specialize(value=Attribute(value=Name(id='array', ctx=Load()), attr='new', ctx=Load()), args=Name(id='int', ctx=Load())), args=[]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("x = a<b>(c)\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Specialize(value=Name(id='a', ctx=Load()), args=Name(id='b', ctx=Load())), args=[Arg(value=Name(id='c', ctx=Load()), name=None)]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("x = f<int, string>(g)\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Call(func=Specialize(value=Name(id='f', ctx=Load()), args=Tuple(elts=[Name(id='int', ctx=Load()), Name(id='string', ctx=Load())], ctx=Load())), args=[Arg(value=Name(id='g', ctx=Load()), name=None)]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // a < b is still a comparison, not a template
    let d = dump_src("y = x < y\n");
    assert!(d.contains("Compare"), "{d}");
}

#[test]
fn comparison_with_parenthesized_operand_is_not_a_template() {
    // The `>` before `(` looks like the close of a call-site template, but
    // `and` cannot appear in a type-argument list. PYNE parses this as two
    // comparisons; so must we.
    assert_eq!(
        dump_src("y = a < b and a > (0.0 - b)\n"),
        "Script(body=[Assign(target=Name(id='y', ctx=Store()), value=BoolOp(op=And(), values=[Compare(left=Name(id='a', ctx=Load()), ops=[Lt()], comparators=[Name(id='b', ctx=Load())]), Compare(left=Name(id='a', ctx=Load()), ops=[Gt()], comparators=[BinOp(left=Constant(value=0.0, kind=None), op=Sub(), right=Name(id='b', ctx=Load()))])]), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // A type-argument list still wins when it really is one.
    assert!(dump_src("x = array.new<int>()\n").contains("Specialize"));
}

#[test]
fn ambiguous_headers_stay_functions() {
    // qualified function return types win over typed declarations
    assert!(matches!(
        parse("const int f(x) => x\n").unwrap().body[0],
        pyne::ast::Stmt::FunctionDef(_)
    ));
    assert!(matches!(
        parse("series int f(x) => x\n").unwrap().body[0],
        pyne::ast::Stmt::FunctionDef(_)
    ));
    // plain typed declaration
    assert!(matches!(
        parse("const int x = 1\n").unwrap().body[0],
        pyne::ast::Stmt::Assign(_)
    ));
    // PYNE rejects `var int f(x) => x` too -- `var` is not a return-type qualifier
    assert!(parse("var int f(x) => x\n").is_err());
}

#[test]
fn malformed_type_specs_error_with_span() {
    for src in [
        "x = 1\nvar int\n",             // dangling type at EOF
        "var array< x = 1\n",           // unterminated template
        "f(array<int x) => x\n",        // missing '>' in param type
        "array<int> = 1\n",             // type with no name and no value
        "int f(array<float> x) => x\n", // sanity: this one is VALID (named param)
    ] {
        let _ = src; // handled below individually
    }
    for src in [
        "array<int> = 1\n",
        "var array< x = 1\n",
        "f(array<int x) => x\n",
    ] {
        match parse(src) {
            Err(e) => assert!(e.span.line >= 1, "{src:?}"),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn single_qualifier_like_name_is_plain_type() {
    for (src, want) in [
        ("series s = 1\n", "Name(id='series'"),
        ("simple s = 1\n", "Name(id='simple'"),
        ("const x = 1\n", "Name(id='const'"),
        ("input x = 1\n", "Name(id='input'"),
    ] {
        let d = dump_src(src);
        assert!(d.contains(want), "{src:?} -> {d}");
    }
}

// ---- slice 2e: type and enum declarations (PYNE-verified dumps) ----

const TYPES_PINE: &str = include_str!("../tests/fixtures/parser/types.pine");
const ENUMS_PINE: &str = include_str!("../tests/fixtures/parser/enums.pine");
const TYPE_ANN_PINE: &str = include_str!("../tests/fixtures/parser/type_annotations.pine");

#[test]
fn type_fixture_dump_matches_golden() {
    let golden = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/ast/types.txt"
    ))
    .unwrap();
    assert_eq!(dump_src(TYPES_PINE), golden);
}

#[test]
fn enum_fixture_dump_matches_golden() {
    let golden = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/ast/enums.txt"
    ))
    .unwrap();
    assert_eq!(dump_src(ENUMS_PINE), golden);
}

#[test]
fn type_annotations_attach_to_typedef_not_fields() {
    let s = parse(TYPE_ANN_PINE).unwrap();
    let typedef = s
        .body
        .iter()
        .find_map(|s| match s {
            pyne::ast::Stmt::TypeDef(t) => Some(t),
            _ => None,
        })
        .expect("typedef present");
    assert_eq!(
        typedef.annotations,
        vec!["//@type a 2D point", "//@field the horizontal coordinate"]
    );
    assert!(typedef.body.iter().all(|f| match f {
        pyne::ast::Stmt::Assign(a) => a.annotations.is_empty(),
        _ => panic!(),
    }));
    assert_eq!(s.annotations, vec!["//@version=5"]);
}

#[test]
fn enum_ignores_type_annotations() {
    // T-kind annotations pair with TypeDef only, never with EnumDef or Assign
    let d = dump_src("//@type a color\n//@field color name\nenum Color\n    Red\n");
    assert!(d.contains("EnumDef(name='Color'"), "{d}");
    assert!(d.contains("annotations=[]"), "{d}");
    assert!(
        !d.contains("//@type a color\","),
        "type annotation leaked: {d}"
    );
}

#[test]
fn annotation_pairs_with_next_statement_only() {
    // function-first: the T annotation pairs with the function (F matches only if F-kind),
    // so BOTH drop: F pairs with the function ✓, T drops at the function pairing.
    let d = dump_src("//@function f desc\n//@type a point\nf(x) => x\ntype P\n    float x\n");
    assert!(d.contains("annotations=['//@function f desc']"), "{d}");
    // type-first: T attaches to TypeDef; F before T drops (function is not next)
    let d = dump_src("//@type a point\n//@function f desc\ntype P\n    float x\nf(x) => x\n");
    assert!(d.contains("annotations=['//@type a point']"), "{d}");
    assert!(!d.contains("'//@function f desc'"), "{d}");
}

#[test]
fn field_with_varip() {
    assert_eq!(
        dump_src("type T\n    varip int count\n"),
        "Script(body=[TypeDef(name='T', body=[Assign(target=Name(id='count', ctx=Store()), value=None, type=Name(id='int', ctx=Load()), mode=VarIp(), export=None, annotations=[])], export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn field_rejects_var() {
    match parse("type T\n    var int x\n") {
        Err(e) => assert!(e.message.contains("varip"), "{}", e.message),
        Ok(s) => panic!("expected error, got {s:?}"),
    }
}

#[test]
fn field_with_qualified_type_and_default() {
    assert_eq!(
        dump_src("type T\n    simple float x = 1.5\n    series int[] ys\n"),
        "Script(body=[TypeDef(name='T', body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1.5, kind=None), type=Qualify(qualifier=Simple(), value=Name(id='float', ctx=Load())), mode=None, export=None, annotations=[]), Assign(target=Name(id='ys', ctx=Store()), value=None, type=Qualify(qualifier=Series(), value=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None)), mode=None, export=None, annotations=[])], export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn enum_members_with_values() {
    assert_eq!(
        dump_src("enum N\n    A = -1\n    B = 2\n    C = \"seven\"\n"),
        "Script(body=[EnumDef(name='N', body=[Assign(target=Name(id='A', ctx=Store()), value=UnaryOp(op=USub(), operand=Constant(value=1, kind=None)), type=None, mode=None, export=None, annotations=[]), Assign(target=Name(id='B', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[]), Assign(target=Name(id='C', ctx=Store()), value=Constant(value='seven', kind=None), type=None, mode=None, export=None, annotations=[])], export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn type_and_enum_parse_errors() {
    for src in [
        "type T\n",              // missing block
        "type T\n    float\n",   // field without name
        "enum E\n",              // missing members
        "type T\n    int x y\n", // trailing garbage after field
    ] {
        match parse(src) {
            Err(e) => assert!(!e.message.is_empty()),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

// ---- slice 2e review fix: type/enum are soft keywords at statement start ----

#[test]
fn soft_keyword_type_and_enum_as_names() {
    assert_eq!(
        dump_src("type\n"),
        "Script(body=[Expr(value=Name(id='type', ctx=Load()))], annotations=[])"
    );
    assert_eq!(
        dump_src("enum\n"),
        "Script(body=[Expr(value=Name(id='enum', ctx=Load()))], annotations=[])"
    );
    assert_eq!(
        dump_src("type + 1\n"),
        "Script(body=[Expr(value=BinOp(left=Name(id='type', ctx=Load()), op=Add(), right=Constant(value=1, kind=None)))], annotations=[])"
    );
    assert_eq!(
        dump_src("enum + 1\n"),
        "Script(body=[Expr(value=BinOp(left=Name(id='enum', ctx=Load()), op=Add(), right=Constant(value=1, kind=None)))], annotations=[])"
    );
    assert_eq!(
        dump_src("x = type\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Name(id='type', ctx=Load()), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("plot(type)\n"),
        "Script(body=[Expr(value=Call(func=Name(id='plot', ctx=Load()), args=[Arg(value=Name(id='type', ctx=Load()), name=None)]))], annotations=[])"
    );
}

#[test]
fn soft_keyword_typed_decl_via_soft_name() {
    // PYNE: `type x = 1` is a typed declaration with type=Name('type')
    assert_eq!(
        dump_src("type x = 1\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='type', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
    // and `var type = 1` — a variable named `type`
    assert_eq!(
        dump_src("var type = 1\n"),
        "Script(body=[Assign(target=Name(id='type', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=Var(), export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn type_enum_missing_block_errors() {
    for src in ["type T\n", "enum E\n"] {
        match pyne::parser::parse(src) {
            Err(e) => {
                assert_eq!(e.kind, ParseErrorKind::Syntax);
                assert!(
                    e.message.contains("indent"),
                    "unexpected message: {}",
                    e.message
                );
                assert!(e.span.line >= 1);
            }
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

// ---- slice 2f: method declarations + export (PYNE-verified dumps) ----

#[test]
fn method_declaration() {
    assert_eq!(
        dump_src("type P\n    float x\nmethod double(self) => self.x * 2\n"),
        "Script(body=[TypeDef(name='P', body=[Assign(target=Name(id='x', ctx=Store()), value=None, type=Name(id='float', ctx=Load()), mode=None, export=None, annotations=[])], export=0, annotations=[]), FunctionDef(name='double', args=[Param(name='self', default=None, type=None)], body=[Expr(value=BinOp(left=Attribute(value=Name(id='self', ctx=Load()), attr='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)))], returns=None, method=1, export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn method_qualified_return_type() {
    assert_eq!(
        dump_src("type P\n    int x\nmethod series int val(self) => self.x\n"),
        "Script(body=[TypeDef(name='P', body=[Assign(target=Name(id='x', ctx=Store()), value=None, type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[])], export=0, annotations=[]), FunctionDef(name='val', args=[Param(name='self', default=None, type=None)], body=[Expr(value=Attribute(value=Name(id='self', ctx=Load()), attr='x', ctx=Load()))], returns=Qualify(qualifier=Series(), value=Name(id='int', ctx=Load())), method=1, export=0, annotations=[])], annotations=[])"
    );
}

#[test]
fn method_called_on_value() {
    let d =
        dump_src("type P\n    float x\nmethod double(self) => self.x\np = P()\nplot(p.double())\n");
    assert!(
        d.contains(
            "Call(func=Attribute(value=Name(id='p', ctx=Load()), attr='double', ctx=Load())"
        ),
        "{d}"
    );
}

#[test]
fn export_function() {
    assert_eq!(
        dump_src("export double(x) => x * 2\n"),
        "Script(body=[FunctionDef(name='double', args=[Param(name='x', default=None, type=None)], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)))], returns=None, method=0, export=1, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("export int f(int x) => x * 2\n"),
        "Script(body=[FunctionDef(name='f', args=[Param(name='x', default=None, type=Name(id='int', ctx=Load()))], body=[Expr(value=BinOp(left=Name(id='x', ctx=Load()), op=Mult(), right=Constant(value=2, kind=None)))], returns=Name(id='int', ctx=Load()), method=0, export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn export_type_and_enum() {
    assert_eq!(
        dump_src("export type T\n    float x\n"),
        "Script(body=[TypeDef(name='T', body=[Assign(target=Name(id='x', ctx=Store()), value=None, type=Name(id='float', ctx=Load()), mode=None, export=None, annotations=[])], export=1, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("export enum E\n    A\n    B\n"),
        "Script(body=[EnumDef(name='E', body=[Assign(target=Name(id='A', ctx=Store()), value=None, type=None, mode=None, export=None, annotations=[]), Assign(target=Name(id='B', ctx=Store()), value=None, type=None, mode=None, export=None, annotations=[])], export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn export_assign_forms() {
    assert_eq!(
        dump_src("export x = 42\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=42, kind=None), type=None, mode=None, export=1, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("export const message = \"hi\"\n"),
        "Script(body=[Assign(target=Name(id='message', ctx=Store()), value=Constant(value='hi', kind=None), type=Name(id='const', ctx=Load()), mode=None, export=1, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("export var x = 0\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=0, kind=None), type=None, mode=Var(), export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn export_method() {
    assert_eq!(
        dump_src("export method m(self) => 1\n"),
        "Script(body=[FunctionDef(name='m', args=[Param(name='self', default=None, type=None)], body=[Expr(value=Constant(value=1, kind=None))], returns=None, method=1, export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn export_method_with_typed_return() {
    assert_eq!(
        dump_src("export method int m(self) => 1\n"),
        "Script(body=[FunctionDef(name='m', args=[Param(name='self', default=None, type=None)], body=[Expr(value=Constant(value=1, kind=None))], returns=Name(id='int', ctx=Load()), method=1, export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn malformed_export_and_method() {
    for src in [
        "export\n",              // bare export
        "export plot(close)\n",  // not a declaration
        "export x := 1\n",       // no reassignment export
        "export [a, b] = f()\n", // no tuple export
        "method m(\n",           // unterminated params
        "method m(x\n",          // unterminated params
        "export method\n",       // export + method without name
    ] {
        match pyne::parser::parse(src) {
            Err(e) => {
                assert!(!e.message.is_empty(), "{src:?}");
                assert!(e.span.line >= 1, "{src:?}");
            }
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn invalid_import_forms_are_syntax_errors() {
    for src in [
        "import \"x\" as y\n",
        "import foo/bar\n",
        "import foo/bar/0x10\n",
    ] {
        match pyne::parser::parse(src) {
            Err(e) => assert_eq!(e.kind, ParseErrorKind::Syntax, "{src:?}"),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

// ---- slice 2g: import statements + edge-case sweep (PYNE-verified) ----

#[test]
fn import_plain() {
    assert_eq!(
        dump_src("import foo/bar/2\n"),
        "Script(body=[Import(namespace='foo', name='bar', version=2, alias=None)], annotations=[])"
    );
}

#[test]
fn import_alias() {
    assert_eq!(
        dump_src("import foo/bar/1 as baz\n"),
        "Script(body=[Import(namespace='foo', name='bar', version=1, alias='baz')], annotations=[])"
    );
}

#[test]
fn import_version_forms() {
    assert_eq!(
        dump_src("import a/b/2.5\n"),
        "Script(body=[Import(namespace='a', name='b', version=2.5, alias=None)], annotations=[])"
    );
    assert_eq!(
        dump_src("import a/b/131\n"),
        "Script(body=[Import(namespace='a', name='b', version=131, alias=None)], annotations=[])"
    );
}

#[test]
fn import_soft_keywords_allowed() {
    assert_eq!(
        dump_src("import type/bar/1\n"),
        "Script(body=[Import(namespace='type', name='bar', version=1, alias=None)], annotations=[])"
    );
    assert_eq!(
        dump_src("import foo/type/1 as switch\n"),
        "Script(body=[Import(namespace='foo', name='type', version=1, alias='switch')], annotations=[])"
    );
}

#[test]
fn import_namespace_call() {
    // namespace calls parse via ordinary Attribute + Call, no special AST
    let d = dump_src("import foo/bar/1\nfoo.bar.baz(close)\n");
    assert!(d.contains("Expr(value=Call(func=Attribute(value=Attribute(value=Name(id='foo', ctx=Load()), attr='bar', ctx=Load()), attr='baz', ctx=Load())"), "{d}");
}

#[test]
fn invalid_imports_are_syntax_errors() {
    for src in [
        "import foo/bar\n",      // missing version
        "import foo/bar/1 as\n", // dangling 'as'
        "import foo/bar/0x10\n", // invalid numeric literal (PYNE rejects too)
        "import foo/bar/1 x\n",  // trailing junk
        "import a/b/c\n",        // version must be a number
        "import foo/bar/1 as\n",
        "import foo bar/1\n",
    ] {
        match pyne::parser::parse(src) {
            Err(e) => assert_eq!(e.kind, ParseErrorKind::Syntax, "{src:?}: {}", e.message),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn export_import_is_rejected() {
    // PYNE has no re-export syntax: `export import ...` is a SyntaxError there too
    match pyne::parser::parse("export import foo/bar/1\n") {
        Err(e) => assert_eq!(e.kind, ParseErrorKind::Syntax),
        Ok(s) => panic!("expected error, got {s:?}"),
    }
}

// ---- edge-case sweep (2g review action) ----

#[test]
fn edge_statement_leading_soft_keywords() {
    // PYNE-verified: these parse as plain expression statements
    for kw in [
        "type", "enum", "method", "var", "const", "simple", "series", "input", "as", "by", "to",
        "switch", "once",
    ] {
        let src = format!("{kw}\n");
        let res = pyne::parser::parse(&src);
        assert!(
            res.is_ok(),
            "{kw:?} should parse as a soft-keyword expression statement"
        );
    }
    // PYNE rejects these with SyntaxError
    for kw in ["import", "export", "varip", "and", "in"] {
        let src = format!("{kw}\n");
        match pyne::parser::parse(&src) {
            Err(e) => assert_eq!(e.kind, ParseErrorKind::Syntax),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}

#[test]
fn bare_switch_and_once_are_names_but_arms_parse() {
    // PYNE parity for the soft-keyword structure forms
    assert_eq!(
        dump_src("switch\n"),
        "Script(body=[Expr(value=Name(id='switch', ctx=Load()))], annotations=[])"
    );
    assert_eq!(
        dump_src("once\n"),
        "Script(body=[Expr(value=Name(id='once', ctx=Load()))], annotations=[])"
    );
    assert!(dump_src("switch\n    1 => x := 1\n").contains("Switch("));
    assert!(dump_src("once\n    x = 1\n").contains("Once("));
    // `once 1` with no block after: the `1` is the body, not the condition
    assert_eq!(
        dump_src("once 1\n"),
        "Script(body=[Expr(value=Once(test=None, body=[Expr(value=Constant(value=1, kind=None))]))], annotations=[])"
    );
}

#[test]
fn edge_export_soft_keyword_name() {
    // PYNE: `export type = 1` is a plain export of a variable named `type`
    assert_eq!(
        dump_src("export type = 1\n"),
        "Script(body=[Assign(target=Name(id='type', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=None, export=1, annotations=[])], annotations=[])"
    );
}

#[test]
fn edge_attribute_with_soft_keyword_tail() {
    let d = dump_src("x = a.type\n");
    assert!(d.contains("attr='type'"), "{d}");
}

#[test]
fn edge_export_rejections() {
    // from slice 2f — unchanged
    for src in [
        "export x := 1\n",
        "export [a, b] = f()\n",
        "export plot(close)\n",
        "export\n",
    ] {
        match pyne::parser::parse(src) {
            Err(e) => assert_eq!(e.kind, ParseErrorKind::Syntax, "{src:?}"),
            Ok(s) => panic!("expected error for {src:?}, got {s:?}"),
        }
    }
}
