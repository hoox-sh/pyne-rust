# Slice 5a — Compiler design + IR plan (design only)

Status: DRAFT for review — **no implementation in this slice**.
Author: oo-rust · Date: 2026-11-25 · Card: `pyne-rust slice 5a: compiler design + IR plan (no implementation)`

Audience: oo-checker (review), oo-spec-2 (5b–5e cards), oo-spec-1 (scope decisions).

## 1. Goal and source-of-truth boundary

Goal: define how PYNE's compiler concept (compile Pine v6 once per script, then
run a fast inner loop over bars) maps onto this Rust codebase, and decide what
the *first* compiler slice builds.

Source of truth, in descending order:

1. **The Rust interpreter** (`src/eval/`) — the only executable spec we fully
   own. 661 tests pass on it; every semantic decision in this plan defers to it
   for behavior, and it stays as the reference and fallback.
2. **PYNE** (`../pynescript/src/pynescript/compiler/`) — the *architecture*
   source: what gets hoisted, how state is laid out, how the bar loop is
   structured, what the object-mode/numeric-mode split buys. Used as a design
   oracle, not as a drop-in.
3. **Pine v6 docs** — language semantics where our ports already document a
   divergence (e.g. `stdev` default), kept as-is unless a later slice re-litigates.

Explicitly out of scope for 5a: any code, any crate, any benchmark.

## 2. The interpreter baseline (what we already have)

- `src/eval/mod.rs`: `Value` (Rc-shared arrays/objects/functions), `Env` scope stack
  (global + block + function frames), `eval_bars` bar loop with per-bar fresh
  locals, `var`/`varip` span-keyed persistence (scalar-snapshot rule), series
  engine (absolute-bar-indexed shared buffers, span-keyed derived-series sites, NaN padding),
  call-site-keyed `ta.*` state with per-bar memoization.
- `src/eval/builtins.rs`: scalar builtins (`math.*`, `str.*`, `na`/`nz`, `input.*`, `array`).
- `src/eval/ta.rs`: 30+ ta functions, multi-output via `Array` values.
- `src/eval/plots.rs`: plot-family recording stubs, `request.security`, `library`/`export` registry.
- Tests: **661** across 18 test files (lexer, parser, unparse, eval_* 30+ files of golden +
  hand-computed cases). Goldens mirror PYNE's `eval_golden.py` outputs (169 cases).
- The interpreter is effectively PYNE's **object mode** (pure dynamic dispatch,
  no JIT) — it is correct-first, "slow but sure".

What it proves: the semantics are implementable, testable, and pin-down-able. It
does **not** prove anything about throughput; it is the correctness oracle, not
the performance story.

What the interpreter is *not*: a compiler. It re-walks the AST every bar, re-resolves
names per access, re-validates arity per call, and re-checks types per operator.
Rough order of magnitude vs. a tight loop: 5–20× slower than an
eagerly dispatched loop. That's the gap the compiler closes — but only where it
pays: dispatch overhead and name/arity resolution, not the math.

## 3. Options considered

| Criterion | (a) bytecode IR + VM | (b) Rust source codegen | (c) serialized IR for worker/WASM |
|---|---|---|---|
| Semantic fidelity vs interpreter | **Same IR ops, same `Value` model; trivially shared builtin layer** | New code paths from AST → Rust tokens → rustc; semantics drift likely | Identical to (a) |
| Build cost | None at runtime beyond VM start; zero external crates | Needs rustc at runtime or a build-time codegen step; toolchain at runtime; huge latency; not viable for a library | (a) + (de)serialization only |
| Debuggability | Spans on every instruction; verifiable; single step-able VM | Binary blobs or `.rs` files; two-language debugging; worse | Same as (a) |
| Iteration speed / CI | In-process tests | Cycle time = rustc invocation per fixture | Same as (a) + serialize tests |
| WASM/worker reuse | Via `#[cfg]`-free portable codebase; wasm32 target is just another build | Practically impossible without embedding a toolchain | **This is (a) with a reader/writer** |
| Failure modes | Bad IR → clean verifier error | Miscompiles, wrong-target bugs, unsafe codegen | Corrupt cache — mitigated by versioned hash |
| Peak performance ceiling | Good (still dynamic values); not native | Highest (inlined typed loops) | Good (same as (a)) |
| Match to repo constraints (no crates, no network) | **Yes** | Partially (needs toolchain; breaks hermetic builds) | Yes |

