// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `pyne::lexer` — a port of PYNE's Pine Script v6 lexer.
//!
//! Source of truth: `pynescript/src/pynescript/ast/grammar/antlr4/resource/
//! PinescriptLexer.g4` and `PinescriptLexerBase.py`. The implementation
//! deliberately mirrors the Python structure (pending-token queue,
//! one-token `following` lookahead, start-of-input bootstrap, synthetic
//! INDENT/DEDENT) so traces can be diffed against `tests/golden/lexer/*.json`.
//!
//! ## Input normalization
//!
//! `Lexer::new` replaces `\r\n` and lone `\r` with `\n`. All spans and offsets
//! refer to the *normalized* source. Parity is only defined on normalized
//! text; `Span` columns count Unicode scalar values (chars), not bytes,
//! matching ANTLR Python columns.
//!
//! ## Channels
//!
//! `0` = default (parser-visible), `1` = hidden (WS, joined newlines, hidden
//! string original), `2` = comment. All channels appear in the emitted
//! stream; the parser filters later. Channel numbers match ANTLR's.
//!
//! Synthetic tokens carry `<INDENT>` / `<DEDENT>` / `<NEWLINE>` / `<EOF>`
//! text and a zero-width span at the base token's position, mirroring the
//! Python `<NAME>` placeholder behavior.

mod scan;
mod token;
mod unicode;

pub use token::{Channel, LexError, LexErrorKind, Span, Token, TokenKind};

use scan::{RawToken, Scanner};
use std::borrow::Cow;
use std::collections::VecDeque;

const TAB_WIDTH: u32 = 4;
const INDENT_WIDTH: u32 = 4;

/// Tokens that keep a newline joined onto the previous logical line.
/// Verbatim from `PinescriptLexerBase._operator_types`.
const OP_TOKENS: &[TokenKind] = &[
    TokenKind::AND,
    TokenKind::COLON,
    TokenKind::COLONEQUAL,
    TokenKind::COMMA,
    TokenKind::EQEQUAL,
    TokenKind::EQUAL,
    TokenKind::GREATER,
    TokenKind::GREATEREQUAL,
    TokenKind::LESS,
    TokenKind::LESSEQUAL,
    TokenKind::MINEQUAL,
    TokenKind::MINUS,
    TokenKind::NOT,
    TokenKind::NOTEQUAL,
    TokenKind::OR,
    TokenKind::PERCENT,
    TokenKind::PERCENTEQUAL,
    TokenKind::PLUS,
    TokenKind::PLUSEQUAL,
    TokenKind::QUESTION,
    TokenKind::SLASH,
    TokenKind::SLASHEQUAL,
    TokenKind::STAR,
    TokenKind::STAREQUAL,
    TokenKind::AMP,
    TokenKind::PIPE,
    TokenKind::CARET,
    TokenKind::LSHIFT,
    TokenKind::RSHIFT,
    TokenKind::TILDE,
];

/// `OP_TOKENS ∪ {DOT, LPAR, LSQB, TO, BY, IN}` — permits a newline after a
/// block header at a non-multiple-of-4 indent without an error.
const LINE_JOIN: &[TokenKind] = &[
    TokenKind::DOT,
    TokenKind::LPAR,
    TokenKind::LSQB,
    TokenKind::TO,
    TokenKind::BY,
    TokenKind::IN,
];

fn is_op(kind: TokenKind) -> bool {
    OP_TOKENS.contains(&kind)
}

fn is_line_join(kind: TokenKind) -> bool {
    LINE_JOIN.contains(&kind) || is_op(kind)
}

fn is_block_header(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::IF | TokenKind::FOR | TokenKind::WHILE | TokenKind::ONCE | TokenKind::ELSE
    )
}

/// Indentation width of a run of `WS` text: space = 1, tab = `TAB_WIDTH`,
/// form feed resets to 0.
fn indent_len(ws: &str) -> u32 {
    let mut len = 0u32;
    for c in ws.chars() {
        match c {
            ' ' => len += 1,
            '\t' => len += TAB_WIDTH,
            '\x0c' => len = 0,
            _ => {}
        }
    }
    len
}

/// The Pine Script lexer. See module docs. Create with [`Lexer::new`], then
/// pull tokens with [`Lexer::next_token`], or drain everything with
/// [`Lexer::tokenize`].
///
/// Never panics on any input; malformed input yields `TokenKind::ERROR_TOKEN`
/// and entries in [`Lexer::diagnostics`].
pub struct Lexer {
    scanner: Scanner,
    pending: VecDeque<Token>,
    current: Option<RawToken>,
    following: Option<RawToken>,
    indent_stack: Vec<u32>,
    num_opens: u32,
    num_sq_brackets: u32,
    last_token_any: Option<TokenKind>,
    last_default_token: Option<TokenKind>,
    /// The last token pushed to `pending` (used for the start-of-input
    /// leading-WS check). Cloned; small and rare.
    last_pushed: Option<Token>,
    input_started: bool,
    block_header_open: bool,
    diagnostics: Vec<LexError>,
    eof_seen: Option<(u32, u32)>,
    eof_token: Option<Token>,
}

