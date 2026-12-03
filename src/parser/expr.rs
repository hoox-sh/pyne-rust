// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Expression parsing (precedence climbing, mirroring `PinescriptParser.g4`
//! bottom-up precedence: ternary < or < and < bitwise | ^ & < equality <
//! inequality < shift < additive < multiplicative < unary < postfix).

use super::*;
use crate::ast::*;

/// Soft keywords usable as names (ANTLR `name` rule), beyond plain NAMEs.
const SOFT_KEYWORDS: &[TokenKind] = &[
    TokenKind::TYPE,
    TokenKind::METHOD,
    TokenKind::CONST,
    TokenKind::INPUT,
    TokenKind::SIMPLE,
    TokenKind::SERIES,
    TokenKind::ENUM,
    TokenKind::AS,
    TokenKind::BY,
    TokenKind::TO,
    TokenKind::VAR,
    TokenKind::SWITCH,
    TokenKind::ONCE,
];

pub(super) fn is_name_like(kind: TokenKind) -> bool {
    kind == TokenKind::NAME || SOFT_KEYWORDS.contains(&kind)
}

fn name_span_text(c: &mut Cursor) -> (String, Span) {
    let t = c.bump();
    (t.text, t.span)
}

pub(super) fn parse_expression(c: &mut Cursor) -> Result<Expr, ParseError> {
    parse_conditional(c)
}

fn spanned(start: Span, end: Span) -> Span {
    Span {
        start: start.start,
        end: end.end,
        line: start.line,
        column: start.column,
    }
}

fn parse_conditional(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    let test = parse_disjunction(c)?;
    if c.eat(TokenKind::QUESTION).is_some() {
        let body = parse_expression(c)?;
        c.expect(TokenKind::COLON, "':' in conditional expression")?;
        let orelse = parse_expression(c)?;
        let end = c.prev_end();
        return Ok(Expr::Conditional(Conditional {
            test: Box::new(test),
            body: Box::new(body),
            orelse: Box::new(orelse),
            span: spanned(start, end),
        }));
    }
    Ok(test)
}

fn parse_disjunction(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    let first = parse_conjunction(c)?;
    if c.peek().kind != TokenKind::OR {
        return Ok(first);
    }
    let mut values = vec![first];
    while c.eat(TokenKind::OR).is_some() {
        values.push(parse_conjunction(c)?);
    }
    let end = c.prev_end();
    Ok(Expr::BoolOp(BoolOpExpr {
        op: BoolOp::Or,
        values,
        span: spanned(start, end),
    }))
}

fn parse_conjunction(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    let first = parse_bitwise_or(c)?;
    if c.peek().kind != TokenKind::AND {
        return Ok(first);
    }
    let mut values = vec![first];
    while c.eat(TokenKind::AND).is_some() {
        values.push(parse_bitwise_or(c)?);
    }
    let end = c.prev_end();
    Ok(Expr::BoolOp(BoolOpExpr {
        op: BoolOp::And,
        values,
        span: spanned(start, end),
    }))
}

fn binop_loop(
    c: &mut Cursor,
    mut lhs: Expr,
    ops: &[TokenKind],
    parse_rhs: fn(&mut Cursor) -> Result<Expr, ParseError>,
    map: fn(TokenKind) -> BinOp,
) -> Result<Expr, ParseError> {
    while ops.contains(&c.peek().kind) {
        let start = lhs.span();
        let op = map(c.bump().kind);
        let rhs = parse_rhs(c)?;
        let end = rhs.span();
        lhs = Expr::BinOp(BinOpExpr {
            left: Box::new(lhs),
            op,
            right: Box::new(rhs),
            span: spanned(start, end),
        });
    }
    Ok(lhs)
}

fn parse_bitwise_or(c: &mut Cursor) -> Result<Expr, ParseError> {
    let lhs = parse_bitwise_xor(c)?;
    binop_loop(c, lhs, &[TokenKind::PIPE], parse_bitwise_xor, |_| {
        BinOp::BitOr
    })
}

fn parse_bitwise_xor(c: &mut Cursor) -> Result<Expr, ParseError> {
    let lhs = parse_bitwise_and(c)?;
    binop_loop(c, lhs, &[TokenKind::CARET], parse_bitwise_and, |_| {
        BinOp::BitXor
    })
}

fn parse_bitwise_and(c: &mut Cursor) -> Result<Expr, ParseError> {
    let lhs = parse_equality(c)?;
    binop_loop(c, lhs, &[TokenKind::AMP], parse_equality, |_| BinOp::BitAnd)
}

