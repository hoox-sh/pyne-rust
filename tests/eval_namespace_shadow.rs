// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 15a: namespace member resolution under a shadowing binding.
//!
//! PYNE's rule (mirrored from `ast/evaluator/names.py` and the compiler's
//! qualified-path fold): `ns.member` is resolved against the built-in
//! namespace registry/context **before** any same-named local binding is
//! considered. A known member therefore wins over a local/parameter named
//! like the namespace; an *unknown* member falls back to the binding
//! (user field access for objects; `na` for built-in scalars since slice 25a).
//! See the **qualified-path rule** in GLOSSARY.md and slice 15a on the board.
//!
//! Coverage: every built-in namespace family, member-vs-user-field
//! precedence, unknown members, strategy's known-but-unimplemented members,
//! the 013-style `export init(int size=20)` shape, a 001-style library
//! body, and interpreter/IR parity.

use pyne::eval::eval_script;
use pyne::eval::{eval_bars_full, eval_bars_full_with_options, Bar, EvalOptions, Value};
use pyne::ir::{eval_bars_ir_with_options, eval_script_ir};
use pyne::parser::parse;

// ────────────────────────────── scaffolding ─────────────────────────────

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 15.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_ir(src: &str) -> Value {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script_ir(&script).unwrap_or_else(|e| panic!("ir eval failed for {src:?}: {e}"))
}

/// Both engines must agree on the value.
fn both(src: &str) -> (Value, Value) {
    (run(src), run_ir(src))
}

fn both_err(src: &str) -> (String, String) {
    let script = parse(src).unwrap();
    let a = eval_script(&script).unwrap_err().message;
    let b = eval_script_ir(&script).unwrap_err().message;
    (a, b)
}

// ─────────────────── member wins over a shadowing binding ────────────────

#[test]
fn param_named_size_resolves_size_member() {
    // 013 shape: parameter `size`, body reads `size.normal`.
    let src = "f(int size) => size.normal\nf(3)\n";
    let (a, b) = both(src);
    assert_eq!(a, Value::Int(12));
    assert_eq!(b, Value::Int(12));
}

#[test]
fn local_named_size_resolves_size_member() {
    let (a, b) = both("size = 42\nsize.small\n");
    assert_eq!(a, Value::Int(10));
    assert_eq!(b, Value::Int(10));
}

#[test]
fn reassigned_shadowing_binding_still_resolves_member() {
    let (a, b) = both("size = 1\nsize := 2\nsize.huge\n");
    assert_eq!(a, Value::Int(20));
    assert_eq!(b, Value::Int(20));
}

#[test]
fn member_of_every_builtin_namespace_wins_over_a_shadowing_local() {
    // One case per built-in namespace (all seeded namespaces): a local with
    // the namespace's name must not hide a known member.
    let cases: &[&str] = &[
        "size = 1\nsize.tiny",                  // size.tiny -> 8
        "math = 1\nmath.pi",                    // math.pi -> float
        "str = 1\nstr.upper",                   // str.upper -> builtin
        "input = 1\ninput.int",                 // input.int -> builtin
        "array = 1\narray.size",                // array.size -> builtin
        "ta = 1\nta.sma",                       // ta.sma -> builtin
        "request = 1\nrequest.security",        // request.security -> builtin
        "color = 1\ncolor.red",                 // color.red -> \"#f23645\"
        "format = 1\nformat.mintick",           // -> \"mintick\"
        "currency = 1\ncurrency.USD",           // -> \"USD\" (compiler arm)
        "display = 1\ndisplay.all",             // -> 15
        "position = 1\nposition.middle_center", // -> \"middle_center\"
        "xloc = 1\nxloc.bar_time",              // -> \"bar_time\"
        "extend = 1\nextend.both",              // -> \"both\"
        "yloc = 1\nyloc.abovebar",              // -> \"abovebar\"
        "text = 1\ntext.align_left",            // -> \"align_left\"
        "plot = 1\nplot.style_circles",         // -> \"style_circles\"
        "hline = 1\nhline.style_dashed",        // -> \"dashed\"
        "shape = 1\nshape.triangleup",          // -> \"triangleup\"
        "location = 1\nlocation.abovebar",      // -> \"abovebar\"
        "line = 1\nline.style_dashed",          // -> \"dashed\"
        "label = 1\nlabel.style_label_up",      // -> \"label_up\"
        "table = 1\ntable.new",                 // -> builtin table.new
        "position = 1\nposition.top_left",      // -> \"top_left\"
        "strategy = 1\nstrategy.long",          // -> \"long\"
        "syminfo = 1\nsyminfo.ticker",          // -> \"AAPL\"
        "timeframe = 1\ntimeframe.period",      // -> \"D\"
        "barstate = 1\nbarstate.islast",        // -> true (single-shot)
    ];
    for src in cases {
        let (a, b) = both(&format!("{src}\n"));
        // Just require: no error, and both engines agree.
        assert_eq!(
            format!("{a:?}"),
            format!("{b:?}"),
            "engine disagreement for {src:?}: interp={a:?} ir={b:?}"
        );
    }
}

