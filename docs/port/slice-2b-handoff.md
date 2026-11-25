# Slice 2b handoff — control flow + if-expressions with PYNE dump parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2c prep)
objective: `for`/`while`/`switch`/`once`/`break`/`continue` and if-expressions implemented; all 11 corpus fixtures byte-identical to PYNE `dump()` (annotations.pine added after review).
artifacts:
  - src/ast/mod.rs — new nodes with spans on EVERY node: `ForTo`, `ForIn`, `While`, `Switch`, `Case`, `Once`, `Break`, `Continue`; `Expr::If` reused. `span` is diagnostic-only; `dump()` never prints it (PYNE `include_attributes=False`).
  - src/parser/mod.rs — new statement forms; annotations post-pass (leading group → script, `@variable` → following `Assign`, F/T kinds dropped until 2c, trailing S-group → script, matching PYNE's pairing algorithm)
  - tests/fixtures/parser/harness_control.pine, harness_loops.pine — added byte-identically from pynescript tv_goldens
  - tests/fixtures/parser/annotations.pine — `//@version=5` + `//@description` leading group; both land in `Script.annotations` (addition requested in 2b review); corpus is now 11 fixtures
  - tests/golden/ast/*.txt — 11 goldens (`OK_ast_dumps fixtures=11`)
  - tests/ast_units.rs — +22 tests at slice end; tests/ast_parity.rs expects 11 fixtures after the annotations fixture (98 tests)
  - scripts/verify.sh — unchanged from 2a (Artifact step already wired)

## PYNE-verified semantics baked in

- `x = if … else …` (and `:=`, `+=`, tuple targets) parse as compound assignment with `If` RHS; statement ends with the block, no trailing NEWLINE expected — a statement ending `… else\n    …\n` consumes its own terminator.
- `(if …)` in parens is a SyntaxError (verified against PYNE).
- `elif` does not exist in Pine; `else if` nests `If` inside `orelse = [Expr(If(…))]`.
- `for i = a to b [by c]` → `ForTo(start, end, step?)`; `for x in xs` → `ForIn`; typed iterators (`for int i = …`, `for float x in …`) drop the type, same as PYNE (dump identical to untyped).
- Tuple loop targets (`for [i, v] in arr`, names only) → `Tuple(ctx=Store)`.
- `for` bounds are ordinary expressions (dynamic `to` allowed, e.g. `to len - 1`).
- `break`/`continue` → `Break()` / `Continue()` statements.
- `switch [subject]` with `=>` arms; bare `=>` arm is the default (`pattern=None`); multi-pattern arms `1, 2 => x` dump as `Tuple(elts=[…], ctx=Load())`; arms may be single statements or indented blocks; switch may be a statement or a value (`y = switch …`).
- `once` with no condition (`test=None`); with a condition only when an expression precedes the block unambiguously (backtracking: `once x := 1` → body statement, `once x > 1` → condition).
- Multi-arm bodies dump as `Expr(value=Constant(...))` etc. — arms always wrap in statements.
- `for`/`while`/`switch`/`once` are NOT valid on the RHS of nothing — all are valid as RHS of `=`/`:=`/aug-assign (structure_expression); `once` is NOT (PYNE grammar excludes it).
- `if`-expression blocks produce `body=[Expr(value=…)]` per arm — the value of the if is carried by the Expr statements (evaluator concern, not parser).

## Spans (decision)

Every statement/expression node now carries `span: Span { start, end, line, column }` (byte offsets, 1-based line, 0-based char column — same convention as the lexer). Leaf spans cover the token; compound spans cover first-token-start → last-token-end. `Script` has none (PYNE `mod` has no attributes). `dump()` ignores spans entirely; parity stays byte-exact.

## Annotations

Port of `helper._add_annotations`, subset: collect `@`-comments in stream order; leading group (before the first statement) → S-kinds → `script.annotations` in source order; `@variable` (V) comments attach to the following `Assign` (anything else drops them); trailing S group after the last statement also lands on `Script.annotations`. Function/Type kinds (`@function`, `@param`, `@type`, `@field`) are collected by the classifier but dropped — they need FunctionDef/TypeDef (2c). Verified: `//@variable …\nlen = 14` → `Assign.annotations=['//@variable …']`, matching PYNE byte-for-byte.

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings   # clean
    cargo test                                                      # 98 passed (54 ast_units + 38 lexer + 4 adversarial + 2 parity)
    python3 scripts/ast_dump.py --check                             # OK_ast_dumps fixtures=11
    ./scripts/verify.sh all                                         # all passed (5 passed, 1 skipped), Artifact step included

## Slice 2c boundary (needs sign-off)

- Function declarations (`name(params) => body`, optional return type, `method`), `type` declarations, `enum` declarations, `export` prefixes.
- Typed variable declarations (`var/varip/const/simple/series` + type specifications) and their `Assign.annotations` wiring (V-kind now lands on Assign; `Assign.type`/`mode`/`export` fields stay None until then).
- Type grammar: `type_specification`, qualifiers, `array<T>`/templates, `T[]`, function return types.
- `import` statements, `export`, library namespaces.
- Function/type annotation attachment (F/T kinds): `//@function`, `//@param` → FunctionDef, `//@type`, `//@field` → TypeDef.
- `once` with forced condition vs. body disambiguation when the first body statement begins with an expression — currently a heuristic (error → backtrack); 2c should mirror `once` fully if new forms appear.
- Known leniency vs PYNE: `x = if …` etc. is accepted anywhere an RHS is expected; we don't reject structure-valued statements in comma chains beyond one rule, and error messages are Rust-style, not ANTLR-style.
- No unparser/evaluator yet. Lexer/parser are both done; nothing about `pyne` output is executed anywhere.
