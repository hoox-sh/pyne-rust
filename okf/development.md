---
type: Guide
title: Development
description: Setup, checks, and the pre-commit hook.
tags: [development, verification]
status: stable
---

# Development

## Checks

```sh
# no project commands detected
./scripts/verify.sh
```

## Benchmarks

`pyne-bench` (`src/bin/pyne-bench.rs`) is the generic benchmark harness. It runs a
corpus of `.pine` files over a bar series (`--bars FILE.json|.csv` or
deterministic `--bars-synth N`), optionally gates on an opaque baseline command
(`--baseline-cmd "<cmd>"`, invoked per script as `<cmd> --script S --bars B`,
output `{"values":[...]}`), and only then reports timings (warmup + median of
`--repeat`; `µs/bar`, total ms, cold start, peak RSS from `/proc/self/status`).
Parity runs before timing: any mismatch prints the first divergent bar and
withholds all timing output. Timing refuses debug builds unless `--allow-debug`.
Scripts that `import` local libraries resolve them with the repeatable
`--library-path <dir>` (searched in order, `<dir>/<namespace>/<name>/<version>.pine`,
first match wins; no network, no registry). Empty by default, so imports error
with "no library search paths configured" unless the flag is given.

```sh
cargo run --release --bin pyne-bench -- \
  --corpus /path/to/pine/scripts --bars-synth 500 --baseline-cmd "<baseline>" --json report.json
```

Parity tests (stub/echo and wrong baselines) live in `tests/bench_harness.rs`;
`tests/fixtures/bench/wrong_baseline.sh` is the deliberately-wrong baseline.
The engine's declaration builtins (`indicator`, `study`, `strategy`,
`library`) are implemented with PYNE parity: the declaration records once
per run in `EvalOutput::library` (field kept for back-compat; it carries any
script declaration — see GLOSSARY "Script declaration"). Unknown kwargs are
accepted and stored, never rejected; overlay defaults follow PYNE
(`strategy` → `true`, otherwise `false`; `force_overlay` wins; an explicit
kwarg wins overall); missing title is legal (records `""`). Declaration
results bind to `na`.

`./scripts/verify.sh` runs format, lint, typecheck, OKF validation, and tests.
Pass `pre-commit` or `pre-push` to match the hooks.

The pre-commit hook runs format, lint, typecheck, and OKF validation. The
pre-push hook adds the test suite. Skip a step for one run with:

```sh
OO_SKIP="lint,typecheck" git commit ...
```

Set `OO_STRICT=1` to fail instead of skipping a missing tool.

## Hooks

The hooks live in `.githooks/` and run through `scripts/verify.sh`. Install or
repair them with:

```sh
./scripts/install-hooks.sh
```

If husky already owns `core.hooksPath`, leave it alone and compose instead:

```sh
oo hooks compose
```

## Related

- [Architecture](architecture.md)
- [Security](security.md)

## Compiled backend (experimental)

The `jit` cargo feature (default **off**) enables an experimental Cranelift-
compiled backend for the bar loop. Ineligible modules run on the VM
byte-identically (`Auto` + `vm_fallbacks` counter) or error out (`Compiled`);
`PYNE_BACKEND=vm|auto|compiled` selects the backend when
`EvalOptions::backend` is left at its default; the default is the VM.

```sh
cargo test --features jit          # the jit suite (2020 tests)
PYNE_BACKEND=auto cargo test --features jit
```

Trusted, first-party scripts only — the JIT is not a sandbox; bounds, fuel
and no-unwind guarantees are the design's (see
`docs/port/phase6-compiled-backend.md`). No 50M/s claim; measured ~8.8× on
`sma_cross_strategy` (10k bars) vs the VM. Productization (aarch64, CI/fuzzing,
security review) is a separate decision, not started.
