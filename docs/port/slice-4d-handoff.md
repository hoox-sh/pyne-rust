# Slice 4d handoff — member access + pure scalar builtins

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4e prep)
objective: `math.*`, `str.*`, `na`/`nz`, `input.*` scalar builtins + namespace/member resolution.
card: pyne-rust-slice-4d-member-access-a00c3055
artifacts:
  - src/eval/builtins.rs — registry + implementations (all pure, no I/O)
  - src/eval/mod.rs — `Value::Namespace` / `Value::Builtin`, `Attribute` resolution, call dispatch, namespaces seeded into the global scope
  - scripts/builtin_golden.py + tests/golden/eval/builtins.tsv — 135 cases (131 PYNE-checked, 4 `unsupported_by_pyne`, pinned by unit tests)
  - tests/eval_builtins.rs — 28 tests (golden harness + unit)
  - scripts/verify.sh — artifact chain now includes `builtin_golden.py --check`
  - GLOSSARY.md — Namespace, Builtin

## Resolution rules

`ns.member` where `ns` evaluates to `Value::Namespace("math"|"str"|"input")`:
unknown member → `EvalError "unknown member `ns.member`"` with span (never a silent string).
`ns` itself is a value (`x = math` works; `math(1)` → `` `math` is a namespace, not a function ``).
Namespaces are seeded in the global scope; a user binding `math = 3` shadows — then `math.abs(1)` is `member access on int`.
Bare `na` / `nz` resolve to builtins by name in call position (user bindings shadow them everywhere else).
`Builtin` values can be aliased and passed (`f = math.abs; f(-3)` → 3.0).
Builtin callees take positional args only; named args → `EvalError` ("does not accept named arguments"), except `input.*`, which ignores extra args/named metadata (`title=`, `minval=`, …) — they are inert headless.

## Builtin semantics (PYNE `literal_eval` = SoT unless noted)

Common: numbers are f64 internally; `na` argument ⇒ `na` result (except `na()`/`nz()` which test na); **arity violations → `EvalError` with span** (PYNE raises too). Numeric strings coerce (`math.abs('123')` → 123.0). Result-type conventions match PYNE: `abs`/`min`/`max`/`avg`/pow/sqrt/log/exp → float; `floor`/`ceil`/`sign` → int; `round` → int without precision arg, float with.

| Builtin | Semantics (PYNE-verified unless noted) |
| --- | --- |
| `math.abs/max/min/avg/sum` | variadic (avg/sum ≥ 1 arg); any `na` → `na`; zero-arg max/min → `na` (PYNE), avg/sum → `EvalError`; mixed int/float → float; sum keeps int for all-int input |
| `math.round` | ties-to-even via exact-decimal formatting (`round(2.5)→2`, `round(1.005, 2)→1.0`, `round(2.675, 2)→2.67`); precision arg optional, 0–15 |
| `math.floor/ceil` | int, toward ∓∞ |
| `math.sign` | `-1/0/1` int (`sign(-0.0)` → 0) |
| `math.sqrt` | `na` for negative input (not an error) |
| `math.pow` | `pow(0, -1)` and `pow(-1, 0.5)` → **na** (PYNE raises `ValueError`; normalized, documented) |
| `math.log/log10` | natural/base-10; non-positive → `na`; `log(x, base)` supported, base ≤ 0 or 1 → `na` |
| `math.exp` | `exp(1000)` overflow → `na` (PYNE agrees) |
| `math.pi/e/phi/rphi` | f64 constants |
| `math.todegrees/toradians` | `x * 180/π` / `x * π/180` |
| `str.tostring` | no-format: Python `str()` semantics — ints plain, floats via shortest-repr, bools `True/False`, na → `NaN`, colors pass through. With a format string: Pine pattern subset `#`/`0`/`.`/`,`/trailing `%` + `percent`/`mintick`/`price`/`volume` keywords; anything else → `EvalError`. `%` does **not** scale by 100 (PYNE behavior) |
| `str.length` | codepoints, not bytes (`'日本語'` → 3); non-strings coerced via stringification |
| `str.contains/startswith/endswith` | substring/prefix/suffix; any na arg → na |
| `str.upper/lower` | full Unicode case mapping (`ß` → `SS`) |
| `str.replace` | `replace(s, target, repl[, occurrence=0])` — replaces the *occurrence-th* match (first by default); out-of-range → unchanged; empty target inserts before index `occurrence` |
| `str.substring` | Python slice semantics incl. negative indices; begin/end clamped; reversed → `""`; codepoints |
| `str.format` | `{N}` / `{N,spec}` placeholders (spec ignored, PYNE same); out-of-range index → empty string; bare `{}` left literal; non-matching braces left literal |
| `na(x)` | `true` iff `x` is `na` |
| `nz(x[, replacement])` | `x` if not na, else replacement (default `0` int) |
| `input.int/float/bool/string/color` | returns the default, PYNE passthrough semantics: bool→`bool()`, float→`float()` (na → `EvalError`), int→int passthrough with integral-float→int coercion, string→`str()` (na → `"None"`), missing default → per-type zero value, extras ignored |

## Divergences from PYNE (all intentional, all documented)

1. Type-mismatched numeric operands → `EvalError` with span (PYNE: `na`). Numeric strings still coerce (PYNE parity). Rationale: the spec requires type errors with spans; Pine rejects these statically anyway.
2. `math.pow` domain errors → `na` (PYNE: `ValueError`). `math.exp(1000)` → `na` (PYNE: `na`). 
3. `math.sum(...)` is variadic scalar (`math.sum(1, 2, 3)` → 6); PYNE's `math.sum(source, length)` is the series form and is rejected by `literal_eval` — variadic form is an extension, marked `unsupported_by_pyne` in the golden.
4. `round()` uses Rust's correctly-rounded formatting (identical decimal results to CPython on all probed cases incl. `2.675`); huge negative precisions clamp to ±15.
5. `str.format` supports `{N}` and `{N,spec}` only (spec ignored) — a strict subset of MessageFormat (PYNE's is also a partial implementation).
6. `input.*` values are inert (no `_input_declarations` side channel; no override hook) — headless evaluator.

## verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 367 passed (28 new eval_builtins + 4-4 golden harness updates)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169 (unchanged)
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4e scope

- Subscripts: indexing into series/arrays/strings, history operator `[n]`, assignment to `x[i]`.
- User-value member access beyond namespaces (struct/enum values, methods).
- UDT values (`type` instances), `method` dispatch with `self`.
- `for … in` iteration once collections exist.
- `input.*` source params, `math.sum(source, length)` / `math.avg(source, length)` series forms.

## Slice 4f scope

- Series/history model: ring buffers, `bar_index`, `time`, OHLCV host injection; `var`/`varip` persistence across bars; `ta.*` with call-site-keyed state; `ta` builtins (`sma`, `ema`, `rma`, `crossover`, `atr`, …); `plot`/`plotshape`/etc. stubs; `request.*` stubs; qualifier enforcement (`series`/`simple`/`input`/`const`); import/export library semantics + `library()`.
