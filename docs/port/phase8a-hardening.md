# Phase 8a — compiled backend hardening audit

Date: 2026-11-30 · Branch `oo/phase-8a-hardening` · Scope: audit every memory
acces the compiled backend emits, classify OOM/OOB/UB risks, fix P0s, file the
rest. **Verdict up front: no P0 found; 4 P1s (listed, not fixed in this
slice).** `jit` remains default-off; untrusted scripts must stay on the VM;
no 50M claim is made or implied anywhere in this tree.

Trust model (unchanged from 6a/6d): the compiled backend executes
Cranelift-generated code. Its memory safety rests on (a) the eligibility
pass admitting only ops whose memory behaviour we control, (b) the verifier
for table bounds, (c) cranelift's own correctness, and (d) W^X for the code
pages. The audit makes each of those explicit below.

## 1. What the generated code can touch

Every memory access in generated code is one of the following. Anything else
in a tier-1 module would be rejected by the eligibility pass
(`eligibility`, `src/jit/compile.rs:946`, audited op-by-op in
`audit`, `src/jit/compile.rs:263`; exhaustive match, no wildcard — a new `Op`
fails the build until audited).

| # | Access | Emitted at | Bound argument | On violation | Verdict |
|---|--------|-----------|----------------|--------------|---------|
| 1 | Seed columns `open/high/low/close/volume/time` + derived `hl2/hlc3/ohlc4/hlcc4` | `emit_body` loads, `OFF_OPEN…` (`src/jit/compile.rs:194`) | `BarColumns` borrows `Bar`s; buffer length `n = bars.len()`; the JIT loop guard is `i < n` (line ~1610) and the bar index comes only from that loop counter (never from script data) | cannot be violated by script data; OOB requires a broken bar count, which is a host bug | **OK** |
| 2 | `RunState` scalars (`fuel`, `error`, `n`) | `OFF_FUEL`/`OFF_N` stores, `src/jit/compile.rs:1616-1623` | scalar i64s at fixed `offset_of!` offsets in a `#[repr(C)]` struct | heap corruption of two words if offsets disagree — mitigated by `offset_of!` (compile-time) | **OK** |
| 3 | Per-site series lanes `*mut f64` (`OFF_LANES` + `site*8`) | every fused `ta.*` emission | `site < plan.len() ≤ MAX_SITES (8)` at emission; `bar*8` index with `bar < n`; lanes NaN-initialized (`src/jit/compile.rs:1344-1347`) | would read/write outside the lane Vec → heap corruption | **OK** (bound proven at emission; `lanes` sized `n`) |
| 4 | SMA ring pool `*mut f64` (`OFF_SMA_POOL` + pool offset + `head*8`) | `emit_sma_step` + `Op::TaSmaDyn` arm | sized exactly to `elig.sma_pool_f64` (starts at 0; grows per site by the static len, or `MAX_SMA_LEN` per dynamic site), capped at `MAX_SMA_POOL_F64 = 16384` (`src/jit/compile.rs:108`); an SMA-free module allocates 1 f64. `head < len ≤ MAX_SMA_LEN = 4096` after clamp; per-site offsets assigned in `eligibility` under the same cap | OOB within the pool allocation at worst | **OK** |
| 5 | `values` sink `*mut f64` / `kinds` `*mut u8` | Halt emission (`OFF_VALUES/OFF_KINDS`) | index = bar counter, `< n`; both Vecs sized `n` (`src/jit/compile.rs:1349`) | bar bound holds by the loop guard | **OK** |
| 6 | `slot_bits` (f64) / `slot_kinds` (u8) — script-global slots | `StoreGlobal` / unbound-check in `LoadGlobal` | index = global slot id, a compile-time immediate validated `< n_globals` by the verifier (`src/ir/mod.rs:580`) | — | **OK** |
| 7 | `params` block `[f64; 16]` | `Op::LoadParam` emission | slot `< MAX_PARAMS = 16` enforced by verifier (`src/ir/mod.rs:545`) | — | **OK** |
| 8 | `strategy_sites: *const [StrategySite]` (fat) | `pyne_rt_strategy` shim | `sites.get(site)` bounds-checked at call time (`src/jit/strategy.rs:159`) | bad `site` → `Err`, never OOB read | **OK** |
| 9 | `session` raw `*const RefCell<BarSession>` | shims | `Rc` owned by the `Env`, which outlives the JIT call; no `&`/`&mut` handed out outside the call; borrow taken per shim call (`src/jit/strategy.rs:107,135`) | double-borrow → panic → caught by `catch_unwind` → exit code 4 | **OK** |
| 10 | `env: *mut crate::eval::Env` | begin/end shims (`set_bar_position`), strategy shim | same discipline; `Env` methods take `&mut self` for the call duration only | aliasing UB if the host stashed a `&Env` across the call — none does (run() owns it exclusively) | **OK** |
| 11 | Params written by `run_with_params` (`src/jit/compile.rs:1260`) | host writes `param_block` before the JIT call; JIT reads via `OFF_PARAMS` | arity checked against `param_count` **before** any bar runs; NaN-filled rest | — | **OK** |
| 12 | Call into shims with `bar` = loop index | emit sites | shims assume `bar < n`; loop enforces it; shims additionally clamp nothing, so a *corrupted* `n` would overrun — but `n` is host-supplied, not script-controllable | mis-compilation upstream | **OK** (upstream assumption, documented) |

