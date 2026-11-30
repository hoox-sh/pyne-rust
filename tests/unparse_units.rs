// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Unparser unit tests: precedence levels, parens, literals, templates,
//! out-of-scope errors.

use pyne::ast::dump;
use pyne::parser::parse;
use pyne::unparse::unparse;

fn roundtrip(src: &str) -> String {
    let once = parse(src).expect("parse once");
    let text = unparse(&once).expect("unparse");
    let twice = parse(&text).expect("re-parse");
    assert_eq!(dump(&once), dump(&twice), "dump mismatch via `{text}`");
    text
}

fn rendered(src: &str) -> String {
    let once = parse(src).expect("parse once");
    unparse(&once).expect("unparse")
}

#[test]
fn precedence_mul_over_add() {
    assert_eq!(rendered("x = a + b * c\n").trim(), "x = a + b * c");
    assert_eq!(rendered("x = a * b * c\n").trim(), "x = a * b * c");
    // left-assoc: parens kept on the right only when required
    assert_eq!(rendered("x = a - (b - c)\n").trim(), "x = a - (b - c)");
    assert_eq!(rendered("x = a - b - c\n").trim(), "x = a - b - c");
}

#[test]
fn precedence_add_over_shift() {
    assert_eq!(rendered("x = a << 2 + 1\n").trim(), "x = a << 2 + 1");
    assert_eq!(rendered("x = (a << 2) + 1\n").trim(), "x = (a << 2) + 1");
}

#[test]
fn precedence_bitwise_chain() {
    assert_eq!(rendered("x = a & b | c ^ d\n").trim(), "x = a & b | c ^ d");
    assert_eq!(rendered("x = a | b & c\n").trim(), "x = a | b & c");
    // and binds tighter than or, looser than bitwise
    assert_eq!(rendered("x = a or b and c\n").trim(), "x = a or b and c");
    assert_eq!(rendered("x = a and b or c\n").trim(), "x = a and b or c");
    assert_eq!(rendered("x = a & b or c\n").trim(), "x = a & b or c");
}

#[test]
fn precedence_comparison_and_not() {
    assert_eq!(rendered("x = a == b != c\n").trim(), "x = a == b != c");
    assert_eq!(
        rendered("x = a < b and b < c\n").trim(),
        "x = a < b and b < c"
    );
    assert_eq!(rendered("x = not a == b\n").trim(), "x = not a == b");
    assert_eq!(rendered("x = not (a == b)\n").trim(), "x = not (a == b)");
}

#[test]
fn precedence_ternary_nesting() {
    assert_eq!(rendered("x = a ? b : c\n").trim(), "x = a ? b : c");
    assert_eq!(
        rendered("x = a ? b : c ? d : e\n").trim(),
        "x = a ? b : c ? d : e"
    );
    assert_eq!(
        rendered("x = (a ? b : c) + 1\n").trim(),
        "x = (a ? b : c) + 1"
    );
    assert_eq!(rendered("x = a ? b + 1 : c\n").trim(), "x = a ? b + 1 : c");
}

#[test]
fn explicit_parens_preserved_where_needed() {
    assert_eq!(rendered("x = (a + b) * c\n").trim(), "x = (a + b) * c");
    assert_eq!(rendered("x = a * (b + c)\n").trim(), "x = a * (b + c)");
    assert_eq!(rendered("x = a / (b / c)\n").trim(), "x = a / (b / c)");
    assert_eq!(rendered("x = (a * b) * c\n").trim(), "x = a * b * c");
    assert_eq!(rendered("x = -(a + b)\n").trim(), "x = -(a + b)");
    assert_eq!(rendered("x = not (a and b)\n").trim(), "x = not (a and b)");
}

