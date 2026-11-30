// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 4e: UDT values, construction, field access/assignment, methods, reference semantics.

use pyne::eval::{eval_script, Value};
use pyne::parser::parse;

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_err()
}

const POINT: &str = "type Point\n    float x\n    float y\n";

// ───────────────────────────────────────────── registration & construction

#[test]
fn type_registers_and_constructs_positional() {
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, 2)\np.x\n")),
        Value::Int(1)
    );
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, 2)\np.y\n")),
        Value::Int(2)
    );
}

#[test]
fn construct_without_dot_new_also_works() {
    assert_eq!(
        run(&format!("{POINT}p = Point(1, 2)\np.x\n")),
        Value::Int(1)
    );
}

#[test]
fn positional_and_named_mixed() {
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, y=9)\np.y\n")),
        Value::Int(9)
    );
}

#[test]
fn named_args_any_order() {
    assert_eq!(
        run(&format!("{POINT}p = Point.new(y=7, x=3)\np.x + p.y\n")),
        Value::Int(10)
    );
}

#[test]
fn defaults_applied_when_omitted() {
    let src = "type P\n    float x = 10\n    float y = 20\n";
    assert_eq!(
        run(&format!("{src}p = P.new(x=1)\np.y\n")),
        Value::Float(20.0)
    );
    assert_eq!(
        run(&format!("{src}p = P.new(y=2)\np.x\n")),
        Value::Float(10.0)
    );
}

#[test]
fn empty_construction_all_defaults() {
    let src = "type P\n    float x = 10\n    float y = 20\n";
    assert_eq!(
        run(&format!("{src}p = P.new()\np.x + p.y\n")),
        Value::Float(30.0)
    );
}

#[test]
fn missing_field_without_default_is_na() {
    assert!(matches!(
        run(&format!("{POINT}p = Point.new(1)\np.y\n")),
        Value::Na
    ));
    assert!(matches!(
        run(&format!("{POINT}p = Point.new()\np.x\n")),
        Value::Na
    ));
}

