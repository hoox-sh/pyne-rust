# Slice 2g handoff — import statements + library namespaces + edge-case sweep

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 3 prep)
objective: `import` support (final parser gap), the soft-keyword edge-case sweep, and confirmation that no grammar construct is silently unsupported.
artifacts:
  - src/ast/mod.rs — `Import { namespace: String, name: String, version: ConstantValue, alias: Option<String>, span }` (new node; dump `Import(namespace='x', name='y', version=1, alias=None)`)
  - src/parser/mod.rs — `IMPORT` statement arm; `parse_import_statement` (name SLASH name SLASH version [AS name]); `parse_export_statement` rewritten to re-enter `parse_statement` and mark the single resulting declaration (`Assign` → Assign with `export=Some(1)`, target must be a plain `Name`, matching PYNE's name-only export rule); soft-keyword guards for `switch`/`once`/`method`; `ParseErrorKind::Unsupported` removed entirely — every input now yields either a full AST or a `Syntax` error
  - tests/fixtures/parser/imports.pine, import_alias.pine, import_versions.pine — PYNE-verified; corpus now **30 fixtures, 30/30 dump parity**
  - tests/ast_units.rs — import tests + 10-case PYNE-verified soft-keyword/edge sweep (126 ast_units tests)
  - `re_exports.pine` DROPPED — PYNE has no syntactic re-export: `export import …` is a `SyntaxError` ("no viable alternative")

## Import grammar (PYNE-verified)

`import <name>/<name>/<number> [as <name>] NEWLINE` — exactly two slashes.

- `name` segments: any `name`-class token incl. soft keywords (`type`, `switch`, …).
- `version`: any number literal accepted by PYNE's `_parse_number_literal` (int and float; `0x10`, `1e3`-forms rejected as in PYNE).
- `alias`: any `name`-class token incl. soft keywords (`as switch` ok).
- `import` at statement start only; `import` cannot be an expression; `import foo/bar` (no version), `import foo/bar/c`, `import foo/bar/1 as` are all SyntaxError.
- `export import foo/bar/1` → SyntaxError (no re-export syntax).
- `Import` is a statement, never an expression; `Import` nodes never carry annotations.

## Edge-case sweep results

Fixed during this slice, all verified against PYNE:

- `var`/`const`/… bare (no right-hand side) parse as soft-keyword expression statements (`Expr(Name('var'))`), not declarations — attempt-then-backtrack restores correctly.
- `method` alone → `Expr(Name('method'))`; `method` + name-like → method declaration.
- `switch` alone → `Expr(Name('switch'))`; `switch` + subject or NEWLINE+INDENT → `switch` statement.
- `once` alone → `Expr(Name('once'))`; `once 1` (no INDENT after the newline) → `Once(test=None, body=[Expr(1)])` (the token after `once` is the body, not the test); `once x\n    y = 1` → `test=Name(x)`.
- `type`/`enum` unchanged (2e behavior preserved).
- `export type = 1` → `Assign(Name('type'), value=1, export=1)` (verified PYNE), `export type`/`export method`/`export` with nothing after → SyntaxError, `export x.y = 1` / `export [a, b] = f()` / `export x := 1` → all SyntaxError (plain-name targets only), `export const message = "hi"` → `export=1`.

## Zero unsupported constructs

`ParseErrorKind` now has exactly one variant (`Syntax`). Every grammar construct from `PinescriptParser.g4` is implemented: lexer/parser/AST end-to-end for programs. What does not exist and will not exist here: cross-file resolution, library namespaces beyond `namespace.name` attribute paths, evaluator, unparser (slice 3), compiler (slice 5).

## Slice 3 plan (unparser)

- Strategy: AST-driven pretty-printer that prints the dump-critical structure unambiguously, then asserts `parse(dump_roundtrip(src)) == dump(parse(src))` — byte parity of the *second* dump, plus formatting invariants (stable whitespace, canonical parentheses only where required).
- Corpus: the full fixture corpus (30) + adversarial examples (wraps/wrappers); round-trip identity on all of them.
- Oracle: `pynescript.ast.helper.unparse` if available for reference formatting; otherwise our own printer validated by the re-parse-dump-parity oracle (self-roundtrip), which is strictly weaker but sufficient as a first gate; a PYNE cross-check pass on the corpus closes the loop.
- Watch out for: precedence parenthesization, `UnaryOp` vs binary minus spacing, comments/annotations (`//@version` and `//@param` must survive round-trip), indentation synthesis from INDENT/DEDENT (currently re-inserted by the printer; needs golden tests), structured strings (triple-quote passthrough), and float formatting (reuse `py_repr_float` via dump).
