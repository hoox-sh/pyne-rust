# Phase 8c — compiled-backend security review

Date: 2026-11-30 · Branch `oo/phase-8c-security` · Scope: the compiled (`jit`)
backend only. The interpreter/VM is the existing reference and is out of scope
except as the parity oracle. **Verdict: no P0 found.** Four P1 items from the
8a audit are closed in this slice (fixes below). This review does **not** make
the JIT safe for untrusted input — the trust model is unchanged.

## How to read this

Scope: every path the JIT touches — codegen inputs, the `RunState` ABI, the
shim boundary, error mapping, fallback semantics, and the build flags. Reviewer
notes per component; each finding carries P0/P1/P2 + status. "Accepted" means
we knowingly ship with it documented, not that it is desirable.

## Threat model

| Actor / asset | In scope? | Notes |
|---|---|---|
| First-party or sandboxed-first-party scripts (our own strategy definitions) | **Yes, supported** | The compiled backend exists for these |
| Untrusted Pine (arbitrary user scripts, e.g. marketplace) | **No — stay on the VM** | JIT is not a sandbox; see below |
| Hostile *input data* (NaN, inf, huge bars) driving a trusted script | Partially | NaN semantics are pinned (canonical NaN); huge bar counts bound memory; no script-controlled pointers exist |
| Malicious `.pine` meant to escape the JIT into the host | **Must not be possible via tier-1 rejection** | Ineligible ⇒ whole-module fallback or hard error |
| DoS of the host process by a compiled script | Partially | Fuel bounds bars/bar; per-bar instruction count is bounded by module size; fuel is a tripwire, not a quota |
| Supply chain (crates.io deps of cranelift) | Out of scope here | Pinned + locked; `cargo audit` not run in this slice |

**Crash isolation:** a fault in JIT code (or an FFI-boundary panic) terminates
the *process*, not a thread — there is no isolation boundary. Hence: trusted
code only, or run the whole process out-of-process. This is the fundamental
residual risk, accepted knowingly, and the reason `jit` is default-off.

## Component review

### Codegen inputs and eligibility
- `eligibility()` (`src/jit/compile.rs`) is an exhaustive op-by-op whitelist;
  no wildcard arm — adding an op fails the build until audited. Any
  disallowed op rejects the **whole module** (no partial lowering). ✅
- Verifier bounds every slot/op index (`src/ir/mod.rs`): globals, strings,
  spans, call-site arg counts, `FunctionValue`/`TypeValue` table indices,
  `LoadParam` slot `< MAX_PARAMS`. ✅
- Effect is fail-closed in both `Auto` (VM runs it) and `Compiled` (hard
  error before bar 0). No mid-run backend switching. ✅

### The `RunState` ABI (`src/jit/compile.rs`)
- All JIT-addressed fields are 8-byte-aligned; `repr(C)` + `offset_of!` —
  and now **compile-time asserted** (`layout_checks` module added in 8c,
  `src/jit/compile.rs`, mirrors floor.rs). ✅ (was P1-4, fixed)
- `lanes`/`sites` sized by `MAX_SITES`; lanes are `n`-element per-site buffers,
  fully initialized (NaN) before use. SMA pool sized exactly per module
  (`sma_pool_f64`, capped at `MAX_SMA_POOL_F64`) and bounds-checked per site.
- `params` block: 16 f64 slots, written only by `run_with_params` with
  arity checked against the module's actual slot usage before any bar runs.
  `LoadParam` indices verifier-bounded. ✅
- `values`/`kinds` sinks: exactly `n` per run; `n` is the host's bar count.
- `strategy_sites` fat pointer: borrowed from `CompiledModule` (outlives the
  run); shim bounds-checks the index. ✅

### FFI boundary (`src/jit/strategy.rs`)
- All three shims wrap their bodies in `catch_unwind`; no unwinding crosses
  the JIT frame (an unwind through generated code would be UB; a panic is
  converted to exit code 4 → `EvalError` with span). ✅
- `pyne_rt_strategy`: argument marshalling clones constants only; no script
  pointers are followed; `sites.get(idx)` is checked. ✅
