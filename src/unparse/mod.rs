// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `pyne::unparse` — AST → Pine source text.
//!
//! Slice 3b: full structural coverage — `if`/`else if`/`else`, `for … to|in …`,
//! `while`, `switch`, `once`, nested blocks, expression statements, all
//! declarations (assignments, function/method/type/enum/import/export),
//! literals and expressions, and annotation emission at every position the AST
//! stores them. The output is one statement per line, 4-space indents, no
//! semicolons.
//!
//! The printer is precedence-correct but not byte-minimal: parentheses are
//! emitted only when a child binds too loosely for its slot. Verification
//! oracle: `dump(parse(unparse(parse(src)))) == dump(parse(src))`.

use crate::ast::*;

#[derive(Debug)]
pub struct UnparseError {
    pub message: String,
}

impl std::fmt::Display for UnparseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot unparse: {}", self.message)
    }
}
impl std::error::Error for UnparseError {}

fn err<T>(msg: impl Into<String>) -> Result<T, UnparseError> {
    Err(UnparseError {
        message: msg.into(),
    })
}

const P_COND: u8 = 1;
const P_OR: u8 = 2;
const P_AND: u8 = 3;
const P_BITOR: u8 = 4;
const P_BITXOR: u8 = 5;
const P_BITAND: u8 = 6;
const P_CMP: u8 = 7;
const P_SHIFT: u8 = 9;
const P_ADD: u8 = 10;
const P_MUL: u8 = 11;
const P_UNARY: u8 = 12;
const P_ATOM: u8 = 14;

fn prec_of(e: &Expr) -> u8 {
    match e {
        Expr::Conditional(_) => P_COND,
        Expr::BoolOp(b) => match b.op {
            BoolOp::Or => P_OR,
            BoolOp::And => P_AND,
        },
        Expr::BinOp(b) => bin_prec(&b.op),
        Expr::Compare(_) => P_CMP,
        Expr::UnaryOp(_) => P_UNARY,
        _ => P_ATOM,
    }
}

fn bin_prec(op: &BinOp) -> u8 {
    match op {
        BinOp::BitOr => P_BITOR,
        BinOp::BitXor => P_BITXOR,
        BinOp::BitAnd => P_BITAND,
        BinOp::Add | BinOp::Sub => P_ADD,
        BinOp::Mult | BinOp::Div | BinOp::Mod => P_MUL,
        BinOp::LShift | BinOp::RShift => P_SHIFT,
    }
}

fn bin_text(op: &BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mult => "*",
        BinOp::Div => "/",
        BinOp::Mod => "%",
        BinOp::LShift => "<<",
        BinOp::RShift => ">>",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
    }
}

fn un_text(op: &UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "not ",
        UnaryOp::UAdd => "+",
        UnaryOp::USub => "-",
        UnaryOp::Invert => "~",
    }
}

fn cmp_text(op: &CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "==",
        CmpOp::NotEq => "!=",
        CmpOp::Lt => "<",
        CmpOp::LtE => "<=",
        CmpOp::Gt => ">",
        CmpOp::GtE => ">=",
    }
}

fn qual_text(q: &TypeQual) -> &'static str {
    match q {
        TypeQual::Const => "const",
        TypeQual::Input => "input",
        TypeQual::Simple => "simple",
        TypeQual::Series => "series",
    }
}

fn pine_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn pine_number(v: &ConstantValue) -> String {
    match v {
        ConstantValue::Int(i) => i.to_string(),
        ConstantValue::Float(f) => crate::ast::py_repr_float(*f),
        ConstantValue::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        ConstantValue::Str(s) => pine_string(s),
    }
}

fn render_expr(e: &Expr, min_prec: u8, indent: usize) -> Result<String, UnparseError> {
    if prec_of(e) < min_prec {
        Ok(format!("({})", render(e, 0, indent)?))
    } else {
        render(e, 0, indent)
    }
}

fn child(e: &Expr, parent_prec: u8, right: bool, indent: usize) -> Result<String, UnparseError> {
    let need = if right { parent_prec + 1 } else { parent_prec };
    render_expr(e, need, indent)
}

