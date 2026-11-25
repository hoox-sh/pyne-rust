# Slice 4f handoff — arrays + subscripts + `for … in` + collection annotations

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4g prep)
objective: arrays as the single collection type, subscripts, iteration, array builtins, accepted-but-unenforced collection annotations.
card: pyne-rust-slice-4f-arrays-subscr-7c903cb6
artifacts:
  - src/eval/mod.rs — `Value::Array` (replaces `Value::Tuple`), subscript eval/assign, `for in`, annotation gate relaxation, `Span`-carrying index errors
  - src/eval/builtins.rs — `array` namespace (15 builtins), `udt.copy`
  - tests/eval_arrays.rs — 52 tests; updates in eval_scalar/eval_functions/eval_udt (subscript semantics changed)
  - GLOSSARY.md — Array value, Subscript, Collection type

## Array/subscript semantics (PYNE-probed)

| Topic | Rule |
| --- | --- |
| type | `Value::Array(Rc<RefCell<Vec<Value>>>)` — reference semantics; `q = arr` aliases; mutations visible through all bindings. The 4c "tuple value" is gone — `[1, 2]` literals, `array.from`, destructuring patterns all produce/consume this one type |
| `array.new<T>()` | 0 args → empty; `new(n)` → n × na; `new(n, init)` → n copies of `init` (shared references — documented); negative size → `EvalError`; fractional size truncates |
| `array.from(a, b, …)` | variadic constructor; zero args → empty array |
| read `arr[i]` | index: int/bool pass through, float truncates toward zero, numeric strings parse, na → `na`; negative wraps (`-1` = last); OOB (incl. too-negative) → `na` |
| write `arr[i] = v` / `arr[i] := v` | negative wraps; OOB above end **pads with na** (PYNE behavior); negative beyond start → silently ignored (PYNE); hard cap 100 000 elements; OOB index > cap → `EvalError` |
| aliasing writes | all bindings of the array see writes; `arr[i] := v` visible through every alias |
| `for v in arr` | iterates a **snapshot** (PYNE); loop-var block-scoped; loop value = last body value; `break`/`continue` work; `for v in na` → zero iterations; non-array → `EvalError` (PYNE soft-fails to 0 — documented divergence); destructuring targets rejected |
| `array.push` / `array.insert` | return the array (PYNE) |
| `array.pop` | last element, or `na` on empty |
| `array.get/set` | get OOB → na; set OOB → pads with na (above); negative beyond start → no-op; both take the same coercions as `arr[i]` |
| `array.remove(i)` | removes index `i`, **returns** the element; OOB → `EvalError` with span |
| `array.insert(i, v)` | clamps index to `[0, len]`; returns the array |
| `array.clear` | empties in place; returns `na` |
| `array.size` | length |
| `array.sum/avg/min/max` | skip `na` elements; empty or all-`na` → `na`; bools count as 0/1; result is always float (e.g. `10.0`); non-numeric elements are ignored (PYNE coercion semantics) |
| `array.copy` / `arr.copy()` | **shallow** — new outer vector, shared elements |
| `.copy()` on UDTs | shallow — new instance, cloned field map, shared nested values |
| `str.tostring(arr)` | `[1, 2, 3]` (no spaces after commas? — exactly `", "` joined) |
| template args | parsed, never enforced (`array<int>` accepts float elements); type checking is the compiler slice |
| template args | `array.new<int>()` etc. work; `<T>` is discarded |

## Annotation gate (4e re-review fix)

All type annotations are now accepted without evaluation: bare names (`int x`), qualifiers (`series`, `simple`, `const`, `input` — **no-op, no enforcement — 5/compiler territory**), specializations (`array<int>`, `matrix<float>`, `map<string, float>`), `T[]` suffixes, and nested combinations. The `is_type_annotation` walker validates the shape only; anything else → `unsupported type annotation` with span (unreachable from Pine source today).

## Divergences from PYNE (documented)

1. `arr[i] = v` / `arr[i] := v` assignment syntax — PYNE raises ValueError ("Unsupported reassignment target"); we implement it per the slice spec.
2. Non-array `for … in` → `EvalError`; PYNE runs zero iterations silently.
3. `for … in` on `na` → zero iterations (both agree, listed for completeness).
4. Subscript OOB write pads with na up to a hard 100 000 cap; PYNE has no cap.
5. `input.*` count, function registration rules, etc. inherited from earlier slices unchanged.

## What remains out of scope (all → `EvalError`, named)

- Series/history (`close[1]`), **cross-bar `var`/`varip` persistence** (4g), `bar_index`/`time`/OHLCV hosts. Note: single-bar `var`/`varip` declarations are accepted and behave as plain assignments (verified by `var_and_varip_declarations_are_plain_assignments`); only persistence across bars is out of scope.
- `ta.*`, `plot`/drawing, `request.*`, UDT-qualified methods on builtin namespaces (`math.pi` is still a constant, not a method).
- `import`/`export`/`library()`, enum values, qualifier enforcement, fixed-point/type checking of array element types.
- `math.sum(source, length)` series form.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 463 passed (52 new eval_arrays; 2 stale expectations updated)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4g scope

- Series engine: bar loop driver, OHLCV injection, `bar_index`, `time`, `time_close`, `barstate.*`
- History access `x[n]` on series (ring buffer per series or persistent snapshot model — decision point), `var`/`varip` persistence across bars
- `ta.*` builtins with call-site span-keyed state (`sma`, `ema`, `rma`, `stdev`, `crossover`, `crossunder`, `cross`, `barssince`, `valuewhen`, …)
- `plot`/`plotshape`/`hline` stubs (record-only), `input.*` gains source params
- `barmerge` semantics: confirm vs realtime bars, `request.*` stubs

## Slice 5 scope (compiler)

- Type/qualifier checker over the same AST (element types, series/simple/input/const flow), constant propagation, error messages with spans, `library()` linking, dead code elimination, "compile to host evaluator" codegen story, publish/typing docs.
