// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Type specifications (`type_specification`) and type qualifiers.
//!
//! Grammar covered (Pine v6 `type_specification`):
//!
//! ```text
//! type_specification      : type_qualifier? attributed_type_name template_spec_suffix? array_type_suffix?
//! type_qualifier          : CONST | INPUT | SIMPLE | SERIES
//! attributed_type_name    : name (DOT name)*
//! template_spec_suffix    : LESS type_argument_list? (GREATER | RSHIFT-with-credit)
//! array_type_suffix       : LSQB RSQB
//! ```
//!
//! `>>` in nested position lexes as a single RSHIFT token: our template parser
//! implements the grammar's `rshift_closed_type_args` via a *credit* counter —
//! consuming RSHIFT spends one angle and credits the enclosing level one, so
//! `array<array<array<int>>>` closes three levels with `RSHIFT GREATER`.
//!
//! `array<>` (empty argument list) is accepted: `Specialize.args = None`.
//! `f<T>(args)` (call-site template) is also accepted and wraps the callee in
//! `Specialize`, mirroring the grammar's `primary expression template_spec_suffix`.

use super::expr::is_name_like;
use super::*;
use crate::ast::*;

pub(super) fn qualifier_of(kind: TokenKind) -> Option<TypeQual> {
    match kind {
        TokenKind::CONST => Some(TypeQual::Const),
        TokenKind::INPUT => Some(TypeQual::Input),
        TokenKind::SIMPLE => Some(TypeQual::Simple),
        TokenKind::SERIES => Some(TypeQual::Series),
        _ => None,
    }
}

pub(super) fn take_qualifier(c: &mut Cursor) -> Option<TypeQual> {
    let q = qualifier_of(c.peek().kind)?;
    c.bump();
    Some(q)
}

pub(super) fn qualify(q: Option<TypeQual>, ty: Expr) -> Expr {
    match q {
        Some(qualifier) => {
            let span = ty.span();
            Expr::Qualify(Qualify {
                qualifier,
                value: Box::new(ty),
                span,
            })
        }
        None => ty,
    }
}

/// Parse the dotted name part of a type (`int`, `math.avg`, …). No template or
/// suffix handling; callers apply `parse_template_suffix` / the `[]` suffix.
pub(super) fn parse_dotted_name(c: &mut Cursor) -> Result<Expr, ParseError> {
    let t = c.peek().clone();
    if !is_name_like(t.kind) {
        return Err(c.err(format!("expected a type name, found {}", c.describe())));
    }
    c.bump();
    let mut expr = Expr::Name(Name {
        id: t.text,
        ctx: ExprCtx::Load,
        span: t.span,
    });
    while c.at(TokenKind::DOT) {
        if !c.peek_at(1).is_some_and(|n| is_name_like(n.kind)) {
            break;
        }
        c.bump(); // the dot
        let a = c.bump();
        let span = spanned(expr.span(), a.span);
        expr = Expr::Attribute(Attribute {
            value: Box::new(expr),
            attr: a.text,
            ctx: ExprCtx::Load,
            span,
        });
    }
    Ok(expr)
}

fn at_close_angle(c: &Cursor, credit: u32) -> bool {
    credit > 0 || c.at(TokenKind::GREATER) || c.at(TokenKind::RSHIFT)
}

/// Consume one closing angle bracket, splitting RSHIFT when needed.
pub(super) fn expect_angle(c: &mut Cursor, credit: &mut u32, what: &str) -> Result<(), ParseError> {
    if *credit > 0 {
        *credit -= 1;
        return Ok(());
    }
    if c.eat(TokenKind::GREATER).is_some() {
        return Ok(());
    }
    if c.at(TokenKind::RSHIFT) {
        c.bump(); // `>>` closes both this level and is credited to the enclosing one
        *credit += 1;
        return Ok(());
    }
    Err(c.err(format!(
        "expected '>' to close {what}, found {}",
        c.describe()
    )))
}

