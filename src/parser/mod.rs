// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `pyne::parser` — recursive-descent parser for the supported Pine v6 subset.
//!
//! Mirrors `PinescriptParser.g4` statement structure; expressions use
//! precedence climbing with the same levels as the grammar. Only the
//! default channel is consumed; `INDENT`/`DEDENT` are structural.
//!
//! Implemented subset (slice 2d): expression statements, assignments (`=`,
//! `:=`, augmented), tuple assignment, calls with positional/named args
//! (including call-site templates `f<T>(…)`), the expression grammar
//! (ternary, boolean/bitwise ops, comparisons, shifts, unary, precedence),
//! `if`/`else if`/`else` (statement and expression form),
//! `for … to/in … (by …)`, `while`, `switch` (expression and statement),
//! `once`, `break`, `continue`, function declarations (qualifier? return
//! type, defaults, type-prefixed calls), full `type_specification`
//! (qualifiers, dotted names, `T[]`, `T<...>`), typed variable declarations
//! (`var`/`varip`/`const`/`simple`/`series`/`input`), and annotation
//! attachment for scripts, `Assign`, and `FunctionDef`.
//! The grammar is fully covered: anything outside it is a syntax error with a span.

mod expr;
mod types;

use crate::ast::*;
use crate::lexer::{Channel, Lexer, Span, Token, TokenKind};
use types::{qualifier_of, qualify, take_qualifier};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// Lexically well-formed input that does not match the grammar.
    Syntax,
}

#[derive(Debug, Clone)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub message: String,
    pub span: Span,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} at {}:{}: {}",
            match self.kind {
                ParseErrorKind::Syntax => "syntax error",
            },
            self.span.line,
            self.span.column,
            self.message
        )
    }
}

impl std::error::Error for ParseError {}

/// Parse a full script. Returns the `Script`, or the first error.
///
/// Lexer diagnostics are treated as fatal and surface as `ParseErrorKind::Syntax`.
pub fn parse(source: &str) -> Result<Script, ParseError> {
    let mut lexer = Lexer::new(source);
    let mut all = Vec::new();
    loop {
        let t = lexer.next_token();
        let done = t.kind == TokenKind::EOF;
        all.push(t);
        if done {
            break;
        }
    }
    let diags = lexer.diagnostics();
    if let Some(d) = diags.first() {
        return Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: format!("lexer: {}", d.message),
            span: d.span,
        });
    }

    let annotations = collect_annotations(&all);

    let toks: Vec<Token> = all
        .into_iter()
        .filter(|t| t.channel == Channel::Default)
        .collect();
    let mut c = Cursor::new(toks);
    let mut body = Vec::new();
    loop {
        c.skip_newlines();
        if c.at(TokenKind::EOF) {
            break;
        }
        if c.at(TokenKind::INDENT) || c.at(TokenKind::DEDENT) {
            return Err(c.err("unexpected indentation at statement level".to_string()));
        }
        body.extend(parse_statement(&mut c)?);
    }
    let mut script = Script {
        body,
        annotations: Vec::new(),
    };
    attach_annotations(&mut script, annotations);
    Ok(script)
}

// ---- cursor -------------------------------------------------------------

pub(crate) struct Cursor {
    toks: Vec<Token>,
    pos: usize,
    last_end: Span,
}

impl Cursor {
    fn new(toks: Vec<Token>) -> Self {
        let last_end = Span {
            start: 0,
            end: 0,
            line: 1,
            column: 0,
        };
        Cursor {
            toks,
            pos: 0,
            last_end,
        }
    }

    pub(crate) fn peek(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    pub(crate) fn peek_at(&self, ahead: usize) -> Option<&Token> {
        self.toks.get(self.pos + ahead)
    }

    pub(crate) fn at(&self, kind: TokenKind) -> bool {
        self.peek().kind == kind
    }

    pub(crate) fn bump(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        self.last_end = t.span;
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    pub(crate) fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.bump())
        } else {
            None
        }
    }

    pub(crate) fn expect(&mut self, kind: TokenKind, what: &str) -> Result<Token, ParseError> {
        if self.at(kind) {
            Ok(self.bump())
        } else {
            Err(self.err(format!("expected {what}, found {}", self.describe())))
        }
    }

    pub(crate) fn err(&self, message: String) -> ParseError {
        let t = self.peek();
        ParseError {
            kind: ParseErrorKind::Syntax,
            message,
            span: t.span,
        }
    }

    pub(crate) fn describe(&self) -> String {
        let t = self.peek();
        format!("{} {:?}", t.kind.name(), t.text)
    }

    fn skip_newlines(&mut self) {
        while self.at(TokenKind::NEWLINE) {
            self.bump();
        }
    }

    fn prev_end(&self) -> Span {
        self.last_end
    }

    fn save(&self) -> (usize, Span) {
        (self.pos, self.last_end)
    }

    fn restore(&mut self, state: (usize, Span)) {
        self.pos = state.0;
        self.last_end = state.1;
    }
}

pub(crate) fn spanned(start: Span, end: Span) -> Span {
    Span {
        start: start.start,
        end: end.end,
        line: start.line,
        column: start.column,
    }
}

// ---- annotations -----------------------------------------------------------

