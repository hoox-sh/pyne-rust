# Slice 4c handoff — function calls + tuple values/destructuring

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4d prep)
objective: `FunctionDef` registration + `Call` evaluation, tuple values and `[a, b] = …` destructuring.
card: pyne-rust-slice-4c-function-call-9054d3d3
artifacts:
  - src/eval/mod.rs — `Value::Function`, `Value::Tuple`, `Env` frame chain (parent links), call machinery (`eval_call`, `bind_and_run`), `bind_pattern` destructuring
  - tests/eval_functions.rs — 52 tests
  - src/eval/mod.rs `MAX_CALL_DEPTH = 256`
  - GLOSSARY.md — Function value, Call frame, Tuple value

## Function semantics

| topic | rule |
| --- | --- |
| registration | `f(x) => …` binds `f` to a `Value::Function` in the current scope; name is reusable as a value (`alias = f; alias(1)`) |
| scope | callee frame's parent is the **global** frame — callees see globals + params + locals, never the caller's locals. Probed in PYNE: PYNE leaks the flat context instead (caller locals visible) — we follow Pine scoping, PYNE diverges |
| locals | `x = …` inside a body is function-frame local; `:=` finds nearest binding (own frame → global); never leaks across functions |
| return | no `return` keyword; the value of the body is the last statement's value (assignments yield their value; empty body → `na`) |
| args | positional in order, then named (any written order); bound to params in declaration order |
| named dupes | duplicate named arg, named colliding with positional → `duplicate argument` error with span |
| unknown named | → `unknown argument \`n\` for function \`f\`` error with span |
| too many positional | → `` `f` takes at most N argument(s) `` error |
| missing required | → `missing argument \`name\` for function \`f\`` error |
| defaults | evaluated **after** provided args are bound, in the callee frame, in declaration order; may reference earlier parameters and earlier defaults (`c = a + b` works); PYNE-verified |
| recursion | allowed; depth guard **256 calls** → `EvalError: maximum call depth of 256 exceeded`. PYNE has no limit (hits CPython's recursion limit). Divergence documented |
| `break`/`continue` in body | without an enclosing loop → `EvalError`; with a loop, the loop catches them (normal rules) |
| function values | compare by identity (`Rc::ptr_eq`); callable via any binding; `Display` shows `<function name>` |
| `export` on functions / `method` defs | `EvalError` naming the construct (out of scope, like export assignments) |
| block-scoped defs | `FunctionDef` inside a block is visible only in that block (same rule as any declaration) |

## Tuple model

| topic | rule |
| --- | --- |
| value | `Value::Tuple(Vec<Value>)`; `[a, b]` literals; nesting allowed; elementwise equality; lexicographic ordering; `==` across different lengths is false |
| truthiness | non-empty tuple is truthy |
| destructure | `[a, b, …] = expr` and `:=` — element-wise into the target; **arity must match exactly**; duplicate target names rejected; nested tuple *patterns* are rejected by the parser (parse error, not eval) |
| targets | attributes/subscripts in patterns rejected (parser, then again defensively in eval) |
| passing | tuples are ordinary values: arguments, return values, stored in variables |
| as operand | `tuple <op> x` (non-eq) → ordering is lexicographic for Tuple-vs-Tuple; mixing tuple with number/string → `na`/false per type-mismatch rules |
| subscript | `t[0]` still `EvalError` (slice 4d) |

## Errors (all carry `Span`)

`unknown function`, `not callable`, `unknown argument`, `duplicate argument`, `missing argument`, `at most N arguments`, `maximum call depth`, `cannot destructure <type>`, `tuple pattern has N element(s) but the value has M`, `duplicate target`, `export function declarations are out of scope`, `method declarations are out of scope`, `break/continue outside of a loop (in function body)`.

## Deliberate divergences from PYNE (all documented)

1. Callee scope excludes caller locals (Pine rule; PYNE's shared flat context leaks them).
2. Recursion depth cap 256 with a clean error (PYNE: unbounded until CPython raises `RecursionError`).
3. Tuple *patterns* restricted to flat names by the parser (PYNE's evaluator would accept nested names into lists; our parser already rejects them — Pine as implemented here only destructures flat name lists at statement level).

## verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 339 passed (52 new in tests/eval_functions.rs + tuple/scope updates)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4d scope

- Builtins: `math.*`, `str.*`, `str.tostring/format`, `na()`, `nz()`, `na` handling helpers; `input.*` as literals if needed by fixtures; `ta.*` deferred to 4d+ (call-site state) — see 4a/4b handoffs.
- Series model: bar/history ring buffers, `var`/`varip` persistence across bars, `[]` history operator, `close`/`open`/… host-injected.
- Member access + member calls, subscripts (both as rvalue and as assignment target), UDT values (`type` construction), methods.
- `for … in` over collections, `for i, x in …` if needed.
- `export`/`import` library semantics, `library()` handling.
- Call-site span keying for stateful builtins (`ta.*`), series broadcast rules, qualifier enforcement (`series`/`simple`/`input`/`const`).

## Slice 5 (compiler) preview

Once the evaluator is semantics-complete: type/qualifier checking pass, lowering to a bytecode/IR or direct Rust spans, error spans end-to-end, "compiler" = borrower of the same AST with only earlier phases replaced.