#[test]
fn calls_and_named_args() {
    assert_eq!(
        rendered("x = f(1, 2, z=3, w=4)\n").trim(),
        "x = f(1, 2, z=3, w=4)"
    );
    assert_eq!(
        rendered("plot(ta.sma(close, 14), title=\"sma\")\n").trim(),
        "plot(ta.sma(close, 14), title=\"sma\")"
    );
    assert_eq!(
        rendered("x = g(named=h(1, i=2))\n").trim(),
        "x = g(named=h(1, i=2))"
    );
    assert_eq!(rendered("x = f()\n").trim(), "x = f()");
}

#[test]
fn subscripts_and_tuples() {
    assert_eq!(rendered("x = a[0]\n").trim(), "x = a[0]");
    assert_eq!(rendered("x = b[1 + 1]\n").trim(), "x = b[1 + 1]");
    assert_eq!(rendered("x = c[d[0]]\n").trim(), "x = c[d[0]]");
    assert_eq!(rendered("x = [1, 2]\n").trim(), "x = [1, 2]");
    assert_eq!(rendered("[a, b] = f()\n").trim(), "[a, b] = f()");
}

#[test]
fn templates_render() {
    assert_eq!(
        rendered("x = array.new<int>(3)\n").trim(),
        "x = array.new<int>(3)"
    );
    assert_eq!(
        rendered("x = map.new<string, float>()\n").trim(),
        "x = map.new<string, float>()"
    );
    assert_eq!(
        rendered("x = array.new<array<int>>()\n").trim(),
        "x = array.new<array<int>>()"
    );
}

#[test]
fn literals_roundtrip() {
    for src in [
        "x = 2.0\n",
        "x = 0.0001\n",
        "x = 1e16\n",
        "x = 123456789012345\n",
        "x = \"hello world\"\n",
        "x = \"a\\nb\"\n",
        "x = \"quote: \\\"\"\n",
        "x = true\n",
        "x = false\n",
        "x = #ff0000\n",
    ] {
        roundtrip(src);
    }
}

#[test]
fn floats_keep_their_kind() {
    // dump comparison catches int/float flips
    for src in ["x = 2.0\n", "x = 1e16\n", "x = 0.5\n", "x = 1000000.0\n"] {
        let once = parse(src).unwrap();
        let twice = parse(&unparse(&once).unwrap()).unwrap();
        assert_eq!(pyne::ast::dump(&once), pyne::ast::dump(&twice), "{src}");
    }
}

