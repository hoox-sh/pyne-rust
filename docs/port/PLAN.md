# pyne-rust — Port Plan (Rust Pine Script v6 from PYNE)

Status: slice 1a (contract). Source of truth (SoT): the PYNE Python package and
its ANTLR grammar under `pynescript/` (`src/pynescript/ast/grammar/antlr4/`).
Where this document and PYNE disagree, PYNE wins; fix the doc.

## Goal and SoT boundary

Build a Rust implementation of the Pine Script v6 toolchain that is
behavior-identical to PYNE: lexer → parser/AST → unparser → evaluator →
compiler. PYNE's ANTLR lexer + `PinescriptLexerBase` define token behavior;
PYNE's parser defines the grammar; the golden artifacts we check in define
*observed* behavior. Rust never leads; it follows the goldens.

In scope (whole project): everything a Pine v6 script needs to lex, parse,
round-trip, evaluate, and compile to PYNE's target semantics.
Out of scope (whole project): the LSP, charts/backends, package registry.

## Crate layout (recommended)

One crate, `pyne`, modules `lexer`, `ast`, `parser`, `unparse` (+ `eval`,
`compile` in later slices). One crate now because: the modules share tightly
coupled types (rowan-style green trees would argue otherwise, but we are not
re-parenting the AST yet), the parity goldens compare at the lexer boundary,
and premature crate splitting multiplies version friction before the AST
shape stabilizes. Split into `pyne-syntax` / `pyne-eval` only after slice 3,
if compile times or API hygiene demand it. `pyne` stays the facade crate
people depend on.

## Lexer design: hand-written, not generated

Recommend a hand-written scanner. Reasons:

- The hard part is not regular matching, it is the *channel and indent
  protocol* in `PinescriptLexerBase.py` (pending-token queue, hidden WS,
  COMMENT channel, INDENT/DEDENT synthesis, block-header state). ANTLR hides
  this behind `Lexer` internals that do not exist in Rust; we would be
  re-implementing it anyway.
- Direct control of spans (byte offsets + line/col) and zero-allocation fast
  paths; no runtime dependency on generated tables.
- Error messages and recovery are ours to design (diagnostics collection
  instead of exceptions).

Tradeoff, accepted: we hand-port ~115 grammar rules and must prove parity
mechanically, which is exactly what the golden harness does. A generator
(e.g. porting the .g4 to `antlr4rust` or `lalrpop`) would save rule-typing
but reintroduce impedance at the LexerBase layer (predicates, channel
rewriting, synthetic tokens) and a second grammar dialect to keep in sync.

## Parser strategy — options and recommendation

| Option | Fidelity to ANTLR grammar | Error spans | Maintenance |
| --- | --- | --- | --- |
| Hand-written recursive descent + Pratt for expressions | High — we control recovery and indentation inserts; grammar is small enough | Best (exact byte spans, custom diagnostics) | One grammar to read; mirrors `PinescriptParser.g4` rule-for-rule |
| `chumsky` | Medium — combinators fight INDENT/DEDENT tokens and the ANTLR conflict resolution; error messages need heavy tuning | Good | Library churn; grammar drift hard to audit |
| `lalrpop` | Medium — LALR cannot express the lexer-side indent protocol; error messages opaque | Mediocre | Two artifacts to sync (.lalrpop + goldens) |
| `pest` | Low–medium — PEG semantics silently diverge from ALL(*) on ambiguity; no good ambiguity errors | Good spans, poor conflicts | PEG silently accepts a different language than PYNE |

Recommendation: **hand-written recursive descent with a Pratt expression
layer**, mirroring `PinescriptParser.g4` rule-for-rule, fed by the lexer's
token stream (including INDENT/DEDENT, hidden tokens filtered). Keep the
grammar adjacent (`docs/port/`) and regenerate goldens whenever PYNE moves.
Fallback: if recursive descent stalls on expression ambiguity, introduce
Pratt only for expressions, never for statements.

## Parity harness

Python dumps the golden token stream from PYNE's own lexer; Rust must
reproduce it byte-for-byte:

- Fixtures: `tests/fixtures/lexer/*.pine` (13 files, LF, hand-audited).
- Goldens: `tests/golden/lexer/<name>.json` — `[{type, text, line, column,
  channel}]`, stream order, EOF included, hidden and comment channels
  included, `\r\n` normalized to `\n`.
