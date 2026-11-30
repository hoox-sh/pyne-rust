// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Raw (protocol-free) scanner: the mechanical "next longest match" pass.
//!
//! Mirrors what the ANTLR-generated `PinescriptLexer` does before the
//! `PinescriptLexerBase` protocol rewrites the stream: it finds the next raw
//! token with no indentation or channel logic. Positions are char-based
//! internally; spans surface byte offsets into the (LF-normalized) source.

use super::token::{Channel, TokenKind};
use super::unicode::{is_id_continue, is_id_start};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawToken {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub col: u32,
    pub channel: Channel,
}

pub(crate) struct Scanner {
    src: String,
    chars: Vec<char>,
    /// byte offset of `chars[i]`; `offsets[chars.len()] == src.len()`.
    offsets: Vec<usize>,
    pos: usize,
    line: u32,
    col: u32,
}

const NOISE: &[(char, char)] = &[
    ('\u{2190}', '\u{2193}'),
    ('\u{21D0}', '\u{21D3}'),
    ('\u{2022}', '\u{2022}'),
    ('\u{00B7}', '\u{00B7}'),
    ('\u{2013}', '\u{2013}'),
    ('\u{2014}', '\u{2014}'),
    ('\u{2018}', '\u{2019}'),
    ('\u{201C}', '\u{201D}'),
];

impl Scanner {
    pub(crate) fn new(src: String) -> Self {
        let mut chars = Vec::with_capacity(src.len());
        let mut offsets = Vec::with_capacity(src.len() + 1);
        for (i, c) in src.char_indices() {
            offsets.push(i);
            chars.push(c);
        }
        offsets.push(src.len());
        Scanner {
            src,
            chars,
            offsets,
            pos: 0,
            line: 1,
            col: 0,
        }
    }

    pub(crate) fn src(&self) -> &str {
        &self.src
    }

    #[inline]
    fn byte(&self, pos: usize) -> usize {
        self.offsets[pos]
    }

    #[inline]
    fn char_at(&self, rel: usize) -> Option<char> {
        self.chars.get(self.pos + rel).copied()
    }

    #[inline]
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn at(&self, s: &str) -> bool {
        self.src[self.byte(self.pos)..].starts_with(s)
    }

    #[inline]
    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 0;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn bump_n(&mut self, n: usize) {
        for _ in 0..n {
            self.bump();
        }
    }

    /// Byte offset of absolute char index `i`.
    #[inline]
    fn abs_byte(&self, i: usize) -> usize {
        self.offsets[i]
    }

