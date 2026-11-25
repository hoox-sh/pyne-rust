# Slice 5d handoff — IR functions, call frames, tuples/destructuring

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5e prep)
card: pyne-rust slice 5d: IR functions + call frames + tuples/destructuring
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - src/ir/mod.rs — `Op::{FunctionValue, LoadGlobal, StoreGlobal, LoadNamed, LoadFnName, TestBound, CallDyn, MakeArray, ArrayLen, ArrayIdx, DestructureCheck}`; `Module::{functions, call_sites, globals, n_globals}`; `Function`/`FuncParam`/`ArgBinding`; per-fragment verifier (script + each function)
  - src/ir/lower.rs — two-space naming (absolute globals vs frame-relative locals), `FunctionDef` lowering, call lowering, tuple/destructuring lowering
  - src/ir/vm.rs — frame-based execution, arg binding, recursion guard, tuple ops
  - src/eval/mod.rs — `wrap_index` made `pub(crate)` for the VM (shared kernel, no reimplementation)
  - tests/ir_functions.rs — 55 tests incl. a 34-case interpreter-parity battery (values, error messages, error spans)
  - tests/ir_scalar.rs — 59 tests (3 "unsupported" tests rewritten as supported)
  - GLOSSARY.md — `Function table` (`Call frame` already present)
  - okf/log.md

## Frame layout

- Two disjoint slot spaces share one `Vec<Value>`:
  - **Globals** are absolute (`LoadGlobal`/`StoreGlobal`), indices `0..n_globals`:
    `GLOBAL_SEEDS` (0..9) first, then top-level declarations in source order.
    `module.globals: Vec<(name, slot)>` is the name→slot table; `LoadNamed`/
    `LoadFnName` resolve names through it at run time (never inlined).
  - **Frame locals** are relative: params occupy slots `0..n_params-1`, followed
    by a self-recursion slot (the frame rebinds its own `FunctionValue`), then
    locals in declaration order. The script frame's base is `n_globals`; a
    callee's base is `slots.len()` at the call.
- `Frame { func: Option<usize>, pc, base, stack_base, bound }` — `bound` is a
  64-bit mask (n_params ≤ 64, enforced at lowering) used by `TestBound`.
- On `Halt`/fall-off-the-end the VM pops the top value (na if the stack is
  empty at/below `stack_base`), truncates slots to the frame base, and splices
  the return value onto the caller's stack.

## Function definition lowering

