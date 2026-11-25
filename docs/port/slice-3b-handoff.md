# Slice 3b handoff — blocks, annotations, full-corpus round-trip

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4 prep)
objective: complete the unparser — block statements, declaration bodies, annotation emission at every stored position, and the full 30-fixture round-trip.
artifacts:
  - src/unparse/mod.rs — block/indent walker on top of the 3a expression printer
  - src/parser/mod.rs — parser fix: annotations now attach across the whole tree (see below)
  - tests/unparse_roundtrip.rs — extended to all 30 parser fixtures + 6 expr fixtures (36 total)
  - tests/unparse_units.rs — 46 tests (blocks, elif chains, nested blocks, switch arms, once, exports, annotations at every position, long lines, no-semicolon checks)
  - docs/port/slice-3a-handoff.md — reconciled precedence table (P_CMP shared by equality and relational)
  - no changes to lexer, AST shapes, or golden dumps

## Block / indent rules

- 4 spaces per level; one statement per line; no semicolons; no continuation lines.
- `if`/`else if`/`else`: `else` sits at the `if`'s indent; `else if` stays flat (parser folds it into a nested `If` in `orelse`; the printer re-flattens).
- `for i = a to b [by c]`, `for v in xs`, `while cond`: header on one line, body indented one level.
- `switch`: arms at +1 level; `case =>` inline body when it is a single simple statement, otherwise the body on the following lines at +2. Default arm prints as `=> expr` with no leading space. `switch x` / bare `switch` both render.
  - `switch` in assignment position (`x = switch …`) prints as a multi-line expression (first line after `= `, arms indented relative to the statement).
- `once [cond]`: header line, body one level in.
- Function definitions: single simple-statement body prints inline (`f(x) => x * 2`); anything else a block. Same rule for switch arms. Exports/methods print `export method name(...)` prefixes.
- `type` / `enum`: fields/members are plain `Assign` rows (`value=None`) and render without `=` when valueless.
- Assignment targets `export`, `var`/`varip`, and type qualifiers (`series int x = …`) all round-trip.

## Annotation placement (PYNE parity)

| position | source form | emitted as |
| --- | --- | --- |
| before first statement | `//@version=5` etc. (S-kinds) | file head, one per line, in source order |
| Assign (any depth) | `//@variable …` | comment line directly above the statement, same indent |
| FunctionDef | `//@function`, `//@param`, `//@returns` | comment lines directly above the def |
| TypeDef | `//@type` | comment lines directly above `type` |
| EnumDef | `//@type` is not emitted; enums take no annotations in PYNE dump either |
| mid-file S-kinds (`//@description` between statements) | dropped — matches PYNE |
| trailing S-kinds after the last statement | re-emitted; re-parse lands them in `script.annotations` in the same order |
| `//@field` | dropped by the parser in both PYNE and us (verified: PYNE drops it even directly above the field) |

**Parser fix (root cause):** the annotation attach pass only walked top-level statements, so `//@variable` before a statement nested in an `if` body was silently dropped (PYNE attaches it). `attach_annotations` now walks the whole tree in source order (statements and their bodies, including `elif` chains and switch arms), matching PYNE's `StatementCollector`. Golden dumps unchanged (`ast_dump.py --check` passes) — no existing fixture carried a nested annotation.

## Round-trip results

- `dump(parse(unparse(parse(src)))) == dump(parse(src))` on all 30 parser fixtures + 6 slice-3a expression fixtures = **36/36**.
- `cargo test` → 198 passed (46 unparse unit tests, round-trip harness expanded, everything else unchanged).
- Unit coverage added for: `if`/`elif`/`else`, nested `if`, `for to`/`for in`/`by`, `while`, `break`/`continue`, `switch` (subject / no subject / multi-statement arms / default arm), `once` with and without test, expression-bodied and block-bodied functions, methods, typed params with defaults, type fields incl. bare `array<int>` and `= 1.5` defaults, enum members with and without values, `export` on assignments/functions/types/enums, `var`/`varip`, imports, typed declarations, annotations at all positions (including nested-in-`if`), long-line emission, `x = if …` multi-line expressions, and a no-semicolon/no-double-indent guard.

## Remaining limitations (deliberate)

- Plain (non-`//@`) comments are dropped — they are not in the AST.
- S-kind annotations mid-file are dropped (PYNE parity, not an oversight).
- `//@field` is dropped by the parser (PYNE parity).
- Statements always render on one line; a statement longer than terminal width stays on one line (always re-parseable).
- `x = if …` renders multi-line with the body at statement-indent + 1; Pine accepts this form.

## Known-good commands (this machine, 2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 198 passed
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    python3 scripts/unparse_crosscheck.py     # OK_unparse_crosscheck fixtures=36
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4 (evaluator) — what it needs from the AST

- `Script { annotations, body }` with statements in source order — annotation emission order is stable, so `//@version` dispatch can key off `script.annotations` at index 0.
- Every function body is a `Vec<Stmt>` and can end without an explicit `return` (Pine returns the last statement's value); the evaluator must treat the last expression statement (or branch yield) as the return value — `If`/`switch` are `Expr` nodes, so "last statement yields a value" falls out naturally if `eval_stmt` returns `Option<Value>`.
- `Assign` without value = declaration of a name without a value (type fields, enum members, bare `int x`) — evaluator must not require a `value`.
- `export == Some(1)` on assignments / `export == 1` on defs is already decoded; the evaluator needs an export table for `import` consumers.
- Type qualifiers (`series`/`simple`/`input`/`const`) ride on `Assign.r#type.qualifier` — needed for qualifier checking, not for value evaluation.
- Built-ins (`ta.*`, `math.*`, `str.*`, series history `close[1]`) are library calls outside the AST; the evaluator must own the namespace tables.
- Stateful built-ins (`ta.sma` etc.) need per-bar call-site state; the AST carries no site identity, so slice 4 decision: key state by call-site span (`Expr::Call.span`) or by evaluation counter. The AST must not be re-ordered by earlier passes for that to work.
- `Once` is a stateful once-per-script (or per-bar?) guard — semantics TBD in the Pine reference; the node exists and round-trips, evaluator must pick a semantics explicitly.