- **`session_ptr` ownership (P1-2)**: `RunState.session` is an un-owned raw
  pointer into the `Env`'s `Rc<RefCell<BarSession>>`. Invariant: the `Rc`
  outlives the run (it lives in `Env`, which `run()` owns by value for the
  whole call). Not expressible in the type system. **Now enforced in debug
  builds**: each shim asserts (under `cfg(debug_assertions)`) that
  `env.session_ptr()` still equals the stored pointer; a mismatch panics
  inside `catch_unwind` → exit code 4 → error, never UB. Unit test:
  `jit::strategy::tests::stale_session_pointer_is_detected`. Release builds
  pay nothing. **Residual**: a session dropped and a *different* session
  allocated at the same address would compare equal — mitigations would need
  a generation counter; judged unnecessary for a single-threaded run whose
  Env is borrowed for the call's duration (see P2-3).

### Series lanes / strategy buffers
- Lanes are plain f64 buffers indexed by bar — no `Value` materialization in
  the hot path. NaN (canonical) propagates per the pinned FP semantics.
- Strategy series buffers are written only when `series_live` (no in-script
  `strategy.*` series reads ⇒ dead stores are skipped — correct, and the VM
  path never skips them).
- `equity_curve` always pushed (it is part of the output contract).

### Error mapping
- Exit codes: 0 ok; 2 fuel exhaustion (miscompile tripwire; fuel = `n`, so
  correct code never trips it); 3 unbound global (VM raises the same class of
  error); 4 strategy shim failure (span-carrying message preserved).
- Unexpected codes → "compiled backend: unexpected exit code" — no path
  silently returns success.

### W^X / memory protection
- cranelift-jit (0.135.10) allocates code pages RW, writes them, then
  `mprotect`s to `PROT_READ|PROT_EXEC` before first use; never RWX at once;
  icache flushed; BTI flag honored on aarch64-linux (`memory/system.rs`,
  `memory/mod.rs` in the vendored crate). JIT code is never written after
  finalization. ✅

### Cranelift as TCB
- Codegen correctness is **not** provable here; the verifier is a
  compile-time check only. Mitigations: eligibility whitelist; NaN pinning;
  fuel tripwire; bit-exact differential testing vs the VM (incl. a 400-case
  seeded fuzz, `tests/jit_fuzz.rs`); the VM as oracle.
- **P1-1 fix**: the verifier can now be forced on in release via the
  `jit-verify` feature / `scripts/check-jit-verify.sh` (runs the whole jit
  suite with `enable_verifier` on). Default release keeps it off
  (compile-time cost). Trade-off documented; P1-1 closed as "option exists
  and is exercised by the script; default off by deliberate choice".

### Sanitizer coverage (P1-3)
- No Miri (FFI); ASan needs nightly. `scripts/check-sanitizers.sh` now runs
  the jit parity suites under ASan (`-Zsanitizer=address` with `-Zbuild-std`).
  **Phase 8d: nightly 1.102.0 + rust-src installed (user-approved); ASan
  suite passes 51/51 tests** (jit_strategy_parity 5, jit_ema_parity 12,
  jit_rsi_parity 12, jit_sma_cross_parity 13, jit_cfg_parity 8, jit_fuzz 1 —
  all bit-exact). **Caveat: ASan instruments the Rust host code only; it
  does not instrument cranelift-generated machine code.** Residual codegen
  risk is covered by parity/fuzz, not by sanitizers. CI wiring still open.

## Findings

### P0 — none found

No OOB read/write, no fuel/termination gap, no unwind-into-JIT, no W^X
violation, no uninitialised read, no stale-pointer dereference reachable
(debug-checked) was found.

### P1 — all four from the 8a audit now addressed

- **P1-1 (verifier off in release)** — **fixed (opt-in).** `jit-verify`
  cargo feature forces `enable_verifier` on in release; `scripts/
  check-jit-verify.sh` runs the suite under it (passes: 2053 tests). Default
  unchanged by design; documented trade-off.
- **P1-2 (`session_ptr` ownership unenforced)** — **fixed (debug).**
  `session_matches()` identity check in all three shims under
  `debug_assertions`; panics inside `catch_unwind` → exit 4 → loud error;
  unit-tested (`stale_session_pointer_is_detected`). Release: zero cost.
  Residual (same-address reuse across session replacement) documented as
  accepted, bounded by run()'s exclusive ownership of `Env`.