impl Lexer {
    /// Create a lexer over `src`. `\r\n` and lone `\r` are normalized to `\n`
    /// first; spans refer to the normalized text.
    pub fn new(src: &str) -> Self {
        let normalized = normalize_newlines(src);
        Lexer {
            scanner: Scanner::new(normalized.into_owned()),
            pending: VecDeque::new(),
            current: None,
            following: None,
            indent_stack: Vec::new(),
            num_opens: 0,
            num_sq_brackets: 0,
            last_token_any: None,
            last_default_token: None,
            last_pushed: None,
            input_started: false,
            block_header_open: false,
            diagnostics: Vec::new(),
            eof_seen: None,
            eof_token: None,
        }
    }

    /// Diagnostics collected so far (never thrown).
    pub fn diagnostics(&self) -> &[LexError] {
        &self.diagnostics
    }

    /// Next token; the stream always terminates in a single `EOF` token.
    /// Repeated calls after EOF keep returning it.
    pub fn next_token(&mut self) -> Token {
        if let Some(eof) = &self.eof_token {
            return eof.clone();
        }
        if self.pending.is_empty() {
            self.check_fill();
        }
        self.pending.pop_front().unwrap_or_else(|| self.make_eof())
    }

    /// Drain all tokens (including hidden/comment channels and EOF).
    pub fn tokens(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        loop {
            let t = self.next_token();
            let done = t.kind == TokenKind::EOF;
            out.push(t);
            if done {
                break;
            }
        }
        out
    }

    /// Drain the stream; `Err` if any diagnostic was recorded. The token
    /// stream is always available via [`Lexer::next_token`]/[`Lexer::tokens`]
    /// regardless.
    pub fn tokenize(mut self) -> Result<Vec<Token>, Vec<LexError>> {
        let tokens = self.tokens();
        if self.diagnostics.is_empty() {
            Ok(tokens)
        } else {
            Err(self.diagnostics)
        }
    }

    // ---- internals -------------------------------------------------------

    fn text_of(&self, raw: &RawToken) -> &str {
        &self.scanner.src()[raw.start..raw.end]
    }

    fn raw_token(&self, raw: &RawToken) -> Token {
        Token {
            kind: raw.kind,
            text: self.text_of(raw).to_string(),
            span: Span {
                start: raw.start,
                end: raw.end,
                line: raw.line,
                column: raw.col,
            },
            channel: raw.channel,
        }
    }

    fn synthetic(&self, kind: TokenKind, text: &str, base: &RawToken, channel: Channel) -> Token {
        // Synthetic tokens are zero-width at the base token's start,
        // mirroring ANTLR's `stop = start - 1` clones.
        Token {
            kind,
            text: text.to_string(),
            span: Span::zero_width_at(base.start, base.line, base.col),
            channel,
        }
    }

    fn make_eof(&mut self) -> Token {
        if let Some(t) = &self.eof_token {
            return t.clone();
        }
        let (line, col) = self.eof_seen.unwrap_or((1, 0));
        let off = self.scanner.src().len();
        let tok = Token {
            kind: TokenKind::EOF,
            text: "<EOF>".to_string(),
            span: Span {
                start: off,
                end: off,
                line,
                column: col,
            },
            channel: Channel::Default,
        };
        self.eof_token = Some(tok.clone());
        tok
    }

    fn push_pending(&mut self, tok: Token) {
        self.last_token_any = Some(tok.kind);
        if tok.channel == Channel::Default {
            self.last_default_token = Some(tok.kind);
            if is_block_header(tok.kind) {
                self.block_header_open = true;
            }
        }
        self.last_pushed = Some(tok.clone());
        self.pending.push_back(tok);
    }

    fn push_raw(&mut self, raw: &RawToken) {
        let tok = self.raw_token(raw);
        self.push_pending(tok);
    }

    fn push_raw_as(&mut self, raw: &RawToken, channel: Channel) {
        let mut tok = self.raw_token(raw);
        tok.channel = channel;
        self.push_pending(tok);
    }

    fn set_next_internal(&mut self) {
        self.current = match self.following.take() {
            Some(t) => Some(t),
            None => Some(self.scanner.next_token()),
        };
        match self.current {
            Some(t) if t.kind == TokenKind::EOF => self.following = Some(t),
            _ => self.following = Some(self.scanner.next_token()),
        }
    }

