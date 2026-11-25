# Slice 1 — Lexer Port Contract

Status: contract for slice 1b (Rust lexer). Slice 1a delivered this document,
the fixtures, and the PYNE golden token dumps.

Source of truth: `pynescript/src/pynescript/ast/grammar/antlr4/resource/PinescriptLexer.g4`
(grammar), `PinescriptLexerBase.py` (indent/channel protocol), and the
checked-in goldens under `tests/golden/lexer/` (observed behavior). If this
document and PYNE disagree, PYNE wins.

## 1. Token inventory

Rust enum: `TokenKind` in `pyne::lexer`. **Variant names are exactly the
grammar rule names** (SCREAMING_SNAKE). This is deliberate: the parity check
maps `TokenKind` ↔ golden `type` strings by identity, and audits against the
`.g4` are mechanical. Do not apply Rust naming conventions here.

Channels: `0` = default, `1` = hidden, `2` = comment (ANTLR numbering).

### 1.1 Synthetic (from `tokens { }` and ANTLR's EOF)

| Grammar source | Rust variant | Channel | Notes |
| --- | --- | --- | --- |
| `INDENT` (`tokens{}`) | `INDENT` | default | Synthetic. Text is `<INDENT>`, zero-width span at the trigger token's start. |
| `DEDENT` (`tokens{}`) | `DEDENT` | default | Synthetic. Text is `<DEDENT>`, zero-width span at the trigger token's start. |
| ANTLR `Token.EOF` (-1) | `EOF` | default | Text is `<EOF>`. Golden `type` is `EOF`. Ends every stream. |

### 1.2 Keywords (28) — all default channel, text = lowercase literal

| Grammar rule | Literal | Rust variant |
| --- | --- | --- |
| `AND: 'and'` | `and` | `AND` |
| `AS: 'as'` | `as` | `AS` |
| `BREAK: 'break'` | `break` | `BREAK` |
| `BY: 'by'` | `by` | `BY` |
| `CONST: 'const'` | `const` | `CONST` |
| `CONTINUE: 'continue'` | `continue` | `CONTINUE` |
| `ELSE: 'else'` | `else` | `ELSE` |
| `ENUM: 'enum'` | `enum` | `ENUM` |
| `EXPORT: 'export'` | `export` | `EXPORT` |
| `FALSE: 'false'` | `false` | `FALSE` |
| `FOR: 'for'` | `for` | `FOR` |
| `IF: 'if'` | `if` | `IF` |
| `IMPORT: 'import'` | `import` | `IMPORT` |
| `IN: 'in'` | `in` | `IN` |
| `INPUT: 'input'` | `input` | `INPUT` |
| `METHOD: 'method'` | `method` | `METHOD` |
| `NOT: 'not'` | `not` | `NOT` |
| `ONCE: 'once'` | `once` | `ONCE` |
| `OR: 'or'` | `or` | `OR` |
| `SERIES: 'series'` | `series` | `SERIES` |
| `SIMPLE: 'simple'` | `simple` | `SIMPLE` |
| `SWITCH: 'switch'` | `switch` | `SWITCH` |
| `TO: 'to'` | `to` | `TO` |
| `TYPE: 'type'` | `type` | `TYPE` |
| `TRUE: 'true'` | `true` | `TRUE` |
| `VAR: 'var'` | `var` | `VAR` |
| `VARIP: 'varip'` | `varip` | `VARIP` |
| `WHILE: 'while'` | `while` | `WHILE` |

### 1.3 Punctuation and operators (33) — all default channel

