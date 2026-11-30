// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 16a: multi-declarator simple-statement lines, e.g.
//! `int[] a = na, float[] b = na` (the line the 009 ArrayStatistics corpus
//! library depends on via `RicardoSantos/ArrayExtension/1.pine`).
//!
//! PYNE grammar: `simple_statements: simple_statement (COMMA simple_statement)* COMMA? NEWLINE`
//! where each `simple_statement` may be a `simple_name_initialization`
//! (a declaration). Expected dumps below were generated with
//! `pynescript.ast.helper.dump` and are byte-exact.

use pyne::ast::{dump, Stmt};
use pyne::eval::{eval_script, Value};
use pyne::ir::eval_script_ir;
use pyne::parser::parse;

fn dump_src(src: &str) -> String {
    dump(&parse(src).expect("parse"))
}

fn run_interp(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

/// Both engines must agree.
fn both(src: &str) -> (Value, Value) {
    (run_interp(src), run_ir(src))
}

// ───────────────────────── AST dump parity (PYNE byte-exact) ─────────────────────────

#[test]
fn two_typed_declarators_dump() {
    assert_eq!(
        dump_src("int[] a = na, float[] b = na\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Name(id='na', ctx=Load()), type=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Name(id='na', ctx=Load()), type=Subscript(value=Name(id='float', ctx=Load()), slice=None, ctx=None), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn two_typed_declarators_array_dump() {
    assert_eq!(
        dump_src("int[] a = na, int[] b = na\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Name(id='na', ctx=Load()), type=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Name(id='na', ctx=Load()), type=Subscript(value=Name(id='int', ctx=Load()), slice=None, ctx=None), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn var_and_varip_declarators_dump() {
    assert_eq!(
        dump_src("var int a = 1, var int b = 2\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=Var(), export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=Name(id='int', ctx=Load()), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
    assert_eq!(
        dump_src("varip float x = 1.5, float y = 2.5\n"),
        "Script(body=[Assign(target=Name(id='x', ctx=Store()), value=Constant(value=1.5, kind=None), type=Name(id='float', ctx=Load()), mode=VarIp(), export=None, annotations=[]), Assign(target=Name(id='y', ctx=Store()), value=Constant(value=2.5, kind=None), type=Name(id='float', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn plain_name_continuation_dump() {
    // `int a = 1, b = 2`: the continuation is an untyped declaration.
    assert_eq!(
        dump_src("int a = 1, b = 2\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // bare `var` bindings continue untyped too
    assert_eq!(
        dump_src("var a = 1, b = 2\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=None, mode=Var(), export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn const_qualifier_declarators_dump() {
    assert_eq!(
        dump_src("const int a = 1, const int b = 2\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=Qualify(qualifier=Const(), value=Name(id='int', ctx=Load())), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=Qualify(qualifier=Const(), value=Name(id='int', ctx=Load())), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn three_way_mixed_declarators_dump() {
    assert_eq!(
        dump_src("int a = 1, float b = 2, string c = \"s\"\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=Name(id='float', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='c', ctx=Store()), value=Constant(value='s', kind=None), type=Name(id='string', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
    // mixed typed / untyped continuations keep source order
    assert_eq!(
        dump_src("int a = 1, b = 2, c = 3\n"),
        "Script(body=[Assign(target=Name(id='a', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='b', ctx=Store()), value=Constant(value=2, kind=None), type=None, mode=None, export=None, annotations=[]), Assign(target=Name(id='c', ctx=Store()), value=Constant(value=3, kind=None), type=None, mode=None, export=None, annotations=[])], annotations=[])"
    );
    // `var` mid-list applies to that declarator only
    assert_eq!(
        dump_src("int _a = 1, float _b = 2.5, var bool _c = true\n"),
        "Script(body=[Assign(target=Name(id='_a', ctx=Store()), value=Constant(value=1, kind=None), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='_b', ctx=Store()), value=Constant(value=2.5, kind=None), type=Name(id='float', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='_c', ctx=Store()), value=Constant(value=True, kind=None), type=Name(id='bool', ctx=Load()), mode=Var(), export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn zero09_style_line_declarators_dump() {
    // The exact shape from RicardoSantos/ArrayExtension/1.pine (009's library).
    assert_eq!(
        dump_src("int _tempv = int(na), int _tempi = int(na)\n"),
        "Script(body=[Assign(target=Name(id='_tempv', ctx=Store()), value=Call(func=Name(id='int', ctx=Load()), args=[Arg(value=Name(id='na', ctx=Load()), name=None)]), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[]), Assign(target=Name(id='_tempi', ctx=Store()), value=Call(func=Name(id='int', ctx=Load()), args=[Arg(value=Name(id='na', ctx=Load()), name=None)]), type=Name(id='int', ctx=Load()), mode=None, export=None, annotations=[])], annotations=[])"
    );
}

#[test]
fn declarator_spans_track_their_own_source() {
    let src = "int[] a = na, float[] b = na\n";
    let script = parse(src).expect("parse");
    let [Stmt::Assign(a), Stmt::Assign(b)] = &script.body[..] else {
        panic!("expected two Assign statements, got {:?}", script.body);
    };
    assert_eq!(&src[a.span.start..a.span.end], "int[] a = na");
    assert_eq!(&src[b.span.start..b.span.end], "float[] b = na");
    assert_eq!((a.span.line, a.span.column), (1, 0));
    assert_eq!((b.span.line, b.span.column), (1, 14));
    // source order is preserved
    assert!(a.span.start < b.span.start);
}

#[test]
fn trailing_comma_is_allowed() {
    // PYNE: `simple_statements: ... COMMA? NEWLINE`
    let script = parse("int a = 1, b = 2,\n").expect("trailing comma");
    assert_eq!(script.body.len(), 2);
}

// ─────────────────────────── malformed lists ───────────────────────────

#[test]
fn malformed_multi_declaration_lists_error_with_span() {
    for src in [
        "int[] a = na, float[]\n",         // dangling type, no name, no value
        "int[] a = na, = na\n",            // no type/name in the continuation
        "int[] a = na, float[] b =\n",     // missing initializer
        "int[] a = na, float[] b = = 1\n", // broken initializer
        "int a = 1,, b = 2\n",             // empty continuation
        "int a = 1 2\n",                   // juxtaposed statements on one line
        "int a = 1, b = 2 x\n",            // trailing garbage after a complete line
        "int a = 1, 3 = 4\n",              // non-target in declarator position
    ] {
        match parse(src) {
            Err(e) => {
                assert!(e.span.line >= 1, "{src:?}: span line");
                assert!(!e.message.is_empty(), "{src:?}: empty message");
            }
            Ok(s) => panic!(
                "expected parse error for {src:?}, got {} statements",
                s.body.len()
            ),
        }
    }
}

// ─────────────────────────── evaluation & IR parity ───────────────────────────

#[test]
fn declared_variables_bind_in_both_engines() {
    let src = "int[] a = array.from(1, 2, 3), float[] b = array.from(0.5, 1.5)\narray.size(a) + array.size(b)\n";
    let (i, r) = both(src);
    assert_eq!(i, Value::Int(5));
    assert_eq!(r, Value::Int(5));
}

#[test]
fn typed_and_untyped_continuations_bind_in_both_engines() {
    let (i, r) = both("int a = 20, b = 22\na + b\n");
    assert_eq!(i, Value::Int(42));
    assert_eq!(r, Value::Int(42));
}

#[test]
fn var_modes_on_one_line_bind_in_both_engines() {
    let (i, r) = both("var int k = 1, var float m = 2.5\nk + m\n");
    assert_eq!(i, Value::Float(3.5));
    assert_eq!(r, Value::Float(3.5));
}

#[test]
fn nine_line_shape_inside_function_both_engines() {
    // Mirrors the declaration style of the 009 ArrayStatistics library:
    // a leading `int[] x = na, float[] y = na` inside a branch, then use.
    let src = "f(float[] sample) =>\n    int _size = array.size(sample)\n    if _size < 1\n        int[] _A = na, float[] _B = na\n        7\n    else\n        int[] _C = array.from(0, 1), float[] _D = array.from(1.5, 2.5)\n        array.size(_C) + array.size(_D)\nf(array.from(1.0))\n";
    let (i, r) = both(src);
    assert_eq!(i, Value::Int(4));
    assert_eq!(r, Value::Int(4));
    // exercise the if-branch with a na-initialized pair
    let (i2, r2) = both(&src.replace("f(array.from(1.0))", "f(array.from())"));
    assert_eq!(i2, Value::Int(7));
    assert_eq!(r2, Value::Int(7));
}

#[test]
fn nine_library_multi_declarators_parse() {
    // The 009 dependency chain: `<libs>/RicardoSantos/ArrayExtension/1.pine`
    // carries the `int[] _A = na, float[] _B = na` lines. Read it read-only;
    // never vendored. Skip if the local corpus is absent.
    let mut candidates = vec!["/tmp/pyne-libs/RicardoSantos/ArrayExtension/1.pine".to_string()];
    if let Ok(dir) = std::env::var("PYNE_LIBS") {
        candidates.insert(0, format!("{dir}/RicardoSantos/ArrayExtension/1.pine"));
    }
    let Some(path) = candidates
        .iter()
        .find(|p| std::path::Path::new(p).is_file())
    else {
        eprintln!("skip: RicardoSantos/ArrayExtension/1.pine not reachable (set PYNE_LIBS)");
        return;
    };
    let src = std::fs::read_to_string(path).expect("read library");
    let script = parse(&src).unwrap_or_else(|e| panic!("{path} must parse: {e}"));
    let dumped = dump(&script);
    // Two occurrences of the `_A`/`_B` pair in the corpus file.
    assert!(
        dumped.matches("target=Name(id='_A'").count() >= 2,
        "expected at least two _A declarators in {path}"
    );
    assert!(
        dumped.contains("target=Name(id='_B'"),
        "expected _B declarator"
    );
}
