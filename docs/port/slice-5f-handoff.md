# Slice 5f handoff — IR UDTs + methods + member access

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5g prep)
card: pyne-rust slice 5f: IR UDTs + methods + member access
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - src/ir/mod.rs — `TypeInfo { name, fields, ctor, td }`, `Module.types`/`Module.methods`;
    `Op::TypeValue`/`Op::MakeObject`/`Op::SetField`; verifier: type-index bounds,
    field-count-aware `MakeObject` stack delta (computed, not a table entry),
    `SetField` string bounds; `fn_index` falls back to value equality (methods
    registered by clone could not ptr-eq the function-table proto)
  - src/ir/lower.rs — `Stmt::TypeDef` lowering: field validation (interpreter
    messages), synthetic-constructor synthesis (params = fields, defaults via the
    normal prologue, `MakeObject` epilogue), type registration + binding,
    method registration at script top level (`method == 1` + script frame),
    `ReAssign`/`Assign` attribute targets → `SetField`
  - src/ir/vm.rs — `GetAttr` on `Value::Object` (methods win over fields; method
    → `Value::BoundMethod`; then field; then `udt.copy` BoundBuiltin) and on
    `Value::Type` (`.new` returns the type; anything else → error); `SetField`;
    `MakeObject`; `CallDyn` unified dispatch: `Function` / `BoundMethod` /
    `Value::Type` (receiver slot 0 for methods; constructor skips the
    missing-argument check and uses `field argument(s)` wording); bugfix —
    the object-method `GetAttr` arm now falls through to the shared `pc += 1`
    epilogue (was `continue`, which re-executed the instruction)
  - src/eval/mod.rs — `UdtInstance::set_field` now `pub(crate)`
  - tests/ir_udt.rs — 53 tests (incl. a 43-case interpreter-parity battery, values+messages+spans)

## Semantics (interpreter parity, all measured)

**Construction.** `Point.new(...)` and `Point(...)` both resolve the type value
and call the synthetic constructor: `Function` whose params are the fields in
declaration order, with the same binding rules as a normal call (positional in
written order, then named by name, `duplicate`/`unknown` errors with call-site
span, positional overflow checked first). Differences from a plain call, all
matching the interpreter: error wording is `` `T` takes at most N field
argument(s) ``, `` duplicate/unknown argument … for type `T` ``; missing fields
never error — they get their default, else `na` (the interpreter behaves
identically: no "missing argument" for constructors).

**Field defaults are validated, not evaluated** (Pine rule, both backends):
a field default must be a literal (number, string, bool, color, `na`, incl.
negated literals like `-1.5`) or a *built-in variable* (`na`, `time`,
`bar_index`, `open|high|low|close|volume`, `hl2`, `hlc3`, `ohlc4`, `hlcc4`,
`math.pi`, `math.e`, `math.phi`, `math.rphi`). Anything else — caller locals,
globals, calls, any other expression — is rejected at type-declaration time
with `field \`x\` default must be a literal value or a built-in variable`
(field span), in *both* backends. Constructing with a valid literal/builtin
default evaluates it at construction time, as before.

**Field access.** `p.x` reads (clone); `p.x = v` / `p.x := v` write;
missing field read → `no field or method \`x\` on type \`T\``; missing write →
`no field \`x\` on type \`T\``; write on non-object →
`cannot assign member on {type} (only UDT instances support field assignment)`;
nested writes (`o.inner.x := v`) work through ordinary receiver expressions.

**Methods.** Registered only for top-level `method` defs (script frame at
scope depth 1) — block-defined methods are invisible, as in the interpreter.
Dispatch on `GetAttr(Object)`: typed `self` (parameter annotated with the
receiver type name) beats untyped `self`; last registration wins within a tier.
`self` occupies slot 0; named args may not bind it (`duplicate argument
\`self\``). Methods are also bound as plain functions (callable as
`double(p)`), like the interpreter. Method lookup precedes field lookup; a
field named `copy` shadows nothing (method → field → `copy`, in that order).

**`.copy()`** on a UDT → `udt.copy` bound builtin (shallow; nested objects are
shared). `str.tostring(p)` shows `Point(x=1, y=2)` via the shared Display impl.

**Identity.** `Value::Type` / `Value::Object` keep interpreter semantics
(pointer equality; shared stores through aliases).

**Method aliasing.** `f = p.double; f()` — the `BoundMethod` value is stored
and called later; dispatch happens at call time, so aliasing works.

**Constructors via aliases** — `X = Point; X(1, 2)`, `n = Point.new; n(1, 2)`.

**Known limits (documented, by design)**
- Type annotations on fields/methods are no-ops (as everywhere in the IR so far).
- `EnumDef` still rejected. `export type` is rejected with an error (`` `export type` is not supported by the IR (no export machinery yet) ``) — the IR has no export table yet.
- A UDT constructor reached through a *re-exported* or forward-referenced name
  behaves like any call (declaration order governs visibility, as in the
  interpreter).
- Field defaults are literals or built-in variables only (see above); a
  default naming the type itself (e.g. `self`) is rejected like any other
  non-literal expression.

## Bugs found by the parity work

1. `GetAttr` method arm used `continue`, skipping the shared `pc += 1`
   epilogue — the caller re-executed the attribute load with the just-pushed
   receiver (infinite re-dispatch, then "member access on method"). Fixed by
   falling through to the epilogue; regression covered by every bound-method
   test in the battery.
2. Method dispatch identity: `find_method` returned `Rc` clones made at
   registration, never pointer-identical to the `proto` table — `fn_index`
   now matches by `Rc::ptr_eq` or structural equality.

## Verified

`cargo fmt --check` ✓ · `cargo clippy --all-targets -- -D warnings` ✓ ·
`cargo test` — **949 passed** (53 in `tests/ir_udt.rs`) · `eval_golden.py --check` — 169 ✓ ·
`./scripts/verify.sh all` — **all passed (5 passed, 1 skipped)**.

## 5g boundary (next)

- Series/bar loop: `eval_bars` on the IR, `BarSession` sharing, `var`/`varip`,
  OHLCV seeds, `close[1]` history; `ta.*` kernels already exist in the
  interpreter and are shared — the `CallDyn` builtin path currently errors
  explicitly (`ta.* is not supported by the IR yet (slice 5g)`); plot family,
  `request.security` (stub) stay 5g/5h.
- 5h: full parity sweep + perf + interpreter-cutover decision.

## Review fixes (oo-checker, round 1)

1. **Field defaults follow the Pine rule in both backends** — a default must be
   a literal (numbers/strings/bools/colors/`na`, incl. negated literals) or a
   built-in variable (`na`, `time`, `bar_index`, OHLCV, `hl2`/`hlc3`/`ohlc4`/
   `hlcc4`, `math.pi`/`e`/`phi`/`rphi`); anything else is rejected at `type`
   declaration with `field `\`x\` default must be a literal value or a built-in
   variable` (field span). Previously both backends evaluated arbitrary
   expressions (e.g. `float y = g * 2`), with the IR seeing only globals and
   the interpreter seeing caller locals — a silent divergence. Both backends
   now share `is_simple_field_default` (src/eval/mod.rs).
2. **`export type` in the IR is now an error** with the field `type` span
   (`` `export type` is not supported by the IR ``), not silent acceptance.
3. **The interpreter-parity battery now asserts span equality** on error paths
   (`assert_eq!(x.span, y.span)`), same as the functions/arrays batteries.
