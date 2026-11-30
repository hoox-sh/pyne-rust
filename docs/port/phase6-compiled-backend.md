# Phase 6 — compiled backend (experimental, `jit` feature)

Status: **merged to `main` behind the default-off `jit` feature** (once the
6d card lands; `main` itself is never force-merged by the implementer).
This document is the durable summary; the running design log and per-phase
measurements live in the local, gitignored notes (see *References*).

## What it is

An optional Cranelift-based compiled backend for the bar loop. Eligible
modules are lowered to CLIF and run as one native function per run; the
Python-free, allocation-free hot path shares the exact kernels and output
construction the VM uses. The VM remains the reference implementation and the
fallback on every doubt.

## Scope (what is in, what is out)

**In (tier 1):** `Const`/`Load`/`Store`/`LoadGlobal`/`StoreGlobal`;
`TaEma`, `TaRsi`, `TaSma`, `TaCrossover`, `TaCrossunder`; `Cmp`;
`Jump`/`JumpIfFalse` block-structured control flow (no loops); `TrackBind`;
`Pop`/`Halt`; plus the strategy family — the `strategy("…")` declaration,
`strategy.entry`, `strategy.close`, and `strategy.long`/`strategy.short` as
direction values — with compile-time-constant callees and arguments.
`series_live` elimination keeps per-bar strategy bookkeeping off the hot path
when the script never reads `strategy.*` series.

**Out:** everything else. One ineligible construct rejects the **whole
module** — there is no partial lowering, no silent degradation. `strategy.exit`,
arithmetic on floats (`Add`/`Sub`/…), arrays, loops, UDTs, methods,
`strategy.*` series reads — all bail to the VM today.

## Results (10,000-bar synthetic workloads; medians of interleaved rounds, `nice -n 19 ionice -c3`)

| Slice | Result |
|---|---|
| Scaffolding floor (kill gate >100 ns/bar) | **2.90–2.97 ns/bar** |
| `ta.ema(close, 14)` vs VM | **8.26×** |
| `ta.rsi(close, 14)` vs VM | **8.17×** |
| `ta.sma(close, 14)` vs VM | **8.22×** (commit-time) / **8.41×** (recovery re-run) |
| `ta.crossover(ta.sma(10), ta.sma(30))` | **10.05× / 9.79×** |
| `sma_cross_strategy` end-to-end | **8.84×** (implementer, 6c bench proof) · **8.89×** (re-run on the 6d branch, proof `65ba8582-ac1e-47b1-ac2f-d2d1122c2f86`) · **8.99×** (7a re-measure, cranelift `opt_level=speed`, same bit-exact gate) · 8.83–9.04× (three checker re-runs, reported on the 6d card) |

Three-way parity (interpreter ↔ VM ↔ compiled) is **bit-exact**, incl. NaN
and the full strategy ledger (trade prices/qty/ids, equity curve,
aggregates) on the 10k-bar workload; 2,020 tests pass under
`--features jit`; VM suite unchanged at 1,968; `alloc_count` 0.0000.

## Trust model — read before enabling

> Phase 8c security review: `docs/port/phase8c-security-review.md` (threat
> model, per-component findings, P0/P1/P2, checklist below is the gate).
> The four 8a P1s are closed (verifier-on option + check script; session
> pointer identity check in shims; sanitizer script; layout static
> assertions). No P0. This document's checklist is the release gate.

- **Trusted, first-party scripts only.** The compiled backend executes
  memory-unsafe-adjacent machine code produced by our own compiler. Its
  safety rests on the eligibility pass and the compiler's bounds discipline;
  it is **not** a sandbox. Untrusted or tenant-supplied scripts must stay on
  the VM.
- **W^X / no unwind across the boundary.** JIT'd code never returns to the
  VM or panics into it; all runtime callbacks are `extern "C"` shims with
  `catch_unwind`, error codes, and no exceptions crossing frames. There is no
  signal-based watchdog (JIT code cannot be interrupted); the **fuel**
  counter (1 per bar) is the only termination guarantee, enforced inside the
  generated code.
- **Bounds are the compiler's responsibility.** Seed columns are read-only
  `*const f64`; per-bar writes go to owned scratch; the generated code never
  dereferences script-controlled pointers (there are none — tier 1 has no
  address arithmetic).
- **Fallback is whole-module and loud.** `Auto` runs the VM byte-identically
  and bumps `vm_fallbacks` (read via `jit_stats()`); `Compiled` turns any
  ineligibility into a hard `EvalError` before bar 0. `Auto` never switches
  mid-run.