| Grammar rule | Literal | Rust variant |
| --- | --- | --- |
| `LPAR` | `(` | `LPAR` |
| `RPAR` | `)` | `RPAR` |
| `LSQB` | `[` | `LSQB` |
| `RSQB` | `]` | `RSQB` |
| `LSHIFT` | `<<` | `LSHIFT` |
| `RSHIFT` | `>>` | `RSHIFT` |
| `LESSEQUAL` | `<=` | `LESSEQUAL` |
| `GREATEREQUAL` | `>=` | `GREATEREQUAL` |
| `EQEQUAL` | `==` | `EQEQUAL` |
| `NOTEQUAL` | `!=` | `NOTEQUAL` |
| `LESS` | `<` | `LESS` |
| `GREATER` | `>` | `GREATER` |
| `EQUAL` | `=` | `EQUAL` |
| `RARROW` | `=>` | `RARROW` |
| `DOT` | `.` | `DOT` |
| `COMMA` | `,` | `COMMA` |
| `COLON` | `:` | `COLON` |
| `QUESTION` | `?` | `QUESTION` |
| `TILDE` | `~` | `TILDE` |
| `AMP` | `&` | `AMP` |
| `PIPE` | `\|` | `PIPE` |
| `CARET` | `^` | `CARET` |
| `PLUS` | `+` | `PLUS` |
| `MINUS` | `-` | `MINUS` |
| `STAR` | `*` | `STAR` |
| `SLASH` | `/` | `SLASH` |
| `PERCENT` | `%` | `PERCENT` |
| `PLUSEQUAL` | `+=` | `PLUSEQUAL` |
| `MINEQUAL` | `-=` | `MINEQUAL` |
| `STAREQUAL` | `*=` | `STAREQUAL` |
| `SLASHEQUAL` | `/=` | `SLASHEQUAL` |
| `PERCENTEQUAL` | `%=` | `PERCENTEQUAL` |
| `COLONEQUAL` | `:=` | `COLONEQUAL` |

Multi-char operators must win longest-match (ANTLR does this by the
"Multi-char ops first" rule order): `<<` `>>` `<=` `>=` `==` `!=` `+=` `-=`
`*=` `/=` `%=` `:=` `=>` are single tokens, never two.

### 1.4 Common (default channel)

| Grammar rule | Rust variant | Text | Notes |
| --- | --- | --- | --- |
| `NAME: ID_START ID_CONTINUE*` | `NAME` | as written | `ID_START` = `\p{L}_`, `ID_CONTINUE` = `\p{L}\p{Nd}_` (Unicode, code-point semantics) |
| `NUMBER: NUMBER_LITERAL` | `NUMBER` | as written | See fragments §1.7. `0x10`, `0b1010`, `0o777`, `1e10`, `1_000`, `.5`, `2.`, `1j` all valid |
| `STRING: STRING_LITERAL` | `STRING` | as written | May span raw newlines; see §4.5 |
| `COLOR: COLOR_LITERAL` | `COLOR` | as written | `#` + 6 or 8 hex digits; see §6 ambiguity rule |
| `NEWLINE: OS_INDEPENDENT_NL` | `NEWLINE` | `\n` (after CRLF normalization) | Channel may be flipped to HIDDEN by the base protocol |

### 1.5 Whitespace, comments, misc

| Grammar rule | Rust variant | Channel | Notes |
| --- | --- | --- | --- |
| `WS: [ \t\f]+` | `WS` | **hidden (1)** | May carry the indentation text consumed by the indent algorithm |
| `COMMENT: '//' ~[\r\n]*` | `COMMENT` | **comment (2)** | Includes `//@version=6` |
| `BLOCK_COMMENT: '/*' .*? '*/'` | `COMMENT` (type-remapped) | comment (2) | Non-greedy; spans lines; text includes newlines |
| `HASH_COMMENT: '#' ([ \t\f] ~[\r\n]* \| ~[0-9a-fA-F\r\n] ~[\r\n]*)` | `COMMENT` (type-remapped) | comment (2) | `#` must NOT be followed by a hex digit or bare digits |
| `BACKTICKS: '`'+` | `COMMENT` (type-remapped) | comment (2) | Run of backticks only, nothing else |
| `UNICODE_NOISE: [\u2190-\u2193\u21d0-\u21d3\u2022\u00b7\u2013\u2014\u2018\u2019\u201c\u201d]` | `UNICODE_NOISE` | **hidden (1)** | Pasted unicode arrows/quotes; silently dropped |
| `ERROR_TOKEN: .` | `ERROR_TOKEN` | default | Single unmatched char; lexer must also raise a diagnostic |