#[test]
fn member_values_are_the_real_namespace_values() {
    assert_eq!(run("size = 42\nsize.normal\n"), Value::Int(12));
    assert_eq!(
        run("color = 42\ncolor.red\n"),
        Value::Color(std::rc::Rc::from("#f23645".to_string()))
    );
    assert_eq!(
        run("format = 42\nformat.mintick\n"),
        Value::Str(std::rc::Rc::from("mintick".to_string()))
    );
    assert_eq!(run("display = 42\ndisplay.all\n"), Value::Int(15));
    assert_eq!(
        run("position = 42\nposition.bottom_right\n"),
        Value::Str(std::rc::Rc::from("bottom_right".to_string()))
    );
    assert_eq!(
        run("xloc = 42\nxloc.bar_index\n"),
        Value::Str(std::rc::Rc::from("bar_index".to_string()))
    );
    assert_eq!(
        run("extend = 42\nextend.both\n"),
        Value::Str(std::rc::Rc::from("both".to_string()))
    );
    assert_eq!(
        run("yloc = 42\nyloc.price\n"),
        Value::Str(std::rc::Rc::from("price".to_string()))
    );
    assert_eq!(
        run("text = 42\ntext.align_bottom\n"),
        Value::Str(std::rc::Rc::from("align_bottom".to_string()))
    );
    assert_eq!(
        run("currency = 42\ncurrency.EUR\n"),
        Value::Str(std::rc::Rc::from("EUR".to_string()))
    );
    assert_eq!(run("syminfo = 42\nsyminfo.mintick\n"), Value::Float(0.01));
    assert_eq!(
        run("timeframe = 42\ntimeframe.period\n"),
        Value::Str(std::rc::Rc::from("D".to_string()))
    );
    assert_eq!(run("barstate = 42\nbarstate.islast\n"), Value::Bool(true));
    assert_eq!(
        run("hline = 42\nhline.style_solid\n"),
        Value::Str(std::rc::Rc::from("solid".to_string()))
    );
    assert_eq!(
        run("label = 42\nlabel.style_label_up\n"),
        Value::Str(std::rc::Rc::from("label_up".to_string()))
    );
    assert_eq!(
        run("line = 42\nline.style_dotted\n"),
        Value::Str(std::rc::Rc::from("dotted".to_string()))
    );
    assert_eq!(
        run("shape = 42\nshape.circle\n"),
        Value::Str(std::rc::Rc::from("circle".to_string()))
    );
    assert_eq!(
        run("location = 42\nlocation.absolute\n"),
        Value::Str(std::rc::Rc::from("absolute".to_string()))
    );
    assert_eq!(
        run("strategy = 42\nstrategy.long\n"),
        Value::Str(std::rc::Rc::from("long".to_string()))
    );
    assert_eq!(
        run("text = 42\ntext.align_top\n"),
        Value::Str(std::rc::Rc::from("align_top".to_string()))
    );
}

// ─────────────── strategy: known-but-unimplemented members ────────────────

#[test]
fn strategy_known_but_unimplemented_members_error_through_a_shadow() {
    // order/cancel/cancel_all are registered builtins in PYNE (they resolve,
    // then fail as "not implemented"); a shadowing local must not hide that.
    let (a, b) = both_err("strategy = 42\nstrategy.order\n");
    assert!(a.contains("not implemented"), "{a}");
    assert!(b.contains("not implemented"), "{b}");
}

#[test]
fn strategy_series_member_resolves_to_scalar_default_under_shadow() {
    let (a, b) = both("strategy = 42\nstrategy.position_size\n");
    assert_eq!(a, Value::Float(0.0));
    assert_eq!(b, Value::Float(0.0));
}

#[test]
fn strategy_declaration_constants_resolve_under_shadow() {
    let (a, b) = both("strategy = 42\nstrategy.percent_of_equity\n");
    assert_eq!(
        a,
        Value::Str(std::rc::Rc::from("percent_of_equity".to_string()))
    );
    assert_eq!(
        b,
        Value::Str(std::rc::Rc::from("percent_of_equity".to_string()))
    );
}

// ───────── unknown members: user binding governs (PYNE fallback) ─────────

#[test]
fn unknown_member_falls_back_to_shadowing_binding_na() {
    // Slice 25a: an unknown member on a shadowing built-in scalar binding
    // is `na` (PYNE soft-fail), not a member-access error.
    let (a, b) = both("size = 42\nsize.bogus\n");
    assert!(matches!(a, Value::Na), "{a:?}");
    assert!(matches!(b, Value::Na), "{b:?}");
}

#[test]
fn unknown_member_without_shadow_is_the_usual_namespace_error() {
    let (a, b) = both_err("size.bogus\n");
    assert!(a.contains("unknown member `size.bogus`"), "{a}");
    assert!(b.contains("unknown member `size.bogus`"), "{b}");
}

#[test]
fn udt_binding_named_like_namespace_field_member_precedence() {
    // member wins for known members …
    let src = "type Pair\n    int normal\n    int other\nsize = Pair.new(11, 22)\nsize.normal\n";
    let (a, b) = both(src);
    assert_eq!(a, Value::Int(12));
    assert_eq!(b, Value::Int(12));
}