fn cmp_op(kind: TokenKind) -> Option<CmpOp> {
    match kind {
        TokenKind::EQEQUAL => Some(CmpOp::Eq),
        TokenKind::NOTEQUAL => Some(CmpOp::NotEq),
        TokenKind::LESS => Some(CmpOp::Lt),
        TokenKind::LESSEQUAL => Some(CmpOp::LtE),
        TokenKind::GREATER => Some(CmpOp::Gt),
        TokenKind::GREATEREQUAL => Some(CmpOp::GtE),
        _ => None,
    }
}

fn parse_equality(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    let left = parse_inequality(c)?;
    let mut ops = Vec::new();
    let mut comparators = Vec::new();
    while let Some(op) = match c.peek().kind {
        TokenKind::EQEQUAL => Some(CmpOp::Eq),
        TokenKind::NOTEQUAL => Some(CmpOp::NotEq),
        _ => None,
    } {
        c.bump();
        ops.push(op);
        comparators.push(parse_inequality(c)?);
    }
    if ops.is_empty() {
        Ok(left)
    } else {
        let end = comparators.last().map(|e| e.span()).unwrap_or(c.prev_end());
        Ok(Expr::Compare(Compare {
            left: Box::new(left),
            ops,
            comparators,
            span: spanned(start, end),
        }))
    }
}

fn parse_inequality(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    let left = parse_shift(c)?;
    let mut ops = Vec::new();
    let mut comparators = Vec::new();
    while let Some(op) = match c.peek().kind {
        TokenKind::LESS | TokenKind::LESSEQUAL | TokenKind::GREATER | TokenKind::GREATEREQUAL => {
            cmp_op(c.peek().kind)
        }
        _ => None,
    } {
        c.bump();
        ops.push(op);
        comparators.push(parse_shift(c)?);
    }
    if ops.is_empty() {
        Ok(left)
    } else {
        let end = comparators.last().map(|e| e.span()).unwrap_or(c.prev_end());
        Ok(Expr::Compare(Compare {
            left: Box::new(left),
            ops,
            comparators,
            span: spanned(start, end),
        }))
    }
}

fn parse_shift(c: &mut Cursor) -> Result<Expr, ParseError> {
    let mut lhs = parse_additive(c)?;
    while matches!(c.peek().kind, TokenKind::LSHIFT | TokenKind::RSHIFT) {
        let start = lhs.span();
        let op = if c.bump().kind == TokenKind::LSHIFT {
            BinOp::LShift
        } else {
            BinOp::RShift
        };
        let rhs = parse_additive(c)?;
        let end = rhs.span();
        lhs = Expr::BinOp(BinOpExpr {
            left: Box::new(lhs),
            op,
            right: Box::new(rhs),
            span: spanned(start, end),
        });
    }
    Ok(lhs)
}

fn parse_additive(c: &mut Cursor) -> Result<Expr, ParseError> {
    let mut lhs = parse_multiplicative(c)?;
    while matches!(c.peek().kind, TokenKind::PLUS | TokenKind::MINUS) {
        let start = lhs.span();
        let op = if c.bump().kind == TokenKind::PLUS {
            BinOp::Add
        } else {
            BinOp::Sub
        };
        let rhs = parse_multiplicative(c)?;
        let end = rhs.span();
        lhs = Expr::BinOp(BinOpExpr {
            left: Box::new(lhs),
            op,
            right: Box::new(rhs),
            span: spanned(start, end),
        });
    }
    Ok(lhs)
}

fn parse_multiplicative(c: &mut Cursor) -> Result<Expr, ParseError> {
    let mut lhs = parse_unary(c)?;
    while matches!(
        c.peek().kind,
        TokenKind::STAR | TokenKind::SLASH | TokenKind::PERCENT
    ) {
        let start = lhs.span();
        let op = match c.bump().kind {
            TokenKind::STAR => BinOp::Mult,
            TokenKind::SLASH => BinOp::Div,
            _ => BinOp::Mod,
        };
        let rhs = parse_unary(c)?;
        let end = rhs.span();
        lhs = Expr::BinOp(BinOpExpr {
            left: Box::new(lhs),
            op,
            right: Box::new(rhs),
            span: spanned(start, end),
        });
    }
    Ok(lhs)
}

fn parse_unary(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    match c.peek().kind {
        TokenKind::NOT | TokenKind::PLUS | TokenKind::MINUS | TokenKind::TILDE => {
            let kind = c.bump().kind;
            let op = match kind {
                TokenKind::NOT => UnaryOp::Not,
                TokenKind::PLUS => UnaryOp::UAdd,
                TokenKind::MINUS => UnaryOp::USub,
                _ => UnaryOp::Invert,
            };
            let operand = parse_unary(c)?;
            let end = operand.span();
            Ok(Expr::UnaryOp(UnaryOpExpr {
                op,
                operand: Box::new(operand),
                span: spanned(start, end),
            }))
        }
        _ => parse_postfix(c),
    }
}