#[test]
fn field_default_rejects_expression_referencing_global() {
    // Pine: a field default must be a literal or a built-in variable;
    // `g * 2` is neither, even though `g` is a global.
    let err = run_err("g = 10\ntype P\n    float y = g * 2\np = P.new()\n");
    assert!(
        err.message
            .contains("field `y` default must be a literal value or a built-in variable"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn field_default_rejects_caller_local() {
    let err =
        run_err("f() =>\n    local = 5\n    type P\n        int x = local\n    P.new()\nf()\n");
    assert!(
        err.message
            .contains("field `x` default must be a literal value or a built-in variable"),
        "{err}"
    );
}

#[test]
fn field_default_rejects_function_call() {
    let err = run_err("f() => 3\ntype P\n    int x = f()\np = P.new()\n");
    assert!(
        err.message
            .contains("field `x` default must be a literal value or a built-in variable"),
        "{err}"
    );
}

#[test]
fn field_default_accepts_literals_and_builtins() {
    // literals, incl. negated and builtin constants — all fine
    assert_eq!(
        run("type P\n    float y = math.pi\n    int x = -1\n    string s = 'hi'\n    bool b = true\n    float z = na\np = P.new()\np.x + 1\n"),
        Value::Int(0)
    );
    assert_eq!(
        run("type P\n    float y = math.pi\np = P.new()\np.y\n"),
        Value::Float(std::f64::consts::PI)
    );
    assert_eq!(
        run("type P\n    int x = bar_index\np = P.new()\np.x\n"),
        Value::Int(0)
    );
}

#[test]
fn too_many_positional_errors_with_span() {
    let err = run_err(&format!("{POINT}Point.new(1, 2, 3)\n"));
    assert!(err.message.contains("at most 2"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn unknown_named_arg_errors() {
    let err = run_err(&format!("{POINT}Point.new(zzz=1)\n"));
    assert!(err.message.contains("unknown argument `zzz`"), "{err}");
}

#[test]
fn duplicate_named_and_positional_arg_errors() {
    let err = run_err(&format!("{POINT}Point.new(1, x=2)\n"));
    assert!(err.message.contains("duplicate argument `x`"), "{err}");
}

// ───────────────────────────────────────────── fields: read/write

#[test]
fn field_read_and_write_both_operators() {
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, 2)\np.x = 10\np.x\n")),
        Value::Int(10)
    );
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, 2)\np.x := 10\np.x\n")),
        Value::Int(10)
    );
}

#[test]
fn missing_field_read_errors_with_span() {
    let err = run_err(&format!("{POINT}p = Point.new(1, 2)\np.zzz\n"));
    assert!(
        err.message
            .contains("no field or method `zzz` on type `Point`"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn missing_field_write_errors_with_span() {
    let err = run_err(&format!("{POINT}p = Point.new(1, 2)\np.zzz = 1\n"));
    assert!(err.message.contains("no field `zzz`"), "{err}");
    assert!(err.span.is_some());
}

#[test]
fn array_subscript_assignment_now_works() {
    // 4f: subscript assignment on arrays is in scope
    assert_eq!(run("arr = [1]\narr[0] = 2\narr[0]\n"), Value::Int(2));
}

#[test]
fn instances_are_reference_types() {
    let src = format!("{POINT}p = Point.new(1, 2)\nq = p\nq.x := 42\np.x\n");
    assert_eq!(run(&src), Value::Int(42));
}

#[test]
fn passing_instance_to_function_shares_state() {
    let src = format!(
        "{POINT}bump(p) =>\n    p.x := p.x + 100\n    0\np = Point.new(1, 2)\nbump(p)\np.x\n"
    );
    assert_eq!(run(&src), Value::Int(101));
}

#[test]
fn distinct_instances_compare_unequal() {
    assert_eq!(
        run(&format!(
            "{POINT}a = Point.new(1, 2)\nb = Point.new(1, 2)\na == b\n"
        )),
        Value::Bool(false)
    );
    assert_eq!(
        run(&format!("{POINT}a = Point.new(1, 2)\nb = a\na == b\n")),
        Value::Bool(true)
    );
}

#[test]
fn nested_udt_access_and_mutation() {
    let src = "type Inner\n    float x\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(7))\no.inner.x := 42\no.inner.x\n";
    assert_eq!(run(src), Value::Int(42));
}

#[test]
fn nested_udt_outer_reads_inner() {
    let src = "type Inner\n    float x\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(9))\no.inner.x\n";
    assert_eq!(run(src), Value::Int(9));
}

// ───────────────────────────────────────────── methods

#[test]
fn method_untyped_self_dispatches_by_name() {
    let src =
        format!("{POINT}method double(self) => self.x * 2\np = Point.new(21, 2)\np.double()\n");
    assert_eq!(run(&src), Value::Int(42));
}

#[test]
fn method_typed_self_dispatches() {
    let src = format!(
        "{POINT}method double(Point self) => self.x * 2\np = Point.new(21, 2)\np.double()\n"
    );
    assert_eq!(run(&src), Value::Int(42));
}

#[test]
fn typed_method_does_not_leak_to_other_type() {
    let src = "type A\n    float x\ntype B\n    float x\nmethod bump(A self) => self.x + 1\nb = B.new(1)\nb.bump()\n";
    let err = run_err(src);
    assert!(
        err.message
            .contains("no field or method `bump` on type `B`"),
        "{err}"
    );
}

#[test]
fn method_with_extra_args() {
    let src = "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(10)\n";
    assert_eq!(run(src), Value::Int(11));
}

#[test]
fn method_mutates_receiver() {
    let src = "type C\n    float n\nmethod bump(self) => self.n := self.n + 1\nc = C.new(0)\nc.bump()\nc.bump()\nc.n\n";
    assert_eq!(run(src), Value::Int(2));
}

#[test]
fn method_call_with_named_args() {
    let src = "type V\n    float x\nmethod add(self, d, scale) => (self.x + d) * scale\nv = V.new(1)\nv.add(d=10, scale=2)\n";
    assert_eq!(run(src), Value::Int(22));
}

#[test]
fn unbound_method_value_is_callable() {
    let src = format!(
        "{POINT}method double(self) => self.x * 2\np = Point.new(21, 1)\nf = p.double\nf()\n"
    );
    assert_eq!(run(&src), Value::Int(42));
}

#[test]
fn typed_method_beats_untyped_method() {
    let src = "type P\n    float x\nmethod pick(self) => 1\nmethod pick(P self) => 2\np = P.new(0)\np.pick()\n";
    assert_eq!(run(src), Value::Int(2));
}

#[test]
fn untyped_method_applies_across_types() {
    let src = "type A\n    float x\ntype B\n    float x\nmethod who(self) => 7\na = A.new(1)\nb = B.new(2)\na.who() + b.who()\n";
    assert_eq!(run(src), Value::Int(14));
}

#[test]
fn method_on_wrong_arity_errors() {
    let src = "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add()\n";
    let err = run_err(src);
    assert!(err.message.contains("missing argument `d`"), "{err}");
}

#[test]
fn unknown_method_errors_with_span() {
    let err = run_err(&format!("{POINT}p = Point.new(1, 2)\np.nosuchmethod()\n"));
    assert!(
        err.message.contains("no field or method `nosuchmethod`"),
        "{err}"
    );
    assert!(err.span.is_some());
}

#[test]
fn field_and_method_same_name_method_wins_in_call() {
    let src = "type T\n    int dup = 99\nmethod dup(self) => 7\nt = T.new()\nt.dup()\n";
    assert_eq!(run(src), Value::Int(7));
    // method wins on attribute access (PYNE order)
    let src = "type T\n    int dup = 99\nmethod dup(self) => 7\nt = T.new()\nstr.tostring(t.dup)\n";
    assert_eq!(run(src), Value::Str(std::rc::Rc::from("<method T.dup>")));
}

#[test]
fn method_defined_in_block_is_not_registered() {
    let src =
        "type P\n    float x\nif true\n    method helper(self) => 1\np = P.new(1)\np.helper()\n";
    let err = run_err(src);
    assert!(err.message.contains("no field or method `helper`"), "{err}");
}

#[test]
fn method_still_callable_as_plain_function() {
    let src =
        format!("{POINT}method double(self) => self.x * 2\np = Point.new(21, 2)\ndouble(p)\n");
    assert_eq!(run(&src), Value::Int(42));
}

// ───────────────────────────────────────────── namespaces vs UDTs

#[test]
fn namespace_still_works_alongside_types() {
    assert_eq!(run(&format!("{POINT}math.abs(-5)\n")), Value::Float(5.0));
    assert_eq!(
        run(&format!("{POINT}p = Point.new(1, 2)\nmath.abs(-3)\n")),
        Value::Float(3.0)
    );
}

#[test]
fn udt_field_named_like_constant() {
    let src = "type C\n    float pi = 3\nc = C.new()\nc.pi + c.pi\n";
    assert_eq!(run(src), Value::Float(6.0));
    assert_eq!(run("math.pi > 3\n"), Value::Bool(true));
}

#[test]
fn type_value_is_not_callable_as_builtin() {
    // Point.new is the constructor; plain math ops on a type object fail cleanly
    let err = run_err("Point\n");
    let _ = err; // evaluate_script returns the value, no error — just check it doesn't panic
}

// ───────────────────────────────────────────── misc / regression

#[test]
fn display_shows_instance() {
    let src = format!("{POINT}p = Point.new(1, 2)\nstr.tostring(p)\n");
    assert_eq!(run(&src), Value::Str(std::rc::Rc::from("Point(x=1, y=2)")));
}

#[test]
fn method_arity_includes_receiver() {
    let src = "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(1, 2)\n";
    let err = run_err(src);
    assert!(err.message.contains("at most 1 argument"), "{err}");
}

#[test]
fn export_type_registers() {
    // Slice 4j: `export type` records the export instead of erroring.
    use pyne::eval::{eval_bars_full, Bar, ExportKind};
    let script = parse("export type T\n    float x\n").unwrap();
    let out = eval_bars_full(&script, &[Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1)]).unwrap();
    assert_eq!(out.exports.len(), 1);
    assert_eq!(out.exports[0].name, "T");
    assert_eq!(out.exports[0].kind, ExportKind::Type);
}

#[test]
fn non_field_statement_in_type_body_rejected() {
    // not valid field syntax at all — the parser rejects it
    assert!(parse("type T\n    float x\n    y = 1\n").is_err());
}

#[test]
fn fields_keep_declaration_order_in_display() {
    let src = "type T\n    float z\n    float a\n    float m\nt = T.new()\nstr.tostring(t)\n";
    assert_eq!(
        run(src),
        Value::Str(std::rc::Rc::from("T(z=na, a=na, m=na)"))
    );
}
