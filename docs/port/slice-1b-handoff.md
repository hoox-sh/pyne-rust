# Slice 1b handoff — Rust lexer + PYNE token parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2 prep)
objective: Rust `lexer` module lands with byte-identical parity against the PYNE goldens. Done and verified.
artifacts:
  - Cargo.toml, src/lib.rs, src/lexer/{mod.rs,scan.rs,token.rs,unicode.rs}
  - tests/lexer_parity.rs (golden parity, all 14 fixtures / 1011 tokens)
  - tests/lexer_units.rs (38 unit tests), tests/lexer_adversarial.rs (11 malformed inputs, no panics)
  - tests/fixtures/adversarial/*.pine (never part of parity)
  - tests/fixtures/lexer/unicode_noise.pine (new in 1b; goldens now 14 fixtures / 1011 tokens)
  - scripts/lexer_golden.py (+ TSV export tests/golden/lexer_tsv/, JSON stays canonical)
  - scripts/verify.sh — FORMAT/LINT/TEST now wired to cargo (ROOT line untouched)
  - docs/port/slice-1-lexer.md nits fixed (UNICODE_NOISE golden; symbolicNames/<INVALID> wording)
decisions:
  - TokenKind variants are the grammar rule names (SCREAMING_SNAKE), per the 1b contract; EF this is checked in review by eye against PinescriptLexer.g4.
  - `Lexer::new` normalizes \r\n and lone \r → \n; spans/columns refer to the normalized text; columns count Unicode scalar values (chars), matching ANTLR.
  - Tokens own their text (`String`); `Lexer` is not generic over a lifetime. Zero-copy is a future optimization, not a correctness question.
  - Unicode identifier tables are exact \p{L} / \p{Nd} (generated from Unicode 16.0.0 in src/lexer/unicode.rs) — deliberately NOT Rust's is_alphabetic(), which is a superset (includes Nl and Other_Alphabetic marks).
  - `tokenize()` returns `Err(diagnostics)` on any diagnostic; the token stream is still reachable via `next_token()` / `tokens()`.
  - JSON goldens remain canonical; TSVs are derived for the Rust side (no serde dependency — std only).
  - `scripts/verify.sh` was edited by hand (never `oo autosetup`); OKF kept; ROOT line kept.
open questions (for slice 2):
  1. Parser shape: recursive descent + Pratt, mirroring PinescriptParser.g4 rule-for-rule (recommended in PLAN.md) — needs sign-off before AST work starts.
  2. AST parity strategy: PYNE AST dump vs canonical S-expression — decide at slice 2 start.
  3. Whether verify.sh gains `python3 scripts/lexer_golden.py --check` as an explicit step (currently parity is enforced by cargo test reading TSVs; the TSVs can only be regenerated together with the JSON via the Python script, which fails loudly on PYNE-side drift).
next gate: slice 2 (parser + AST) after this card is accepted.

## What landed and how to verify

```
cargo fmt --check            # clean
cargo clippy --all-targets -- -D warnings   # clean
cargo test                   # 43 passed (38 unit + 4 adversarial + 1 parity)
python3 scripts/lexer_golden.py --check     # OK_lexer_goldens fixtures=14 tokens=1011
./scripts/verify.sh all      # all passed (fmt, clippy, okf, test)
```

Parity detail: `cargo test --test lexer_parity -- --nocapture` prints per-fixture
results and a `parity: 14 fixtures, 1011 tokens compared` summary.

## Regenerating goldens

```
python3 scripts/lexer_golden.py --write   # rewrites tests/golden/lexer/*.json AND tests/golden/lexer_tsv/*.tsv
python3 scripts/lexer_golden.py --check   # verifies both; exit 1 on drift
```

The parity test compares against the TSVs; the TSVs are only regenerated together
with the JSON from PYNE's lexer. If PYNE's grammar changes, regenerate and re-review
the diff like any other artifact.

## Unicode table regeneration

`src/lexer/unicode.rs` is generated from the local Python `unicodedata`
(Unicode 16.0.0) by a throwaway script; column layout: `L_RANGES` (general
category L*), `ND_RANGES` (Nd). Binary search, ~160 lines total. To regenerate,
run the snippet recorded in git history for this file or re-derive with
`unicodedata.category(c) == 'L*' | 'Nd'` over `range(0x110000)`.

Generated files are covered by the repository-level license (`LICENSE` /
`LICENSING.md`). `src/lexer/unicode.rs` is exempt from the per-file
`SPDX-License-Identifier` header because regeneration would drop it. If the
generator is ever checked into the repo, it must emit
`// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial`
as the first line of the generated file.

## Known deviations from the 1a contract

None in behavior. Deliberate, documented deviations in API shape only:
tokens own their text (`String`) rather than `Cow<'a, str>`; `Lexer` is not
lifetime-generic. Contract §7 already marked signatures as non-normative.

## Adversarial coverage (no panics, diagnostics present)

tests/fixtures/adversarial/: unterminated_string, unterminated_block_comment
(parity-faithful: lexes as SLASH STAR, no diagnostic, matching PYNE),
bad_dedent (`inconsistent dedent`), misaligned_block_header
(`indentation is not a multiple of 4`), hash_edge, lone_backslashes,
deep_nesting (6 levels), form_feed, lone_cr, nul_byte, truncated_after_block_header.

## Slice 2 needs

- The lexer stream (all channels) is ready; the parser will filter to
  `Channel::Default` and treat INDENT/DEDENT as structural.
- `TokenKind::name()` exists for stable diagnostics mapping.
- No AST yet; PLAN.md slice 2 = parser + AST with its own parity strategy.