    /// Consume until (not including) the next `\n` or end of input.
    fn consume_to_eol(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' {
                break;
            }
            self.bump();
        }
    }

    /// Consume until the absolute char index `end` is reached.
    fn consume_to(&mut self, end: usize) {
        while self.pos < end {
            self.bump();
        }
    }

    fn hex_run(&self, from: usize) -> usize {
        let mut n = 0;
        while self
            .chars
            .get(from + n)
            .is_some_and(|c| c.is_ascii_hexdigit())
        {
            n += 1;
        }
        n
    }

    fn is_hex_digit(c: char) -> bool {
        c.is_ascii_hexdigit()
    }

    fn is_bin_digit(c: char) -> bool {
        c == '0' || c == '1'
    }

    fn is_oct_digit(c: char) -> bool {
        ('0'..='7').contains(&c)
    }

    fn scan_digit_part(&self, mut i: usize, is_digit: fn(char) -> bool) -> usize {
        debug_assert!(is_digit(self.chars[i]));
        i += 1;
        loop {
            match self.chars.get(i) {
                Some(&c) if is_digit(c) => i += 1,
                Some(&'_') if self.chars.get(i + 1).is_some_and(|c| is_digit(*c)) => i += 2,
                _ => break,
            }
        }
        i
    }

    /// End index (exclusive) of the number starting at `self.pos`.
    /// Caller guarantees the dispatch condition (starts with a digit, or `.` + digit).
    fn number_end(&self) -> usize {
        let i0 = self.pos;
        let ascii_digit = |c: char| c.is_ascii_digit();

        // Radix integers: 0x / 0b / 0o (no imaginary suffix; grammar excludes it).
        if self.chars[i0] == '0' {
            let radix = match self.chars.get(i0 + 1) {
                Some('x') | Some('X') => Some(Self::is_hex_digit as fn(char) -> bool),
                Some('b') | Some('B') => Some(Self::is_bin_digit as fn(char) -> bool),
                Some('o') | Some('O') => Some(Self::is_oct_digit as fn(char) -> bool),
                _ => None,
            };
            if let Some(is_d) = radix {
                let mut j = i0 + 2;
                let mut seen = false;
                loop {
                    match self.chars.get(j) {
                        Some(&c) if is_d(c) => {
                            j += 1;
                            seen = true;
                        }
                        Some(&'_') if self.chars.get(j + 1).is_some_and(|&c| is_d(c)) => {
                            j += 2;
                            seen = true;
                        }
                        _ => break,
                    }
                }
                if seen {
                    return j;
                }
                // else: `0x` with no digits is really DEC_INTEGER `0` + NAME, handled below.
            }
        }

        let mut i = i0;
        if self.chars[i] == '.' {
            // leading FRACTION: `.` DIGIT_PART
            i += 1;
            i = self.scan_digit_part(i, ascii_digit as fn(char) -> bool);
        } else {
            i = self.scan_digit_part(i, ascii_digit as fn(char) -> bool);
            if self.chars.get(i) == Some(&'.') {
                if self.chars.get(i + 1).is_some_and(|&c| c.is_ascii_digit()) {
                    i += 1;
                    i = self.scan_digit_part(i, ascii_digit as fn(char) -> bool);
                } else {
                    i += 1; // trailing-dot POINT_FLOAT, e.g. `2.`
                }
            }
        }
        // Optional exponent with ANTLR's backtrack rule (`1e` leaves `e` for NAME).
        if matches!(self.chars.get(i), Some('e') | Some('E')) {
            let mut j = i + 1;
            if matches!(self.chars.get(j), Some('+') | Some('-')) {
                j += 1;
            }
            if self.chars.get(j).is_some_and(|&c| c.is_ascii_digit()) {
                i = self.scan_digit_part(j, ascii_digit as fn(char) -> bool);
            }
        }
        // Optional imaginary suffix
        if matches!(self.chars.get(i), Some('j') | Some('J')) {
            i += 1;
        }
        i
    }

    /// Try to match a string starting at `self.pos`.
    /// Returns the char index just past the closing quote, or `None` if unterminated.
    fn string_end(&self) -> Option<usize> {
        let q = self.chars[self.pos];
        let triple =
            self.chars.get(self.pos + 1) == Some(&q) && self.chars.get(self.pos + 2) == Some(&q);
        if triple {
            if let Some(end) = self.triple_end(q) {
                return Some(end);
            }
            // Fall back to single-quote match at the same position
            // (ANTLR longest-match picks `""` out of `"""`).
            return self.single_end(q);
        }
        self.single_end(q)
    }

    fn single_end(&self, q: char) -> Option<usize> {
        let mut i = self.pos + 1;
        while i < self.chars.len() {
            let c = self.chars[i];
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                return Some(i + 1);
            }
            i += 1;
        }
        None
    }

    fn triple_end(&self, q: char) -> Option<usize> {
        let mut i = self.pos + 3;
        while i < self.chars.len() {
            let c = self.chars[i];
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q && self.chars.get(i + 1) == Some(&q) && self.chars.get(i + 2) == Some(&q) {
                return Some(i + 3);
            }
            i += 1;
        }
        None
    }

    fn keyword(name: &str) -> Option<TokenKind> {
        use TokenKind::*;
        Some(match name {
            "and" => AND,
            "as" => AS,
            "break" => BREAK,
            "by" => BY,
            "const" => CONST,
            "continue" => CONTINUE,
            "else" => ELSE,
            "enum" => ENUM,
            "export" => EXPORT,
            "false" => FALSE,
            "for" => FOR,
            "if" => IF,
            "import" => IMPORT,
            "in" => IN,
            "input" => INPUT,
            "method" => METHOD,
            "not" => NOT,
            "once" => ONCE,
            "or" => OR,
            "series" => SERIES,
            "simple" => SIMPLE,
            "switch" => SWITCH,
            "to" => TO,
            "type" => TYPE,
            "true" => TRUE,
            "var" => VAR,
            "varip" => VARIP,
            "while" => WHILE,
            _ => return None,
        })
    }

    /// Scan the next raw token. Never fails; anything unmatchable becomes a
    /// one-char `ERROR_TOKEN`, mirroring the grammar's catch-all.
    pub(crate) fn next_token(&mut self) -> RawToken {
        let start_pos = self.pos;
        let (line, col) = (self.line, self.col);

        let mk = |kind: TokenKind, channel: Channel, start_b: usize, end_b: usize| RawToken {
            kind,
            start: start_b,
            end: end_b,
            line,
            col,
            channel,
        };

        let Some(c) = self.peek() else {
            return RawToken {
                kind: TokenKind::EOF,
                start: self.byte(start_pos),
                end: self.byte(start_pos),
                line,
                col,
                channel: Channel::Default,
            };
        };

        // Newline (input is LF-normalized; `\r\n` never reaches us).
        if c == '\n' {
            self.bump();
            return mk(
                TokenKind::NEWLINE,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Whitespace: [ \t\f]+ (hidden)
        if c == ' ' || c == '\t' || c == '\x0c' {
            while matches!(self.peek(), Some(' ' | '\t' | '\x0c')) {
                self.bump();
            }
            return mk(
                TokenKind::WS,
                Channel::Hidden,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Comments and slashes
        if c == '/' {
            if self.at("//") {
                self.consume_to_eol();
                return mk(
                    TokenKind::COMMENT,
                    Channel::Comment,
                    self.byte(start_pos),
                    self.byte(self.pos),
                );
            }
            if self.at("/*") {
                // Find the closing delimiter (non-greedy, may span lines).
                let start_byte = self.byte(self.pos) + 2;
                if let Some(rel) = self.src[start_byte..].find("*/") {
                    let end_byte = start_byte + rel + 2;
                    let end_char = match self.offsets.binary_search(&end_byte) {
                        Ok(i) => i,
                        Err(i) => i,
                    };
                    self.consume_to(end_char);
                    return mk(
                        TokenKind::COMMENT,
                        Channel::Comment,
                        self.byte(start_pos),
                        self.byte(self.pos),
                    );
                }
                // No closing `*/`: the block-comment alternative fails and the
                // lexer falls back to SLASH (verified against PYNE).
                self.bump();
                return mk(
                    TokenKind::SLASH,
                    Channel::Default,
                    self.byte(start_pos),
                    self.byte(self.pos),
                );
            }
            if self.at("/=") {
                self.bump_n(2);
                return mk(
                    TokenKind::SLASHEQUAL,
                    Channel::Default,
                    self.byte(start_pos),
                    self.byte(self.pos),
                );
            }
            self.bump();
            return mk(
                TokenKind::SLASH,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Numbers before names (`0x..` shares no prefix with identifiers).
        if c.is_ascii_digit() || (c == '.' && self.char_at(1).is_some_and(|d| d.is_ascii_digit())) {
            let end = self.number_end();
            self.consume_to(end);
            return mk(
                TokenKind::NUMBER,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Names and keywords (Unicode).
        if is_id_start(c) {
            let mut end = start_pos + 1;
            while self.chars.get(end).is_some_and(|&c| is_id_continue(c)) {
                end += 1;
            }
            let kind = {
                let text = &self.src[self.byte(start_pos)..self.byte(end)];
                Self::keyword(text).unwrap_or(TokenKind::NAME)
            };
            self.consume_to(end);
            return mk(
                kind,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Hash: COLOR, hash-comment, or error.
        if c == '#' {
            let hex_run = self.hex_run(self.pos + 1);
            if hex_run >= 6 {
                let take = if hex_run >= 8 { 8 } else { 6 };
                self.bump_n(1 + take);
                return mk(
                    TokenKind::COLOR,
                    Channel::Default,
                    self.byte(start_pos),
                    self.byte(self.pos),
                );
            }
            match self.char_at(1) {
                None => {}
                Some('\n') => {}
                Some(c1)
                    if c1 == ' '
                        || c1 == '\t'
                        || c1 == '\x0c'
                        || (!c1.is_ascii_hexdigit() && c1 != '\r') =>
                {
                    // HASH_COMMENT → COMMENT channel
                    self.consume_to_eol();
                    return mk(
                        TokenKind::COMMENT,
                        Channel::Comment,
                        self.byte(start_pos),
                        self.byte(self.pos),
                    );
                }
                Some(_) => {}
            }
            self.bump();
            return mk(
                TokenKind::ERROR_TOKEN,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Backtick runs
        if c == '`' {
            while self.peek() == Some('`') {
                self.bump();
            }
            return mk(
                TokenKind::COMMENT,
                Channel::Comment,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Strings (single, double, triple-quoted)
        if c == '\'' || c == '"' {
            return match self.string_end() {
                Some(end) => {
                    let tok = mk(
                        TokenKind::STRING,
                        Channel::Default,
                        self.byte(start_pos),
                        self.abs_byte(end),
                    );
                    self.consume_to(end);
                    tok
                }
                None => {
                    // Unterminated: ERROR_TOKEN for the opening quote only,
                    // matching ANTLR's catch-all fallback.
                    self.bump();
                    mk(
                        TokenKind::ERROR_TOKEN,
                        Channel::Default,
                        self.byte(start_pos),
                        self.byte(self.pos),
                    )
                }
            };
        }

        // Two-character operators (maximal munch)
        const TWO: &[(&str, TokenKind)] = &[
            ("<<", TokenKind::LSHIFT),
            (">>", TokenKind::RSHIFT),
            ("<=", TokenKind::LESSEQUAL),
            (">=", TokenKind::GREATEREQUAL),
            ("==", TokenKind::EQEQUAL),
            ("!=", TokenKind::NOTEQUAL),
            ("+=", TokenKind::PLUSEQUAL),
            ("-=", TokenKind::MINEQUAL),
            ("*=", TokenKind::STAREQUAL),
            ("/=", TokenKind::SLASHEQUAL),
            ("%=", TokenKind::PERCENTEQUAL),
            (":=", TokenKind::COLONEQUAL),
            ("=>", TokenKind::RARROW),
        ];
        for (s, kind) in TWO {
            if self.at(s) {
                self.bump_n(2);
                return mk(
                    *kind,
                    Channel::Default,
                    self.byte(start_pos),
                    self.byte(self.pos),
                );
            }
        }

        // Single-character tokens
        let single = match c {
            '(' => Some(TokenKind::LPAR),
            ')' => Some(TokenKind::RPAR),
            '[' => Some(TokenKind::LSQB),
            ']' => Some(TokenKind::RSQB),
            '<' => Some(TokenKind::LESS),
            '>' => Some(TokenKind::GREATER),
            '=' => Some(TokenKind::EQUAL),
            '.' => Some(TokenKind::DOT),
            ',' => Some(TokenKind::COMMA),
            ':' => Some(TokenKind::COLON),
            '?' => Some(TokenKind::QUESTION),
            '~' => Some(TokenKind::TILDE),
            '&' => Some(TokenKind::AMP),
            '|' => Some(TokenKind::PIPE),
            '^' => Some(TokenKind::CARET),
            '+' => Some(TokenKind::PLUS),
            '-' => Some(TokenKind::MINUS),
            '*' => Some(TokenKind::STAR),
            '%' => Some(TokenKind::PERCENT),
            _ => None,
        };
        if let Some(kind) = single {
            self.bump();
            return mk(
                kind,
                Channel::Default,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Unicode-noise (hidden)
        if NOISE.iter().any(|&(lo, hi)| c >= lo && c <= hi) {
            self.bump();
            return mk(
                TokenKind::UNICODE_NOISE,
                Channel::Hidden,
                self.byte(start_pos),
                self.byte(self.pos),
            );
        }

        // Catch-all, like the grammar's `ERROR_TOKEN: .`
        self.bump();
        mk(
            TokenKind::ERROR_TOKEN,
            Channel::Default,
            self.byte(start_pos),
            self.byte(self.pos),
        )
    }
}
