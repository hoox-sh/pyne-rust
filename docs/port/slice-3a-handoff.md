# Slice 3a handoff — expression unparser + precedence round-trip

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 3b prep)
objective: `unparse(script) -> Result<String, UnparseError>` for the expression-statement subset; `dump(parse(unparse(ast))) == dump(ast)` as the oracle.
artifacts:
  - src/unparse/mod.rs — the printer (precedence-correct parenthesization, minimal parens)
  - tests/unparse_roundtrip.rs — 13 fixtures round-tripped (7 first-party expression-only + 6 new: precedence, parentheses, ternary, calls_named, subscripts, templates)
  - tests/unparse_units.rs — 14 unit tests (per-level precedence, parens, literals, annotations, out-of-scope errors)
  - tests/fixtures/unparse/expr/*.pine — 6 new PYNE-verified fixtures
  - scripts/unparse_crosscheck.py — PYNE `unparse()` re-parse dump-equality over all 30 parser fixtures + 6 new ones (informational; all 36 pass)
  - scripts/verify.sh — unchanged (cargo test + golden checks cover the round-trip)

## What renders

Everything the 3a subset has: `indicator/strategy` calls, assignments (`=`, `:=`, augmented), tuple targets, expression statements, all expression forms (literals incl. color, names, attribute access, calls with positional/named args, subscripts, templates `T<U>`, unary/binary/ternary, parenthesized expressions), `//@version`-style script annotations and Assign annotations (re-emitted verbatim as comments before their statement so the annotate-then-reparse semantics reproduce).

## Precedence table (looser → tighter)

| level | construct | binds tighter than |
| --- | --- | --- |
| 1 | ternary `a ? b : c` | — |
| 2 | `or` | everything below |
| 3 | `and` | |
| 4 | bitwise `\|` | |
| 5 | bitwise `^` | |
| 6 | bitwise `&` | |
| 7 | `==` `!=` `<` `<=` `>` `>=` — all comparisons share one level (`P_CMP`); chained comparisons stay one flat Compare node | |
| 9 | `<<` `>>` | |
| 10 | `+` `-` | |
| 11 | `*` `/` `%` | |
| 12 | unary `not + - ~` | |
| 14 | call/attribute/subscript/atoms (`P_ATOM`) | |

Left-associative; right children at equal precedence parenthesize (`a - (b - c)`). Comparison chains print flat (`a < b < c`) matching the flat Compare node; nested comparisons arise only across levels and print correctly via the CMP/UNARY rules. Ternary test prints at P_COND; arms too — arms never bind tighter than the cond slot needs, so parens appear exactly when the grammar demands them.

## Float/string policy

- Floats reuse `py_repr_float` (extracted to `crate::ast::py_repr_float`, pub(crate)): shortest round-trip representation with `e+16`-style exponents — byte-identical to CPython repr, so re-parsed literals reproduce themselves.
- Ints stay ints (`2` not `2.0`).
- Strings are emitted double-quoted with backslash escapes (`\\`, `\"`, `\n`, `\r`, `\t`, other C0/0x7f as `\xHH`); raw non-ASCII passes through. Re-parsing yields the identical Unicode string.
- Colors print as bare `#ff0000` tokens.

## Out of scope (returns UnparseError)

Control flow (`if/for/while/switch/once`), function/type/enum declarations, imports, `break`/`continue`, `Assign.value=None` (type/enum fields), non-Name/non-Tuple tuple targets with non-Name elements, `Qualify` (type qualifiers — 2c nodes in expression position; NOTE: template types print fine, qualifiers inside them do not). The error message names the offending construct; nothing silently emits.

## verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings
    cargo test                             # 166 passed (107 ast_units + 14 unparse_units + 38 lexer + 4 adversarial + 1 ast parity + 1 roundtrip [13 fixtures])
    python3 scripts/ast_dump.py --check   # OK_ast_dumps fixtures=30
    python3 scripts/unparse_crosscheck.py # OK_unparse_crosscheck fixtures=36
    ./scripts/verify.sh all               # all passed (5 passed, 1 skipped)

## Slice 3b scope

- Block printing with INDENT synthesis: `if`/`for`/`while`/`switch`/`once` bodies, block headers (`=>`, trailing colon rules), nested indents.
- All annotations (function/type/param/script position rules from PYNE pairing).
- Script is already round-tripped sans control flow; 3b extends the walker to statements and re-checks the oracle on all 30 fixtures.
- Round-trip risk areas to watch: semicolons (never emit them), blank lines between logical lines, comment reattachment (only leading `//@version` is deterministic today), multi-line statements from the lexer's `\` convention (we never re-join; each statement renders on one line, which is always legal).