    fn check_fill(&mut self) {
        if self.last_token_any == Some(TokenKind::EOF) {
            return; // already finished; next_token() falls back to EOF
        }
        self.set_next_internal();
        if !self.input_started {
            self.handle_start_of_input();
        }
        let Some(cur) = self.current else { return };
        match cur.kind {
            TokenKind::LPAR => {
                self.num_opens = self.num_opens.saturating_add(1);
                self.push_raw(&cur);
            }
            TokenKind::LSQB => {
                self.num_sq_brackets = self.num_sq_brackets.saturating_add(1);
                self.push_raw(&cur);
            }
            TokenKind::RPAR => {
                self.num_opens = self.num_opens.saturating_sub(1);
                self.push_raw(&cur);
            }
            TokenKind::RSQB => {
                self.num_sq_brackets = self.num_sq_brackets.saturating_sub(1);
                self.push_raw(&cur);
            }
            TokenKind::NEWLINE => self.handle_newline(cur),
            TokenKind::STRING => self.handle_string(&cur),
            TokenKind::ERROR_TOKEN => {
                self.diagnostics.push(LexError {
                    kind: LexErrorKind::Syntax,
                    message: format!("token recognition error at: '{}'", self.text_of(&cur)),
                    span: Span {
                        start: cur.start,
                        end: cur.end,
                        line: cur.line,
                        column: cur.col,
                    },
                });
                self.push_raw(&cur);
            }
            TokenKind::EOF => self.handle_eof(cur),
            _ => self.push_raw(&cur),
        }
    }

    /// Mirror of `PinescriptLexerBase._handleStartOfInputIfNecessary`.
    fn handle_start_of_input(&mut self) {
        self.input_started = true;
        self.indent_stack.push(0);
        loop {
            let Some(cur) = self.current else { return };
            if cur.kind == TokenKind::EOF {
                return;
            }
            if cur.channel == Channel::Default {
                if cur.kind == TokenKind::NEWLINE {
                    self.push_raw_as(&cur, Channel::Hidden);
                    self.set_next_internal();
                    continue;
                }
                // First default-channel, non-NEWLINE token: check leading indent.
                if let Some(prev) = &self.last_pushed {
                    if prev.kind == TokenKind::WS && indent_len(&prev.text) != 0 {
                        self.diagnostics.push(LexError {
                            kind: LexErrorKind::Indentation,
                            message: "first statement indented".to_string(),
                            span: Span {
                                start: cur.start,
                                end: cur.end,
                                line: cur.line,
                                column: cur.col,
                            },
                        });
                        let tok = self.synthetic(
                            TokenKind::INDENT,
                            "first statement indented",
                            &cur,
                            Channel::Default,
                        );
                        self.push_pending(tok);
                    }
                }
                return;
            }
            self.push_raw(&cur);
            self.set_next_internal();
        }
    }

    /// Mirror of `PinescriptLexerBase._handle_NEWLINE_token`.
    fn handle_newline(&mut self, nl: RawToken) {
        // 1. Join condition: inside brackets, or after an operator / continuation token.
        if self.num_opens > 0
            || self.num_sq_brackets > 0
            || self.last_default_token.is_some_and(|k| {
                is_op(k) || matches!(k, TokenKind::TO | TokenKind::BY | TokenKind::IN)
            })
        {
            self.push_raw_as(&nl, Channel::Hidden);
            return;
        }

        // 2. Look across a single WS token if present.
        let mut ws_tok: Option<RawToken> = None;
        let mut f_kind = self.following.map(|t| t.kind).unwrap_or(TokenKind::EOF);
        if f_kind == TokenKind::WS {
            let ws = self.following.expect("checked above");
            self.set_next_internal(); // current := WS, following := token after WS
            f_kind = self.following.map(|t| t.kind).unwrap_or(TokenKind::EOF);
            ws_tok = Some(ws);
        }
        let f_tok = self.following;
        self.newline_after_lookahead(nl, ws_tok, f_kind, f_tok);
    }

