// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `dump` — byte-for-byte port of `pynescript.ast.helper.dump` with
//! `annotate_fields=True, include_attributes=False, indent=None`.
//!
//! Rules mirrored from the Python implementation:
//!   * every field prints as `name=value`, in field order;
//!   * lists print as `[a, b]` (empty = `[]`), elements joined by `, `;
//!   * scalars use Python `repr`: `True`/`False`/`None`, ints as-is, floats
//!     via CPython's shortest-roundtrip formatting (e.g. `2.0`, `1e+16`),
//!     strings single-quoted (double-quoted iff the value contains a single
//!     quote but no double quote), control chars escaped as `\n`, `\t`, `\xHH`…
//!   * nodes print as `ClassName(f=v, ...)`.

use super::*;

/// Public entry: dump a parsed script, byte-identical to Python's
/// `dump(tree, annotate_fields=True, include_attributes=False, indent=None)`.
pub fn dump(script: &Script) -> String {
    let mut out = String::new();
    write_script(script, &mut out);
    out
}

pub(crate) fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 8);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// CPython `repr(float)`: shortest string that round-trips, fixed notation
/// for 1e-4 <= |x| < 1e16, scientific otherwise with a signed, ≥2-digit exponent.
pub(crate) fn py_repr_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "-inf".into() } else { "inf".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let sign = if f < 0.0 { "-" } else { "" };
    let abs = f.abs();
    let sci = format!("{abs:e}"); // e.g. "1.5e-3", "1e16"
    let (mant, exp_s) = sci.split_once('e').expect("{:e} always contains e");
    let exp10: i32 = exp_s.parse().expect("exponent is an integer");
    // digits of the mantissa without the dot; exp10 is the exponent of the leading digit.
    let dot = mant.find('.');
    let int_part = dot.map(|i| &mant[..i]).unwrap_or(mant);
    let frac_part = dot.map(|i| &mant[i + 1..]).unwrap_or("");
    let digits: String = format!("{int_part}{frac_part}");
    let digits = digits.trim_end_matches('0').to_string();
    let digits = if digits.is_empty() {
        "0".to_string()
    } else {
        digits
    };
    let k = digits.len() as i32;

    let body = if (-4..16).contains(&exp10) {
        // fixed notation
        if exp10 >= k - 1 {
            // all digits are integer digits; pad with zeros
            let mut s = digits.clone();
            for _ in 0..(exp10 - k + 1) {
                s.push('0');
            }
            format!("{s}.0")
        } else if exp10 >= 0 {
            let split = (exp10 + 1) as usize;
            format!("{}.{}", &digits[..split], &digits[split..])
        } else {
            // 0.00ddd
            let zeros = (-exp10 - 1) as usize;
            format!("0.{}{}", "0".repeat(zeros), digits)
        }
    } else {
        // scientific notation, exponent signed with min 2 digits
        let frac = if k > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        let esign = if exp10 < 0 { '-' } else { '+' };
        format!("{}{}e{}{:02}", &digits[..1], frac, esign, exp10.abs())
    };
    format!("{sign}{body}")
}

fn py_repr_const(v: &ConstantValue) -> String {
    match v {
        ConstantValue::Int(i) => i.to_string(),
        ConstantValue::Float(f) => py_repr_float(*f),
        ConstantValue::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        ConstantValue::Str(s) => py_repr_str(s),
    }
}

fn opt_str(v: &Option<String>) -> String {
    match v {
        Some(s) => py_repr_str(s),
        None => "None".to_string(),
    }
}

fn opt_i64(v: &Option<i64>) -> String {
    match v {
        Some(i) => i.to_string(),
        None => "None".to_string(),
    }
}

fn join_list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

fn node(name: &str, fields: Vec<String>) -> String {
    format!("{name}({})", fields.join(", "))
}

fn ctx(ctx: &ExprCtx) -> String {
    match ctx {
        ExprCtx::Load => "Load()".to_string(),
        ExprCtx::Store => "Store()".to_string(),
    }
}