/// `//@...` comment classification, mirroring `PinescriptCommentParser`.
/// Returns the kind string (`@=S`, `@0S`/`@0F`/`@0T`/`@0V`, `@1F`/`@1T`, `#`),
/// or None for non-annotation comments.
fn classify_annotation(text: &str) -> Option<&'static str> {
    fn opt_ws(s: &str) -> &str {
        s.trim_start_matches([' ', '\t', '\x0c'])
    }
    fn req_ws(s: &str) -> Option<&str> {
        let t = opt_ws(s);
        if t.len() != s.len() {
            Some(t)
        } else {
            None
        }
    }
    let rest = text.strip_prefix("//")?;
    if let Some(r) = rest.strip_prefix('#') {
        let v = opt_ws(r);
        return if v == "region" || v == "endregion" {
            Some("#")
        } else {
            None
        };
    }
    let r0 = opt_ws(rest);
    let r0 = r0.strip_prefix('@')?;
    let r = opt_ws(r0);
    if let Some(r2) = r.strip_prefix("version") {
        let r2 = opt_ws(r2);
        let r2 = r2.strip_prefix('=')?;
        return if !opt_ws(r2).is_empty() {
            Some("@=S")
        } else {
            None
        };
    }
    for (kw, kind) in [
        ("description", "@0S"),
        ("strategy_alert_message", "@0S"),
        ("function", "@0F"),
        ("returns", "@0F"),
        ("type", "@0T"),
        ("variable", "@0V"),
    ] {
        if let Some(r2) = r.strip_prefix(kw) {
            return match req_ws(r2) {
                Some(rest) if !rest.is_empty() => Some(kind),
                _ => None,
            };
        }
    }
    for (kw, kind) in [("param", "@1F"), ("field", "@1T")] {
        if let Some(r2) = r.strip_prefix(kw) {
            let r3 = req_ws(r2)?;
            let word_end = r3
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(r3.len());
            if word_end == 0 {
                return None;
            }
            return match req_ws(&r3[word_end..]) {
                Some(rest) if !rest.is_empty() => Some(kind),
                _ => None,
            };
        }
    }
    None
}

struct Annotation {
    /// byte offset of the comment's start (source order)
    pos: usize,
    kind: &'static str,
    text: String,
}

/// Collect every annotation comment (those whose text matches the PYNE
/// classifier) in source order.
fn collect_annotations(all: &[Token]) -> Vec<Annotation> {
    let mut out = Vec::new();
    for t in all {
        if t.channel != Channel::Comment {
            continue;
        }
        if let Some(kind) = classify_annotation(&t.text) {
            out.push(Annotation {
                pos: t.span.start,
                kind,
                text: t.text.clone(),
            });
        }
    }
    out
}