    fn newline_after_lookahead(
        &mut self,
        nl: RawToken,
        ws: Option<RawToken>,
        f_kind: TokenKind,
        f_tok: Option<RawToken>,
    ) {
        // 3. Blank line or comment line → the newline is hidden.
        if f_kind == TokenKind::NEWLINE || f_kind == TokenKind::COMMENT {
            self.push_raw_as(&nl, Channel::Hidden);
            if let Some(ws) = ws {
                self.push_raw(&ws);
            }
            return;
        }

        if let Some(ws) = ws {
            let base = f_tok.unwrap_or(ws);
            let ws_text = self.text_of(&ws).to_string();
            let indent = if f_kind == TokenKind::EOF {
                0
            } else {
                indent_len(&ws_text)
            };
            if indent % INDENT_WIDTH == 0 {
                // 4a. Legal block indentation.
                self.block_header_open = false;
                self.push_raw(&nl);
                self.push_raw(&ws);
                self.insert_indent_or_dedent(indent, &base);
            } else if self.block_header_open && !is_line_join(f_kind) {
                // 4b. Misaligned body of a block header.
                self.diagnostics.push(LexError {
                    kind: LexErrorKind::Indentation,
                    message: "indentation is not a multiple of 4".to_string(),
                    span: Span {
                        start: base.start,
                        end: base.end,
                        line: base.line,
                        column: base.col,
                    },
                });
                let tok = self.synthetic(
                    TokenKind::ERROR_TOKEN,
                    "indentation is not a multiple of 4",
                    &base,
                    Channel::Default,
                );
                self.push_pending(tok);
            } else {
                // 4c. Wrapped continuation line at a non-multiple-of-4 indent.
                self.push_raw_as(&nl, Channel::Hidden);
                self.push_raw(&ws);
            }
            return;
        }

        // 5. No WS: the next line starts at column 0.
        self.block_header_open = false;
        self.push_raw(&nl);
        let base = f_tok.expect("following is always set to at least EOF");
        self.insert_indent_or_dedent(0, &base);
    }

    fn insert_indent_or_dedent(&mut self, indent: u32, base: &RawToken) {
        let prev = *self
            .indent_stack
            .last()
            .expect("indent stack starts with 0");
        if indent > prev {
            let tok = self.synthetic(TokenKind::INDENT, "<INDENT>", base, Channel::Default);
            self.push_pending(tok);
            self.indent_stack.push(indent);
            return;
        }
        while indent < *self.indent_stack.last().expect("indent stack non-empty") {
            self.indent_stack.pop();
            let top = *self.indent_stack.last().expect("indent stack non-empty");
            if indent <= top {
                let tok = self.synthetic(TokenKind::DEDENT, "<DEDENT>", base, Channel::Default);
                self.push_pending(tok);
            } else {
                self.diagnostics.push(LexError {
                    kind: LexErrorKind::Indentation,
                    message: "inconsistent dedent".to_string(),
                    span: Span {
                        start: base.start,
                        end: base.end,
                        line: base.line,
                        column: base.col,
                    },
                });
                let tok = self.synthetic(
                    TokenKind::ERROR_TOKEN,
                    "inconsistent dedent",
                    base,
                    Channel::Default,
                );
                self.push_pending(tok);
            }
        }
    }

    /// Mirror of `PinescriptLexerBase._handle_STRING_token`.
    fn handle_string(&mut self, cur: &RawToken) {
        let text = self.text_of(cur).to_string();
        if text.starts_with("\"\"\"") || text.starts_with("'''") {
            self.push_raw(cur); // triple-quoted: verbatim
            return;
        }
        if !text.contains('\n') && !text.contains('\r') {
            self.push_raw(cur);
            return;
        }
        // 1) collapse runs of newlines into one
        let mut t1 = String::with_capacity(text.len());
        let mut last_was_nl = false;
        for c in text.chars() {
            if c == '\n' {
                if !last_was_nl {
                    t1.push('\n');
                }
                last_was_nl = true;
            } else {
                last_was_nl = false;
                t1.push(c);
            }
        }
        // 2) strip `\n` + following whitespace entirely
        let mut t2 = String::with_capacity(t1.len());
        let mut it = t1.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\n' && it.peek().is_some_and(|c| c.is_whitespace()) {
                while it.peek().is_some_and(|c| c.is_whitespace()) {
                    it.next();
                }
                continue;
            }
            t2.push(c);
        }
        if t2 == text {
            self.push_raw(cur);
            return;
        }
        // Visible token with the rewritten text…
        let mut tok = self.raw_token(cur);
        tok.text = t2;
        self.push_pending(tok);
        // …followed by the original, hidden.
        self.push_raw_as(cur, Channel::Hidden);
    }

    fn handle_eof(&mut self, eof: RawToken) {
        self.eof_seen = Some((eof.line, eof.col));
        if let Some(last) = self.last_default_token {
            if last != TokenKind::NEWLINE && last != TokenKind::DEDENT {
                let tok = self.synthetic(TokenKind::NEWLINE, "<NEWLINE>", &eof, Channel::Default);
                self.push_pending(tok);
            }
            self.insert_indent_or_dedent(0, &eof);
        }
        let tok = self.synthetic(TokenKind::EOF, "<EOF>", &eof, Channel::Default);
        self.push_pending(tok);
    }
}

fn normalize_newlines(src: &str) -> Cow<'_, str> {
    if !src.contains('\r') {
        return Cow::Borrowed(src);
    }
    let mut out = String::with_capacity(src.len());
    let mut iter = src.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '\r' {
            if iter.peek() == Some(&'\n') {
                iter.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}