#[test]
fn udt_binding_named_like_namespace_unknown_member_falls_back_to_field() {
    // … and the user field wins for non-members (PYNE: user binding governs).
    let src = "type Pair\n    int normal\n    int other\nsize = Pair.new(11, 22)\nsize.other\n";
    let (a, b) = both(src);
    assert_eq!(a, Value::Int(22));
    assert_eq!(b, Value::Int(22));
}

#[test]
fn udt_binding_named_like_namespace_missing_member_and_field_errors() {
    let src = "type Pair\n    int normal\nsize = Pair.new(11)\nsize.bogus\n";
    let (a, b) = both_err(src);
    assert!(a.contains("no field or method `bogus`"), "{a}");
    assert!(b.contains("no field or method `bogus`"), "{b}");
}

// ───────────── 013-style: library init with param shadowing ───────────────

const DEBUG_CONSOLE_013: &str = r#"library(title='DebugConsoleLite')

export init(int size = 20) =>
    var table _t = table.new(position.bottom_left, 1, 1)
    table.cell(
         table_id=_t,
         column=0,
         row=0,
         text='',
         text_size=size.normal,
         bgcolor=color.new(color.black, 0))
    size.normal
"#;

#[test]
fn snippet_013_init_param_shadows_size_namespace() {
    // Direct script form of the 013 `export init(int size=20)` shape.
    let src = "t = table.new(position.bottom_left, 1, 1)\n\
               table.cell(table_id=t, column=0, row=0, text='', text_size=size.normal)\n\
               int size = 20\nsize.normal\n";
    // Sanity: plain script resolves the member too.
    let script = parse(src).unwrap();
    let out = eval_bars_full(&script, &bars()).unwrap();
    assert_eq!(out.tables.len(), 3);
    for rec in &out.tables {
        assert_eq!(rec.cells.len(), 1);
        assert_eq!(rec.cells[0].text_size, Value::Int(12));
    }

    // The library form: import and call `init()` with no argument (default 20).
    let dir = std::env::temp_dir().join(format!(
        "pyne-15a-013-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("acme").join("debugconsolelite")).unwrap();
    std::fs::write(
        dir.join("acme").join("debugconsolelite").join("1.pine"),
        DEBUG_CONSOLE_013,
    )
    .unwrap();
    let opts = EvalOptions::with_library_paths(vec![dir.clone()]);
    let caller = "import acme/debugconsolelite/1 as dc\ndc.init()\n";
    let script = parse(caller).unwrap();
    let out_interp = eval_bars_full_with_options(&script, &bars(), &opts)
        .unwrap_or_else(|e| panic!("interp: {e}"));
    let out_ir =
        eval_bars_ir_with_options(&script, &bars(), &opts).unwrap_or_else(|e| panic!("ir: {e}"));
    assert_eq!(out_interp.values, vec![Value::Int(12); 3]);
    assert_eq!(out_ir.values, vec![Value::Int(12); 3]);
    for rec in &out_interp.tables {
        assert_eq!(rec.cells[0].text_size, Value::Int(12));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ───────────── 001-style: library body, param named like a ns ────────────

const COLOR_LIB_001: &str = r#"library(title='ColorLite')

export tint(color color, int transp) =>
    color.new(color, transp)
"#;

#[test]
fn snippet_001_library_body_param_shadows_color_namespace() {
    let dir = std::env::temp_dir().join(format!(
        "pyne-15a-001-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("acme").join("colorlite")).unwrap();
    std::fs::write(
        dir.join("acme").join("colorlite").join("1.pine"),
        COLOR_LIB_001,
    )
    .unwrap();
    let opts = EvalOptions::with_library_paths(vec![dir.clone()]);
    // The member call `color.new(...)` inside the library must resolve the
    // builtin even though `color` is the parameter name — and the first
    // argument (the local `color`) must still be the parameter.
    let caller = "import acme/colorlite/1 as cl\ncl.tint(color.red, 50)\n";
    let script = parse(caller).unwrap();
    let out_interp = eval_bars_full_with_options(&script, &bars(), &opts)
        .unwrap_or_else(|e| panic!("interp: {e}"));
    let out_ir =
        eval_bars_ir_with_options(&script, &bars(), &opts).unwrap_or_else(|e| panic!("ir: {e}"));
    for out in [&out_interp.values, &out_ir.values] {
        assert!(
            out.iter().all(|v| matches!(v, Value::Color(_))),
            "expected Color results, got {out:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ───────────── shadowing a namespace inside a library function body ───────

#[test]
fn library_body_local_shadow_resolves_member() {
    // The 013 failure mode found in the corpus: inside a body, a local
    // named like a namespace shadowed the member access.
    let src = "text = 1\ntext.align_left\n";
    let (a, b) = both(src);
    assert_eq!(a, Value::Str(std::rc::Rc::from("align_left".to_string())));
    assert_eq!(b, Value::Str(std::rc::Rc::from("align_left".to_string())));
}