/// PYNE `_add_annotations`: leading (and trailing) S-kind annotations go to
/// the script; `variable` (V-kind) attach to the next `Assign`,
/// `function`/`returns` (F-kinds) attach to the next `FunctionDef`;
/// `type` (T-kind) attach to the next `TypeDef`. Statements are visited in
/// source order across the *whole* tree (nested blocks included), matching
/// PYNE's statement collector.
fn attach_annotations(script: &mut Script, annotations: Vec<Annotation>) {
    struct Cursor {
        it: std::iter::Peekable<std::vec::IntoIter<Annotation>>,
        pending_v: Vec<String>,
        pending_f: Vec<String>,
        pending_t: Vec<String>,
        script_annotations: Vec<String>,
        seen_stmt: bool,
    }
    impl Cursor {
        fn drain(&mut self, end: usize) {
            while self.it.peek().is_some_and(|a| a.pos < end) {
                let a = self.it.next().expect("peeked");
                if a.kind.ends_with('S') {
                    if !self.seen_stmt {
                        self.script_annotations.push(a.text);
                    }
                } else if a.kind.ends_with('V') {
                    self.pending_v.push(a.text);
                } else if a.kind.ends_with('F') {
                    self.pending_f.push(a.text);
                } else if a.kind.ends_with('T') {
                    self.pending_t.push(a.text);
                }
            }
        }
        fn visit_stmt(&mut self, stmt: &mut Stmt) {
            self.drain(stmt.span().start);
            match stmt {
                Stmt::Assign(a) if !self.pending_v.is_empty() => {
                    a.annotations.append(&mut self.pending_v);
                }
                Stmt::FunctionDef(f) if !self.pending_f.is_empty() => {
                    f.annotations.append(&mut self.pending_f);
                }
                Stmt::TypeDef(t) if !self.pending_t.is_empty() => {
                    t.annotations.append(&mut self.pending_t);
                }
                _ => {}
            }
            self.pending_v.clear();
            self.pending_f.clear();
            self.pending_t.clear();
            self.seen_stmt = true;
            match stmt {
                Stmt::Expr(e) => self.visit_expr(&mut e.value),
                Stmt::FunctionDef(f) => {
                    for s in &mut f.body {
                        self.visit_stmt(s);
                    }
                }
                Stmt::TypeDef(t) => {
                    for s in &mut t.body {
                        self.visit_stmt(s);
                    }
                }
                Stmt::EnumDef(e) => {
                    for s in &mut e.body {
                        self.visit_stmt(s);
                    }
                }
                _ => {}
            }
        }
        fn visit_expr(&mut self, expr: &mut Expr) {
            match expr {
                Expr::If(i) => {
                    for s in &mut i.body {
                        self.visit_stmt(s);
                    }
                    for s in &mut i.orelse {
                        self.visit_stmt(s);
                    }
                }
                Expr::ForTo(f) => {
                    for s in &mut f.body {
                        self.visit_stmt(s);
                    }
                }
                Expr::ForIn(f) => {
                    for s in &mut f.body {
                        self.visit_stmt(s);
                    }
                }
                Expr::While(w) => {
                    for s in &mut w.body {
                        self.visit_stmt(s);
                    }
                }
                Expr::Once(o) => {
                    for s in &mut o.body {
                        self.visit_stmt(s);
                    }
                }
                Expr::Switch(sw) => {
                    for case in &mut sw.cases {
                        for s in &mut case.body {
                            self.visit_stmt(s);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut cur = Cursor {
        it: annotations.into_iter().peekable(),
        pending_v: Vec::new(),
        pending_f: Vec::new(),
        pending_t: Vec::new(),
        script_annotations: Vec::new(),
        seen_stmt: false,
    };
    for stmt in &mut script.body {
        cur.visit_stmt(stmt);
    }
    // trailing group: S-kinds attach to the script (PYNE odd-group rule)
    for a in cur.it {
        if a.kind.ends_with('S') {
            cur.script_annotations.push(a.text);
        }
    }
    script.annotations.append(&mut cur.script_annotations);
}

// ---- function declarations -------------------------------------------------

/// Balanced-parenthesis scan; true iff the token after the matching ')' is RARROW.
fn parens_then_rarrow(toks: &[Token], open: usize) -> bool {
    let mut depth = 0i32;
    let mut i = open;
    while i < toks.len() {
        match toks[i].kind {
            TokenKind::LPAR => {
                depth += 1;
                i += 1;
            }
            TokenKind::RPAR => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return toks
                        .get(i)
                        .map(|t| t.kind == TokenKind::RARROW)
                        .unwrap_or(false);
                }
            }
            TokenKind::EOF => return false,
            _ => i += 1,
        }
    }
    false
}

/// True when the tokens at the cursor look like `[qualifier] name... ( ... ) =>`.
/// `switch` at statement start is a structure when it has a subject on the
/// same line or an indented arm block follows the newline; a bare `switch`
/// is a soft-keyword name expression (PYNE parity).
fn switch_is_structure(c: &Cursor) -> bool {
    match c.peek_at(1).map(|t| t.kind) {
        Some(TokenKind::NEWLINE) => c.peek_at(2).map(|t| t.kind) == Some(TokenKind::INDENT),
        _ => true,
    }
}

/// Same for `once`: a bare `once` is a name expression; `once <expr>` starts a structure.
fn once_is_structure(c: &Cursor) -> bool {
    match c.peek_at(1).map(|t| t.kind) {
        Some(TokenKind::NEWLINE) => c.peek_at(2).map(|t| t.kind) == Some(TokenKind::INDENT),
        _ => true,
    }
}

/// `type`/`enum` begin a declaration only when followed by a name and a
/// newline (`type T\n` / `enum E\n`). Otherwise they are ordinary (soft)
/// keywords usable as names: `type`, `enum + 1`, `x = type`.
fn looks_like_type_or_enum_decl(c: &Cursor) -> bool {
    if !matches!(c.peek().kind, TokenKind::TYPE | TokenKind::ENUM) {
        return false;
    }
    if !c.peek_at(1).is_some_and(|t| expr::is_name_like(t.kind)) {
        return false;
    }
    c.peek_at(2).map(|t| t.kind) == Some(TokenKind::NEWLINE)
}

fn looks_like_function_decl(c: &Cursor) -> bool {
    let toks = &c.toks[c.pos..];
    if toks.is_empty() {
        return false;
    }
    // Declaration keywords that always mean something else are never a function.
    if matches!(
        toks[0].kind,
        TokenKind::METHOD
            | TokenKind::TYPE
            | TokenKind::ENUM
            | TokenKind::EXPORT
            | TokenKind::IMPORT
    ) {
        return false;
    }
    let mut i = 0usize;
    if qualifier_of(toks[i].kind).is_some() {
        i += 1;
    }
    if i >= toks.len() || !expr::is_name_like(toks[i].kind) {
        return false;
    }
    i += 1;
    while i < toks.len() && toks[i].kind == TokenKind::DOT {
        if i + 1 < toks.len() && expr::is_name_like(toks[i + 1].kind) {
            i += 2;
        } else {
            return false;
        }
    }
    if toks.get(i).map(|t| t.kind) == Some(TokenKind::LPAR) {
        // A leading dotted segment directly before `(` is the function name
        // (no return type). A leading qualifier with no type name is
        // reported by the real parser instead of silently accepted.
        return parens_then_rarrow(toks, i);
    }
    if toks.get(i).is_some_and(|t| expr::is_name_like(t.kind)) {
        i += 1;
        if toks.get(i).map(|t| t.kind) == Some(TokenKind::LPAR) {
            return parens_then_rarrow(toks, i);
        }
    }
    false
}

/// Parse `[qualifier] <type> <name>` for a function header, or a bare name
/// (no return type). PYNE semantics: a single name is the function's name;
/// two name-ish segments mean return type + name.
fn parse_fn_signature(c: &mut Cursor) -> Result<(String, Option<Expr>), ParseError> {
    let save = c.save();
    // attempt 1: qualified type + name
    if let Some(q) = take_qualifier(c) {
        let mut credit = 0u32;
        if let Ok(base) = types::parse_type_spec(c, &mut credit) {
            if is_name_like_kind(c.peek().kind) {
                let ty = qualify(Some(q), base);
                let ntok = c.bump();
                return Ok((ntok.text, Some(ty)));
            }
        }
        c.restore(save);
    }
    // attempt 2: plain (possibly dotted) type + name, or a bare function name
    let mut credit = 0u32;
    let base = types::parse_type_spec(c, &mut credit)?;
    if is_name_like_kind(c.peek().kind) {
        let ntok = c.bump();
        return Ok((ntok.text, Some(base)));
    }
    match base {
        Expr::Name(n) => Ok((n.id, None)),
        other => Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "expected a function name after the return type".to_string(),
            span: other.span(),
        }),
    }
}

fn parse_function_def(c: &mut Cursor) -> Result<FunctionDef, ParseError> {
    parse_fn_common(c, 0, 0)
}

/// `method [qualifier type] name (params) => body` — a method is a
/// `FunctionDef` with `method = 1`.
fn parse_method_def(c: &mut Cursor) -> Result<FunctionDef, ParseError> {
    c.expect(TokenKind::METHOD, "'method'")?;
    parse_fn_common(c, 1, 0)
}

/// `import namespace/name/version [as alias]`
fn parse_import_statement(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::IMPORT, "'import'")?;
    let (namespace, _) = expect_plain_name(c, "an import namespace")?;
    c.expect(TokenKind::SLASH, "'/' after import namespace")?;
    let (name, _) = expect_plain_name(c, "an import library name")?;
    c.expect(TokenKind::SLASH, "'/' after library name")?;
    let version_tok = c.peek().clone();
    if version_tok.kind != TokenKind::NUMBER {
        return Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: format!("expected a version number, found {}", c.describe()),
            span: version_tok.span,
        });
    }
    c.bump();
    let version = expr::parse_number_literal(&version_tok.text, version_tok.span)?;
    let alias = if c.eat(TokenKind::AS).is_some() {
        let (alias, _) = expect_plain_name(c, "an import alias")?;
        Some(alias)
    } else {
        None
    };
    expect_statement_end(c)?;
    let span = spanned(start, c.prev_end());
    Ok(Stmt::Import(Import {
        namespace,
        name,
        version,
        alias,
        span,
    }))
}