fn binop(op: &BinOp) -> &'static str {
    match op {
        BinOp::Add => "Add()",
        BinOp::Sub => "Sub()",
        BinOp::Mult => "Mult()",
        BinOp::Div => "Div()",
        BinOp::Mod => "Mod()",
        BinOp::BitAnd => "BitAnd()",
        BinOp::BitOr => "BitOr()",
        BinOp::BitXor => "BitXor()",
        BinOp::LShift => "LShift()",
        BinOp::RShift => "RShift()",
    }
}

fn boolop(op: &BoolOp) -> &'static str {
    match op {
        BoolOp::And => "And()",
        BoolOp::Or => "Or()",
    }
}

fn unaryop(op: &UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "Not()",
        UnaryOp::UAdd => "UAdd()",
        UnaryOp::USub => "USub()",
        UnaryOp::Invert => "Invert()",
    }
}

fn cmpop(op: &CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "Eq()",
        CmpOp::NotEq => "NotEq()",
        CmpOp::Lt => "Lt()",
        CmpOp::LtE => "LtE()",
        CmpOp::Gt => "Gt()",
        CmpOp::GtE => "GtE()",
    }
}

fn decl_mode(m: &DeclMode) -> &'static str {
    match m {
        DeclMode::Var => "Var()",
        DeclMode::VarIp => "VarIp()",
    }
}

fn opt_decl_mode(m: &Option<DeclMode>) -> String {
    m.map(|m| decl_mode(&m).to_string())
        .unwrap_or_else(|| "None".to_string())
}