fn parse_postfix(c: &mut Cursor) -> Result<Expr, ParseError> {
    let mut expr = parse_atomic(c)?;
    loop {
        match c.peek().kind {
            TokenKind::DOT => {
                let start = expr.span();
                c.bump();
                let (attr, attr_span) = name_span_text(c);
                let span = spanned(start, attr_span);
                expr = Expr::Attribute(Attribute {
                    value: Box::new(expr),
                    attr,
                    ctx: ExprCtx::Load,
                    span,
                });
            }
            TokenKind::LPAR => {
                let start = expr.span();
                c.bump();
                let mut args = Vec::new();
                if c.peek().kind != TokenKind::RPAR {
                    loop {
                        args.push(parse_argument(c)?);
                        if c.eat(TokenKind::COMMA).is_some() {
                            if c.at(TokenKind::RPAR) {
                                break; // trailing comma
                            }
                            continue;
                        }
                        break;
                    }
                }
                let end = c.expect(TokenKind::RPAR, "')' after arguments")?.span;
                expr = Expr::Call(Call {
                    func: Box::new(expr),
                    args,
                    span: spanned(start, end),
                });
            }
            TokenKind::LESS => match super::types::try_call_template(c, expr.clone())? {
                Some(specialized) => expr = specialized,
                None => break,
            },
            TokenKind::LSQB => {
                let start = expr.span();
                c.bump();
                let first = parse_expression(c)?;
                let slice = if c.eat(TokenKind::COMMA).is_some() {
                    let tuple_start = first.span();
                    let mut elts = vec![first];
                    loop {
                        if c.at(TokenKind::RSQB) {
                            break;
                        }
                        elts.push(parse_expression(c)?);
                        if c.eat(TokenKind::COMMA).is_some() {
                            continue;
                        }
                        break;
                    }
                    let tspan = spanned(tuple_start, c.prev_end());
                    Expr::Tuple(Tuple {
                        elts,
                        ctx: ExprCtx::Load,
                        span: tspan,
                    })
                } else {
                    first
                };
                let end = c.expect(TokenKind::RSQB, "']' after subscript")?.span;
                expr = Expr::Subscript(Subscript {
                    value: Box::new(expr),
                    slice: Some(Box::new(slice)),
                    ctx: Some(ExprCtx::Load),
                    span: spanned(start, end),
                });
            }
            _ => break,
        }
    }
    Ok(expr)
}

fn parse_argument(c: &mut Cursor) -> Result<Arg, ParseError> {
    // (name_store EQUAL)? expression
    if is_name_like(c.peek().kind) {
        if let Some(next) = c.peek_at(1) {
            if next.kind == TokenKind::EQUAL {
                let start = c.peek().span;
                let name = c.bump().text;
                c.bump(); // '='
                let value = parse_expression(c)?;
                let end = value.span();
                return Ok(Arg {
                    value,
                    name: Some(name),
                    span: spanned(start, end),
                });
            }
        }
    }
    let start = c.peek().span;
    let value = parse_expression(c)?;
    let end = value.span();
    Ok(Arg {
        value,
        name: None,
        span: spanned(start, end),
    })
}