/// `export <declaration>` — the declaration is parsed by the regular path and
/// then marked exported. PYNE only allows: function/method definitions, type/enum
/// declarations, and variable declarations with a plain-name target. Anything
/// else (`export plot(…)`, `export x := …`, `export [a, b] = …`, `export import …`)
/// is a syntax error, exactly as PYNE rejects them.
fn parse_export_statement(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::EXPORT, "'export'")?;
    if c.at(TokenKind::EXPORT) {
        return Err(c.err("nested 'export'".to_string()));
    }
    let stmts = parse_statement(c)?;
    if stmts.len() != 1 {
        return Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "'export' applies to a single declaration".to_string(),
            span: start,
        });
    }
    let mut stmt = stmts.into_iter().next().expect("one statement");
    match &mut stmt {
        Stmt::Assign(a) => {
            if !matches!(a.target, Expr::Name(_)) {
                return Err(ParseError {
                    kind: ParseErrorKind::Syntax,
                    message: "'export' requires a plain name target".to_string(),
                    span: start,
                });
            }
            a.export = Some(1);
        }
        Stmt::FunctionDef(f) => f.export = 1,
        Stmt::TypeDef(t) => t.export = 1,
        Stmt::EnumDef(e) => e.export = 1,
        _ => {
            return Err(ParseError {
                kind: ParseErrorKind::Syntax,
                message: "'export' applies only to declarations".to_string(),
                span: start,
            })
        }
    }
    Ok(stmt)
}

fn parse_fn_common(c: &mut Cursor, method: i64, export: i64) -> Result<FunctionDef, ParseError> {
    let start = c.peek().span;
    let (name, returns) = parse_fn_signature(c)?;
    c.expect(TokenKind::LPAR, "'(' after function name")?;
    let mut args = Vec::new();
    if !c.at(TokenKind::RPAR) {
        loop {
            args.push(parse_param(c)?);
            if c.eat(TokenKind::COMMA).is_some() {
                if c.at(TokenKind::RPAR) {
                    break; // trailing comma
                }
                continue;
            }
            break;
        }
    }
    c.expect(TokenKind::RPAR, "')' after parameters")?;
    c.expect(TokenKind::RARROW, "'=>' after function parameters")?;
    let body = parse_local_block(c)?;
    let span = spanned(start, c.prev_end());
    Ok(FunctionDef {
        name,
        args,
        body,
        returns,
        method,
        export,
        annotations: Vec::new(),
        span,
    })
}

fn parse_param(c: &mut Cursor) -> Result<Param, ParseError> {
    let start = c.peek().span;

    // Qualified attempt: `qualifier? dottedName` with a trailing parameter name.
    let save = c.save();
    if let Some(q) = take_qualifier(c) {
        if let Ok(base) = types::parse_type_spec(c, &mut 0) {
            let ty = qualify(Some(q), base);
            if is_name_like_kind(c.peek().kind) {
                let ntok = c.bump();
                let default = parse_default(c)?;
                return Ok(Param {
                    name: ntok.text,
                    default,
                    r#type: Some(ty),
                    span: spanned(start, c.prev_end()),
                });
            }
        }
        c.restore(save);
    }

    // Unqualified: `dottedName (name)?` — a lone plain name is the parameter itself.
    let base = types::parse_type_spec(c, &mut 0)?;
    if is_name_like_kind(c.peek().kind) {
        let ntok = c.bump();
        let default = parse_default(c)?;
        return Ok(Param {
            name: ntok.text,
            default,
            r#type: Some(base),
            span: spanned(start, c.prev_end()),
        });
    }
    match base {
        Expr::Name(n) => {
            let default = parse_default(c)?;
            Ok(Param {
                name: n.id,
                default,
                r#type: None,
                span: spanned(start, c.prev_end()),
            })
        }
        other => Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "expected a parameter name after the type".to_string(),
            span: other.span(),
        }),
    }
}

fn parse_default(c: &mut Cursor) -> Result<Option<Expr>, ParseError> {
    if c.eat(TokenKind::EQUAL).is_some() {
        Ok(Some(expr::parse_expression(c)?))
    } else {
        Ok(None)
    }
}

fn is_name_like_kind(k: TokenKind) -> bool {
    expr::is_name_like(k)
}

// ---- statements ----------------------------------------------------------------

fn parse_statement(c: &mut Cursor) -> Result<Vec<Stmt>, ParseError> {
    match c.peek().kind {
        TokenKind::IF => {
            let if_expr = parse_if(c)?;
            let span = if_expr.span;
            Ok(vec![Stmt::Expr(ExprStmt {
                value: Expr::If(Box::new(if_expr)),
                span,
            })])
        }
        TokenKind::FOR => {
            let value = parse_for(c)?;
            let span = value.span();
            Ok(vec![Stmt::Expr(ExprStmt { value, span })])
        }
        TokenKind::WHILE => {
            let value = parse_while(c)?;
            let span = value.span();
            Ok(vec![Stmt::Expr(ExprStmt { value, span })])
        }
        TokenKind::SWITCH if switch_is_structure(c) => {
            let value = parse_switch(c)?;
            let span = value.span();
            Ok(vec![Stmt::Expr(ExprStmt { value, span })])
        }
        TokenKind::ONCE if once_is_structure(c) => {
            let value = parse_once(c)?;
            let span = value.span();
            Ok(vec![Stmt::Expr(ExprStmt { value, span })])
        }
        TokenKind::BREAK => {
            let span = c.bump().span;
            Ok(vec![Stmt::Break(Break { span })])
        }
        TokenKind::CONTINUE => {
            let span = c.bump().span;
            Ok(vec![Stmt::Continue(Continue { span })])
        }
        TokenKind::TYPE | TokenKind::ENUM if looks_like_type_or_enum_decl(c) => {
            Ok(vec![if c.at(TokenKind::TYPE) {
                parse_type_def(c)?
            } else {
                parse_enum_def(c)?
            }])
        }
        TokenKind::METHOD if c.peek_at(1).is_some_and(|t| expr::is_name_like(t.kind)) => {
            Ok(vec![Stmt::FunctionDef(parse_method_def(c)?)])
        }
        TokenKind::EXPORT => Ok(vec![parse_export_statement(c)?]),
        TokenKind::IMPORT => Ok(vec![parse_import_statement(c)?]),
        _ if looks_like_function_decl(c) => Ok(vec![Stmt::FunctionDef(parse_function_def(c)?)]),
        _ => parse_simple_statements(c),
    }
}