- Generator: `scripts/lexer_golden.py` (`--write` / `--check`), exits 1 on
  drift; fails on any lexer error in a fixture (fixtures must stay
  lexically valid Pine v6).
- Rust side (slice 1b): integration test loads goldens, lexes the matching
  fixture, asserts deep equality. This is the gate, not a snapshot crate.

Goldens are generated from PYNE at goldens-generation time; they are data,
not code, and are reviewed like any other checked-in artifact.

## Slice order and gates

| Slice | Deliverable | Gate (all must pass) |
| --- | --- | --- |
| 1a | This contract: plan, fixtures, goldens, handoff | `python3 scripts/lexer_golden.py --check` → exit 0 |
| 1b | `pyne` crate, `lexer` module, parity test | `cargo fmt --check && cargo clippy -- -D warnings && cargo test` green; parity = all goldens byte-identical; zero diagnostics; no panics on malformed corpus |
| 2 | `ast` + `parser` | All fixtures parse; AST goldens vs PYNE (or canonical S-expr dump if PYNE AST dumps are unstable — decision recorded then); error-recovery tests |
| 3 | `unparse` | parse → unparse → reparse is a fixed point on all fixtures; text snapshots stable |
| 4 | `eval` | Fixture scripts evaluate to PYNE evaluator outputs (golden values) |
| 5 | `compile` | End-to-end compile+run matches PYNE on fixture corpus |

## Non-goals for slice 1a

No Rust code, no `Cargo.toml`, no toolchain install, no parser/AST/evaluator,
no LSP, no backend/charts, no packaging or publishing, no changes to
`pynescript/`.

## Risks

- **INDENT/DEDENT fidelity** — block headers require indentation to a
  multiple of 4; continuation lines must not emit INDENT/DEDENT; the
  `block_header_open` state and the "not a multiple of 4" error path are
  easy to miss. Mitigate: goldens exercise `if`/`else`, `for`, and wrapped
  lines; 1b adds a dedent-inconsistency error fixture.
- **Newline joining** — NEWLINE is hidden after operators, after
  `to`/`by`/`in`/`dot`/open brackets; forgetting one token type re-enables
  premature NEWLINEs mid-expression. The operator set is enumerated
  verbatim in the contract.
- **Newlines inside brackets/parens** — hidden regardless of indentation,
  including at 1-space indents. Goldens cover this (`line_continuation`).
- **CRLF** — harness and goldens normalize `\r\n`→`\n`; Rust parity runs on
  normalized text. Raw CRLF lexing (one NEWLINE per `\r\n`) is specified but
  not gated.
- **Triple-quoted strings** — newlines and indents kept verbatim; a
  single/double-quoted string wrapped across lines is rewritten (collapse
  `\n+`→`\n`, then strip `\n` + following indent, token text replaced,
  original emitted hidden). Different code path from triple-quoted;
  easy to conflate.
- **Unicode identifiers** — `\p{L}`/`\p{Nd}`; ANTLR Python columns count
  code points, so Rust `char` counts (not bytes) must be used for
  `column` to match goldens.
- **Channels** — WS and line-joining NEWLINEs are HIDDEN (1); comments are
  COMMENT channel (2) via type-remap (`BLOCK_COMMENT`/`HASH_COMMENT`/
  `BACKTICKS` → `COMMENT`). The parity stream includes all channels;
  `WS`/`NEWLINE` appear on channel 1 in goldens — do not "clean them up".
- **Synthetic token texts** — INDENT/DEDENT/EOF-inserted NEWLINE carry
  `<INDENT>`/`<DEDENT>`/`<NEWLINE>`/`<EOF>` text; byte equality requires
  Rust to emit the same placeholders.
- **HASH_COMMENT vs COLOR** — `#` followed by hex is a COLOR, otherwise a
  comment; `#` alone is an ERROR_TOKEN. Keep grammar order; never
  "simplify".
- **Error recovery divergence** — PYNE reports via error listeners and
  keeps going; Rust must collect diagnostics, never panic, and the parity
  gate applies only to the clean-fixture corpus.