`UNICODE_NOISE` is exercised by the `unicode_noise` fixture (pasted arrow
and bullet, hidden channel), and is part of the parity set.

### 1.6 Synthetic / remapped rule map

| Grammar rule | Emits token | Rust variant |
| --- | --- | --- |
| `TRIPLE_DQ_STRING` (`"""…"""`) | `STRING` | `STRING` |
| `TRIPLE_SQ_STRING` (`'''…'''`) | `STRING` | `STRING` |
| `BLOCK_COMMENT` / `HASH_COMMENT` / `BACKTICKS` | `COMMENT` | `COMMENT` |
| `OS_INDEPENDENT_NL` | `NEWLINE` | `NEWLINE` |
| `INDENT` / `DEDENT` (`tokens{}` block) | `INDENT` / `DEDENT` | `INDENT` / `DEDENT` |

### 1.7 Fragments — no token emitted (Rust: helper fns / inline scanning)

`STRING_LITERAL`, `SINGLE_QUOTED_STRING`, `DOUBLE_QUOTED_STRING`,
`STRING_ITEM_FOR_SINGLE_QUOTE`, `STRING_ITEM_FOR_DOUBLE_QUOTE`,
`STRING_CHAR_NO_SINGLE_QUOTE`, `STRING_CHAR_NO_DOUBLE_QUOTE`,
`STRING_ESCAPE_SEQ`, `COLOR_LITERAL`, `COLOR_LITERAL_RGBA`,
`COLOR_LITERAL_RGB`, `NUMBER_LITERAL`, `INTEGER`, `DEC_INTEGER`,
`BIN_INTEGER`, `OCT_INTEGER`, `HEX_INTEGER`, `NON_ZERO_DIGIT`, `DIGIT`,
`BIN_DIGIT`, `OCT_DIGIT`, `HEX_DIGIT`, `FLOAT_NUMBER`, `POINT_FLOAT`,
`EXPONENT_FLOAT`, `DIGIT_PART`, `FRACTION`, `EXPONENT`, `IMAG_NUMBER`,
`OS_INDEPENDENT_NL`, `ID_START`, `ID_CONTINUE`.

Semantics to port exactly:

- `NUMBER_LITERAL = INTEGER | FLOAT_NUMBER | IMAG_NUMBER`;
  `FLOAT_NUMBER = POINT_FLOAT | EXPONENT_FLOAT`;
  `POINT_FLOAT = DIGIT_PART? FRACTION | DIGIT_PART '.'`;
  so `2.`, `.5`, `1e10`, `2.5e-3`, `1j`, `2.5j` are all one NUMBER token.
- `DEC_INTEGER = NON_ZERO_DIGIT ('_'? DIGIT)* | '0' ('_'? DIGIT)*`;
  binaries `0b…`/`0B…`, octals `0o…`/`0O…`, hex `0x…`/`0X…` with `_` separators.
- `IMAG_NUMBER = (FLOAT_NUMBER | DIGIT_PART) ('j'|'J')`.
- `OS_INDEPENDENT_NL = '\r'? '\n'`.
- `STRING_ESCAPE_SEQ = '\\' .` — any escaped char, including `\n`,
  `\\`, `\'`, `\"`; no validation of escapes.
- Strings: raw newlines allowed inside quoted strings (grammar includes
  them via `~[...]`); see §4.5 for the rewrite PYNE applies.

Variant count check for the port: 2 synthetic + 28 keywords + 33
punctuation/operators + 5 common + 4 misc (`WS`, `COMMENT`, `UNICODE_NOISE`,
`ERROR_TOKEN`) + `EOF` = **73 `TokenKind` variants**. (`PinescriptLexer.symbolicNames`
also has 73 entries, but that is a coincidence: index 0 is `<INVALID>`, so
the grammar defines 72 symbolic tokens — INDENT(1) … ERROR_TOKEN(72) — and
`EOF` is ANTLR's builtin −1 with no entry in `symbolicNames`. Parity
compares `TokenKind::name()` strings, never indices.)

## 2. Channel model

