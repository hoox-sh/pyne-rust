// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Token types for the pyne lexer.
//!
//! `TokenKind` variant names are exactly the grammar rule names in
//! `PinescriptLexer.g4` (SCREAMING_SNAKE) — deliberate, for 1:1 audit and
//! golden parity via `TokenKind::name()`. Do not rename them.

/// ANTLR channel ids used by the golden dumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Channel {
    /// ANTLR `DEFAULT_CHANNEL`.
    Default = 0,
    /// ANTLR `HIDDEN_CHANNEL` — whitespace, joined newlines, hidden string originals.
    Hidden = 1,
    /// ANTLR `COMMENT_CHANNEL` — `//`, block comments, `#` comments, backtick runs.
    Comment = 2,
}

impl Channel {
    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Half-open byte span into the (LF-normalized) source, plus 1-based line and
/// 0-based column counted in Unicode scalar values (chars), matching ANTLR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub column: u32,
}

impl Span {
    /// Zero-width span at a token's start position (synthetic tokens).
    pub(crate) fn zero_width_at(start: usize, line: u32, column: u32) -> Self {
        Span {
            start,
            end: start,
            line,
            column,
        }
    }
}

/// Every token the lexer can emit. Variant names match the grammar rules
/// (`SCREAMING_SNAKE`, deliberately — parity with the goldens compares
/// [`TokenKind::name()`] strings, and audits against the `.g4` stay mechanical).
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    // Synthetic (grammar `tokens { INDENT, DEDENT }` + ANTLR's EOF)
    INDENT,
    DEDENT,
    // Keywords (28)
    AND,
    AS,
    BREAK,
    BY,
    CONST,
    CONTINUE,
    ELSE,
    ENUM,
    EXPORT,
    FALSE,
    FOR,
    IF,
    IMPORT,
    IN,
    INPUT,
    METHOD,
    NOT,
    ONCE,
    OR,
    SERIES,
    SIMPLE,
    SWITCH,
    TO,
    TYPE,
    TRUE,
    VAR,
    VARIP,
    WHILE,
    // Punctuation and operators (33)
    LPAR,
    RPAR,
    LSQB,
    RSQB,
    LSHIFT,
    RSHIFT,
    LESSEQUAL,
    GREATEREQUAL,
    EQEQUAL,
    NOTEQUAL,
    LESS,
    GREATER,
    EQUAL,
    RARROW,
    DOT,
    COMMA,
    COLON,
    QUESTION,
    TILDE,
    AMP,
    PIPE,
    CARET,
    PLUS,
    MINUS,
    STAR,
    SLASH,
    PERCENT,
    PLUSEQUAL,
    MINEQUAL,
    STAREQUAL,
    SLASHEQUAL,
    PERCENTEQUAL,
    COLONEQUAL,
    // Common
    NAME,
    NUMBER,
    STRING,
    COLOR,
    NEWLINE,
    // Whitespace / comments / misc
    WS,
    COMMENT,
    UNICODE_NOISE,
    ERROR_TOKEN,
    // End of input
    EOF,
}

impl TokenKind {
    /// The golden `type` string for this token; exactly the grammar rule name
    /// (or `EOF`). Parity compares this identity, never the discriminant.
    pub fn name(self) -> &'static str {
        match self {
            TokenKind::INDENT => "INDENT",
            TokenKind::DEDENT => "DEDENT",
            TokenKind::AND => "AND",
            TokenKind::AS => "AS",
            TokenKind::BREAK => "BREAK",
            TokenKind::BY => "BY",
            TokenKind::CONST => "CONST",
            TokenKind::CONTINUE => "CONTINUE",
            TokenKind::ELSE => "ELSE",
            TokenKind::ENUM => "ENUM",
            TokenKind::EXPORT => "EXPORT",
            TokenKind::FALSE => "FALSE",
            TokenKind::FOR => "FOR",
            TokenKind::IF => "IF",
            TokenKind::IMPORT => "IMPORT",
            TokenKind::IN => "IN",
            TokenKind::INPUT => "INPUT",
            TokenKind::METHOD => "METHOD",
            TokenKind::NOT => "NOT",
            TokenKind::ONCE => "ONCE",
            TokenKind::OR => "OR",
            TokenKind::SERIES => "SERIES",
            TokenKind::SIMPLE => "SIMPLE",
            TokenKind::SWITCH => "SWITCH",
            TokenKind::TO => "TO",
            TokenKind::TYPE => "TYPE",
            TokenKind::TRUE => "TRUE",
            TokenKind::VAR => "VAR",
            TokenKind::VARIP => "VARIP",
            TokenKind::WHILE => "WHILE",
            TokenKind::LPAR => "LPAR",
            TokenKind::RPAR => "RPAR",
            TokenKind::LSQB => "LSQB",
            TokenKind::RSQB => "RSQB",
            TokenKind::LSHIFT => "LSHIFT",
            TokenKind::RSHIFT => "RSHIFT",
            TokenKind::LESSEQUAL => "LESSEQUAL",
            TokenKind::GREATEREQUAL => "GREATEREQUAL",
            TokenKind::EQEQUAL => "EQEQUAL",
            TokenKind::NOTEQUAL => "NOTEQUAL",
            TokenKind::LESS => "LESS",
            TokenKind::GREATER => "GREATER",
            TokenKind::EQUAL => "EQUAL",
            TokenKind::RARROW => "RARROW",
            TokenKind::DOT => "DOT",
            TokenKind::COMMA => "COMMA",
            TokenKind::COLON => "COLON",
            TokenKind::QUESTION => "QUESTION",
            TokenKind::TILDE => "TILDE",
            TokenKind::AMP => "AMP",
            TokenKind::PIPE => "PIPE",
            TokenKind::CARET => "CARET",
            TokenKind::PLUS => "PLUS",
            TokenKind::MINUS => "MINUS",
            TokenKind::STAR => "STAR",
            TokenKind::SLASH => "SLASH",
            TokenKind::PERCENT => "PERCENT",
            TokenKind::PLUSEQUAL => "PLUSEQUAL",
            TokenKind::MINEQUAL => "MINEQUAL",
            TokenKind::STAREQUAL => "STAREQUAL",
            TokenKind::SLASHEQUAL => "SLASHEQUAL",
            TokenKind::PERCENTEQUAL => "PERCENTEQUAL",
            TokenKind::COLONEQUAL => "COLONEQUAL",
            TokenKind::NAME => "NAME",
            TokenKind::NUMBER => "NUMBER",
            TokenKind::STRING => "STRING",
            TokenKind::COLOR => "COLOR",
            TokenKind::NEWLINE => "NEWLINE",
            TokenKind::WS => "WS",
            TokenKind::COMMENT => "COMMENT",
            TokenKind::UNICODE_NOISE => "UNICODE_NOISE",
            TokenKind::ERROR_TOKEN => "ERROR_TOKEN",
            TokenKind::EOF => "EOF",
        }
    }
}

/// One lexed token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Source slice text; synthetic tokens use `<NAME>` placeholders
    /// (`<INDENT>`, `<DEDENT>`, `<NEWLINE>`, `<EOF>`, or a diagnostic message).
    pub text: String,
    pub span: Span,
    pub channel: Channel,
}

/// How the lexer failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexErrorKind {
    /// A character sequence no rule accepts (ANTLR `ERROR_TOKEN`, e.g. a lone `#`).
    Syntax,
    /// An indentation rule was violated (bad dedent, non-multiple indent after a block header).
    Indentation,
}

/// A diagnostic. The `message` strings mirror `PinescriptLexerBase.py` exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub message: String,
    pub span: Span,
}