## Enabling it

```sh
# Run the JIT test-suite
cargo test --features jit

# Library API: pick the backend explicitly (default is Vm)
use pyne::eval::{Backend, EvalOptions};
let opts = EvalOptions { backend: Backend::Auto, ..Default::default() };
```

```sh
# …or via the environment (unknown values are a hard error)
PYNE_BACKEND=auto   cargo test --features jit     # compiled if eligible, else VM (counted)
PYNE_BACKEND=compiled cargo test --features jit   # hard error on ineligibility
PYNE_BACKEND=vm      cargo test --features jit    # VM only
```

Default (`cargo build`, `cargo test`) is the VM; the `jit` feature is
**default-off**, pinned Cranelift `=0.135.10`, `rust-version = "1.95.0"`
(see `rust-toolchain.toml`).

## Compiled sweeps

`sweep_ir_compiled` (feature `jit`) and `sweep_ir_compiled_parallel`
(features `jit` + `parallel`) run the phase-5b parameter sweep with the
compiled backend: each cell's `input.*` calls whose title matches a grid
axis are replaced by literal constants (**input specialization**), the
script is re-lowered per cell, the fused `ta.*` ops re-emerge, and the cell
compiles to tier 1. Rows stay grid-ordered; a cell that fails to compile
becomes an `Err` row — it never aborts the sweep, and the caller chooses
the fallback (exactly like `Auto` vs `Compiled`). Bit-exact parity with
the VM (with overrides) was verified on all 100 cells of the reference
10×10 grid (interpreter ≡ VM ≡ compiled, values + strategy ledger).

Measured (2 vCPUs, 10×10 grid, 10k bars, medians): VM serial ≈ 1.28–1.30 s;
VM parallel ≈ 0.64 s; compiled serial ≈ 0.10–0.12 s; compiled parallel
≈ 54 ms. **Compiled vs VM: ≈10–13× serial, ≈12× parallel.** Compile+lower
is ≈0.66 ms of the ≈1 ms per-cell cost; per-cell run ≈0.36–0.81 ms.
Projection to 8 cores (assuming 75–100% parallel efficiency, memory
bandwidth not saturated): VM ≈ 180–220 ms, compiled ≈ 15–25 ms. See
`.oo/perf/phase7b-compiled-sweeps.md` for raw numbers and assumptions.

No 50M claim is made. The win is an aggregate-sweep effect, not a new
per-bar hot-path record.

## Runtime sweep parameters (phase 7c)