pub(super) fn parse_number_literal(text: &str, span: Span) -> Result<ConstantValue, ParseError> {
    let t = text;
    let err = || ParseError {
        kind: ParseErrorKind::Syntax,
        message: format!("invalid numeric literal: {t}"),
        span,
    };
    if t.contains('_') || t.ends_with(['j', 'J']) {
        return Err(err());
    }
    if t.len() > 2
        && t.as_bytes()[0] == b'0'
        && matches!(t.as_bytes()[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
    {
        return Err(err());
    }
    if t.bytes().all(|b| b.is_ascii_digit()) {
        return t
            .parse::<i64>()
            .map(ConstantValue::Int)
            .or_else(|_| t.parse::<f64>().map(ConstantValue::Float))
            .map_err(|_| err());
    }
    t.parse::<f64>()
        .map(ConstantValue::Float)
        .map_err(|_| err())
}

fn unescape_string(raw: &str, span: Span) -> Result<String, ParseError> {
    let n = raw.len();
    let is_triple = n >= 6
        && ((raw.starts_with("\"\"\"") && raw.ends_with("\"\"\""))
            || (raw.starts_with("'''") && raw.ends_with("'''")));
    let (body_start, body_end) = if is_triple {
        (3, n - 3)
    } else {
        (1, n.saturating_sub(1))
    };
    let body = &raw[body_start..body_end];
    if !body.contains('\\') {
        return Ok(body.to_string());
    }
    if body_start == 3 {
        // triple-quoted strings: raw content, escapes untouched
        return Ok(body.to_string());
    }
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = chars.next().ok_or_else(|| ParseError {
            kind: ParseErrorKind::Syntax,
            message: "unterminated escape sequence".into(),
            span,
        })?;
        match e {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            'a' => out.push('\u{7}'),
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            '\n' => {} // line continuation
            'x' => {
                let hex: String = chars.by_ref().take(2).collect();
                let v = u8::from_str_radix(&hex, 16).map_err(|_| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid \\x escape".into(),
                    span,
                })?;
                out.push(v as char);
            }
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                let v = u32::from_str_radix(&hex, 16).map_err(|_| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid \\u escape".into(),
                    span,
                })?;
                out.push(char::from_u32(v).ok_or_else(|| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid unicode escape".into(),
                    span,
                })?);
            }
            'U' => {
                let hex: String = chars.by_ref().take(8).collect();
                let v = u32::from_str_radix(&hex, 16).map_err(|_| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid \\U escape".into(),
                    span,
                })?;
                out.push(char::from_u32(v).ok_or_else(|| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid unicode escape".into(),
                    span,
                })?);
            }
            '0'..='7' => {
                let mut v = (e as u32) - ('0' as u32);
                for _ in 0..2 {
                    if let Some(d @ '0'..='7') = chars.clone().next() {
                        let _ = chars.next();
                        v = v * 8 + (d as u32 - '0' as u32);
                    } else {
                        break;
                    }
                }
                out.push(char::from_u32(v).ok_or_else(|| ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "invalid octal escape".into(),
                    span,
                })?);
            }
            // PYNE decodes string literals with Python's `literal_eval`. An
            // unknown escape is kept verbatim (backslash included) with a
            // SyntaxWarning in Python 3.12+, not rejected: corpus scripts
            // contain e.g. `"\T"` and `"\d"`. Match that so the source parses.
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    Ok(out)
}

fn parse_atomic(c: &mut Cursor) -> Result<Expr, ParseError> {
    let tok = c.peek().clone();
    match tok.kind {
        TokenKind::NUMBER => {
            let t = c.bump();
            Ok(Expr::Constant(Constant {
                value: parse_number_literal(&t.text, t.span)?,
                kind: None,
                span: t.span,
            }))
        }
        TokenKind::STRING => {
            let t = c.bump();
            Ok(Expr::Constant(Constant {
                value: ConstantValue::Str(unescape_string(&t.text, t.span)?),
                kind: None,
                span: t.span,
            }))
        }
        TokenKind::TRUE => {
            let t = c.bump();
            Ok(Expr::Constant(Constant {
                value: ConstantValue::Bool(true),
                kind: None,
                span: t.span,
            }))
        }
        TokenKind::FALSE => {
            let t = c.bump();
            Ok(Expr::Constant(Constant {
                value: ConstantValue::Bool(false),
                kind: None,
                span: t.span,
            }))
        }
        TokenKind::COLOR => {
            let t = c.bump();
            Ok(Expr::Constant(Constant {
                value: ConstantValue::Str(t.text.clone()),
                kind: Some("#".to_string()),
                span: t.span,
            }))
        }
        k if is_name_like(k) => {
            let t = c.bump();
            Ok(Expr::Name(Name {
                id: t.text.clone(),
                ctx: ExprCtx::Load,
                span: t.span,
            }))
        }
        TokenKind::LPAR => {
            let start = c.bump().span;
            let e = parse_expression(c)?;
            let end = c.expect(TokenKind::RPAR, "')' after expression")?.span;
            let _ = (start, end);
            Ok(e)
        }
        TokenKind::LSQB => {
            let start = c.bump().span;
            let mut elts = Vec::new();
            if c.peek().kind != TokenKind::RSQB {
                loop {
                    elts.push(parse_expression(c)?);
                    if c.eat(TokenKind::COMMA).is_some() {
                        if c.at(TokenKind::RSQB) {
                            break; // trailing comma: `[1, 2,]`
                        }
                        continue;
                    }
                    break;
                }
            }
            let end = c.expect(TokenKind::RSQB, "']' after tuple")?.span;
            Ok(Expr::Tuple(Tuple {
                elts,
                ctx: ExprCtx::Load,
                span: spanned(start, end),
            }))
        }
        _ => Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: format!("unexpected token {}", c.describe()),
            span: tok.span,
        }),
    }
}