| Channel | Number | Contents |
| --- | --- | --- |
| default | 0 | Everything the parser consumes: tokens, INDENT/DEDENT, EOF, synthetic insertions |
| hidden | 1 | `WS`; `NEWLINE`s removed by line-joining; the hidden original of a rewritten wrapped string; `UNICODE_NOISE` |
| comment | 2 | All comments (`//`, `/* */`, `#…`, backtick runs) — type-remapped to `COMMENT` |

Rules:

- `_addPendingToken`-equivalent: only default-channel tokens update
  `last_token_from_default_channel` and set `block_header_open` (see §4).
  Hidden and comment tokens do not.
- The **parity stream includes all three channels**, in emission order,
  with `channel` recorded per token. Do not drop or reorder anything.
- The future parser reads default-channel tokens only (INDENT/DEDENT
  included). Channel is retained on the token for round-tripping.

## 3. Golden format and parity rule

`tests/golden/lexer/<fixture>.json`: JSON array of
`{"type", "text", "line", "column", "channel"}`, stream order, EOF included.

- `type`: grammar rule name; `EOF` for end of stream. (`ERROR_TOKEN` stays
  `ERROR_TOKEN`.)
- `text`: exact token text; synthetic tokens use `<INDENT>` / `<DEDENT>` /
  `<NEWLINE>` / `<EOF>`.
- `line`: 1-based. `column`: 0-based, in Unicode code points (ANTLR/Python
  semantics). Rust must count `char`s, not bytes, for `column`.
- `channel`: `0 | 1 | 2`.
- Input is LF-normalized (`\r\n` → `\n`) before lexing; goldens are computed
  on normalized text.

Parity rule for 1b: for every `tests/fixtures/lexer/*.pine`, the Rust
`tokenize()` output must equal the golden array element-for-element
(type, text, line, column, channel). Goldens regenerate only via
`python3 scripts/lexer_golden.py --write`; `--check` must exit 0.

## 4. Indentation algorithm (port of `PinescriptLexerBase.py`)

State (all per lexer instance):

```
indent_stack: Vec<u32>          // starts [0]
num_opens: u32                  // '(' depth floor 0
num_sq_brackets: u32            // '[' depth floor 0
last_token_any: TokenKind|EOF   // last token pushed to pending queue (any channel)
last_default_token: TokenKind   // last default-channel token kind (0 = none)
block_header_open: bool         // true after default-channel IF/FOR/WHILE/ONCE/ELSE
input_started: bool             // start-of-input bootstrap done
pending: VecDeque<Token>        // pending emission queue
```

Constants: `TAB_WIDTH = 4`, `INDENT_WIDTH = 4`. `indent_len(ws)`: space=+1,
tab=+4, `\f` resets to 0.

### 4.1 Main loop (`nextToken`)

1. If `last_token_any == EOF`, return EOF.
2. Pull `current` (from stashed `following` if set, else next raw token) and
   compute `following` (one raw token ahead, stashed).
3. If `!input_started`: run §4.6 (start-of-input), then restart step 2.
4. Dispatch on `current.kind`:
   - `LPAR` → `num_opens += 1`, emit.
   - `LSQB` → `num_sq_brackets += 1`, emit.
   - `RPAR` → `num_opens = max(0, num_opens - 1)`, emit.
   - `RSQB` → `num_sq_brackets = max(0, num_sq_brackets - 1)`, emit.
   - `NEWLINE` → §4.3
   - `STRING` → §4.5
   - `ERROR_TOKEN` → diagnostic `"token recognition error at: '<text>'"`;
     emit token unchanged.
   - `EOF` → §4.7
   - anything else → emit.

`emit` = push onto `pending`, set `last_token_any`, and if channel==default
also set `last_default_token` and set `block_header_open = true` iff kind ∈
{IF, FOR, WHILE, ONCE, ELSE}.

### 4.2 Pending queue

One token is returned per `next_token()` call; synthesised tokens can queue
several per input token. `tokenize()` drains until EOF.

### 4.3 NEWLINE handling (in order — order matters)

Let `last_dflt = last_default_token`.