**Recommendation: (a), with (c) designed in but not built until 5e.** Do not do
(b). Rationale: our constraint set (no external crates, no toolchain bootstrap,
everything must be checkable in one `cargo test`) rules out (b) outright, and the
speed delta to a VM is irrelevant until profiling says otherwise. (c) is simply
(a) plus a stable-ish binary encoding; design the IR to be serializable from
day one (no pointers in the IR; everything indices into tables) and serialize
in 5e if the host needs it.

Why this also mirrors PYNE: PYNE's "numeric mode" is *generated Python run
through CPython/Numba* — i.e. still a bytecode VM (CPython's) with a JIT on top.
Their portable, embeddable mode (object mode) is an AST walker — our interpreter.
The PYNE analogue of this proposal is "give the interpreter a real compiler
front-end instead of an AST walker, and keep the runtime". We get most of the
numeric-mode win without a second language or a JIT dependency.

## 4. IR design (sketch)

Design rules: no pointers; everything is indices; spans on every instruction;
stack-based with a separate call stack; instruction stream is `Vec<Instr>` per
function; constant pool and function table are per-module.

### 4.1 Value model
Unchanged from the interpreter: `Value` (Rc-shared arrays/objects/functions,
`NaN`-backed na). No NaN-boxing, no untagged ints in v1 (see §11).

### 4.2 Operands & instruction form
```
struct Instr { op: Op, a: i64, b: i64, c: i64, span: u32 }   // 16 bytes, aligned
```
- `a`, `b`, `c` are generic slot operands whose meaning is defined per op
  (constant index, slot index, jump target, site key, callee index).
- `span: u32` indexes `Module::spans: Vec<Span>` — one map, no inline Spans.

### 4.3 Instruction set (grouped)
```
;; constants & slots
Const(k)           → push consts[k]            // Int/Float/Bool/Str/Color/Na
Load(slot) / Store(slot) / Declare(slot)       // local slots; Declare = var semantics flag
LoadGlobal(name)   / StoreGlobal(name)         // globals by string-constant index
LoadMember / StoreMember(name_idx)             // UDT/method field, namespace member
LoadIndex / StoreIndex                          // a[i], series[n] (dispatcher inside)

;; scalar ops (all define NaN-in → NaN-out)
Add/Sub/Mul/Div/Mod, Neg, Not, And/Or (bool ops on Value), Not
CmpEq/CmpNe/CmpLt/CmpLe/CmpGt/CmpGe           // interpreter compare rules
MakeArray(n) / MakeTuple(n) / Dup/Drop/Swap

;; control flow (structured; compiled from if/for/while/switch)
Jump(t)  JumpIfFalse(t)  JumpIfTrue(t)
ForRangeInit(slot, to_end?) / ForIter(slot, end_slot)  // or compile loops to jumps only
Return                                                  // implicit na() at end of main

;; calls
CallFn(fn_idx, argc, kw?)         // user function; kw via names table for Pine's named args
CallBuiltin(builtin_idx, argc)    // builtins table (§8); TA builtins take a site key
CallBuiltinSite(builtin_idx, site: u32, argc)   // ta.* / series-producing builtins
RaiseFrame(n_frames)             // internal: unwind for try-less error model

;; series / runtime
BarCurrent(idx)                   // 0=open ... 4=volume, 5=time, 6=bar_index (cheap globals)
SeriesNew / SeriesGet / SeriesSet // usually fused into sites; explicit ops kept for clarity
VarPersist / VarSnapshot          // var/varip read/write through the session, same rules as 4g
Once(flag_idx)                    // compiled `once` — flag in session

;; errors
Expect(kind?)                      // only in verifier builds; zero-cost otherwise
```
~50 ops. Tuple return and destructure = `MakeArray` + `LoadIndex`. `switch`
compiles to compare chains. `for … to` compiles to `Load/Const/JumpIfFalse/Store/…`
with the loop counter as a slot; `for … in` over an array snapshot uses the same
snapshot semantics as the interpreter (materialize iterator first).

### 4.4 Call frames
`Vm { stack: Vec<Value>, frames: Vec<Frame>, session: BarSession, bars: BarMeta }`.
`Frame { base: usize, function: FnIdx, return_ip: usize, }`. Locals live on the
stack between `base` and `base + n_locals`; compiler computes max locals per
function with a linear scan (no general liveness needed for slot reuse within a
straight-line region — v1 keeps one slot per source variable, no coloring).
Recursion cap 256 (matches interpreter, `MAX_CALL_DEPTH`).

### 4.5 Constants & spans
`Module { consts: Vec<Value>, strings: Vec<String>, spans: Vec<Span>, functions: Vec<Function>, builtins: BuiltinTable }`.
Module hash = content hash for caching (§9). `Function { code: Vec<Instr>, n_locals: u16, name: String, span: Span }`.

### 4.6 Multi-output
Tuple = `Array`; destructure = `LoadIndex`×n against the array + binds. No new
machinery. `ta.bb`/`ta.macd` reuse the interpreter's `Array` values verbatim.

### 4.7 Error model
Identical to today: `Err(VmError { span: Span, message: String })` prefixed
`bar N:` at the boundary; deopt points (every instruction) carry `span` so the
message can always name the source construct. There are no user-catchable
exceptions; `try` does not exist in Pine.

## 5. Compilation pipeline

```
source ──parse──▶ AST ──lower──▶ IR (Vec<Instr> + tables) ──verify──▶ Vm
                    │                                     ▲
                    └── existing parser (unchanged)       └─ spans attached at lower time
```

Stages:
1. **Lowering** (`lower.rs`): one pass over the existing AST. Reuses the
   interpreter's semantic decisions *deliberately*: same `Value`, same rules
   for na propagation, same series/site model, same builtin entry points.
   Control flow: structured jumps; dead-code pass optional (defer).
2. **Verifier** (always on, cheap): stack-depth balance per basic block, jump
   targets in-bounds & block-aligned, `Store` to declared slots, site keys unique,
   const indices in range. Panics here = compiler bug, never user error.
3. **Optimizer** (opt-in,
   `--opt=basic`): constant folding (respecting NaN semantics: never fold
   `x*0` → 0 since `na*0 = na`), jump threading, dead store elimination.
   **No reassociation, no NaN-unsafe float rewrites.**
4. **Execution**: `Vm::run_script(&Module, &[Bar]) -> Result<Vec<Value>, VmError>`
   mirroring `eval_bars`, plus `run_script_full` → `EvalOutput` (plots/exports reuse `plots.rs`).

Where the interpreter does its work today maps 1:1: `eval_bars` → VM entry;
`eval_stmt_flow` → straight-line IR; `Flow::Break/Continue` → jump patching;
`Flow::Value` propagation → stack discipline.

## 6. Numeric vs object mode — without numba

PYNE needs two backends because numba can't express "any Python object". We do
not have that constraint. Decision:

- **One backend: the VM**, which is "object-capable" by construction (tagged
  values). No `force_object_mode` retry, no dual emitters.
- **No numba, no second language.** `numba_builtins.py` has no counterpart;
  kernels are normal Rust functions over f64 slices (object-safe via the same
  `Value` boundary if needed later).
- **Numeric specialization is *not* in scope for 5b–5e.** If profiling later
  justifies it, the shape is: a per-function monomorphization pass that rewrites
  `Value`-typed arithmetic into a `f64xN` fast path with a dynamic guard
  (`IsFloatSeries` region markers), falling back to generic ops — never a
  separate semantics. Recorded as an open decision (§12), not a plan item.
- `ta.*` stays exactly as today (shared kernels), which is what makes
  "compiled vs interpreted must agree bit-for-bit-ish" achievable.

## 7. Series & state in the IR

The 4g/4i semantics carry over unchanged; the VM only replaces *how the script
is driven*:

- **Call-site keying**: compile-time dense `SiteKey(u32)` replaces span-start
  keys (still recorded for diagnostics). One counter per module, deterministic
  across compilations of the same source (stable across runs → cache-friendly).
- **Site buffers**: identical `BarSession::series_sites` model — absolute
  bar-indexed, NaN-padded at bar start, last-write-wins within a bar. VM holds
  the session; `run_script` builds it exactly like `eval_bars`.
- **`var`/`varip`**: `VarPersist`/`VarSnapshot` ops call the same helpers
  (`scalar_snapshot`, declared-span keys, write-through) — literally the same
  functions, not a reimplementation.
- **OHLCV**: same shared `Rc<RefCell<Vec<f64>>>` buffers; `BarCurrent` op
  reads the OHLCV vector of the current bar directly (no lookup).
- **ta.\***: `CallBuiltinSite(ta_id, site, argc)` → same `TaState` enum and
  seeding; the VM does not re-implement kernels.
- **Memoization**: same per-bar memo keyed by `SiteKey`; a 5e optimization may
  elide it when the site provably executes ≤ once per bar (single-threaded
  straight-line or dominating branch), but correctness never depends on it.
- **History reads**: `LoadIndex` on a series uses `Series::at` — unchanged.

## 8. Builtins and functions

Dispatch: static table `BUILTINS: &[BuiltinEntry { name, arity: (min, max), named_allowed, mode, call }]`,
`call: fn(&mut Vm, &[Value], &dyn Fn(&str) -> Option<Value>, Span) -> Result<Value>` — i.e. the
existing `builtins.rs`/`ta.rs` entry points adapted, **not** rewritten.

- **Pure vs stateful**: every entry marked `Pure` or `Stateful(site)`; verifier
  requires the site operand iff stateful.
- **Named args**: resolved at lower time to positional slots; Pine named-arg
  rules (no double-binding, required positions filled, unknown names rejected)
  become **compile-time** errors with spans — better than today's runtime error,
  same messages.
- **Defaults**: default expressions lowered inline at the call site when arg
  missing (same semantics as today: evaluated in callee frame is preserved by
  lowering them *into* the callee body under `LoadSlot` guards — or, simpler,
  evaluated at the call site like today's `eval_call` does; keep behavior).
- **Methods** (UDT/arrays): receiver is slot 0; method table stays as in the
  interpreter (`Frame::Dispatch` on receiver type) — no new machinery.
- **`input.*`/`plot.*`**: same stubs; the `EvalOutput` shape is unchanged.

## 9. Caching

- Key: `sha256(compiler_version || source)` — compiler version baked in as a
  constant; bump on any IR/semantics change. (PYNE does the same via
  `_DISK_META_VERSION`; the lesson there is that skipping the version bump is
  how stale-IR bugs happen — we make it unforgettable by `const IR_VERSION: u32`.)
- In-memory LRU (128 entries) first; optional disk cache under
  `$XDG_CACHE_HOME/pyne-rust/compile` (opt-in env var `PYNE_IR_CACHE=1`, default off).
- **No cache of native code.** Entries are immutable `Module` (Rc) structures.
- Libraries (slice 5+): each library source compiles to its own `Module`; cache
  key includes dependency hashes (hash of imported library's key), so a lib
  change invalidates importers. Import resolution itself stays beyond slice 5e.

## 10. Parity strategy

Layers, in landing order:

1. **Unit**: every IR op gets interpreter-vs-VM differential tests on literals.
2. **Golden reuse**: the 169-case eval golden suite and the 18 test files
   run against the VM via a switch (`PYNE_BACKEND=vm` env or a `cargo test --features ir`
   in 5b+). Gate: byte-identical output (Float exact equality is fine — same
   kernels; NaN outputs both NaN).
3. **Full suite**: `cargo test` with the VM as the default backend for
   `eval_bars` entrypoints (feature-flagged), all 661 tests must pass.
4. **PYNE oracle (where feasible)**: PYNE can execute the corpus headless; keep
   using it via `scripts/eval_golden.py` for the overlap subset, plus a small
   `scripts/vm_parity.py` comparing VM outputs to the interpreter outputs
   (not to PYNE) on synthetic multi-bar scripts. PYNE compiler comparison is
   *aspirational only*: its numeric mode excludes UDTs/strings/maps — the same
   class of scripts we'd compare.
5. **Differential fuzzing** (5e): structured generator over the AST with a
   fixed seed corpus; interpreter vs VM; any NaN-vs-NaN mismatch is a failure.

Divergence budget: **zero** known-semantic diffs. Performance target: ≥2× faster
on ta-heavy scripts at slice 5e; measure, don't promise, beyond that.

## 11. Slices

> Numbering reconciled in slice 5e (2026-11-25): 5b/5c shipped as split
> scalar-VM and control-flow slices; 5d shipped functions/call frames/tuples;
> **5e is the array slice**; methods/UDTs moved to 5f; series/ta to 5g;
> parity/perf/cutover to 5h. Historical text kept below for the record.

- **5b — IR + scalar VM** (shipped): ops for arithmetic/compare/logic/const/
  locals/jumps + verifier; scalar parity battery.
- **5c — Control flow** (shipped): if/for/while/switch/once/break/continue,
  block scoping; interpreter parity. (Functions were *not* in 5c.)
- **5d — Functions** (shipped): `FunctionDef` lowering, `CallDyn` with
  frame-based calls, recursion cap 256, tuple returns/destructuring,
  interpreter parity.
- **5e — Arrays** (this slice): `Value::Array` from 4f reused; `array.*`
  builtin calls through the shared `call_builtin` kernel; subscript read/write
  (negative wrap, OOB→na read, pad-with-na grow, 100k cap); `for … in` with
  snapshot semantics; collection annotations as no-ops.
- **5f — Methods + UDTs**: `method` dispatch on the IR, UDT construction and
  field access, `x.copy()`-family; no series/ta yet.
- **5g — Series/ta integration**: bar loop driver on shared `BarSession`,
  site keys, `var`/`varip`, all ta.* and series ops via existing kernels;
  plot recording identical to the interpreter.
- **5h — Parity & perf**: full interpreter/IR parity sweep, benchmarks,
  optional IR cache / cutover decision (interpreter remains the default until
  then).

Each slice: docs/port/slice-5x-handoff.md, GLOSSARY additions (`IR`, `Site key`,
`Frame`, `Verifier`), board proof, never Done without checker.

## 12. Non-goals and risks

**Non-goals (5a–5e):** rendering; request/import semantics; strategies/brokers;
UDT layout optimizations; NaN-boxed values; threads/simd; a stable binary IR
format (design allows it, not promised until 5e+); replacing the interpreter
(keep it as the reference for at least one release cycle).

**Risks & mitigations**
- *Semantic drift VM vs interpreter* → shared kernels + shared test harness;
  the VM must never reimplement `ta.*`.
- *Span/error fidelity loss through lowering* → verifier requires `span != u32::MAX`
  on non-trivial ops; error-message golden tests updated only deliberately.
- *Optimizer unsoundness* → const-fold only on NaN-safe identities
  (`x+0`, `x*1`, `x*0` is **not** foldable); every fold has a unit test.
- *Cache poisoning across compiler versions* → `IR_VERSION` in the hash; disk
  cache off by default until 5e.
- *Variable-slot bugs in closures across the global frame* → frames and slots
  mirror interpreter scoping exactly; 5c adds targeted closure/method tests.
- *Scope creep into a "real compiler"* → slices are independently reviewable;
  anything beyond 5b in 5b is rejected at review.
- *PYNE oracle unusable* (numba absent/version skew) → irrelevant; oracle is
  advisory (§10.3), parity gate is internal.

## Decision requested (see handoff)

1. Approve VM (not (b)/(c) now).
2. Approve `IR_VERSION` interlock and cache default-off.
3. Approve scope cut of numeric specialization to 5e-or-never.
4. Approve `eval_script` staying interpreted; VM exposed via `eval_bars_ir`/`EvalOutput`.