/// Parse an expression RHS that may be a *structure* (if/for/while/switch),
/// matching PYNE's `EQUAL structure_expression` (compound assignments) and
/// `EQUAL expression` (simple assignments, which cannot start with a structure).
/// PYNE resolves the ambiguity with ALL(*); we try structure first when the
/// current token can start one, since `expression` can never start with
/// `if`/`for`/`while`/`switch`.
fn parse_rhs(c: &mut Cursor) -> Result<Expr, ParseError> {
    match c.peek().kind {
        TokenKind::IF => parse_if(c).map(|i| Expr::If(Box::new(i))),
        TokenKind::FOR => parse_for(c),
        TokenKind::WHILE => parse_while(c),
        TokenKind::SWITCH => parse_switch(c),
        _ => expr::parse_expression(c),
    }
}

/// Attempt to parse a (possibly typed) declaration statement:
/// `[var|varip] [qualifier] <type> <name> = rhs` or `var name = rhs`.
/// Returns `None` (consuming nothing) when the statement is not a declaration.
fn try_declaration(c: &mut Cursor) -> Option<Result<Stmt, ParseError>> {
    let save_all = c.save();
    let mode = if c.at(TokenKind::VAR) {
        c.bump();
        Some(DeclMode::Var)
    } else if c.at(TokenKind::VARIP) {
        c.bump();
        Some(DeclMode::VarIp)
    } else {
        None
    };
    let after_mode = c.save();
    // qualifier attempt (e.g. `const int x = 1`, `var series int y = 1`)
    if let Some(q) = take_qualifier(c) {
        match typed_decl_tail(c, mode, Some(q)) {
            Ok(Some(stmt)) => return Some(Ok(stmt)),
            Ok(None) => {}
            Err(e) => return Some(Err(e)), // RHS failed to parse — report it
        }
        c.restore(after_mode);
    }
    // plain (no qualifier) typed declaration: `int x = 1`, `int[] x = na`
    match typed_decl_tail(c, mode, None) {
        Ok(Some(stmt)) => return Some(Ok(stmt)),
        Ok(None) => {}
        Err(e) => return Some(Err(e)),
    }
    // bare `var name = rhs` / `varip name = rhs`
    if let Some(m) = mode {
        c.restore(after_mode);
        if is_name_like_kind(c.peek().kind)
            && c.peek_at(1).map(|t| t.kind) == Some(TokenKind::EQUAL)
        {
            let ntok = c.bump();
            c.bump(); // '='
            let value = match parse_rhs(c) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let span = spanned(ntok.span, c.prev_end());
            return Some(Ok(Stmt::Assign(Assign {
                span,
                target: Expr::Name(Name {
                    id: ntok.text,
                    ctx: ExprCtx::Store,
                    span: ntok.span,
                }),
                value: Some(value),
                r#type: None,
                mode: Some(m),
                export: None,
                annotations: Vec::new(),
            })));
        }
    }
    // Nothing matched: restore so the expression-statement path sees the
    // original tokens (e.g. bare `var`/`const` are soft-keyword names).
    c.restore(save_all);
    None
}

fn typed_decl_tail(
    c: &mut Cursor,
    mode: Option<DeclMode>,
    qualifier: Option<TypeQual>,
) -> Result<Option<Stmt>, ParseError> {
    let save = c.save();
    let start = c.peek().span;
    let mut credit = 0u32;
    let base = match types::parse_type_spec(c, &mut credit) {
        Ok(b) => b,
        Err(_) => {
            c.restore(save);
            return Ok(None);
        }
    };
    let ty = qualify(qualifier, base);
    if !is_name_like_kind(c.peek().kind) {
        c.restore(save);
        return Ok(None);
    }
    let ntok = c.bump();
    if c.peek().kind != TokenKind::EQUAL {
        c.restore(save);
        return Ok(None);
    }
    c.bump(); // '='
    let value = parse_rhs(c)?; // errors propagate to the caller
    let span = spanned(start, c.prev_end());
    Ok(Some(Stmt::Assign(Assign {
        span,
        target: Expr::Name(Name {
            id: ntok.text.clone(),
            ctx: ExprCtx::Store,
            span: ntok.span,
        }),
        value: Some(value),
        r#type: Some(ty),
        mode,
        export: None,
        annotations: Vec::new(),
    })))
}

/// True when `e` is a structure-valued expression (`if`/`for`/`while`/
/// `switch`). Such a statement consumes its own terminating newline, so a
/// comma after one is an error and no NEWLINE is required after it.
fn is_structure_expr(e: &Expr) -> bool {
    matches!(
        e,
        Expr::If(_) | Expr::ForTo(_) | Expr::ForIn(_) | Expr::While(_) | Expr::Switch(_)
    )
}

/// One element of a comma-separated simple-statement line.
///
/// PYNE's `simple_statement` covers both (typed) declarations and plain
/// (re)assignments/expressions, and `simple_statements` is
/// `simple_statement (COMMA simple_statement)* COMMA? NEWLINE` — so
/// `int[] a = na, float[] b = na` is two declarations on one line.
/// Declarations are tried first; anything that is not a declaration falls
/// back to [`parse_simple_statement`].
fn parse_simple_statement_any(c: &mut Cursor) -> Result<(Stmt, bool), ParseError> {
    if let Some(res) = try_declaration(c) {
        let stmt = res?;
        let structure_rhs = match &stmt {
            Stmt::Assign(a) => a.value.as_ref().is_some_and(is_structure_expr),
            _ => false,
        };
        return Ok((stmt, structure_rhs));
    }
    parse_simple_statement(c)
}

