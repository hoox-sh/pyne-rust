# Slice 4b handoff — control-flow execution + block scopes

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4c prep)
objective: `if`/`elif`/`else`, `for … to/by`, `while`, `switch`, `once`, `break`/`continue`, block scopes — with Pine v6 semantics as probed in PYNE.
card: pyne-rust-slice-4b-control-flow--d7aa1979
artifacts:
  - src/eval/mod.rs — `Flow` (`Value`/`Break`/`Continue`) threaded through `eval_expr_flow`/`eval_stmt_flow`; public `eval_expr`/`eval_stmt`/`eval_script` unchanged in shape (uncaught `break`/`continue` → `EvalError` with span)
  - tests/eval_flow.rs — 56 tests
  - tests/eval_scalar.rs — updated: statements now yield their value (`x = 1` → `eval_script` is `Int(1)`); two stale 4a cases fixed
  - GLOSSARY.md — Flow, step guard

## Semantics (all probed against PYNE `NodeLiteralEvaluator`)

| construct | semantics |
| --- | --- |
| block scopes | fresh scope per block; declarations die at block end; `:=` finds the nearest outer binding; loop *variables* live in the loop scope and do not escape it |
| `if` / `elif` / `else` | branch picked by truthiness (`na` → false); branch value = last statement value; `break`/`continue` inside propagate to the enclosing loop; `else if` is the parser's nested `if` and flattens naturally |
| if as expression | same evaluator path; `if` in operand position is a parse error (parser limitation, same as Pine); `x = if c …` is the expression form |
| if without `else`, falsy test | value is `na` |
| no-else `if` statement | runs body, statement value `na` |
| block value | value of the block's last statement (assignments included — PYNE `visit_Assign` returns the stored value; we match) |
| `for i = a to b` | **inclusive** end; default step `+1` if `a <= b` else `-1`; `by s` explicit; `by 0` → zero iterations, no error (PYNE); descending with positive step → zero iterations |
| bounds evaluation | `end` re-evaluated **every iteration** (v6 dynamic bounds); start/step evaluated once; `na` start/end → zero iterations; explicit `na` step → zero iterations (no error); counter is `Int` when integral, else `Float` |
| iteration guard | 1,000,000 iterations → `EvalError` naming the loop (PYNE stops silently at the same count — deliberate divergence: we fail loudly instead of returning a partial result) |
| `while` | test re-evaluated per iteration; `na` → false → loop does not run; same 1M guard |
| `for` loop value | last body value across iterations (PYNE); `break` keeps the value accumulated so far |
| `switch` with subject | arm matches iff `subject == pattern`; `na` subject matches only `na` pattern; multi-value arm (`1, 2 => …`) — any element matches |
| `switch` without subject | arm pattern must be truthy; first match wins; default arm (`=> …`) matches |
| `switch` no match, no default | value `na` |
| arm bodies | single-expression arms inline; multi-statement arms run as a block; block scope applies |
| `once` | per-environment (per `eval_script` run): body runs at most once, after the first time its condition (if any) holds truthy; `na` condition = does not fire; fires at most once per `eval_script` call (bar-loop persistence is 4c/4d) |
| `break` / `continue` | unwind to the innermost enclosing loop (through `if`/`switch` blocks); outside a loop → `EvalError` with span. `switch` does **not** catch them — they reach the enclosing loop |
| statements' values | `Assign`/`ReAssign`/`AugAssign` yield the stored value; `Expr` statements yield the expression; `if`/`switch`/loop statements yield their value. `break`/`continue` alone carry no value |
| `for … in` | out of scope (4c) — `EvalError` names it |
| loop closure caveat | declarations inside a loop body die each iteration; the loop variable dies with the loop |

## Deliberate divergences from PYNE

1. Block-scoped declarations (PYNE leaks into its flat context; Pine itself scopes them — we follow the spec + Pine).
2. 1M-iteration guard raises `EvalError`; PYNE truncates silently.
3. Assignments return their value (PYNE does the same — see above; noted because it changed two 4a test expectations).
4. Loop variables are block-scoped to the loop (PYNE leaks them).

## Known behavior changes from 4a

- `eval_stmt`/`eval_script`: assignments now yield `Some(value)` (was `None`); `eval_script("x = 1\n")` → `Int(1)`; last-statement value flows from any statement kind, matching PYNE.
- `if`/`for`/`while`/`switch`/`once` are now implemented (previously `EvalError`); call sites that assumed "out of scope" errors are updated in `eval_scalar.rs`.

## Out of scope (all raise `EvalError` naming the node)

Calls, member access, subscripts, tuples (still — even `[a, b] = f()`), `for in`, imports, function/type/enum declarations, **`export` on any statement** (`export x = 1` → `EvalError: export assignments are out of scope (slice 4c)` with the statement span), `var`/`varip` persistence semantics (accepts and evaluates initializers; no cross-bar retention).

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 287 passed (56 eval_flow + 33 eval_scalar + rest)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4c scope (functions + tuple/export)

- `FunctionDef` (expression and block bodies), function calls, argument passing (positional/named/defaults), recursion, return via block value; `method` flag semantics (evaluator treats `self` as a normal first parameter).
- Tuple targets (`[a, b] = expr`, including `f()` returning multiple values) — needs tuple values; unpack into block scope.
- `export` semantics (library export table; no-op for scripts).
- Function values in env (`Value::Function` or a separate callable slot), arity/error reporting, spans on call errors.
- Still out: series model, builtins (`ta.*`, `math.*` …), subscripts, member access, qualifiers enforcement.

## Slice 4d scope (series + builtins)

- Series model (history ring buffer per series), `var`/`varip` persistence across bars, `[]` history operator, `[]` out-of-bounds → `na`.
- `bar_index`, `time`, `close`/`open`/`high`/`low`/`volume` as series inputs (host-injected).
- `ta.*` call-site state keyed by call-site span; pure builtins first (`math.*`, `str.*`, `input.*` stubs).
- Scalar/series mixing rules (broadcasting), na propagation through series ops.