/// Parse the contents of `<...>` — a comma-separated type list, possibly empty.
/// The caller has already consumed `<`; this consumes the closing `>`.
fn parse_template_args(c: &mut Cursor, credit: &mut u32) -> Result<Option<Expr>, ParseError> {
    let start = c.peek().span;
    if at_close_angle(c, *credit) {
        expect_angle(c, credit, "template arguments")?;
        return Ok(None);
    }
    let mut args = Vec::new();
    loop {
        // A template argument is a full `type_specification`, qualifiers
        // included: `array<series float>`, `map<string, const int>`.
        let qualifier = take_qualifier(c);
        let ty = parse_type_spec(c, credit)?;
        args.push(qualify(qualifier, ty));
        if c.eat(TokenKind::COMMA).is_some() {
            continue;
        }
        break;
    }
    let end = c.prev_end();
    expect_angle(c, credit, "template arguments")?;
    let args = match args.len() {
        1 => args.pop().unwrap(),
        _ => Expr::Tuple(Tuple {
            elts: args,
            ctx: ExprCtx::Load,
            span: spanned(start, end),
        }),
    };
    Ok(Some(args))
}

/// Apply an optional `<...>` suffix, then at most one `[]` suffix.
pub(super) fn parse_template_and_suffix(
    c: &mut Cursor,
    base: Expr,
    credit: &mut u32,
) -> Result<Expr, ParseError> {
    let mut expr = base;
    if c.at(TokenKind::LESS) {
        let start = expr.span();
        c.bump(); // `<`
        let args = parse_template_args(c, credit)?;
        let span = spanned(start, c.prev_end());
        expr = Expr::Specialize(Specialize {
            value: Box::new(expr),
            args: args.map(Box::new),
            span,
        });
    }
    if c.at(TokenKind::LSQB) && c.peek_at(1).map(|t| t.kind) == Some(TokenKind::RSQB) {
        let start = expr.span();
        c.bump();
        c.bump();
        let span = spanned(start, c.prev_end());
        expr = Expr::Subscript(Subscript {
            value: Box::new(expr),
            slice: None,
            ctx: None,
            span,
        });
    }
    Ok(expr)
}

/// Full type specification excluding the leading qualifier handling:
/// `dotted template? []?`
pub(super) fn parse_type_spec(c: &mut Cursor, credit: &mut u32) -> Result<Expr, ParseError> {
    let base = parse_dotted_name(c)?;
    parse_template_and_suffix(c, base, credit)
}

/// Call-site template: `callee<T...>(...)`. Returns `Some(specialized)` when a
/// balanced `<...>` directly precedes `(`, else `None` and the caller treats
/// `<` as a comparison operator.
pub(super) fn try_call_template(c: &mut Cursor, callee: Expr) -> Result<Option<Expr>, ParseError> {
    if !c.at(TokenKind::LESS) {
        return Ok(None);
    }
    if !scan_balanced_angles(c) {
        return Ok(None);
    }
    let start = callee.span();
    c.bump(); // `<`
    let mut credit = 0u32;
    let args = parse_template_args(c, &mut credit)?;
    let span = spanned(start, c.prev_end());
    Ok(Some(Expr::Specialize(Specialize {
        value: Box::new(callee),
        args: args.map(Box::new),
        span,
    })))
}

/// Scan from `<` for the matching `>` followed by `(` (the template-call shape).
/// Rejects anything containing a paren, newline or mismatched angle brackets.
fn scan_balanced_angles(c: &Cursor) -> bool {
    let toks = &c.toks;
    let mut depth: i32 = 1; // the opening '<' at c.pos
    let mut i = c.pos + 1;
    while i < toks.len() {
        match toks[i].kind {
            TokenKind::LESS => depth += 1,
            TokenKind::GREATER => depth -= 1,
            TokenKind::RSHIFT => depth -= 2,
            // Only tokens that can appear in a type-argument list. Anything
            // else (boolean/arithmetic operators, literals, parentheses, …)
            // means the `<` is a comparison: `a < b and a > (c)` must not be
            // mistaken for a call-site template just because the `>` is
            // followed by `(`.
            TokenKind::NAME
            | TokenKind::DOT
            | TokenKind::COMMA
            | TokenKind::LSQB
            | TokenKind::RSQB
            | TokenKind::CONST
            | TokenKind::INPUT
            | TokenKind::SIMPLE
            | TokenKind::SERIES => {}
            _ => return false,
        }
        if depth == 0 {
            return toks
                .get(i + 1)
                .map(|t| t.kind == TokenKind::LPAR)
                .unwrap_or(false);
        }
        if depth < 0 {
            return false;
        }
        i += 1;
        if depth > 64 {
            return false;
        }
    }
    false
}