fn parse_simple_statements(c: &mut Cursor) -> Result<Vec<Stmt>, ParseError> {
    let mut stmts = Vec::new();
    let mut last_was_structure;
    loop {
        let (stmt, structure_rhs) = parse_simple_statement_any(c)?;
        stmts.push(stmt);
        last_was_structure = structure_rhs;
        if c.eat(TokenKind::COMMA).is_some() {
            if last_was_structure {
                return Err(c.err(
                    "expected end of statement after a structure-valued expression".to_string(),
                ));
            }
            if c.at(TokenKind::NEWLINE) || c.at(TokenKind::EOF) {
                break;
            }
            continue;
        }
        break;
    }
    // Statements whose RHS was a structure consume their own terminating
    // newline inside the block (PYNE: compound statements are not followed
    // by NEWLINE). All others require one.
    if !last_was_structure && !c.at(TokenKind::EOF) && !c.at(TokenKind::DEDENT) {
        c.expect(TokenKind::NEWLINE, "end of statement")?;
    }
    Ok(stmts)
}

fn parse_simple_statement(c: &mut Cursor) -> Result<(Stmt, bool), ParseError> {
    let expr = expr::parse_expression(c)?;
    // assignment forms
    if c.at(TokenKind::EQUAL) {
        c.bump();
        let value = parse_rhs(c)?;
        let structure_rhs = is_structure_expr(&value);
        // Attribute/subscript targets with `=` are ReAssign in PYNE;
        // plain names and (names-only) tuples are Assign.
        return match expr {
            Expr::Attribute(_) | Expr::Subscript(_) => {
                let target = as_store_target(expr, false, c)?;
                Ok((
                    Stmt::ReAssign(ReAssign {
                        span: spanned(target.span(), value.span()),
                        target,
                        value,
                    }),
                    structure_rhs,
                ))
            }
            _ => {
                let target = as_store_target(expr, true, c)?;
                let vspan = value.span();
                Ok((
                    Stmt::Assign(Assign {
                        span: spanned(target.span(), vspan),
                        target,
                        value: Some(value),
                        r#type: None,
                        mode: None,
                        export: None,
                        annotations: Vec::new(),
                    }),
                    structure_rhs,
                ))
            }
        };
    }
    if c.at(TokenKind::COLONEQUAL) {
        c.bump();
        if matches!(expr, Expr::Tuple(_)) {
            return Err(ParseError {
                kind: ParseErrorKind::Syntax,
                message: "tuple reassignment is not valid".to_string(),
                span: c.peek().span,
            });
        }
        let value = parse_rhs(c)?;
        let structure_rhs = is_structure_expr(&value);
        let target = as_store_target(expr, false, c)?;
        Ok((
            Stmt::ReAssign(ReAssign {
                span: spanned(target.span(), value.span()),
                target,
                value,
            }),
            structure_rhs,
        ))
    } else if let Some(op) = match c.peek().kind {
        TokenKind::PLUSEQUAL => Some(BinOp::Add),
        TokenKind::MINEQUAL => Some(BinOp::Sub),
        TokenKind::STAREQUAL => Some(BinOp::Mult),
        TokenKind::SLASHEQUAL => Some(BinOp::Div),
        TokenKind::PERCENTEQUAL => Some(BinOp::Mod),
        _ => None,
    } {
        c.bump();
        let value = parse_rhs(c)?;
        let structure_rhs = is_structure_expr(&value);
        let target = as_store_target(expr, false, c)?;
        Ok((
            Stmt::AugAssign(AugAssign {
                span: spanned(target.span(), value.span()),
                target,
                op,
                value,
            }),
            structure_rhs,
        ))
    } else if c.at(TokenKind::RARROW) {
        Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "'=>' here: function declarations are only valid as a whole statement"
                .to_string(),
            span: c.peek().span,
        })
    } else {
        // plain expression statement — only valid when the whole thing is an expression
        Ok((
            Stmt::Expr(ExprStmt {
                span: expr.span(),
                value: expr,
            }),
            false,
        ))
    }
}

/// Convert a parsed expression to a store target.
/// `allow_tuple` — top-level `Tuple` is only legal as a `=`-target, and its
/// elements must be plain names (PYNE `tuple_declaration`).
fn as_store_target(e: Expr, allow_tuple: bool, c: &Cursor) -> Result<Expr, ParseError> {
    match e {
        Expr::Name(n) => Ok(Expr::Name(Name {
            ctx: ExprCtx::Store,
            ..n
        })),
        Expr::Attribute(a) => Ok(Expr::Attribute(Attribute {
            ctx: ExprCtx::Store,
            ..a
        })),
        Expr::Subscript(s) => Ok(Expr::Subscript(Subscript {
            ctx: Some(ExprCtx::Store),
            ..s
        })),
        Expr::Tuple(t) if allow_tuple => {
            let mut elts = Vec::with_capacity(t.elts.len());
            for elt in t.elts {
                match elt {
                    Expr::Name(n) => elts.push(Expr::Name(Name {
                        ctx: ExprCtx::Store,
                        ..n
                    })),
                    _ => {
                        return Err(ParseError {
                            kind: ParseErrorKind::Syntax,
                            message: "tuple assignment targets must be plain names".to_string(),
                            span: c.peek().span,
                        })
                    }
                }
            }
            Ok(Expr::Tuple(Tuple {
                elts,
                ctx: ExprCtx::Store,
                span: t.span,
            }))
        }
        _ => Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "invalid assignment target".to_string(),
            span: c.peek().span,
        }),
    }
}

/// `type Name NEWLINE INDENT field* DEDENT`
fn parse_type_def(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::TYPE, "'type'")?;
    let (name, _) = expect_plain_name(c, "a type name")?;
    c.expect(TokenKind::NEWLINE, "newline after type name")?;
    let body = parse_indented_block(c, parse_field, "field")?;
    let span = spanned(start, c.prev_end());
    Ok(Stmt::TypeDef(TypeDef {
        name,
        body,
        export: 0,
        annotations: Vec::new(),
        span,
    }))
}

/// `enum Name NEWLINE INDENT member* DEDENT`
fn parse_enum_def(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::ENUM, "'enum'")?;
    let (name, _) = expect_plain_name(c, "an enum name")?;
    c.expect(TokenKind::NEWLINE, "newline after enum name")?;
    let body = parse_indented_block(c, parse_enum_member, "member")?;
    let span = spanned(start, c.prev_end());
    Ok(Stmt::EnumDef(EnumDef {
        name,
        body,
        export: 0,
        annotations: Vec::new(),
        span,
    }))
}

