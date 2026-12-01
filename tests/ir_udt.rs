// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5f: IR UDTs — construction, field access, methods, member access.
//! Mirrors tests/eval_udt.rs; interpreter is the oracle.

use pyne::eval::{eval_script, EvalError, Value};
use pyne::parser::parse;

fn run_ir(src: &str) -> Result<Value, EvalError> {
    let script =
        parse(&format!("{src}\n")).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    pyne::ir::eval_script_ir(&script)
}

fn assert_int(src: &str, expected: i64) {
    match run_ir(src).unwrap_or_else(|e| panic!("{src:?}: {e}")) {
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

const POINT: &str = "type Point\n    float x\n    float y\n";

// ─────────────────────────── construction

#[test]
fn type_registers_and_constructs_positional() {
    assert_int(&format!("{POINT}p = Point.new(1, 2)\np.x\n"), 1);
    assert_int(&format!("{POINT}p = Point.new(1, 2)\np.y\n"), 2);
}

#[test]
fn construct_without_dot_new_also_works() {
    assert_int(&format!("{POINT}p = Point(1, 2)\np.x\n"), 1);
}

#[test]
fn positional_and_named_mixed() {
    assert_int(&format!("{POINT}p = Point.new(1, y=9)\np.y\n"), 9);
}

#[test]
fn named_args_any_order() {
    assert_int(&format!("{POINT}p = Point.new(y=7, x=3)\np.x + p.y\n"), 10);
}

#[test]
fn defaults_applied_when_omitted() {
    let src = "type P\n    float x = 10\n    float y = 20\n";
    assert_eq!(
        run_ir(&format!("{src}p = P.new(x=1)\np.y\n")).unwrap(),
        Value::Float(20.0)
    );
    assert_eq!(
        run_ir(&format!("{src}p = P.new(y=2)\np.x\n")).unwrap(),
        Value::Float(10.0)
    );
}

#[test]
fn empty_construction_all_defaults() {
    let src = "type P\n    float x = 10\n    float y = 20\n";
    assert_eq!(
        run_ir(&format!("{src}p = P.new()\np.x + p.y\n")).unwrap(),
        Value::Float(30.0)
    );
}

#[test]
fn missing_field_without_default_is_na() {
    assert_na(&format!("{POINT}p = Point.new(1)\np.y\n"));
    assert_na(&format!("{POINT}p = Point.new()\np.x\n"));
}

#[test]
fn field_default_rejects_expression_referencing_global() {
    // Pine: a field default must be a literal or a built-in variable;
    // `g * 2` is neither, even though `g` is a global.
    let err = assert_err(
        "g = 10\ntype P\n    float y = g * 2\np = P.new()\n",
        "field `y` default must be a literal value or a built-in variable",
    );
    assert!(err.span.is_some());
}

#[test]
fn field_default_rejects_caller_local() {
    let err = assert_err(
        "f() =>\n    local = 5\n    type P\n        int x = local\n    P.new()\nf()\n",
        "field `x` default must be a literal value or a built-in variable",
    );
    assert!(err.span.is_some());
}

#[test]
fn field_default_rejects_function_call() {
    assert_err(
        "f() => 3\ntype P\n    int x = f()\np = P.new()\n",
        "field `x` default must be a literal value or a built-in variable",
    );
}

#[test]
fn field_default_accepts_literals_and_builtins() {
    assert_eq!(
        run_ir("type P\n    float y = math.pi\np = P.new()\np.y\n").unwrap(),
        Value::Float(std::f64::consts::PI)
    );
    assert_int("type P\n    int x = bar_index\np = P.new()\np.x\n", 0);
    assert_eq!(
        run_ir("type P\n    string s = 'hi'\np = P.new()\np.s\n").unwrap(),
        Value::Str(std::rc::Rc::from("hi"))
    );
}

#[test]
fn too_many_positional_errors_with_span() {
    let err = assert_err(&format!("{POINT}Point.new(1, 2, 3)\n"), "at most 2");
    assert!(err.span.is_some());
}

#[test]
fn unknown_named_arg_errors() {
    let err = assert_err(
        &format!("{POINT}Point.new(zzz=1)\n"),
        "unknown argument `zzz` for type `Point`",
    );
    assert!(err.span.is_some());
}

#[test]
fn duplicate_named_and_positional_arg_errors() {
    assert_err(
        &format!("{POINT}Point.new(1, x=2)\n"),
        "duplicate argument `x` for type `Point`",
    );
    assert_err(
        &format!("{POINT}Point.new(x=1, x=2)\n"),
        "duplicate argument `x` for type `Point`",
    );
}

// ─────────────────────────── field read / write

#[test]
fn field_read_and_write_both_operators() {
    assert_int(&format!("{POINT}p = Point.new(1, 2)\np.x = 10\np.x\n"), 10);
    assert_int(&format!("{POINT}p = Point.new(1, 2)\np.x := 10\np.x\n"), 10);
}

#[test]
fn nested_udt_access_and_mutation() {
    let src = "type Inner\n    float x\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(7))\no.inner.x := 42\no.inner.x\n";
    assert_int(src, 42);
}

#[test]
fn nested_udt_outer_reads_inner() {
    let src = "type Inner\n    float x\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(9))\no.inner.x\n";
    assert_int(src, 9);
}

#[test]
fn missing_field_read_errors_with_span() {
    let err = assert_err(
        &format!("{POINT}p = Point.new(1, 2)\np.zzz\n"),
        "no field or method `zzz` on type `Point`",
    );
    assert!(err.span.is_some());
}

#[test]
fn missing_field_write_errors_with_span() {
    let err = assert_err(
        &format!("{POINT}p = Point.new(1, 2)\np.zzz = 1\n"),
        "no field `zzz`",
    );
    assert!(err.span.is_some());
}

#[test]
fn field_write_on_non_object_errors() {
    assert_err(
        "var x = \"s\"\nx.foo = 1\n",
        "cannot assign member on string",
    );
}

#[test]
fn assignment_to_attribute_in_field_of_udt_in_container() {
    // writes through arrays of UDTs keep reference semantics
    let src = "type P\n    float x\na = array.from(P.new(1), P.new(2))\nb = array.get(a, 0)\nb.x := 42\narray.get(a, 0).x\n";
    assert_int(src, 42);
}

// ─────────────────────────── reference semantics

#[test]
fn instances_are_reference_types() {
    let src = format!("{POINT}p = Point.new(1, 2)\nq = p\nq.x := 42\np.x\n");
    assert_int(&src, 42);
}

#[test]
fn distinct_instances_compare_unequal() {
    assert_eq!(
        run_ir(&format!(
            "{POINT}a = Point.new(1, 2)\nb = Point.new(1, 2)\na == b\n"
        ))
        .unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        run_ir(&format!("{POINT}a = Point.new(1, 2)\nb = a\na == b\n")).unwrap(),
        Value::Bool(true)
    );
}

// ─────────────────────────── methods

#[test]
fn method_untyped_self_dispatches_by_name() {
    let src =
        format!("{POINT}method double(self) => self.x * 2\np = Point.new(21, 2)\np.double()\n");
    assert_int(&src, 42);
}

#[test]
fn method_typed_self_dispatches() {
    let src = format!(
        "{POINT}method double(Point self) => self.x * 2\np = Point.new(21, 2)\np.double()\n"
    );
    assert_int(&src, 42);
}

#[test]
fn typed_method_beats_untyped_method() {
    let src = "type P\n    float x\nmethod pick(self) => 1\nmethod pick(P self) => 2\np = P.new(0)\np.pick()\n";
    assert_int(src, 2);
}

#[test]
fn untyped_method_applies_across_types() {
    let src = "type A\n    float x\ntype B\n    float x\nmethod who(self) => 7\na = A.new(1)\nb = B.new(2)\na.who() + b.who()\n";
    assert_int(src, 14);
}

#[test]
fn typed_method_does_not_leak_to_other_type() {
    let src = "type A\n    float x\ntype B\n    float x\nmethod bump(A self) => self.x + 1\nb = B.new(1)\nb.bump()\n";
    assert_err(src, "no field or method `bump` on type `B`");
}

#[test]
fn method_with_extra_args() {
    let src = "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(10)\n";
    assert_int(src, 11);
}

#[test]
fn method_call_with_named_args() {
    let src = "type V\n    float x\nmethod add(self, d, scale) => (self.x + d) * scale\nv = V.new(1)\nv.add(d=10, scale=2)\n";
    assert_int(src, 22);
}

#[test]
fn method_named_self_is_duplicate() {
    let src =
        "type V\n    float x\nmethod f(self, d) => self.x + d\nv = V.new(1)\nv.f(self=10, d=1)\n";
    assert_err(src, "duplicate argument `self`");
}

#[test]
fn method_mutates_receiver() {
    let src = "type C\n    float n\nmethod bump(self) => self.n := self.n + 1\nc = C.new(0)\nc.bump()\nc.bump()\nc.n\n";
    assert_int(src, 2);
}

#[test]
fn unbound_method_value_is_callable() {
    let src = format!(
        "{POINT}method double(self) => self.x * 2\np = Point.new(21, 1)\nf = p.double\nf()\n"
    );
    assert_int(&src, 42);
}

#[test]
fn method_still_callable_as_plain_function() {
    let src =
        format!("{POINT}method double(self) => self.x * 2\np = Point.new(21, 2)\ndouble(p)\n");
    assert_int(&src, 42);
}

#[test]
fn method_arity_includes_receiver() {
    let src = "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add()\n";
    assert_err(src, "missing argument `d`");
    let src2 =
        "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(1, 2)\n";
    assert_err(src2, "at most 1 argument");
}

#[test]
fn untyped_last_registration_wins() {
    let src = "type P\n    float x\nmethod pick(self) => 1\nmethod pick(self) => 2\np = P.new(0)\np.pick()\n";
    assert_int(src, 2);
}

#[test]
fn block_scoped_method_not_registered() {
    let src =
        "type P\n    float x\nif true\n    method helper(self) => 1\np = P.new(1)\np.helper()\n";
    assert_err(src, "no field or method `helper`");
}

#[test]
fn method_recursion() {
    let src = "type C\n    float n\nmethod countdown(self, k) => k <= 0 ? 0 : self.countdown(k - 1) + 1\nc = C.new(0)\nc.countdown(10)\n";
    assert_int(src, 10);
}

#[test]
fn field_and_method_same_name_method_wins_in_call() {
    let src = "type T\n    int dup = 99\nmethod dup(self) => 7\nt = T.new()\nt.dup()\n";
    assert_int(src, 7);
    let src = "type T\n    int dup = 99\nmethod dup(self) => 7\nt = T.new()\nstr.tostring(t.dup)\n";
    assert_eq!(
        run_ir(src).unwrap(),
        Value::Str(std::rc::Rc::from("<method T.dup>"))
    );
}

#[test]
fn unknown_method_errors_with_span() {
    let err = assert_err(
        &format!("{POINT}p = Point.new(1, 2)\np.nosuchmethod()\n"),
        "no field or method `nosuchmethod`",
    );
    assert!(err.span.is_some());
}

// ─────────────────────────── namespaces vs UDTs

#[test]
fn namespace_still_works_alongside_types() {
    assert_eq!(
        run_ir(&format!("{POINT}math.abs(-5)\n")).unwrap(),
        Value::Float(5.0)
    );
    assert_eq!(
        run_ir(&format!("{POINT}p = Point.new(1, 2)\nmath.abs(-3)\n")).unwrap(),
        Value::Float(3.0)
    );
}

#[test]
fn udt_field_named_like_constant() {
    let src = "type C\n    float pi = 3\nc = C.new()\nc.pi + c.pi\n";
    assert_eq!(run_ir(src).unwrap(), Value::Float(6.0));
    assert_eq!(run_ir("math.pi > 3\n").unwrap(), Value::Bool(true));
}

#[test]
fn type_alias_constructs() {
    let src = format!("{POINT}X = Point\np = X(3, 4)\np.x + p.y\n");
    assert_int(&src, 7);
    let src = format!("{POINT}n = Point.new\np = n(3, 4)\np.y\n");
    assert_int(&src, 4);
}

#[test]
fn array_of_udts_roundtrip() {
    let src = format!(
        "{POINT}a = array.from(Point.new(1, 2), Point.new(3, 4))\nb = array.get(a, 1)\nb.x\n"
    );
    assert_int(&src, 3);
}

#[test]
fn udt_display_uses_declaration_order() {
    let src = "type T\n    float z\n    float a\n    float m\nt = T.new()\nstr.tostring(t)\n";
    assert_eq!(
        run_ir(src).unwrap(),
        Value::Str(std::rc::Rc::from("T(z=na, a=na, m=na)"))
    );
}

#[test]
fn type_value_alone_is_callable_value() {
    assert!(matches!(
        run_ir(&format!("{POINT}Point\n")).unwrap(),
        Value::Type(_)
    ));
}

#[test]
fn type_value_display() {
    assert_eq!(
        run_ir(&format!("{POINT}str.tostring(Point)\n")).unwrap(),
        Value::Str(std::rc::Rc::from("<type Point>"))
    );
}

#[test]
fn export_type_records_in_ir() {
    // Interpreter parity: the export is recorded and the type still binds.
    use pyne::eval::{eval_bars_full, Bar, ExportKind};
    let script = parse("export type T\n    float x\n").unwrap();
    let bars = [Bar::new(1.0, 1.0, 1.0, 1.0, 1.0, 1)];
    let ir = pyne::ir::eval_bars_ir(&script, &bars).unwrap();
    let interp = eval_bars_full(&script, &bars).unwrap();
    assert_eq!(ir.exports, interp.exports);
    assert_eq!(ir.exports.len(), 1);
    assert_eq!(ir.exports[0].name, "T");
    assert_eq!(ir.exports[0].kind, ExportKind::Type);
}

// ─────────────────────────── copy semantics

#[test]
fn udt_copy_clones_instance() {
    let src = "type P\n    float x\np = P.new(1)\nq = p.copy()\nq.x := 99\np.x\n";
    assert_int(src, 1);
}

#[test]
fn udt_copy_preserves_type() {
    let src = "type P\n    float x\np = P.new(7)\nq = p.copy()\nq.x\n";
    assert_int(src, 7);
}

#[test]
fn nested_udt_copy_is_shallow() {
    let src = "type Inner\n    float v\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(5))\nc = o.copy()\nc.inner.v := 99\no.inner.v\n";
    assert_int(src, 99);
}

#[test]
fn field_named_copy_shadows_copy_builtin() {
    // a field literally named `copy` wins over the BoundBuiltin fallback
    let src = "type T\n    int copy = 3\nt = T.new()\nt.copy\n";
    assert_int(src, 3);
}

// ─────────────────────────── interpreter parity battery

#[test]
fn interpreter_parity_battery() {
    let pnt = "type Point\n    float x\n    float y\n";
    let cases: Vec<String> = vec![
        format!("{pnt}p = Point.new(1, 2)\np.x\n"),
        format!("{pnt}p = Point(1, 2)\np.y\n"),
        format!("{pnt}p = Point.new(1, y=9)\np.y\n"),
        format!("{pnt}p = Point.new(y=7, x=3)\np.x + p.y\n"),
        format!("{pnt}p = Point.new(1)\np.y\n"),
        format!("{pnt}p = Point.new()\np.x\n"),
        "type P\n    float x = 10\n    float y = 20\nP.new(x=1).y\n".into(),
        "type P\n    float x = 10\n    float y = 20\nP.new()\n".into(),
        "type P\n    float y = math.pi\np = P.new()\nq = P.new()\np.y == q.y\n".into(),
        "g = 10\ntype P\n    float y = g * 2\np = P.new()\n".into(),
        "f() => 3\ntype P\n    int x = f()\np = P.new()\n".into(),
        format!("{pnt}Point.new(1, 2, 3)\n"),
        format!("{pnt}Point.new(zzz=1)\n"),
        format!("{pnt}Point.new(1, x=2)\n"),
        format!("{pnt}p = Point.new(1, 2)\np.x = 10\np.x\n"),
        format!("{pnt}p = Point.new(1, 2)\np.x := 10\np.x\n"),
        format!("{pnt}p = Point.new(1, 2)\np.zzz\n"),
        format!("{pnt}p = Point.new(1, 2)\np.zzz = 1\n"),
        format!("{pnt}a = Point.new(1, 2)\nb = a\nb.x := 42\na.x\n"),
        format!("{pnt}a = Point.new(1, 2)\nb = Point.new(1, 2)\na == b\n"),
        "type Inner\n    float x\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(7))\no.inner.x := 42\no.inner.x\n".into(),
        format!("{pnt}method double(self) => self.x * 2\np = Point.new(21, 2)\np.double()\n"),
        format!("{pnt}method double(Point self) => self.x * 2\np = Point.new(21, 2)\np.double()\n"),
        "type A\n    float x\ntype B\n    float x\nmethod bump(A self) => self.x + 1\nb = B.new(1)\nb.bump()\n".into(),
        "type P\n    float x\nmethod pick(self) => 1\nmethod pick(P self) => 2\np = P.new(0)\np.pick()\n".into(),
        "type A\n    float x\ntype B\n    float x\nmethod who(self) => 7\na = A.new(1)\nb = B.new(2)\na.who() + b.who()\n".into(),
        "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(10)\n".into(),
        "type V\n    float x\nmethod add(self, d, scale) => (self.x + d) * scale\nv = V.new(1)\nv.add(d=10, scale=2)\n".into(),
        "type C\n    float n\nmethod bump(self) => self.n := self.n + 1\nc = C.new(0)\nc.bump()\nc.bump()\nc.n\n".into(),
        format!("{pnt}method double(self) => self.x * 2\np = Point.new(21, 1)\nf = p.double\nf()\n"),
        format!("{pnt}method double(self) => self.x * 2\np = Point.new(21, 2)\ndouble(p)\n"),
        "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add()\n".into(),
        "type V\n    float x\nmethod add(self, d) => self.x + d\nv = V.new(1)\nv.add(1, 2)\n".into(),
        "type P\n    float x\nif true\n    method helper(self) => 1\np = P.new(1)\np.helper()\n".into(),
        "type P\n    float x\nmethod pick(self) => 1\nmethod pick(self) => 2\np = P.new(0)\np.pick()\n".into(),
        "type T\n    int dup = 99\nmethod dup(self) => 7\nt = T.new()\nt.dup()\n".into(),
        format!("{pnt}p = Point.new(1, 2)\nstr.tostring(p)\n"),
        "type T\n    float z\n    float a\n    float m\nt = T.new()\nstr.tostring(t)\n".into(),
        "type P\n    float x\np = P.new(7)\nq = p.copy()\nq.x := 99\np.x\n".into(),
        "type Inner\n    float v\ntype Outer\n    Inner inner\no = Outer.new(Inner.new(5))\nc = o.copy()\nc.inner.v := 99\no.inner.v\n".into(),
        format!("{pnt}x = Point\np = x(3, 4)\np.x\n"),
        format!("{pnt}p = Point.new(1, 2)\np == Point.new(1, 2)\n"),
        "math.pi > 3\n".into(),
    ];
    for (n, src) in cases.iter().enumerate() {
        let script = parse(src).unwrap_or_else(|e| panic!("case {n} parse {src:?}: {e}"));
        let interp = eval_script(&script);
        let ir = pyne::ir::eval_script_ir(&script);
        match (&interp, &ir) {
            (Ok(x), Ok(y)) => {
                assert_eq!(format!("{x:?}"), format!("{y:?}"), "case {n} {src:?}")
            }
            (Err(x), Err(y)) => {
                assert_eq!(x.message, y.message, "case {n} {src:?}");
                assert_eq!(x.span, y.span, "case {n} span diverges: {src:?}");
            }
            _ => panic!("case {n} diverges: {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
        }
    }
}
