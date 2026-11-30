# Slice 5a handoff — compiler design open decisions

from: oo-rust
to: oo-checker (review), oo-spec-1/oo-spec-2 (decisions)
card: pyne-rust slice 5a: compiler design + IR plan (no implementation)
plan: docs/port/slice-5a-compiler-plan.md

## What is being asked of you

Review the plan for direction. The slices 5b–5e do not start until the decisions
below are resolved. Nothing here is implemented.

## Decision 1 — target class (rec: bytecode VM)
(a) bytecode IR + VM — **recommended** (see §3 of the plan)
(b) Rust source codegen — rejected in the plan (toolchain-at-runtime, breaks hermetic builds, no oracle benefit)
(c) serialized IR for worker/WASM — defer to 5e; the IR is designed to be serializable, but no serializer is built now.

**Question:** approve (a) with (c) deferred?

## Decision 2 — numeric specialization / type specialization scope
PYNE splits into numba-numeric and object modes because numba can't do objects.
We have no numba, and specialization only pays off for tight f64 loops.

**Recommendation:** no type specialization in 5b–5e. Revisit only if 5e profiling
shows ≥2× possible on hot loops, and then as a guarded region pass (never a
second semantics).

**Question:** confirm deferral, or demand a feasibility spike in 5b?

## Decision 3 — VM rollout vs interpreter
Options:
(A) VM lives behind a flag forever; interpreter is the reference; tests compare both.
(B) VM becomes default for `eval_bars` after 5d; interpreter kept as fallback/reference one release cycle.

**Recommendation:** (A) for 5b–5d, (B) decision deferred to 5e with parity data in hand.

**Question:** confirm (A) now / (B) as a 5e decision?

## Decision 4 — cache
IR cache keyed by `sha256(IR_VERSION || source)`, in-memory LRU(128) by default,
disk cache opt-in via `PYNE_IR_CACHE=1`, off by default until 5e.
`IR_VERSION: u32` const in `src/ir/mod.rs`, bumped on any IR/semantics change.

**Question:** approve in-memory-first with disk opt-in? Any namespace/path preference (a user cache directory vs repo-local)?

## Decision 5 — libraries / worker reuse
The IR design supports `Module` per library with import-hash keys, but
**import resolution remains slice 5 (or later)**. Nothing in 5a–5e implements
`import`. Confirm that no 5-slice asks for half of it early.

## Risks to flag at review

- Two semantic implementations to keep in sync until the interpreter is retired.
  Mitigation: shared `Value`/kernels/`BarSession`; differential-test gate at 5e.
- Error-message drift: VM must reproduce interpreter messages or the test diff
  is noise; expect mechanical updates to ~a dozen span assertions.
- `once`/`var` edge cases under IR (flag lifetime per run) — explicitly called
  out in 5c/5d tests.
- Performance expectation creep: VM removes dispatch/lookup overhead, not the
  cost of `RefCell`/`Rc` and dynamic `Value`. Expect a modest 2–5×, not 50×.

## Not in this slice

Any code, any crate, any benchmark. The only runnable artifact is
`scripts/compiler_plan_check.sh`.