fn render(e: &Expr, _min_prec: u8, indent: usize) -> Result<String, UnparseError> {
    match e {
        Expr::Constant(c) => {
            if c.kind.as_deref() == Some("#") {
                if let ConstantValue::Str(s) = &c.value {
                    return Ok(s.clone());
                }
                return err("color constant is not a string");
            }
            Ok(pine_number(&c.value))
        }
        Expr::Name(n) => Ok(n.id.clone()),
        Expr::Attribute(a) => Ok(format!(
            "{}.{}",
            render_expr(&a.value, P_ATOM, indent)?,
            a.attr
        )),
        Expr::Subscript(s) => {
            let slice = match &s.slice {
                Some(s) => render(s, 0, indent)?,
                None => String::new(),
            };
            Ok(format!(
                "{}[{}]",
                render_expr(&s.value, P_ATOM, indent)?,
                slice
            ))
        }
        Expr::Call(call) => {
            let func = render_expr(&call.func, P_ATOM, indent)?;
            let args = call
                .args
                .iter()
                .map(|a| render_arg(a, indent))
                .collect::<Result<Vec<_>, _>>()?
                .join(", ");
            Ok(format!("{func}({args})"))
        }
        Expr::Tuple(t) => Ok(format!(
            "[{}]",
            t.elts
                .iter()
                .map(|e| render(e, 0, indent))
                .collect::<Result<Vec<_>, _>>()?
                .join(", ")
        )),
        Expr::BinOp(b) => {
            let p = bin_prec(&b.op);
            Ok(format!(
                "{} {} {}",
                child(&b.left, p, false, indent)?,
                bin_text(&b.op),
                child(&b.right, p, true, indent)?
            ))
        }
        Expr::BoolOp(b) => {
            let (op, p) = match b.op {
                BoolOp::And => ("and", P_AND),
                BoolOp::Or => ("or", P_OR),
            };
            Ok(b.values
                .iter()
                .map(|v| render_expr(v, p, indent))
                .collect::<Result<Vec<_>, _>>()?
                .join(&format!(" {op} ")))
        }
        Expr::UnaryOp(u) => {
            let operand = render(&u.operand, 0, indent)?;
            let operand = if prec_of(&u.operand) < P_UNARY {
                format!("({operand})")
            } else {
                operand
            };
            Ok(format!("{}{}", un_text(&u.op), operand))
        }
        Expr::Compare(c) => {
            let mut out = render_expr(&c.left, P_CMP, indent)?;
            for (op, cmp) in c.ops.iter().zip(&c.comparators) {
                out.push(' ');
                out.push_str(cmp_text(op));
                out.push(' ');
                out.push_str(&render_expr(cmp, P_CMP, indent)?);
            }
            Ok(out)
        }
        Expr::Conditional(c) => {
            let test = render_expr(&c.test, P_COND, indent)?;
            let body = render_expr(&c.body, P_COND, indent)?;
            let orelse = render_expr(&c.orelse, P_COND, indent)?;
            Ok(format!("{test} ? {body} : {orelse}"))
        }
        Expr::If(i) => render_if_expr(i, indent),
        // Block statements in expression position: `for`/`while`/`once` have no
        // expression role in Pine, so reaching here means the AST came from
        // somewhere unexpected — say so instead of printing a headless block.
        Expr::ForTo(_) => err("for-to cannot be used in expression position"),
        Expr::ForIn(_) => err("for-in cannot be used in expression position"),
        Expr::While(_) => err("while cannot be used in expression position"),
        Expr::Once(_) => err("once cannot be used in expression position"),
        Expr::Switch(s) => render_switch_expr(s, indent),
        Expr::Qualify(q) => Ok(format!(
            "{} {}",
            qual_text(&q.qualifier),
            render(&q.value, P_ATOM, indent)?
        )),
        Expr::Param(p) => Ok(format!("param({:?}, {})", p.name, p.slot)),
        Expr::Specialize(sp) => {
            let base = render_expr(&sp.value, P_ATOM, indent)?;
            let args = match &sp.args {
                None => String::new(),
                Some(a) => match a.as_ref() {
                    Expr::Tuple(t) => t
                        .elts
                        .iter()
                        .map(|e| render(e, 0, indent))
                        .collect::<Result<Vec<_>, _>>()?
                        .join(", "),
                    _ => render(a, 0, indent)?,
                },
            };
            Ok(format!("{base}<{args}>"))
        }
    }
}

