# Slice 4e handoff — UDT values + methods + member access

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4f prep)
objective: user-defined types as runtime values, method dispatch, field access/assignment.
card: pyne-rust-slice-4e-udt-values-me-4828b43a
artifacts:
  - src/eval/mod.rs — `Value::Type` / `Value::Object` / `Value::BoundMethod`; `UdtInstance`; `Env::methods` registry; attribute/call/Assign dispatch
  - tests/eval_udt.rs — 42 tests
  - tests/eval_scalar.rs — subscript assignment message updated; qualified/collection type-annotation gate tests (`qualified/collection type annotations are out of scope (slice 4f)`)
  - tests/eval_functions.rs — `method` declarations now register (was a hard error)
  - GLOSSARY.md — Type value, Object, Bound method

## Semantics table (semantics probed against PYNE's evaluator where expressible)

| Topic | Rule |
| --- | --- |
| declaration | `type Point` registers `Point` as a `Type` value; field declarations (`float x [= expr]`) define fields in declaration order; `var`/`varip` modes accepted and ignored |
| construction | `Point.new(…)` **and** `Point(…)` both construct. Positional args bind fields in declaration order; named args bind by name |
| defaults | evaluated **fresh at each construction** in a child scope (sees globals); a field with no default and no value → `na` |
| extra args | too many positional, unknown named, or duplicate (positional+named / named twice) → `EvalError` with span (PYNE silently ignores extras — we error, documented divergence) |
| missing no-default | → `na` (PYNE parity) |
| methods | `method name(param …) => …` registers at **top level only**; dispatch: receiver's type's methods with typed first param win; untyped `self` applies to any type; last-defined wins within a tier (PYNE: methods dispatch by name with the receiver as first arg) |
| method call | receiver becomes the first parameter; normal arg machinery applies (arity/named/defaults work unchanged); typed-method arity errors report user-visible arity (excludes the receiver) |
| attribute access | method (if any) wins, else field; missing both → `EvalError` naming the receiver type |
| field write | `p.x = v` and `p.x := v` both allowed; field must exist (no autovivification); missing → `EvalError` with span |
| reference semantics | objects are references (`Rc<RefCell<_>>`); `q = p` aliases; mutations visible through all bindings; `==` on two distinct objects is false; alias is equal |
| namespace vs field | `math.pi` resolves as namespace builtin; `p.pi` is the field; a type named `math` shadows the namespace for its scope (normal shadowing) |
| field defaults referencing globals | allowed and evaluated per construction |
| copy method | **not** implemented (PYNE has `obj.copy()`) — see 4f/4g notes |
| `export type` | rejected (`export … out of scope (slice 4f)`), matching the standing export gate |
| enum declarations | still out of scope (unchanged) |
| methods as plain functions | `double(p)` calls the method body as a plain function (registration does both); `export` on a function still rejected |
| bound method values | `f = p.double; f()` works (receiver prepended) |
| method/field same name | method wins on attribute access (PYNE resolution order); documented |
| method defined inside a block | registers as a plain function visible in that block, NOT as a method (methods register only at top level) |

## Out of scope (raises `EvalError` with span)

- `series int x = 1`, `array<int> x = na`, `int[] x = na`, `simple float x`, `input int x` — any `Assign` whose type annotation is not a bare `Name` raises
  `qualified/collection type annotations are out of scope (slice 4f)` with the statement span. Bare `int x = 1` (plain `Name`) is accepted and evaluated normally.
- Subscript assignment (`x[i] = v`) — `subscript assignment is out of scope (slice 4f)`.
- `export` on type declarations and on assignments (unchanged).
- `enum` declarations (unchanged).

## Probes run (PYNE `NodeLiteralEvaluator`, no bar feed)

- `Point.new(1, 2).x` → `1`; named/partial/all-default construction all work; extras **silently ignored** by PYNE (we error).
- `p.x` missing → `AttributeError: Field 'x' not found on type 'Point'`; calling `p.nosuchmethod()` → same class of error. Ours: `EvalError` naming field/method and the type (parity in spirit; message shape differs).
- Field assignment `p.x = 5` and `p.x := 5` both work; aliases see mutations (`q.x := 42` then `p.x` → 42) — reference semantics confirmed.
- Field default expressions evaluate per construction in PYNE as well (ours match; ours see live globals rather than definition-time values — documented choice).
- Untyped-`self` methods: PYNE's own evaluator fails to register them (`Point.new(21).double()` → returns the instance) — this is a PYNE bug/limitation; Pine dispatches by `self` type, so we support untyped `self` across all types. Typed `Point self` methods work in PYNE and are supported here and win over untyped.
- `p.method` bound to receiver and callable later — supported in both.

## Divergences from PYNE (all recorded)

1. Constructor with extra/unknown/duplicate-named args → error (PYNE: silently ignores).
2. Field defaults evaluated at construction, not at type-declaration time (PYNE: at declaration time, values baked in — we consider that a bug for mutable defaults; fresh eval each construction matches the spec).
3. Untyped-`self` methods dispatch by receiver type at call time for all UDTs (PYNE: never dispatches untyped methods).
4. Methods nested in blocks are not registered (top-level only); plain function binding still works.
5. No `.copy()` builtin method yet.
6. Namespaces can be shadowed by user bindings (unchanged from 4d).

## verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 411 passed (42 eval_udt + 35 eval_scalar incl. 2 new annotation-gate tests)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4f scope

- Subscripts on collections (`arr[i]`, `x[i] := v`) and the history operator on series; `for … in` over collections; tuple indexing if/when tuples grow subscript support; `math.sum(source, length)` series form.
- UDT `.copy()`, UDT comparison helpers if Pine gains them; `enum` values with member semantics.
- `export`/`import` library semantics, `library()` handling.
- Enum member call resolution, qualifier enforcement (`series`/`simple`/`input`/`const`).

## Slice 4g scope

- Series model: bar history ring buffers, `var`/`varip` persistence, `close[1]`-style offsets, `bar_index`, `time`, `barstate.*`; `ta.*` builtins with call-site span-keyed state; `plot`/`plotshape`/`hline` as stubs; `request.*` stubs; ta-type coercion rules; bar-loop driver in the harness.
