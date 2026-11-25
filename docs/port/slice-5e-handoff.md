# Slice 5e handoff — IR arrays + subscripts + `for … in`

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5f prep)
card: pyne-rust slice 5e: IR arrays + subscripts + for-in
plan: docs/port/slice-5a-compiler-plan.md §11 (numbering reconciled there)
artifacts:
  - src/ir/mod.rs — new ops: `LoadBuiltin`, `GetAttr`, `ArraySet`, `ForInSnapshot`;
    `ArrayLen` delta fixed 1 → 0 (latent 5b bug: VM pops/pushes one, verifier
    believed +1; no code emitted `ArrayLen` before 5e, so it was never observable)
  - src/ir/vm.rs — `ArrayIdx` upgraded to full interpreter index semantics;
    `ArraySet` (pad/grow/cap/no-op-negative); `ForInSnapshot`; `GetAttr`
    (namespace member resolution, `array.copy` as bound builtin); `LoadBuiltin`;
    builtin dispatch inside `CallDyn` (`Value::Builtin` / `Value::BoundBuiltin`)
  - src/ir/lower.rs — subscript read/write lowering, `for-in` lowering,
    `array.new/from/…` calls (no special-casing — they flow through builtins),
    `Specialize`/`Qualify` unwrapping in callee position, bare `na`/`nz` as
    builtin callees
  - src/eval/mod.rs — `builtins` module re-exports (`call_builtin`,
    `global_builtin`, `namespace_member`) `pub(crate)`; `index_value` made
    `pub(crate)`; all array semantics are the *same kernels* as the interpreter
  - tests/ir_arrays.rs — 66 tests (incl. a 56-case interpreter-parity battery)

## Array semantics (identical to the interpreter — shared kernels)

| Operation | Rule |
| --- | --- |
| index coercion | `na` → `na` result; float truncates toward 0; numeric strings parse (`"1"`→1); `true`/`false` → 1/0; other non-numbers → `subscript: index must be a number, got …` (span = subscript for reads, statement for writes) |
| negative index | wraps (`i + len`); still negative → read `na`, write is a **no-op** |
| `i >= len` | read → `na`; write → array grows with `na` padding to `i+1` |
| write cap | `j >= 100_000` → `subscript index out of range (max 100000)` (exact interpreter message), span = statement span |
| non-numeric growth cap on `array.set` builtin | `array index out of range (max 100000)` (exact interpreter message) |
| `i < 0` beyond start | no error, no write (PYNE) |
| array equality | by content (`Rc<RefCell<Vec<Value>>>` derived PartialEq) |
| aliasing | `y = x` aliases the buffer; `array.copy` is a shallow clone |

## Builtin dispatch (new in this slice)

Scripts call builtins through `CallDyn` with a value callee, exactly like user
functions — one dispatch path. `CallDyn` now classifies the callee:

1. `Value::Function` → the 5d path (frame dispatch) — unchanged.
2. `Value::Builtin(tag)` → `call_builtin(tag, args, span)` — the *same* builtin
   implementation the interpreter uses, so messages, arity checks and array
   semantics are bit-identical. Named args: `input.*` tolerates and drops them
   (headless inputs); every other builtin errors
   ``builtin `tag` does not accept named arguments`` (interpreter behavior).
   `ta.*` (any tag) → hard error `ta.{x} is not supported by the IR yet (slice 5g)`.
   `request.security` → hard error (no series in the IR yet).
   `input.source` → `na` (matches the headless interpreter, where `close`
   is undefined).
3. `Value::BoundBuiltin(recv, tag)` → receiver prepended to args, then
   `call_builtin` (e.g. `x.copy()` → `call_builtin("array.copy", [x])`).
4. `Value::Namespace` callee → `` `ns` is a namespace, not a function ``.

Member access (`a.b`) lowers to `GetAttr`: namespace receiver → shared
`namespace_member` (e.g. `array.push` → `Builtin("array.push")`, math consts,
`str.*`); array receiver + `copy` → bound-builtin value; anything else →
`no method or property `x` on array (try array.* functions)` / `member access
on {type} is out of scope`. A bare `f = array.push` then `f(x, 1)` works —
builtins are first-class values, as in the interpreter.

`ta.stdev.p` and UDT method resolution (`find_method`) are *not* ported;
both are 5f/5g items. UDT constructor calls (`Type` callees) error explicitly
(`type constructors are not supported by the IR yet (slice 5f)`).

## `for … in` lowering

```text
evaluate iter                       // pushed once
ForInSnapshot                       // array → shallow-cloned snapshot (Vec::clone)
                                    // na → na; anything else → trap "for-in over
                                    // {type} is not supported (expected an array)"
Store(src)                          // snapshot slot (loop-invariant)
lastv = na                          // loop value; na when zero iterations
loop:
  idx >= len(src) → exit            // ArrayLen on the snapshot; na length ⇒ exit
  push_scope; bind target (Name)    // block scope per iteration
  element = ArrayIdx(src, idx)      // (wrap_index, Int indices only)
  body…                             // existing stmt discipline; break/continue patched
  lastv = body value                // per-iteration
  idx += 1; jump loop
exit:
  push lastv
```

- Snapshot semantics match PYNE/interpreter: pushes/clears in the body do **not**
  extend the iteration (tested).
- The loop variable is block-scoped per iteration and not visible after the
  loop (same as the interpreter).
- No iteration cap: the snapshot is finite, so termination is guaranteed by the
  array, not by a counter. (`for to/by` keeps its 1M guard.)
- `continue` → the `idx += 1` block; `break`/`return` paths jump to `exit`,
  which loads `lastv`.

## Interpreter parity

`tests/ir_arrays.rs::interpreter_parity_battery` — 56 cases covering
construction, all mutation builtins, subscripts (reads, writes, padding, caps,
wraps, coercions), for-in (incl. snapshot & zero-trip), aliases/copies,
destructuring, and error cases. Values, error messages **and spans** match.
Full suite: 893 passed, 0 failed.

## Documented divergences / notes

1. `subscripting {type} is out of scope (slice 4g)` — the IR keeps the
   interpreter's message verbatim (including the stale slice reference) to
   keep parity; flagging for a message cleanup in 5h (both sides, one commit).
2. Augmented assignment on subscripts errors with the interpreter's exact text
   (`augmented assignment requires a simple name target`).
3. `ta.*` / `request.security` / namespace `.new` UDT construction are
   explicit "not supported by the IR" errors with spans, never silent values.
4. `input.source` in a headless IR run yields `na` (no bar context); matches
   the interpreter with no script-level `close` binding.
5. The `array.set`/subscript write cap shares one constant: 100 000.
6. Duplicate destructure targets are still rejected at lower time (5d
   divergence, unchanged).

## 5f boundary (not in this slice)

- UDT declarations, construction (`Point.new(...)`), field access/assignment,
  bound methods, `method` dispatch, `udt.copy` dispatch on the BoundBuiltin
  path (already plumbed).
- `array.from` with type annotations stays a no-op (as now).
- `ta.*` and series/history and plots remain 5g; parity/perf cutover 5h.

## Verified

`cargo fmt --check` ✓ · `cargo clippy --all-targets -- -D warnings` ✓ ·
`cargo test` — 893 passed, 0 failed · `python3 scripts/eval_golden.py --check`
— OK (169) · `./scripts/verify.sh all` — all passed (5 passed, 1 skipped).