1. **Join condition.** If `num_opens > 0` OR `num_sq_brackets > 0` OR
   `last_dflt ∈ OP_TOKENS ∪ {TO, BY, IN}`: flip NEWLINE to hidden, emit,
   done. (Newlines inside `(`/`[` and after operators/`to`/`by`/`in` join
   the logical line. Hidden WS does **not** clear this — only
   default-channel tokens reset it.)
2. **Look ahead.** Let `f = following`. If `f.kind == WS`: remember
   `skipped_ws = f`, advance `following` one token, `f = following`.
   Let `f_type` = `f.kind`.
3. **Following is NEWLINE or COMMENT** → hide current NEWLINE; if we skipped
   a WS, emit that WS (pending); done. (Blank lines and comment-only lines
   emit no NEWLINE.)
4. **Else, after skipped WS:** `indent = indent_len(skipped_ws.text)`; if
   `f_type == EOF`, `indent = 0`.
   - `indent % INDENT_WIDTH == 0`: clear `block_header_open`;
     emit NEWLINE; emit the WS; then §4.4(`indent`).
   - elif `block_header_open` and `f_type ∉ LINE_JOIN`: diagnostic
     `IndentationError("indentation is not a multiple of 4")`; emit synthetic
     `ERROR_TOKEN` (text = message, base = following token) at default channel.
   - else: hide current NEWLINE; emit the WS. (Wrapped continuation lines at
     non-multiple-of-4 indent are legal **outside** block headers.)
5. **Else (no WS after NEWLINE):** clear `block_header_open`; emit NEWLINE;
   §4.4(0).

`OP_TOKENS` (verbatim from source):
`AND COLON COLONEQUAL COMMA EQEQUAL EQUAL GREATER GREATEREQUAL LESS LESSEQUAL
MINEQUAL MINUS NOT NOTEQUAL OR PERCENT PERCENTEQUAL PLUS PLUSEQUAL QUESTION
SLASH SLASHEQUAL STAR STAREQUAL AMP PIPE CARET LSHIFT RSHIFT TILDE`.

`LINE_JOIN` (line-continuation lookahead set) = `OP_TOKENS ∪ {DOT, LPAR,
LSQB, TO, BY, IN}`.

### 4.4 `insert_indent_or_dedent(n)`

```
prev = stack.top()
if n > prev:
    emit INDENT (synthetic, base = following token, text "<INDENT>")
    stack.push(n)
else:
    while n < stack.top():
        stack.pop()
        if n <= stack.top():
            emit DEDENT (text "<DEDENT>")
        else:
            diagnostic IndentationError("inconsistent dedent")
            emit ERROR_TOKEN (text = message)   # exactly once per overshoot
```

### 4.5 STRING handling

- Triple-quoted (`"""…` or `'''…`): emit verbatim. Never rewrite.
- Else if text contains `\n` or `\r`:
  1. `t1 = re.sub(r'(\r?\n)+', r'\n', text)`
  2. `t2 = re.sub(r'(\r?\n)(\s)+', '', t1)`
  3. if `t2 == text`: emit as-is; else emit STRING with text `t2` (default
     channel), then emit a hidden-channel STRING with the original text.
  (Net effect: newlines and their following indent vanish from the logical
  token; the raw original is preserved on the hidden channel.)
- Else emit as-is (fast path).

### 4.6 Start of input

Set `input_started`; push `indent_stack = [0]`. While current token is not
EOF: if default-channel and kind == NEWLINE → hide + emit; elif
default-channel → check leading indent: if `last_token_any == WS` and
`indent_len(ws.text) != 0`: diagnostic `IndentationError("first statement
indented")` + synthetic INDENT whose text is the *message* (sic — Python
opaque passes `text=message`); then return. Non-default-channel tokens →
emit as-is; advance. When loop ends (EOF first), return to main loop.

### 4.7 EOF

If `last_default_token != none` (i.e. any default-channel token was seen):

1. If `last_default_token ∉ {NEWLINE, DEDENT}`: synthesize NEWLINE
   (text `<NEWLINE>`, base = following token, i.e. EOF position).
2. `insert_indent_or_dedent(0)` — pops all remaining indents, emitting
   DEDENT for each.

Then emit EOF.

