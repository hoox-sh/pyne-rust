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