For sweeps, `SweepSpec` axes can be bound **without recompiling per cell**:
`specialize_inputs_dynamic` rewrites `input.*` calls whose title is an axis to
`Expr::Param { slot }` (slot = axis order); the lowerer emits `Op::LoadParam`
(f64 from `RunState::params[16]`) and `ta.sma(src, param)` fuses into
`TaSmaDyn` (length popped from the stack, truncated toward zero, clamped to
`[1, 4096]`). `CompiledModule::run_with_params(bars, tf, opts, params)`
fills the block; arity mismatch is a hard error, and plain `run()` on a
param module errors out (the VM refuses the new ops by construction).
Measured on the 5b 3×3 probe grid: **1.5–1.8× faster than per-cell
recompilation (7b)** (checker's honest band; single-run reads up to 1.91×),
**24.5× vs the VM**, with one compile per sweep (per
rayon worker in parallel sweeps); on the full 10×10 100-cell grid:
**7c fully-parallel sweep ≈ 33–37 ms vs VM parallel ≈ 0.69–0.70 s
(≈19–21×)** (`benches/sweep_bench.rs`; medians of interleaved rounds,
`nice -n 19 ionice -c3`). `CompiledModule` is not `Sync` — the parallel
path compiles once per rayon worker. SMA-only for now; no other ta op is
parameterized yet; param modules never run on the VM (constant-specialized
twins are the parity oracle). See `.oo/perf/phase7c-runtime-length-lanes.md`.

## Hardening status (phase 8a, 2026-11-30)

Audit: `docs/port/phase8a-hardening.md`. Result: **no P0 found**; all memory
accesses in generated code are verifier-bounded, bar-bounded, site-bounded,
compile-time-bounded or pre-reserved (evidence cited per item in the audit).
Cranelift remains the TCB; the verifier is a compile-time check only
(disabled in release; kept in debug/test builds). W^X holds for code pages;
`catch_unwind` at every shim FFI boundary; fuel is the only loop bound
(a miscompile tripwire, not a user-facing limit). 4 P1s are listed in the
audit (release-mode cranelift verifier off; `Env::session_ptr` ownership
invariant; cranelift is the TCB without sanitizer coverage on stable;
`FloorCtx`/`RunState` alignment rests on convention, not static assertions) —
none accepted as license to ship to untrusted scripts. **Trusted first-party scripts only; `jit` is
default-off; no 50M/s claim; the VM is the reference and the fallback for
untrusted code.**

`scripts/verify-features.sh` runs fmt + `clippy -D warnings` + tests for the
four feature combos (default, `jit`, `parallel`, `jit,parallel`). A
`scripts/check-aarch64.sh` companion runs the cross-compile check
(`cargo check --target aarch64-unknown-linux-gnu [--features jit]`) when the
aarch64 rustup target is installed and skips cleanly otherwise.

**P2 hygiene (phase 8e):** `JitExit` enum replaces magic exit codes;
`value_kind` documents the per-bar `kinds` byte; `session_generation` in
`Env`/`RunState` closes the same-address-reincarnation hole in the debug
session check; fuzz widened (NaN gaps, strategy template, nested `ta.*`;
600 modules, 0 mismatches); `scripts/check-audit.sh` + `.github/workflows/ci.yml`
(fmt/clippy/test ×4 combos, jit-verify, ASan, aarch64, audit-if-available).

**aarch64 (phases 8b+8d):** the `arm64` cranelift backend is compiled in;
`Triple::host()` == `$TARGET` picks the backend for the compilation target;
per-CPU features are detected at process start on the running machine.
Phase 8d installed qemu-aarch64 + `aarch64-linux-gnu-gcc` and **executed
the key JIT suites under emulation — strategy 5/5, ema 12/12, cfg 8/8,
bit-exact vs the VM** (see `docs/port/phase8a-hardening.md` §5). Still
emulation; no hardware-backed aarch64 CI. Sanitizer status: ASan-green
on this host (51/51 jit-suite tests) — see
`docs/port/phase8c-security-review.md` §Sanitizer coverage.

## Compiler flags (recorded)

`enable_nan_canonicalization=true` (required for bit-exactness),
`opt_level=speed`, `enable_alias_analysis=true` (cranelift 0.135 default),
`enable_verifier=false` in release builds (kept on in debug/tests).
No unrolling/prefetch tricks; the remaining time is the JIT↔FFI skeleton.
Cranelift `=0.135.10`; host ISA detected via `cranelift-native`; see
`pyne::jit::isa_report()`.

## What is NOT claimed

**No 50M ops/s or 50M bars/s single-run claim is made, now or implicitly.**
All numbers above are this host, this corpus, medians of interleaved rounds.
No external baseline, no cross-machine claim.

## Trust-model gate (required before any untrusted use)

- `jit` is **default off**; the VM is the default.
- Untrusted scripts ⇒ VM only; `Compiled` on ineligible = hard error; `Auto`
  falls back whole-module, once, with `vm_fallbacks` counted.
- W^X on JIT pages; no unwinding across the FFI boundary; fuel is the only
  termination mechanism.
- Cranelift is the TCB; release disables its verifier by default
  (`jit-verify` / `scripts/check-jit-verify.sh` re-enables it in CI).
- Never claim 50M ops/s, never claim safety for arbitrary input; untrusted
  Pine is out of scope for this backend by construction.

## Productization — separate decision, not done

This spike proves the tier-1 path end-to-end. Turning it into a supported
product surface needs roughly **14–20 person-weeks**: aarch64 backend, CI
coverage and fuzzing of the eligibility boundary, security review of the
JIT trust model, hardening (W^X verification, panic audits), a performance
budget with regression gates, and docs/support commitments. None of that is
in scope here and none of it is pre-approved by these results.

## Known divergences / limits

- `strategy.*` series reads (`strategy.equity`, …) are *not* compiled — any
  such module is ineligible and runs on the VM.
- The 10k-bar bit-exact result is verified for the tested workloads; the
  tier-1 boundary is enforced by construction (compile-time), not by a
  runtime proof.
- Numbers vary ±0.2 ns/bar between sessions on this host.

## References (local, gitignored)

- `.oo/perf/phase6a-compiled-backend.md` — design + trust model (design §5.5 fallback proof, §8 gate).
- `.oo/perf/phase6b-spike-checkpoint.md` — per-phase log, raw numbers, gates, and the 6c follow-up (8.84×/8.85×).
- `docs/port/phase6-compiled-backend.md` — this file.