- **P1-3 (no sanitizer coverage)** — **mitigated as far as possible here.**
  `scripts/check-sanitizers.sh` (ASan via nightly, else explicit SKIP). Does
  not exist as coverage today; needs CI with nightly or a sanitizer build
  image. Accepted with the gap recorded.
- **P1-4 (alignment by convention)** — **fixed.** `layout_checks` module
  compile-time asserts: `align_of::<RunState>() == 8`, every JIT-addressed
  field offset % 8 == 0, all four site-state structs aligned/sized ×8; same
  for `FloorCtx`. CI compilation fails if the invariants break.

### P2 — status after phase 8e

- **P2-1 (closed in 8e)** Single `JitExit` enum (`src/jit/mod.rs`) is the one
  source of truth for exit codes (`Ok`/`FuelExhausted`/`UnboundSlot`/
  `StrategyShim`); emission, the shims, `floor`, and the `run()` mapping all
  reference it. No more magic numbers; unknown codes still surface as
  `EvalError` via `JitExit::from_code`.
- **P2-2 (closed in 8e)** The `kinds` byte is now documented as a named
  module (`jit::value_kind`): `F64`/`I64`/`BOOL_I8`/`SERIES`, with the
  materialization rule stated in one place. No behavior change.
- **P2-3 (closed in 8e)** `Env` carries a `session_generation: u64` (bumped
  on every install); `RunState` captures it at `run()` entry; the debug-only
  shim check now requires **both** pointer identity and generation equality,
  so same-address reincarnation of a `RefCell<BarSession>` is caught in
  debug builds. Unit-tested (`stale_session_pointer_is_detected`).
- **P2-4 (widened in 8e)** The fuzz target now covers NaN-gapped bars, a
  `strategy.*` template (with ledger comparison: trades, equity bits, final
  equity), and nested `ta.*` chains (600 eligible modules compared, 0
  mismatches at time of writing). Still template-based, still not
  coverage-guided.
- **P2-5 (tooling added in 8e)** `scripts/check-sanitizers.sh`-style loud
  skip: `scripts/check-audit.sh` runs `cargo audit` when installed, else
  SKIPs. Not run here (cargo-audit not installed); CI workflow carries an
  `audit` job (rustsec/audit-check).

## Trust-model gate (checklist — all required, all current)

- [x] `jit` is default **off**; VM is the default.
- [x] Untrusted scripts ⇒ VM; `Compiled` on ineligible is a hard error;
      `Auto` falls back whole-module, once, with a counter (`vm_fallbacks`).
- [x] W^X on JIT pages; RW→RX transition, icache flush, BTI on aarch64.
- [x] Fuel is the only termination mechanism; per bar; miscompile tripwire.
- [x] No unwinding across the FFI boundary (all shims `catch_unwind`).
- [x] No memory access outside the bounds argued in `phase8a-hardening.md` §1.
- [x] NaN canonicalization pinned (`enable_nan_canonicalization=true`).
- [x] Not claimed: 50M/s, untrusted use, product support. **No such claim
      exists anywhere in this tree; keep it that way.**
- [x] Fallback story tested (`strategy_ineligible_falls_back_under_auto`,
      `compiled_rejects_ineligible_with_hard_error`, fuzz).
- [x] P1-3: ASan green on this host (phase 8d); **CI wiring still open** (owner/ops decision).

**Gate verdict: trusted/first-party use only; untrusted stays on the VM;
`jit` default-off. This document is not a statement that the backend is
safe for arbitrary input.**

## What would close the remaining gaps

1. CI job with nightly + `-Zsanitizer=address` on the jit suite (P1-3).
2. A release-with-verifier build in CI (`cargo jit-verify …`) on every PR (P1-1).
3. Generation counter on `Env` sessions (P2-3).
4. `cargo audit` + dependency SBOM pinned review (P2-5).
5. ~~aarch64 execution coverage~~ — done in 8d (qemu-aarch64; strategy/ema/cfg suites green); hardware-backed CI still absent.
