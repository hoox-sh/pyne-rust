# Slice 5b handoff — IR + scalar VM with verifier and interpreter parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5c prep)
card: pyne-rust slice 5b: IR + scalar VM with verifier and interpreter parity
plan: docs/port/slice-5a-compiler-plan.md §4–§10
artifacts:
  - src/ir/mod.rs — `Op` (26 ops), `Instr { op, a, b, c, span }`, `Module` (consts/spans/strings/code), `verify()`, `IrError`, `eval_script_ir`, `eval_expr_ir`
  - src/ir/lower.rs — AST → IR for the scalar subset; seeded globals mirror `Env::new`
  - src/ir/vm.rs — stack VM over the interpreter's kernels
  - src/eval/mod.rs — `unary_op` kernel shared by interpreter and VM (interpreter's `UnaryOp` arm delegates; VM calls directly)
  - tests/ir_scalar.rs — 59 tests (verifier rejections incl. stack overflow + inconsistent join depth, op semantics, parity)

## Op table (26)

| Group | Ops |
| --- | --- |
| consts | `Const(k)` |
| slots | `Load(s)` `LoadNamed(string_idx)` `Store(s)` `Pop` |
| arithmetic | `Add Sub Mul Div Mod` |
| bitwise | `BitAnd BitOr BitXor Shl Shr` |
| unary | `Neg Pos Not Invert` |
| compare | `Cmp(0..5)` → `Eq NotEq Lt LtE Gt GtE` (folded with `AndBool`/`OrBool`) |
| logic | `AndBool OrBool` — fold-only; surface `and`/`or` use jumps |
| control | `Jump` `JumpIfFalse` `JumpIfTrue` |
| end | `Halt` (top of stack, or `na` if empty) |

`Jump*` carry the target in `a`; `Span` is an index into `Module::spans`. Unsupported
nodes (calls, control flow, series/ta, subscripts, attribute access, tuples, UDTs,
imports, `export`) lower to a span-carrying `IrError` naming the node — never a guess.

## Lowering notes

- One slot per declared name (reused on re-declare, matching `define`); scratch
  slots allocated per compare-chain; globals seeded into slots 0..9
  (`na, math, str, input, array, barstate, ta, request, time, bar_index`) — identical to `Env::new`.
- Undefined name in *loadable* position compiles to `LoadNamed(idx)`, a **runtime**
  `undefined name \`x\`` error with the use-site span — this preserves interpreter
  short-circuit semantics exactly: `false and undefined_name` compiles and yields
  `false`, and `undefined_name and true` errors at run time.
- Undefined name in `:=` / `+=` position is a **compile-time** error
  (`cannot assign to \`x\`: not defined`); sound in 5b (no control flow yet);
  must become a runtime check in 5c when branches can skip it.
- `and`/`or` lower to `JumpIf{False,True}` chains (na is falsy, result is a plain
  Bool) — matches the interpreter bit for bit, including `1 and 2 == true`.
- `compare` chains evaluate all operands, fold with `AndBool` (interpreter behavior).
- Ternary is a two-jump branch; `na` test is falsy.
- The interpreter remains the default runtime; the IR path is reachable via
  `pyne::ir::{eval_script_ir, eval_expr_ir, verify, lower_script, run}`.

## Verifier rules

1. every instruction has `span ∈ [0, spans.len())` (no `SPAN_NONE`);
2. `Const` index < `consts.len()`; `Load/Store` slot < `n_slots`; `LoadNamed` string index < `strings.len()`;
3. jump targets ≤ `code.len()` (target == len is legal, = empty successor);
4. stack depth tracked over all paths (worklist dataflow); negative depth → error;
   a block entry reached with a different depth than an existing edge → error
   (`inconsistent stack depth at instruction N`);
5. stack may never exceed `MAX_STACK = 1024`.
Any violation is an internal compiler bug surfaced as `IrError`, never a wrong answer.

## Parity results

- `tests/eval_scalar.rs::golden_matches_pyne_literal_eval`: 169 golden cases
  (163 checked, 6 `unsupported_by_pyne` bitwise skipped) — **all match** when run
  through `eval_script_ir` (test `golden_parity_interp_vs_ir` in `tests/ir_scalar.rs`;
  it also asserts the IR output matches the golden expectation, not just the interpreter).
- `interpreter_and_ir_agree_on_program_battery`: 29 programs (assignments, loops of
  statements, string ops, unary/binary, bool algebra, globals) byte-identical.
- VM entry points share the interpreter's kernels (`binop`, `compare`, `truthy`),
  so divergence is structurally unlikely; the battery would catch it anyway.

## 5c scope (next)

- Control flow: `if`/`elif`/`else`, `for … to/by`, `while`, `switch`, `once`,
  `break`/`continue` — jump patching already exists; loops need slot-based
  iterators and the `for` source expression evaluated once (interpreter matches
  on `1 to N` semantics).
- `once` flag lifetime: **per VM run** (fresh per `eval_bars*` call), never per
  bar — see plan §11 note.
- Functions: `CallFn` op, call frames on the value stack (`Frame { base, fn_idx,
  return_pc }`), caller-visible globals / callee-invisible caller locals (existing
  FrameKind rules), recursion cap 256, named args resolved at compile time,
  methods dispatch as today.
- Tuples/multi-output arrays (destructuring = `LoadIndex` sequence).
- Move `undefined :=` to a runtime check; add `LoadNamed`-style parity for `:=` under branches.
- Plan: unsupported nodes (calls, if, loops, …) become real ops; every error
  keeps its span.

## 5a handoff nits applied (in this slice's commits)

- plan §9/§10: "import resolution stays slice 5" → "**beyond slice 5e**".
- plan §2: "20 suites" → "18 test files" (661 cases), §10 likewise.
- plan §11: explicit note that the interpreter→VM default flip is a **5e** decision;
  5d lands VM behind the flag only. `once` flag lifetime decision recorded in §11.
- GLOSSARY.md: added **IR**, **Site key**, **Frame**, **Verifier**.

## Review fixes (second pass)

- `FunctionDef` lowering now carries `f.span` (was `None`); test asserts `span.is_some()`.
- Verifier stack-overflow path covered by `verifier_rejects_stack_overflow` (1025 pushes → "stack overflow").
- Unary-op logic folded into a shared `pub(crate) unary_op` kernel in `src/eval/mod.rs`
  used by both the interpreter and the VM (same treatment as `binop`/`compare`/`truthy`).

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 720 passed (59 in tests/ir_scalar.rs)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)