All generated loads/stores use `MemFlagsData::trusted()` (notrap + aligned),
meaning cranelift assumes in-bounds, naturally aligned addresses — so classes
of silent corruption are excluded by the table above, not by trap handlers.
Alignment: every emitted access is 8-byte aligned except `kinds`/`slot_kinds`
(1-byte), and every site-state struct is all-f64/i64 (8-byte multiples);
`dyn offsets` are `slot * 8`. No misaligned-f64 is possible by construction.

## 2. Non-memory-safety hazards

| Hazard | Status | Evidence |
|---|---|---|
| JIT code cannot be interrupted (no signals/watchdog inside generated code) | **By design.** The only bounded-execution guarantee is **fuel**: 1 unit per bar, checked every bar (`src/jit/compile.rs:1616`); exhaustion → exit code 2 → `EvalError` ("fuel exhausted", mapped at `src/jit/compile.rs:1428`). Note fuel is `n` by construction, so it cannot exhaust on a correct loop — it is a miscompile tripwire, not a user-facing limit. |
| Unwinding across a JIT frame | **Contained.** All three shims (`pyne_rt_begin_bar`/`end_bar`/`strategy`, `src/jit/strategy.rs:96–190`) wrap bodies in `catch_unwind` and return error codes; nothing unwinds into JIT code. Shim internals have no intended panic paths (see §4); a panic → caught → exit 4 → `EvalError`, never UB. |
| W^X (write XOR execute) | **Holds.** cranelift-jit 0.135.10 allocates code pages RW, finalizes them to `READ\|EXECUTE` (`memory/system.rs: set_readable_and_executable` in the vendored crate), flushes the i-cache; `BTI` flag honored on aarch64-linux. Pages are never RWX at once. |
| Calling convention / ABI | JIT calls shims via cranelift `CallConv::SystemV` unconditionally (`src/jit/compile.rs:1145,1155,1169`; `src/jit/floor.rs:91`). There is no target gate in the code, and SystemV is also the aarch64-linux default CC in cranelift — nothing x86-specific is assumed. (An earlier revision of this row claimed an x86-only gate that does not exist; corrected after checker review.) |
| Non-Sync `CompiledModule` shared across threads | **Contained**: `Cranelift` internals are not `Sync`/`Send`; sweeps compile per rayon worker (`map_init`), never share a module. |
| Silent mid-run fallback VM↔JIT | **Impossible by construction** — `Auto` picks once before bar 0; `Compiled` hard-errors; `Vm` never touches JIT code. `vm_fallbacks` counter proves it. |
| Unwind inside `begin_bar`/`end_bar` leaving half-updated state | Shims mirror the VM exactly; a caught panic leaves `StrategyState` possibly mid-write, but the whole run is then discarded with an `Err` — never observed. |
| Miscompilation in general | Cranelift verifier is a **compile-time** check; it is disabled in release builds (`enable_verifier=false` unless debug_assertions). It does not affect runtime safety; correctness rests on cranelift. (P1-1.) |