fn expect_plain_name(c: &mut Cursor, what: &str) -> Result<(String, Span), ParseError> {
    let tok = c.peek().clone();
    if !expr::is_name_like(tok.kind) {
        return Err(c.err(format!("expected {what}, found {}", c.describe())));
    }
    let t = c.bump();
    Ok((t.text, t.span))
}

/// `VARIP? type_specification name_store (EQUAL expression)? NEWLINE`
fn parse_field(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    if c.at(TokenKind::VAR) {
        // `var` is not a field quantifier; PYNE accepts only `varip` here.
        return Err(ParseError {
            kind: ParseErrorKind::Syntax,
            message: "`var` is not allowed in a type block; use `varip`".to_string(),
            span: c.peek().span,
        });
    }
    let mode = if c.eat(TokenKind::VARIP).is_some() {
        Some(DeclMode::VarIp)
    } else {
        None
    };
    let q = take_qualifier(c);
    let mut credit = 0u32;
    let ty = qualify(q, types::parse_type_spec(c, &mut credit)?);
    // The 2d path does not know about `varip`; reuse its tail by re-parsing
    // the name + default here.
    let name_tok = c.peek().clone();
    if !expr::is_name_like(name_tok.kind) {
        return Err(c.err(format!("expected a field name, found {}", c.describe())));
    }
    let ntok = c.bump();
    let value = if c.eat(TokenKind::EQUAL).is_some() {
        Some(expr::parse_expression(c)?)
    } else {
        None
    };
    expect_statement_end(c)?;
    let span = spanned(start, c.prev_end());
    Ok(Stmt::Assign(Assign {
        target: Expr::Name(Name {
            id: ntok.text,
            ctx: ExprCtx::Store,
            span: ntok.span,
        }),
        value,
        r#type: Some(ty),
        mode,
        export: None,
        annotations: Vec::new(),
        span,
    }))
}

/// `name_store (EQUAL expression)? NEWLINE`
fn parse_enum_member(c: &mut Cursor) -> Result<Stmt, ParseError> {
    let start = c.peek().span;
    let (name, nspan) = expect_plain_name(c, "an enum member name")?;
    let value = if c.eat(TokenKind::EQUAL).is_some() {
        Some(expr::parse_expression(c)?)
    } else {
        None
    };
    expect_statement_end(c)?;
    let span = spanned(start, c.prev_end());
    Ok(Stmt::Assign(Assign {
        target: Expr::Name(Name {
            id: name,
            ctx: ExprCtx::Store,
            span: nspan,
        }),
        value,
        r#type: None,
        mode: None,
        export: None,
        annotations: Vec::new(),
        span,
    }))
}

/// NEWLINE, DEDENT or EOF ends a field/member line (blank-tolerant).
fn expect_statement_end(c: &mut Cursor) -> Result<(), ParseError> {
    if c.eat(TokenKind::NEWLINE).is_some() {
        return Ok(());
    }
    if c.at(TokenKind::DEDENT) || c.at(TokenKind::EOF) {
        return Ok(());
    }
    Err(c.err(format!("expected end of line, found {}", c.describe())))
}

/// `INDENT statement* DEDENT` — caller has consumed the NEWLINE before it.
fn parse_indented_block<F>(c: &mut Cursor, mut item: F, what: &str) -> Result<Vec<Stmt>, ParseError>
where
    F: FnMut(&mut Cursor) -> Result<Stmt, ParseError>,
{
    c.expect(TokenKind::INDENT, "an indented block")?;
    let mut body = Vec::new();
    loop {
        c.skip_newlines();
        if c.at(TokenKind::DEDENT) {
            c.bump();
            return Ok(body);
        }
        if c.at(TokenKind::EOF) {
            return Err(c.err(format!("unterminated {what} block: expected dedent")));
        }
        body.push(item(c)?);
    }
}

/// `if` structure (also used as an expression via [`parse_rhs`]).
fn parse_if(c: &mut Cursor) -> Result<If, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::IF, "'if'")?;
    let test = expr::parse_expression(c)?;
    let body = parse_local_block(c)?;
    let orelse = if c.eat(TokenKind::ELSE).is_some() {
        if c.at(TokenKind::IF) {
            let inner = parse_if(c)?;
            let span = inner.span;
            vec![Stmt::Expr(ExprStmt {
                value: Expr::If(Box::new(inner)),
                span,
            })]
        } else {
            parse_local_block(c)?
        }
    } else {
        Vec::new()
    };
    let end = c.prev_end();
    Ok(If {
        test,
        body,
        orelse,
        span: spanned(start, end),
    })
}

/// `for … to … (by …)` and `for … in …`.
fn parse_for(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::FOR, "'for'")?;

    // Target: [type] name | tuple of names | tuple for `in`.
    let target = parse_for_target(c)?;

    if c.eat(TokenKind::EQUAL).is_some() {
        let start_e = expr::parse_expression(c)?;
        c.expect(TokenKind::TO, "'to' in for-range header")?;
        let end_e = expr::parse_expression(c)?;
        let step = if c.eat(TokenKind::BY).is_some() {
            Some(expr::parse_expression(c)?)
        } else {
            None
        };
        let body = parse_local_block(c)?;
        let end = c.prev_end();
        return Ok(Expr::ForTo(Box::new(ForTo {
            target,
            start: Box::new(start_e),
            end: Box::new(end_e),
            body,
            step,
            span: spanned(start, end),
        })));
    }
    if c.eat(TokenKind::IN).is_some() {
        let iter = expr::parse_expression(c)?;
        let body = parse_local_block(c)?;
        let end = c.prev_end();
        return Ok(Expr::ForIn(Box::new(ForIn {
            target,
            iter: Box::new(iter),
            body,
            span: spanned(start, end),
        })));
    }
    Err(c.err(format!(
        "expected 'to' or 'in' in for-loop header, found {}",
        c.describe()
    )))
}