`Stmt::FunctionDef(f)` → `lower_function` registers the function **before**
compiling its body (so later code in the same scope can reference it; recursion
needs no global round-trip), binds the name in the defining scope (script
top-level → global slot; inside a block → that block's binding), then compiles
the body into a fresh frame (`frame_is_script = false`), and emits
`FunctionValue(fidx)` + store (script frame top-level only via
`emit_store`/`emit_load`, so the statement pushes exactly one value, like
every other statement).

Defaults: per-parameter prologue `TestBound → JumpIfTrue → <default expr> →
Store(param)`, in parameter order, evaluated in the callee frame — so a
default may reference earlier parameters and globals (`f(a, b = a * 2)`,
`f(a, b = g)`).

## Calls (`CallDyn { slot, argc }` + `module.call_sites[site]`)

1. Callee expression evaluated first (name resolved via `resolve`, else
   `LoadFnName` → runtime `unknown function \`x\`` at the call span).
2. Args evaluated left-to-right in written order; `call_sites[site]` records
   `Positional` or `Named(string_idx)` per argument.
3. At run time: positional count is checked **before** binding
   (`` `f` takes at most N argument(s), got M ``), matching the interpreter's
   error precedence. Then positionals bind in order, then named args resolve
   by parameter name (`duplicate argument` / `unknown argument` — positional
   first, then named, in written order, same as the interpreter). Missing
   required params error after the binding loop (`missing argument \`x\` for
   function \`f\``), in parameter order.
4. Callee is dispatched by `Rc::ptr_eq` against `module.functions`
   (protos are cloned into the module, keeping identity stable) — so aliases
   (`g = f; g(1)`), redefinitions, and forward references all dispatch to the
   same value the interpreter would see. Non-`Value::Function` callee →
   `` `T` is not callable (v) `` with the call span.
5. Recursion guard: 256 frames; message
   `maximum call depth of 256 exceeded (recursion limit)` (matches interpreter).
   The VM is iterative — no native stack pressure (the interpreter's own tests
   need a 64 MiB thread for the same check).
6. Spans: call-site errors (arity/unknown/duplicate/missing/not-callable/
   unknown-function/depth) carry the call's span — identical to the
   interpreter, and the parity battery asserts span equality.

## Tuples and destructuring

- `Expr::Tuple` → evaluate elements in order, `MakeArray(n)` — a
  `Value::Array` (4f unification; `Rc<RefCell<Vec<Value>>>`, reference
  semantics, so `t == [1, 2]` structural equality works out of the box).
- Destructuring `[a, b] = e`: RHS on the stack once →
  `DestructureCheck(n)` (arity; exact interpreter message
  `tuple pattern has N element(s) but the value has M`) → per element
  `Dup → Const(i) → ArrayIdx → Store`. Out-of-range index would be `na`
  (`wrap_index`, negative wraps). Non-tuple RHS → `cannot destructure
  <type> into a tuple pattern` (same message shape as the interpreter).
- **Duplicate-target detection happens at lower time** (`duplicate target
  \`a\` in destructuring`); the interpreter detects it at bind time. Same
  message, different precedence vs. other errors on the path (see below).
- Non-name elements (`obj.x`, `x[0]`) are rejected at lower time — the parser
  already rejects attributes/subscripts in this position, so this is a second
  belt.

## Verifier additions

Per-fragment (script + each function) checks: `FunctionValue` index <
`functions.len()`; `CallDyn` site index < `call_sites.len()`, `b` ==
`call_sites[site].len()`, named-arg string indices < `strings.len()`;
`TestBound` param index < fragment's `n_params` (script: `u16::MAX` = skip);
`LoadGlobal`/`StoreGlobal` index < `n_globals`; span presence; jump bounds;
stack-delta join consistency (unchanged). `Halt` terminates a fragment (the
function body ends with `Halt`; falling off the end is treated the same).

## Error-message parity (measured, `tests/ir_functions.rs::interpreter_parity_battery`)

34 cases run through `eval_script` and `eval_script_ir` and compared on
`(value | error message, error span)`: function defs/bodies, defaults
(incl. earlier-param references), named/positional mixes, recursion, tuples,
destructuring, and error cases (too many positional, unknown/duplicate/
missing named, not-callable, unknown function, destructure arity/non-tuple).
All match, including spans.

## Documented divergences (intentional)

1. `[a, a] = expr` is rejected at **compile time** in the IR (the interpreter
   rejects at bind time, after the RHS runs). Same message; different
   precedence when *both* the RHS errors and the pattern has a duplicate or a
   bad arity — IR reports the pattern error first. Programs that reach a
   duplicate-target error at run time in the interpreter always fail at
   compile time in the IR; nothing that runs in the interpreter becomes
   silently wrong in the IR.
2. Error precedence at the recursion-depth boundary: the interpreter checks
   depth *before* evaluating arguments; the VM checks inside `CallDyn`, i.e.
   after arguments evaluated. Arguments that themselves trap would surface
   their own error first in the IR at depth 256 instead of the depth error.
   Only reachable at the depth cap.
3. Calls to a name with only a later definition now work in the IR (global
   slot exists by the time the body runs; `LoadFnName` covers never-defined
   names with interpreter-matching message/span). The interpreter resolves at
   call time, so both agree on success/failure; ordering of side effects is
   identical.

## Not in 5d (next slices)

- **5e**: methods/UDTs (`method` dispatch on the IR), `array.*` beyond tuple
  use, `import`/`library`, exports. (`for … in`, `array.get/set` lowerings,
  if needed there.)
- **5f**: series/ta — OHLCV seeds, per-bar frames, ta state keyed by site.
- **5g**: parity/perf sweep and `eval_script` cutover decision.

## Verified (see okf/log.md + card)

`./scripts/verify.sh all` → `all passed (5 passed, 1 skipped)`;
`cargo test` → 827 passed, 0 failed; parity battery 34/34; golden evaluator
corpus 169/169 (`scripts/eval_golden.py --check`).