fn render_arg(a: &Arg, indent: usize) -> Result<String, UnparseError> {
    match &a.name {
        Some(n) => Ok(format!("{}={}", n, render_expr(&a.value, 0, indent)?)),
        None => render_expr(&a.value, 0, indent),
    }
}

fn render_target(t: &Expr, indent: usize) -> Result<String, UnparseError> {
    match t {
        Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_) => render_expr(t, P_ATOM, indent),
        Expr::Tuple(t) => {
            let elts = t
                .elts
                .iter()
                .map(|e| match e {
                    Expr::Name(_) => render_expr(e, P_ATOM, indent),
                    _ => err("tuple targets must be plain names"),
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("[{}]", elts.join(", ")))
        }
        _ => err("unsupported assignment target"),
    }
}

/// If used as an expression: multi-line text embedded in the surrounding statement.
/// Lines after the first carry their own indent; callers re-indent as needed.
fn render_if_expr(i: &If, indent: usize) -> Result<String, UnparseError> {
    let mut s = format!("if {}\n", render_expr(&i.test, 0, indent)?);
    for stmt in &i.body {
        render_stmt(stmt, indent + 1, &mut s)?;
    }
    render_orelse(&i.orelse, indent, &mut s)?;
    // strip trailing newline; the caller adds its own
    while s.ends_with('\n') {
        s.pop();
    }
    Ok(s)
}

fn render_orelse(orelse: &[Stmt], indent: usize, out: &mut String) -> Result<(), UnparseError> {
    if let [Stmt::Expr(ExprStmt {
        value: Expr::If(elif_),
        ..
    })] = orelse
    {
        push_line(
            out,
            indent,
            &format!("else if {}", render_expr(&elif_.test, 0, indent)?),
        );
        render_block(&elif_.body, indent + 1, out)?;
        return render_orelse(&elif_.orelse, indent, out);
    }
    if !orelse.is_empty() {
        push_line(out, indent, "else");
        render_block(orelse, indent + 1, out)?;
    }
    Ok(())
}

// --------------------------------------------------------- block rendering

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}
fn push_line(out: &mut String, indent: usize, line: &str) {
    out.push_str(&pad(indent));
    out.push_str(line);
    out.push('\n');
}

/// Render a statement inline (no leading indent, no trailing newline).
fn render_inline(stmt: &Stmt, indent: usize) -> Result<String, UnparseError> {
    match stmt {
        Stmt::Expr(e) => render(&e.value, 0, indent),
        Stmt::Assign(a) => {
            let mut s = assign_prefix(a, indent)?;
            if let Some(v) = &a.value {
                s.push_str(" = ");
                s.push_str(&render(v, 0, indent)?);
            }
            Ok(s)
        }
        Stmt::ReAssign(r) => Ok(format!(
            "{} := {}",
            render_target(&r.target, indent)?,
            render(&r.value, 0, indent)?
        )),
        Stmt::AugAssign(a) => Ok(format!(
            "{} {}= {}",
            render_target(&a.target, indent)?,
            bin_text(&a.op),
            render(&a.value, 0, indent)?
        )),
        Stmt::Break(_) => Ok("break".to_string()),
        Stmt::Continue(_) => Ok("continue".to_string()),
        other => Err(UnparseError {
            message: format!("{} is not a simple statement", kind_name(other)),
        }),
    }
}

fn assign_prefix(a: &Assign, indent: usize) -> Result<String, UnparseError> {
    let mut s = String::new();
    if a.export.is_some() {
        s.push_str("export ");
    }
    if let Some(m) = &a.mode {
        s.push_str(match m {
            DeclMode::Var => "var ",
            DeclMode::VarIp => "varip ",
        });
    }
    if let Some(ty) = &a.r#type {
        s.push_str(&render_expr(ty, P_ATOM, indent)?);
        s.push(' ');
    }
    s.push_str(&render_target(&a.target, indent)?);
    Ok(s)
}