fn parse_for_target(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    // Tuple target: [a, b]
    if c.at(TokenKind::LSQB) {
        c.bump();
        let mut elts = Vec::new();
        if !c.at(TokenKind::RSQB) {
            loop {
                let ntok = c.peek().clone();
                if !expr::is_name_like(ntok.kind) {
                    return Err(c.err(format!(
                        "expected loop variable name, found {}",
                        c.describe()
                    )));
                }
                let nsp = ntok.span;
                elts.push(Expr::Name(Name {
                    id: ntok.text,
                    ctx: ExprCtx::Store,
                    span: nsp,
                }));
                c.bump();
                if c.eat(TokenKind::COMMA).is_some() {
                    continue;
                }
                break;
            }
        }
        let end = c.expect(TokenKind::RSQB, "']' after tuple pattern")?.span;
        return Ok(Expr::Tuple(Tuple {
            elts,
            ctx: ExprCtx::Store,
            span: spanned(start, end),
        }));
    }
    // Optional type prefix: `for int i = ...` / `for float x in xs`
    if expr::is_name_like(c.peek().kind)
        && c.peek_at(1).is_some_and(|t| expr::is_name_like(t.kind))
        && c.peek_at(2)
            .is_some_and(|t| matches!(t.kind, TokenKind::EQUAL | TokenKind::IN))
    {
        c.bump(); // type name — ignored (PYNE keeps only the variable name)
    }
    let ntok = c.peek().clone();
    if !expr::is_name_like(ntok.kind) {
        return Err(c.err(format!("expected loop variable, found {}", c.describe())));
    }
    let nsp = ntok.span;
    c.bump();
    Ok(Expr::Name(Name {
        id: ntok.text,
        ctx: ExprCtx::Store,
        span: nsp,
    }))
}

/// `while <expr> <block>`
fn parse_while(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::WHILE, "'while'")?;
    let test = expr::parse_expression(c)?;
    let body = parse_local_block(c)?;
    let end = c.prev_end();
    Ok(Expr::While(Box::new(While {
        test: Box::new(test),
        body,
        span: spanned(start, end),
    })))
}

/// `once [<expr>] <block>` — `once` never takes a subject on the RHS of an assignment.
fn parse_once(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::ONCE, "'once'")?;
    // The optional condition is greedy but must not swallow the body: a condition
    // is only accepted if a local_block can follow it.
    let save = c.save();
    let test = match expr::parse_expression(c) {
        Ok(e) => {
            let follows_block =
                c.at(TokenKind::NEWLINE) && c.peek_at(1).map(|t| t.kind) == Some(TokenKind::INDENT);
            if follows_block || can_start_inline_block(c) {
                Some(e)
            } else {
                None
            }
        }
        Err(_) => None,
    };
    if test.is_none() {
        c.restore(save);
    }
    let body = parse_local_block(c)?;
    let end = c.prev_end();
    Ok(Expr::Once(Box::new(Once {
        test,
        body,
        span: spanned(start, end),
    })))
}

/// `can_start_inline_block`: true when the current token can begin an inline statement.
fn can_start_inline_block(c: &Cursor) -> bool {
    let k = c.peek().kind;
    expr::is_name_like(k)
        || matches!(
            k,
            TokenKind::LSQB
                | TokenKind::LPAR
                | TokenKind::NOT
                | TokenKind::PLUS
                | TokenKind::MINUS
                | TokenKind::TILDE
                | TokenKind::NUMBER
                | TokenKind::STRING
                | TokenKind::TRUE
                | TokenKind::FALSE
                | TokenKind::COLOR
                | TokenKind::IF
                | TokenKind::FOR
                | TokenKind::WHILE
                | TokenKind::SWITCH
                | TokenKind::ONCE
                | TokenKind::BREAK
                | TokenKind::CONTINUE
        )
}

/// `switch [subject] NEWLINE INDENT case* DEDENT`
fn parse_switch(c: &mut Cursor) -> Result<Expr, ParseError> {
    let start = c.peek().span;
    c.expect(TokenKind::SWITCH, "'switch'")?;
    let subject = if c.at(TokenKind::NEWLINE) {
        None
    } else {
        Some(expr::parse_expression(c)?)
    };
    c.expect(TokenKind::NEWLINE, "newline after switch subject")?;
    c.expect(TokenKind::INDENT, "indented switch arms")?;
    let mut cases = Vec::new();
    loop {
        c.skip_newlines();
        if c.at(TokenKind::DEDENT) {
            c.bump();
            break;
        }
        if c.at(TokenKind::EOF) {
            return Err(c.err("unterminated switch: expected dedent".to_string()));
        }
        let case_start = c.peek().span;
        let pattern = if c.eat(TokenKind::RARROW).is_some() {
            // default arm: `=> body`
            None
        } else {
            let first = expr::parse_expression(c)?;
            let pat = if c.eat(TokenKind::COMMA).is_some() {
                let mut elts = vec![first];
                loop {
                    elts.push(expr::parse_expression(c)?);
                    if c.eat(TokenKind::COMMA).is_some() {
                        continue;
                    }
                    break;
                }
                let pstart = elts[0].span();
                let pend = elts.last().map(|e| e.span()).unwrap_or(pstart);
                Expr::Tuple(Tuple {
                    elts,
                    ctx: ExprCtx::Load,
                    span: spanned(pstart, pend),
                })
            } else {
                first
            };
            c.expect(TokenKind::RARROW, "'=>' after switch pattern")?;
            Some(pat)
        };
        let body = parse_local_block(c)?;
        let case_end = c.prev_end();
        cases.push(Case {
            body,
            pattern,
            span: spanned(case_start, case_end),
        });
    }
    let end = c.prev_end();
    Ok(Expr::Switch(Box::new(Switch {
        cases,
        subject,
        span: spanned(start, end),
    })))
}

fn parse_local_block(c: &mut Cursor) -> Result<Vec<Stmt>, ParseError> {
    if c.eat(TokenKind::NEWLINE).is_some() {
        c.expect(TokenKind::INDENT, "indented block after newline")?;
        let mut stmts = Vec::new();
        loop {
            c.skip_newlines();
            if c.at(TokenKind::DEDENT) {
                c.bump();
                return Ok(stmts);
            }
            if c.at(TokenKind::EOF) {
                return Err(c.err("unterminated block: expected dedent".to_string()));
            }
            stmts.extend(parse_statement(c)?);
        }
    } else {
        // inline block: a single statement on the same line
        parse_statement(c)
    }
}