#[test]
fn annotations_are_reemitted() {
    let once = parse("//@version=5\nx = 1\n").unwrap();
    let text = unparse(&once).unwrap();
    assert!(text.starts_with("//@version=5\n"), "{text}");
    assert!(text.contains("x = 1\n"), "{text}");
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

#[test]
fn assign_annotations_are_reemitted() {
    let once = parse("//@variable window size\nwlen = 14\n").unwrap();
    let text = unparse(&once).unwrap();
    assert!(
        text.contains("//@variable window size\nwlen = 14\n"),
        "{text}"
    );
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

// ---------------------------------------------------------------- slice 3b

#[test]
fn if_else_blocks() {
    let src = "if close > open\n    x = 1\nelse\n    x = 2\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    assert_eq!(text, "if close > open\n    x = 1\nelse\n    x = 2\n");
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

#[test]
fn else_if_chain_renders_flat() {
    let src = "if a\n    x = 1\nelse if b\n    x = 2\nelse if c\n    x = 3\nelse\n    x = 4\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    assert_eq!(
        text, "if a\n    x = 1\nelse if b\n    x = 2\nelse if c\n    x = 3\nelse\n    x = 4\n",
        "else-if chain must stay flat: {text}"
    );
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

#[test]
fn nested_if_inside_if() {
    let src = "if a\n    if b\n        x = 1\n    else\n        x = 2\nelse\n    x = 3\n";
    roundtrip(src);
}

#[test]
fn for_to_with_step_and_by() {
    assert_eq!(
        rendered("for i = 0 to 10\n    x += i\n"),
        "for i = 0 to 10\n    x += i\n"
    );
    assert_eq!(
        rendered("for i = 0 to 20 by 5\n    x += i\n"),
        "for i = 0 to 20 by 5\n    x += i\n"
    );
}

#[test]
fn for_in_iterates() {
    let src = "total = 0\nfor v in array.from(1, 2, 3)\n    total := total + v\n";
    roundtrip(src);
}

#[test]
fn while_loop_renders() {
    let src = "i = 0\nwhile i < 10\n    i := i + 1\n";
    let text = rendered(src);
    assert_eq!(text, src);
    roundtrip(src);
}

#[test]
fn break_and_continue_render() {
    let src = "for i = 0 to 9\n    if i == 3\n        break\n    else\n        continue\n";
    let text = rendered(src);
    assert!(text.contains("break"), "{text}");
    assert!(text.contains("continue"), "{text}");
    roundtrip(src);
}

#[test]
fn switch_subject_and_default() {
    let src = "x = switch close\n    1 => 10\n    2 => 20\n    => 0\n";
    let text = rendered(src);
    assert_eq!(text, src);
    roundtrip(src);
}

#[test]
fn switch_no_subject() {
    let src = "y = switch\n    close > open => 1\n    => 0\n";
    let text = rendered(src);
    assert_eq!(text, src);
    roundtrip(src);
}

#[test]
fn switch_arms_multistatement() {
    // a multi-statement arm must keep its body on indented lines
    let src = "result = switch a\n    1 =>\n        x = 1\n        x + 1\n    => 0\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice), "\n{text}");
}

#[test]
fn once_with_and_without_test() {
    roundtrip("once\n    a = 1\nb = 2\n");
    roundtrip("once close > open\n    y = 1\n");
    let text = rendered("once\n    a = 1\nb = 2\n");
    assert!(text.starts_with("once\n    a = 1\n"), "{text}");
}

#[test]
fn generic_bodies_and_nested_templates() {
    roundtrip("x = array.new<int>(3)\n");
    roundtrip("x = map.new<string, float>()\n");
    roundtrip("x = array.new<array<int>>()\n");
}

#[test]
fn if_as_expression_roundtrip() {
    let src = "x = if close > open\n    1\nelse\n    -1\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice), "\n{text}");
}

#[test]
fn assign_if_expr_multi_line() {
    // if-expression on the RHS must produce parseable output
    let once = parse("grade = if fast > slow\n    2\nelse\n    -2\n").unwrap();
    let text = unparse(&once).unwrap();
    let twice = parse(&text).expect("reparse");
    assert_eq!(dump(&once), dump(&twice), "\n{text}");
}

#[test]
fn function_expression_body_and_annotations() {
    let src = "//@function doubles x\n//@param x value\n//@returns double\ndouble(x) => x * 2\nplot(double(close))\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    assert!(
        text.contains(
            "//@function doubles x\n//@param x value\n//@returns double\ndouble(x) => x * 2\n"
        ),
        "{text}"
    );
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

#[test]
fn function_block_body() {
    let src = "f(a, b) =>\n    c = a + b\n    c * 2\nplot(f(1, 2))\n";
    roundtrip(src);
}

#[test]
fn function_defaults_and_types() {
    let src = "f(series float a, float b = 2.0, string c = \"hi\") => a + b\nplot(f(close))\n";
    roundtrip(src);
}

#[test]
fn method_renders_with_method_keyword() {
    let src = "type T\n    float v\nmethod double(self) => self.v * 2\nt = T()\nplot(t.double())\n";
    let text = rendered(src);
    assert!(text.contains("method double(self) => self.v * 2"), "{text}");
    roundtrip(src);
}

#[test]
fn type_block_fields_roundtrip() {
    let src =
        "//@type a point\ntype Point\n    float x\n    float y = 1.5\n    array<int> samples\n";
    let text = rendered(src);
    assert!(text.contains("float x\n"), "{text}");
    assert!(text.contains("float y = 1.5\n"), "{text}");
    assert!(text.contains("array<int> samples\n"), "{text}");
    roundtrip(src);
}

#[test]
fn enum_block_roundtrip() {
    let src = "enum Direction\n    Up\n    Down\n    Flat = 2\n";
    let text = rendered(src);
    assert!(text.contains("Flat = 2"), "{text}");
    roundtrip(src);
}

#[test]
fn export_prefixes() {
    roundtrip("export x = 42\n");
    roundtrip("export const message = \"hi\"\n");
    roundtrip("export var counter = 0\n");
    roundtrip("export double(x) => x * 2\n");
    roundtrip("export type Box\n    float side\n");
    roundtrip("export enum Light\n    On\n    Off\n");
}

#[test]
fn var_and_varip_modes() {
    roundtrip("var float x = 1.0\n");
    roundtrip("varip int y = 1\n");
}

#[test]
fn imports_render() {
    roundtrip("import foo/bar/1 as baz\nimport a/b/2\n");
}

#[test]
fn typed_declarations() {
    roundtrip("series int count = 0\n");
    roundtrip("simple float price = close\n");
    roundtrip("const string label = \"x\"\n");
}

#[test]
fn annotations_everywhere() {
    // script-level
    let once = parse("//@version=5\nindicator(\"t\")\n").unwrap();
    assert_eq!(unparse(&once).unwrap(), "//@version=5\nindicator(\"t\")\n");
    // assign-level
    let once = parse("//@variable hi\nx = 1\n").unwrap();
    assert_eq!(unparse(&once).unwrap(), "//@variable hi\nx = 1\n");
    // function-level, all three
    let once = parse("//@function fn\n//@param x thing\n//@returns result\nf(x) => x\n").unwrap();
    let text = unparse(&once).unwrap();
    assert!(
        text.starts_with("//@function fn\n//@param x thing\n//@returns result\n"),
        "{text}"
    );
    // `//@field` is dropped by the parser (PYNE parity); `//@type` stays on the typedef
    let once = parse("//@type pt\n//@field h-coord\ntype Pt\n    float x\n").unwrap();
    let text = unparse(&once).unwrap();
    assert!(text.starts_with("//@type pt\ntype Pt\n"), "{text}");
}

#[test]
fn long_line_stays_single_line() {
    let long_expr = format!("x = {}", "1 + ".repeat(40) + "1");
    let src = format!("{long_expr}\n");
    let text = rendered(&src);
    assert_eq!(
        text.matches('\n').count(),
        1,
        "long line must not be wrapped"
    );
    roundtrip(&src);
}

#[test]
fn no_trailing_semicolons_or_double_indents() {
    let text = rendered("if a\n    x = 1\n    if b\n        y = 2\n");
    assert!(!text.contains(';'), "{text}");
    assert!(
        !text.contains("        x"),
        "unexpected extra indent: {text}"
    );
    assert!(text.contains("\n        y = 2\n"), "{text}");
}

#[test]
fn augmented_assignments() {
    roundtrip("x += 1\n");
    roundtrip("x -= 1\n");
    roundtrip("x *= 2\n");
    roundtrip("x /= 2\n");
}

#[test]
fn augmented_assign_in_loop() {
    let src = "total = 0\nfor i = 0 to 3\n    total += i\n";
    roundtrip(src);
}

#[test]
fn tuple_assign_and_destructure_call() {
    roundtrip("[a, b] = f()\n");
}

#[test]
fn strategy_entries_and_strategy_calls() {
    roundtrip("strategy(\"t\")\n");
    roundtrip("strategy.entry(\"long\", strategy.long)\n");
}

#[test]
fn annotation_on_nested_statement() {
    let src = "if close > open\n    //@variable inner tracked flag\n    y = 1\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    assert_eq!(text, src, "nested annotation must keep its indent");
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}

#[test]
fn blank_line_separated_statements_stay_legal() {
    // blank lines are dropped; output must still parse to an identical AST
    let src = "a = 1\n\nb = 2\n\nc = 3\n";
    let once = parse(src).unwrap();
    let text = unparse(&once).unwrap();
    let twice = parse(&text).unwrap();
    assert_eq!(dump(&once), dump(&twice));
}