### 4.8 Indent/dedent synthetic token placement

Synthetic `INDENT`/`DEDENT`/`NEWLINE`/`ERROR_TOKEN` clone the *following*
token's position: same line/column, zero-width span (`end = start - 1` in
ANTLR stop semantics → in Rust: `start == end` at the base position).
Text is the `<NAME>` placeholder or the diagnostic message for
`IndentationError`-derived `ERROR_TOKEN`s.

### 4.9 Channel flips recap

- `NEWLINE → hidden` when joined or when following is NEWLINE/COMMENT or
  non-multiple-of-4 indent outside a block header.
- Rewritten wrapped string: visible STRING default + original STRING hidden.
- `WS`, `UNICODE_NOISE`: always hidden.
- Comments: comment channel. Everything else: default.

## 5. Span definition

```rust
pub struct Span { pub start: usize /* byte offset, inclusive */, pub end: usize /* byte offset, exclusive */, pub line: u32 /* 1-based */, pub column: u32 /* 0-based, Unicode scalar values */ }
```

- Offsets index the LF-normalized source `&str` handed to `Lexer::new`.
- `line` increments on `\n`; `column` resets to 0; counts `char`s, matching
  ANTLR Python columns (verified by `unicode_names.json`: `ανία` spans
  columns 0–3).
- CRLF: the parity harness normalizes `\r\n` → `\n` before lexing; goldens
  are computed on normalized text. If `Lexer` ever sees raw `\r\n`, the
  grammar's `OS_INDEPENDENT_NL` still matches one NEWLINE but columns will
  count the `\r`; parity is only defined on normalized input.
- Synthetic tokens: zero-width span at the base token's start offset;
  `line`/`column` of base; text per §4.8.
- EOF: zero-width span at end of input; line/column = position after last
  char.

## 6. Tokenization edge rules (do not "simplify")

- `#` + hex digit ⇒ not a comment. `#` + 6/8 hex ⇒ `COLOR`. `#` + whitespace
  or non-hex ⇒ `HASH_COMMENT` → `COMMENT`. Lone `#` ⇒ `ERROR_TOKEN`.
- `<<`, `>>` beat `<`, `>`; `==` ≠ `=`; `:=` single token; `=>` RARROW not
  split.
- `2.` is NUMBER; `1..2` would lex `1.` then `.2` (both NUMBER) — parser
  concern, not lexer.
- `0x`, `0b`, `0o` with no digits ⇒ `0`? No — `0x` alone fails `HEX_INTEGER`;
  `0` matches `DEC_INTEGER`, leaving `x` as NAME. ANTLR does the same.
- Keywords match only whole words: `iffy` is `NAME(iffy)` (ID_CONTINUE
  consumes the rest greedily), not `IF` + `ffy`.
- Comment channel is not default: `_lastPendingTokenTypeFromDefaultChannel`
  ignores comments, so a comment after an operator still allows newline
  joining on the next line.
- `/* unterminated` ⇒ lexer error (ANTLR `.*?` fails → `ERROR_TOKEN` via
  catch-all, and the `.*?` never matches) — port must report, not panic.
- `ERROR_TOKEN` never aborts the stream; it is emitted and lexing continues.
- `\f` (form feed) in WS resets the indent counter to 0 mid-token.

## 7. Public API sketch (Rust, non-normative except where marked)

```rust
// pyne::lexer  — NORMATIVE: names and semantics, not exact signatures.

pub enum TokenKind { INDENT, DEDENT, AND, /* …exactly the §1 variants, EOF last */ }
pub enum Channel { Default = 0, Hidden = 1, Comment = 2 }
pub struct Span { pub start: usize, pub end: usize, pub line: u32, pub column: u32 }
pub struct Token { pub kind: TokenKind, pub text: Cow<'a, str>, pub span: Span, pub channel: Channel }

pub enum LexErrorKind { Syntax, Indentation }
pub struct LexError { pub kind: LexErrorKind, pub message: String, pub span: Span }

pub struct Lexer<'a> { /* … */ }
impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self;                 // src must be LF-normalized for parity mode
    pub fn next_token(&mut self) -> Token;            // EOF token terminates; never panics
    pub fn tokens(self) -> Vec<Token>;                // convenience drain
    pub fn diagnostics(&self) -> &[LexError];         // collected, never thrown
    pub fn tokenize(self) -> Result<Vec<Token>, Vec<LexError>>;  // Err if any diagnostic
}
```