fn is_simple_stmt(s: &Stmt) -> bool {
    match s {
        Stmt::Expr(e) => !matches!(
            e.value,
            Expr::If(_)
                | Expr::ForTo(_)
                | Expr::ForIn(_)
                | Expr::While(_)
                | Expr::Switch(_)
                | Expr::Once(_)
        ),
        Stmt::Assign(_)
        | Stmt::ReAssign(_)
        | Stmt::AugAssign(_)
        | Stmt::Break(_)
        | Stmt::Continue(_) => true,
        _ => false,
    }
}

fn kind_name(s: &Stmt) -> &'static str {
    match s {
        Stmt::Expr(_) => "expression statement",
        Stmt::Assign(_) => "assignment",
        Stmt::ReAssign(_) => "reassignment",
        Stmt::AugAssign(_) => "augmented assignment",
        Stmt::Break(_) => "break",
        Stmt::Continue(_) => "continue",
        Stmt::Import(_) => "import",
        Stmt::FunctionDef(_) => "function declaration",
        Stmt::TypeDef(_) => "type declaration",
        Stmt::EnumDef(_) => "enum declaration",
    }
}

/// Render one statement at `indent` (0 = top level).
fn render_stmt(stmt: &Stmt, indent: usize, out: &mut String) -> Result<(), UnparseError> {
    let ann: &[String] = match stmt {
        Stmt::Assign(a) => &a.annotations,
        Stmt::FunctionDef(f) => &f.annotations,
        Stmt::TypeDef(t) => &t.annotations,
        Stmt::EnumDef(e) => &e.annotations,
        _ => &[][..],
    };
    for a in ann {
        push_line(out, indent, a);
    }
    match stmt {
        Stmt::Expr(e) => render_expr_stmt(e, indent, out)?,
        Stmt::Assign(_)
        | Stmt::ReAssign(_)
        | Stmt::AugAssign(_)
        | Stmt::Break(_)
        | Stmt::Continue(_) => {
            let line = render_inline(stmt, indent)?;
            push_line(out, indent, &line);
        }
        Stmt::Import(i) => {
            let mut line = format!(
                "import {}/{}/{}",
                i.namespace,
                i.name,
                pine_number(&i.version)
            );
            if let Some(a) = &i.alias {
                line.push_str(" as ");
                line.push_str(a);
            }
            push_line(out, indent, &line);
        }
        Stmt::FunctionDef(f) => render_function_def(f, indent, out)?,
        Stmt::TypeDef(t) => {
            let head = if t.export == 1 {
                format!("export type {}", t.name)
            } else {
                format!("type {}", t.name)
            };
            push_line(out, indent, &head);
            render_block(&t.body, indent + 1, out)?;
        }
        Stmt::EnumDef(e) => {
            let head = if e.export == 1 {
                format!("export enum {}", e.name)
            } else {
                format!("enum {}", e.name)
            };
            push_line(out, indent, &head);
            render_block(&e.body, indent + 1, out)?;
        }
    }
    Ok(())
}

fn render_expr_stmt(e: &ExprStmt, indent: usize, out: &mut String) -> Result<(), UnparseError> {
    match &e.value {
        Expr::If(i) => render_if(i, indent, out),
        Expr::ForTo(f) => {
            push_line(out, indent, &for_to_head(f, indent)?);
            render_block(&f.body, indent + 1, out)
        }
        Expr::ForIn(f) => {
            push_line(
                out,
                indent,
                &format!(
                    "for {} in {}",
                    render_target(&f.target, indent)?,
                    render(&f.iter, 0, indent)?
                ),
            );
            render_block(&f.body, indent + 1, out)
        }
        Expr::While(w) => {
            push_line(
                out,
                indent,
                &format!("while {}", render_expr(&w.test, 0, indent)?),
            );
            render_block(&w.body, indent + 1, out)
        }
        Expr::Switch(s) => {
            out.push_str(&pad(indent));
            out.push_str(&render_switch_expr(s, indent)?);
            out.push('\n');
            Ok(())
        }
        Expr::Once(o) => {
            let head = match &o.test {
                Some(t) => format!("once {}", render_expr(t, 0, indent)?),
                None => "once".to_string(),
            };
            push_line(out, indent, &head);
            render_block(&o.body, indent + 1, out)
        }
        other => {
            push_line(out, indent, &render(other, 0, indent)?);
            Ok(())
        }
    }
}