## 3. Per-lane NaN / determinism

`enable_nan_canonicalization=true` is pinned for every compile
(`src/jit/mod.rs:39-42`), so NaN payloads match Rust's `f64::NAN` (the VM's
`na`). Parity tests (incl. the fuzz target, §6) rely on this; do not relax it.

## 4. Panic-path audit of shim bodies

`pyne_rt_begin_bar` / `pyne_rt_end_bar` / `pyne_rt_strategy`:

- no indexing (all `.get()`/iterators or checked),
- `Vec::push` growth — OOM aborts the process (not unwind); acceptable,
- `RefCell::borrow_mut` — can panic only if a borrow is live; none is across JIT frames (proven by usage sites),
- `Rc::Rc::clone` — infallible,
- no `unwrap`/`expect` outside tests.

## 5. Cranelift / toolchain posture

- `cranelift-* =0.135.10` pinned (`Cargo.toml`); `rust-version = "1.95.0"`;
  `rust-toolchain.toml` pins 1.95.0.
- `opt_level=speed`; `enable_verifier=false` in release (debug/tests keep it);
  `enable_alias_analysis=true` (cranelift 0.135 default);
  `enable_nan_canonicalization=true` (required for VM parity).
- **aarch64: backend compiled in, cross-check green, and (phase 8d) executed under qemu emulation — no hardware, no CI runner.**
  Mechanics, verified in the vendored sources: `target-lexicon-0.13.6/build.rs:50-52`
  builds `Triple::host()` from `env::var("TARGET")`, so `cranelift_native::builder()`
  (`cranelift-native-0.135.10/src/lib.rs:28`) selects the backend for the
  **compilation target**, not the build host. A cross-built aarch64 binary
  therefore selects the aarch64 backend automatically. Before phase 8b the
  blocker was `cranelift-codegen` being built with the `x86` backend only,
  so `isa::lookup` for an aarch64 triple failed cleanly with
  `SupportDisabled` — the JIT was unavailable on aarch64, never
  wrong-ISA. Per-CPU feature flags are detected at process start on the
  executing machine (`is_aarch64_feature_detected!` at
  `cranelift-native-0.135.10/src/lib.rs:113-129`), which is correct for a
  cross-built binary. What 8b changed: the `arm64` backend is compiled in
  (alongside `x86`), `cargo check --target aarch64-unknown-linux-gnu` and
  `--features jit` pass, and unit tests lock the triple→backend mapping for
  both architectures. **Phase 8d: the JIT has now executed on aarch64** —
  `qemu-aarch64` 8.2.2 + `aarch64-linux-gnu-gcc` 13.3.0 (user-approved
  installs); the compiled-path suites pass bit-exact under emulation
  (strategy 5/5, ema 12/12, cfg 8/8). Execution is emulation only — no
  aarch64 hardware, no CI runner. `FloorCtx`/`RunState` contain only
  naturally aligned f64/i64 fields, so their layouts hold on aarch64 too
  (enforced now by the compile-time layout assertions of 8c/P1-4).
- **Cranelift itself is TCB**, not audited here. Miscompilation risk is
  mitigated by: eligibility whitelist, NaN canonicalization, fuel, the
  diff/parity suites (incl. the new JIT fuzz target), and the VM as the
  fallback oracle. It is not eliminated.
- Unwinding out of an `extern "C"` fn would abort (Rust ≥1.81); shims
  pre-empt that with `catch_unwind` — belt and braces.

## 6. Verification artifacts