Notes for the implementer:

- Mirror the pending-queue architecture of `PinescriptLexerBase` — one pass,
  no backtracking beyond the one-token `following` stash. The goldens reward
  structural fidelity, not cleverness.
- `Cow::Borrowed` for real text, `Cow::Owned("<INDENT>")` for synthetics.
- `TokenKind::name() -> &'static str` returns the golden `type` string;
  the parity test compares via this function.
- `#[allow(non_camel_case_types)]` is NOT needed (all-caps variants are
  lint-clean); do not add `#[allow(clippy::upper_case_acronyms)]` either.
- `tokenize()` returning `Result` keeps `?`-ergonomics; `next_token()` +
  `diagnostics()` keeps the stream pull model for the future parser.

## 8. Acceptance criteria for slice 1b

1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
   `cargo test` — all green.
2. Parity: for every `tests/fixtures/lexer/*.pine`, Rust `tokenize()` output
   equals `tests/golden/lexer/*.json` exactly (kind via `name()`, text, line,
   column, channel; including EOF and hidden/comment tokens). Suggested home:
   `tests/parity_lexer.rs` + `serde_json` as dev-dependency.
3. `python3 scripts/lexer_golden.py --check` still exits 0 (goldens are
   inputs, not outputs, of the Rust build).
4. Zero diagnostics on all 13 fixtures.
5. Malformed-input suite (`tests/fixtures/adversarial/`, new in 1b, never
   part of parity): unterminated string/comment, lone `#`, `#zz`, stray
   `)`/`]`, bad dedent, `\f` in source, giant indent (>5 levels) — must
   produce diagnostics and zero panics (property test or explicit corpus).
6. Synthetic-token contract (§4.8) verified by unit tests: `<INDENT>` text,
   zero-width span, base position.
7. No `unsafe`. No dependencies in the lexer module itself (dev-deps only
   for the parity harness).

## 9. Open items carried into 1b

- Decide whether the parity harness is a cargo integration test (proposed)
  or a standalone binary wired into `scripts/verify.sh`.
- Decide whether `ROOT.pine`-style CRLF input is ever supported natively
  (currently: parity is LF-only).
- ~~`UNICODE_NOISE` fixture (pasted arrows)~~ — done in 1b: `unicode_noise` fixture added.
- `#`-immediately-followed-by-non-hex HASH_COMMENT with leading run of
  backticks etc. — covered by comment goldens already.

## 10. Golden coverage map

| Fixture | Locks down |
| --- | --- |
| `version_indicator` | `//@version` comment, minimal stream |
| `numbers` | every number literal form incl. hex/bin/oct/imag/separators |
| `strings` | quotes, escapes, empty, line-wrapped double-quoted (collapse+strip rewrite, hidden original) |
| `triple_strings` | `"""` and `'''` with embedded newlines kept verbatim |
| `colors` | `#RRGGBB`, `#RRGGBBAA`, case-insensitivity, non-hex `#` boundary |
| `operators` | full operator set incl. compound assigns, shifts, bitwise, `?:`/`=>` |
| `keywords` | all 28 keyword tokens |
| `indent_if` | INDENT/DEDENT around `if`/`else`; WS-before-INDENT ordering |
| `indent_for` | INDENT/DEDENT; `for…to…by` header |
| `line_continuation` | operator/open-paren join (hidden newlines, no INDENT), ternary `? :` join |
| `comments` | `//`, trailing, block, multi-line block, `#` hash, backslash-free backtick runs; comment channel |
| `unicode_names` | `\p{L}` identifiers, code-point columns vs byte offsets |
| `unicode_noise` | `UNICODE_NOISE` hidden-channel emission for pasted arrows/bullets |
| `real_sma` | real-world PYNE fixture (copy of `tests/fixtures/first_party/sma.pine`) |
