# Slice 5c handoff — IR control flow (if/for/while/switch/once, break/continue)

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5d prep)
card: pyne-rust slice 5c: IR control flow (if/for/while/switch/once, break/continue)
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - src/ir/mod.rs — new ops: `IsNa`, `MakeNumber`, `Dup`, `Match`, `Trap`; verifier covers them
  - src/ir/lower.rs — block scoping, control-flow lowering, loop machinery
  - src/ir/vm.rs — VM support for the new ops
  - src/ir/mod.rs — verifier unchanged in structure (new ops are covered)
  - tests/ir_flow.rs — 52 tests (incl. a 30-case interpreter/IR parity battery and two 1M-iteration guard tests)
  - GLOSSARY.md — `Jump patch`, `Loop signal`
  - okf/log.md

## What landed

| Construct | Lowering | Notes |
| --- | --- | --- |
| `if` / `elif` / `else` (statement and expression) | `JumpIfFalse` + body value join; both arms leave exactly one value | Empty `else` arm pushes `na`; elif is a nested `else`-`if` |
| `for i = a to b [by s]` | per-iteration `end` re-eval, step latch (implicit ±1 from first iteration), direction check, 1M-iteration `Trap`, per-iteration `i` binding (`Int` when integral, else `Float` — interpreter parity) | dynamic bounds; na start/end/step → zero iterations; `by 0` → zero iterations |
| `while` | same skeleton; truthy test per iteration; `while loop exceeded 1000000 iterations` | value = last body value (na if never entered) |
| `break` / `continue` | jumps registered on the innermost loop's target lists; `Trap`-free; `continue` lands on the increment sequence | nesting-correct; `break` outside a loop is a lower error (`break outside of a loop`, span) |
| `switch` | subject in a slot (or no subject); arms evaluate patterns, `Match` op implements na-semantics (`na` pattern matches only `na` subject); default arm; multi-value (tuple) arms via OR of per-element matches; no match → `na` | multi-statement arms supported; emit order = source order |
| `once` | flag slot (Na-initialized → falsy); body runs at most once per **run** (never per bar) | with/without test expr |
| block scope | slots are allocated per binding; blocks push a scope map; shadowing restores outer bindings after the block | matches interpreter frame semantics exactly (incl. `x = 1` shadowing vs `x := 1` writing through) |
| `:=` / `+=` on undefined name | **runtime** `Trap` (`cannot assign to \`x\`: not defined`, statement span) | compile-time check would be unsound under branches; interpreter-identical behavior |

## Loop-exit value discipline

Every block pushes exactly one value; loops store the body's last value into a
scratch slot (`LASTV`, init `na`) and every exit path reloads it — normal exit,
`break`, and `na`-guard exits all agree, so the verifier's stack-depth check
passes at every join.

`for` counter binding uses `MakeNumber` (Float→Int when integral and |v|<2^63),
matching the interpreter's `loop_counter`.

## Verifier extensions

`IsNa`, `MakeNumber`, `Dup`, `Match` — no operand checks needed beyond the common
span check. `Trap` is a terminator (no successors) and validates its message-string
index; its stack delta is 0 for the dataflow pass. Jump-range and join-depth
rules unchanged.

## Pragmatic divergences (documented, intentional)

- `switch` on a subject: patterns are evaluated (as the interpreter does); the
  na-match rule is a single `Match` op rather than 3 branches — same semantics.
- Loop counter is `Int` for integral values (interpreter does the same via `loop_counter`).
- `once` without a test still pushes `na` when it does not fire (interpreter: identical).
- Loop values from empty bodies are `na` (interpreter: `Value(None)` → `na`).

## 5d scope (next)

- Functions/calls/methods on the IR: `Call`/`CallFn`, frames on the value stack
  (`base`, callee, return pc), recursion cap 256, named args resolved at compile
  time, tuple return + destructuring via arrays, method dispatch by receiver type.
- Runtime-defined-name traps stay as-is (they already work branch-sensitively).
- Series/ta hooks remain 5d+; slots for OHLCV arrive with the bar-loop driver.

## 5a/5b carry-overs fixed in passing

- `for`-step `na` handling is a *jump to exit* (interpreter silently skips the
  loop) — an earlier draft emitted a `Trap` with the wrong message.
- `continue` previously landed after the increment → infinite loop; now lands on
  the increment itself.
- Unpatched explicit-`na`-step exit jump (`u32::MAX` sentinel reached the
  verifier) — now threaded into the loop's epilogue patch set.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 772 passed (52 in tests/ir_flow.rs, incl. 30-case interp/IR parity battery)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)