- Matrix (`scripts/verify-features.sh`, all green): default **1985 passed,
  0 ignored**; `jit` **2049 passed, 2 ignored** (pre-existing timing probes
  in `tests/sweep_compiled.rs`); `parallel` **1986 passed, 1 ignored**;
  `jit+parallel` **2052 passed, 3 ignored** (includes `tests/jit_fuzz.rs`:
  400 seeded tier-1-shaped scripts, VM ≡ compiled bit-exact, values and NaN
  payloads; 0 mismatches at time of writing).
- `cargo test --release --test alloc_count` — compiled path allocates
  0.0000/bar.
- Phase 8d additions: ASan-instrumented jit suite green (6 binaries, 51
  tests; `scripts/check-sanitizers.sh`); aarch64 JIT **executed** under
  qemu-aarch64 (strategy 5/5, ema 12/12, cfg 8/8, bit-exact).

## 7. Findings

### P0 — none found

No out-of-bounds read/write, no fuel/termination gap, no unwind-across-JIT,
no W^X violation, no uninitialised read found. All accesses are either
verifier-bounded, bar-bounded, site-count-bounded, compile-time-bounded, or
capacity-reserved up front (see table).

### P1 (all four addressed in phase 8c — see `phase8c-security-review.md`)

- **P1-1** (fixed in 8c: `jit-verify` feature + `scripts/check-jit-verify.sh`) Release builds disable the cranelift verifier
  (`enable_verifier=false`) to keep compile latency down. Keep it enabled in
  CI's `cargo test` (it is: dev/debug builds) — but any drift between CI
  debug and release codegen is unverified. *Fix:* run the jit suite once
  under a release-but-verify profile if compile time allows.
- **P1-2** (fixed in 8c: debug-only shim-boundary identity check + unit test) `Env::session_ptr()` hands the compiled path a raw pointer whose
  validity relies on the undocumented-but-enforced "session Rc outlives the
  run" invariant; nothing enforces it mechanically (e.g. `debug_assert` on a
  per-run generation counter). Risk: a future refactor of `Env` ownership
  could silently invalidate it. *Fix:* tie the shim borrow to a token with a
  lifetime, or assert on a generation counter in debug builds.
- **P1-3** (8d: ASan run green on this host — 51/51 jit-suite tests pass; nightly 1.102 + rust-src, user-approved. CI wiring still open) The `JIT code is trusted` boundary means a cranelift miscompile
  is memory-unsafety, not just wrong numbers. The fuzz target covers values
  but not coverage of all `Op`s under `-Zsanitizer`. *Fix:* run the jit
  suite under ASan/TSan on x86_64 in CI (needs `-Z sanitizer` or nightly);
  out of scope for the stable toolchain pinned here.
- **P1-4** (fixed in 8c: compile-time `layout_checks` in `src/jit/compile.rs` and `src/jit/floor.rs`) `FloorCtx` and `RunState` rely on natural alignment for all
  fields; `#[repr(C)]` holds today, but a field reorder that breaks 8-byte
  alignment of the f64 arrays would silently misalign codegen's f64 accesses
  (cranelift assumes aligned). *Fix:* `static_assertions`-style compile-time
  `align_of`/`offset_of` assertions next to each `RunState` field.

### Not findings (checked, OK)

- `slot_kinds`/`slot_bits` reads/writes: index is a verifier-bounded immediate.
- `values`/`kinds` writes: bounded by loop counter; both Vecs sized `n`.
- `*_lanes` writes: bounded by site count at emission and `n` at run time.
- SMA ring: `head < len ≤ 4096` after clamp; pool sized and capped at 16384.
- Fuel: decrements once per bar; exhaustion path exits loop via `fuel_fail`.
- Strategy shims bounds-check `site`; `panic → catch_unwind → exit 4`.
- `finish_session` takes ownership and cannot panic on empty results.
- `empty_output()` short-circuits zero-bar runs before any JIT call.

## 8. Verdict

**Ship-gate for untrusted scripts remains CLOSED.** Trusted first-party only.
`jit` stays default-off. No release, external claim, or marketing language
about throughput/safety is licensed by this audit. The next hardening slice
should take P1-2 (ownership invariant) and P1-4 (layout assertions); P1-1 and
P1-3 want CI changes.