fn expr_str(e: &Expr) -> String {
    match e {
        Expr::Name(n) => node(
            "Name",
            vec![
                format!("id={}", py_repr_str(&n.id)),
                format!("ctx={}", ctx(&n.ctx)),
            ],
        ),
        Expr::Attribute(a) => node(
            "Attribute",
            vec![
                format!("value={}", expr_str(&a.value)),
                format!("attr={}", py_repr_str(&a.attr)),
                format!("ctx={}", ctx(&a.ctx)),
            ],
        ),
        Expr::Subscript(s) => node(
            "Subscript",
            vec![
                format!("value={}", expr_str(&s.value)),
                format!(
                    "slice={}",
                    s.slice
                        .as_ref()
                        .map(|s| expr_str(s))
                        .unwrap_or_else(|| "None".to_string())
                ),
                format!(
                    "ctx={}",
                    s.ctx.map(|c| ctx(&c)).unwrap_or_else(|| "None".to_string())
                ),
            ],
        ),
        Expr::Specialize(sp) => node(
            "Specialize",
            vec![
                format!("value={}", expr_str(&sp.value)),
                format!(
                    "args={}",
                    sp.args
                        .as_ref()
                        .map(|a| expr_str(a))
                        .unwrap_or_else(|| "None".to_string())
                ),
            ],
        ),
        Expr::Param(p) => node(
            "Param",
            vec![format!("name={}", p.name), format!("slot={}", p.slot)],
        ),
        Expr::Call(c) => node(
            "Call",
            vec![
                format!("func={}", expr_str(&c.func)),
                format!(
                    "args={}",
                    join_list(&c.args.iter().map(arg_str).collect::<Vec<_>>())
                ),
            ],
        ),
        Expr::Constant(c) => node(
            "Constant",
            vec![
                format!("value={}", py_repr_const(&c.value)),
                format!("kind={}", opt_str(&c.kind)),
            ],
        ),
        Expr::Tuple(t) => node(
            "Tuple",
            vec![
                format!(
                    "elts={}",
                    join_list(&t.elts.iter().map(expr_str).collect::<Vec<_>>())
                ),
                format!("ctx={}", ctx(&t.ctx)),
            ],
        ),
        Expr::BinOp(b) => node(
            "BinOp",
            vec![
                format!("left={}", expr_str(&b.left)),
                format!("op={}", binop(&b.op)),
                format!("right={}", expr_str(&b.right)),
            ],
        ),
        Expr::BoolOp(b) => node(
            "BoolOp",
            vec![
                format!("op={}", boolop(&b.op)),
                format!(
                    "values={}",
                    join_list(&b.values.iter().map(expr_str).collect::<Vec<_>>())
                ),
            ],
        ),
        Expr::UnaryOp(u) => node(
            "UnaryOp",
            vec![
                format!("op={}", unaryop(&u.op)),
                format!("operand={}", expr_str(&u.operand)),
            ],
        ),
        Expr::Compare(c) => node(
            "Compare",
            vec![
                format!("left={}", expr_str(&c.left)),
                format!(
                    "ops={}",
                    join_list(
                        &c.ops
                            .iter()
                            .map(|o| cmpop(o).to_string())
                            .collect::<Vec<_>>()
                    )
                ),
                format!(
                    "comparators={}",
                    join_list(&c.comparators.iter().map(expr_str).collect::<Vec<_>>())
                ),
            ],
        ),
        Expr::Conditional(c) => node(
            "Conditional",
            vec![
                format!("test={}", expr_str(&c.test)),
                format!("body={}", expr_str(&c.body)),
                format!("orelse={}", expr_str(&c.orelse)),
            ],
        ),
        Expr::If(i) => if_str(i),
        Expr::ForTo(f) => node(
            "ForTo",
            vec![
                format!("target={}", expr_str(&f.target)),
                format!("start={}", expr_str(&f.start)),
                format!("end={}", expr_str(&f.end)),
                format!(
                    "body={}",
                    join_list(&f.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
                format!("step={}", opt_expr(&f.step)),
            ],
        ),
        Expr::ForIn(f) => node(
            "ForIn",
            vec![
                format!("target={}", expr_str(&f.target)),
                format!("iter={}", expr_str(&f.iter)),
                format!(
                    "body={}",
                    join_list(&f.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
            ],
        ),
        Expr::While(w) => node(
            "While",
            vec![
                format!("test={}", expr_str(&w.test)),
                format!(
                    "body={}",
                    join_list(&w.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
            ],
        ),
        Expr::Switch(s) => node(
            "Switch",
            vec![
                format!(
                    "cases={}",
                    join_list(&s.cases.iter().map(case_str).collect::<Vec<_>>())
                ),
                format!("subject={}", opt_expr(&s.subject)),
            ],
        ),
        Expr::Qualify(q) => node(
            "Qualify",
            vec![
                format!("qualifier={}", type_qual(&q.qualifier)),
                format!("value={}", expr_str(&q.value)),
            ],
        ),
        Expr::Once(o) => node(
            "Once",
            vec![
                format!("test={}", opt_expr(&o.test)),
                format!(
                    "body={}",
                    join_list(&o.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
            ],
        ),
    }
}

fn case_str(c: &Case) -> String {
    node(
        "Case",
        vec![
            format!(
                "body={}",
                join_list(&c.body.iter().map(stmt_str).collect::<Vec<_>>())
            ),
            format!("pattern={}", opt_expr(&c.pattern)),
        ],
    )
}

fn arg_str(a: &Arg) -> String {
    node(
        "Arg",
        vec![
            format!("value={}", expr_str(&a.value)),
            format!("name={}", opt_str(&a.name)),
        ],
    )
}

fn if_str(i: &If) -> String {
    node(
        "If",
        vec![
            format!("test={}", expr_str(&i.test)),
            format!(
                "body={}",
                join_list(&i.body.iter().map(stmt_str).collect::<Vec<_>>())
            ),
            format!(
                "orelse={}",
                join_list(&i.orelse.iter().map(stmt_str).collect::<Vec<_>>())
            ),
        ],
    )
}

fn opt_expr(v: &Option<Expr>) -> String {
    v.as_ref()
        .map(expr_str)
        .unwrap_or_else(|| "None".to_string())
}

fn param_str(p: &Param) -> String {
    node(
        "Param",
        vec![
            format!("name={}", py_repr_str(&p.name)),
            format!("default={}", opt_expr(&p.default)),
            format!("type={}", opt_expr(&p.r#type)),
        ],
    )
}

fn type_qual(q: &TypeQual) -> &'static str {
    match q {
        TypeQual::Const => "Const()",
        TypeQual::Input => "Input()",
        TypeQual::Simple => "Simple()",
        TypeQual::Series => "Series()",
    }
}

fn stmt_str(s: &Stmt) -> String {
    match s {
        Stmt::Expr(e) => node("Expr", vec![format!("value={}", expr_str(&e.value))]),
        Stmt::Break(_) => "Break()".to_string(),
        Stmt::Continue(_) => "Continue()".to_string(),
        Stmt::Import(i) => node(
            "Import",
            vec![
                format!("namespace={}", py_repr_str(&i.namespace)),
                format!("name={}", py_repr_str(&i.name)),
                format!("version={}", py_repr_const(&i.version)),
                format!("alias={}", opt_str(&i.alias)),
            ],
        ),
        Stmt::TypeDef(td) => node(
            "TypeDef",
            vec![
                format!("name={}", py_repr_str(&td.name)),
                format!(
                    "body={}",
                    join_list(&td.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
                format!("export={}", td.export),
                format!(
                    "annotations={}",
                    join_list(
                        &td.annotations
                            .iter()
                            .map(|s| py_repr_str(s))
                            .collect::<Vec<_>>()
                    )
                ),
            ],
        ),
        Stmt::EnumDef(ed) => node(
            "EnumDef",
            vec![
                format!("name={}", py_repr_str(&ed.name)),
                format!(
                    "body={}",
                    join_list(&ed.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
                format!("export={}", ed.export),
                format!(
                    "annotations={}",
                    join_list(
                        &ed.annotations
                            .iter()
                            .map(|s| py_repr_str(s))
                            .collect::<Vec<_>>()
                    )
                ),
            ],
        ),
        Stmt::FunctionDef(f) => node(
            "FunctionDef",
            vec![
                format!("name={}", py_repr_str(&f.name)),
                format!(
                    "args={}",
                    join_list(&f.args.iter().map(param_str).collect::<Vec<_>>())
                ),
                format!(
                    "body={}",
                    join_list(&f.body.iter().map(stmt_str).collect::<Vec<_>>())
                ),
                format!("returns={}", opt_expr(&f.returns)),
                format!("method={}", f.method),
                format!("export={}", f.export),
                format!(
                    "annotations={}",
                    join_list(
                        &f.annotations
                            .iter()
                            .map(|s| py_repr_str(s))
                            .collect::<Vec<_>>()
                    )
                ),
            ],
        ),
        Stmt::Assign(a) => node(
            "Assign",
            vec![
                format!("target={}", expr_str(&a.target)),
                format!("value={}", opt_expr(&a.value)),
                format!("type={}", opt_expr(&a.r#type)),
                format!("mode={}", opt_decl_mode(&a.mode)),
                format!("export={}", opt_i64(&a.export)),
                format!(
                    "annotations={}",
                    join_list(
                        &a.annotations
                            .iter()
                            .map(|s| py_repr_str(s))
                            .collect::<Vec<_>>()
                    )
                ),
            ],
        ),
        Stmt::ReAssign(r) => node(
            "ReAssign",
            vec![
                format!("target={}", expr_str(&r.target)),
                format!("value={}", expr_str(&r.value)),
            ],
        ),
        Stmt::AugAssign(a) => node(
            "AugAssign",
            vec![
                format!("target={}", expr_str(&a.target)),
                format!("op={}", binop(&a.op)),
                format!("value={}", expr_str(&a.value)),
            ],
        ),
    }
}

fn write_script(s: &Script, out: &mut String) {
    let body = join_list(&s.body.iter().map(stmt_str).collect::<Vec<_>>());
    let annotations = join_list(
        &s.annotations
            .iter()
            .map(|a| py_repr_str(a))
            .collect::<Vec<_>>(),
    );
    out.push_str(&format!("Script(body={body}, annotations={annotations})"))
}