fn for_to_head(f: &ForTo, indent: usize) -> Result<String, UnparseError> {
    let step = match &f.step {
        Some(s) => format!(" by {}", render(s, 0, indent)?),
        None => String::new(),
    };
    Ok(format!(
        "for {} = {} to {}{}",
        render_target(&f.target, indent)?,
        render(&f.start, 0, indent)?,
        render(&f.end, 0, indent)?,
        step
    ))
}

fn render_if(i: &If, indent: usize, out: &mut String) -> Result<(), UnparseError> {
    push_line(
        out,
        indent,
        &format!("if {}", render_expr(&i.test, 0, indent)?),
    );
    render_block(&i.body, indent + 1, out)?;
    render_orelse(&i.orelse, indent, out)
}

fn render_switch_expr(s: &Switch, indent: usize) -> Result<String, UnparseError> {
    let mut out = match &s.subject {
        Some(subj) => format!("switch {}", render(subj, 0, indent)?),
        None => "switch".to_string(),
    };
    for case in &s.cases {
        out.push('\n');
        let mut line = pad(indent + 1);
        match &case.pattern {
            Some(p) => {
                line.push_str(&render(p, 0, indent)?);
                line.push_str(" =>");
            }
            None => line.push_str("=>"),
        }
        if case.body.len() == 1 && is_simple_stmt(&case.body[0]) {
            line.push(' ');
            line.push_str(&render_inline(&case.body[0], indent + 1)?);
            out.push_str(&line);
        } else {
            out.push_str(&line);
            let mut body = String::new();
            render_block(&case.body, indent + 2, &mut body)?;
            out.push('\n');
            out.push_str(body.trim_end_matches('\n'));
        }
    }
    Ok(out)
}

fn render_block(body: &[Stmt], indent: usize, out: &mut String) -> Result<(), UnparseError> {
    for stmt in body {
        render_stmt(stmt, indent, out)?;
    }
    Ok(())
}

fn render_function_def(
    f: &FunctionDef,
    indent: usize,
    out: &mut String,
) -> Result<(), UnparseError> {
    let pad_s = pad(indent);
    let mut head = String::new();
    if f.export == 1 {
        head.push_str("export ");
    }
    if f.method == 1 {
        head.push_str("method ");
    }
    if let Some(r) = &f.returns {
        head.push_str(&render_expr(r, P_ATOM, indent)?);
        head.push(' ');
    }
    head.push_str(&f.name);
    head.push('(');
    let params = f
        .args
        .iter()
        .map(|p| {
            let mut s = String::new();
            if let Some(t) = &p.r#type {
                s.push_str(&render_expr(t, P_ATOM, indent)?);
                s.push(' ');
            }
            s.push_str(&p.name);
            if let Some(d) = &p.default {
                s.push_str(" = ");
                s.push_str(&render_expr(d, 0, indent)?);
            }
            Ok(s)
        })
        .collect::<Result<Vec<_>, UnparseError>>()?
        .join(", ");
    head.push_str(&params);
    head.push_str(") =>");
    if f.body.len() == 1 && is_simple_stmt(&f.body[0]) {
        head.push(' ');
        head.push_str(&render_inline(&f.body[0], indent)?);
        out.push_str(&pad_s);
        out.push_str(&head);
        out.push('\n');
        return Ok(());
    }
    out.push_str(&pad_s);
    out.push_str(&head);
    out.push('\n');
    render_block(&f.body, indent + 1, out)
}

/// Unparse a full script. Errors name the offending construct.
pub fn unparse(script: &Script) -> Result<String, UnparseError> {
    let mut out = String::new();
    for ann in &script.annotations {
        out.push_str(ann);
        out.push('\n');
    }
    for stmt in &script.body {
        render_stmt(stmt, 0, &mut out)?;
    }
    Ok(out)
}
