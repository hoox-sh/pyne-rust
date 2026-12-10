# PYNE engines: Python vs TypeScript vs Rust

Measured **2026-12-03** on the same host, same scripts, and same OHLCV bars.

This is an engineering measurement, not a TradingView certification. Python
`pynescript` is the semantic source of truth (SoT); where an engine disagrees
with Python, that engine is the one with the bug or the documented divergence.

## TL;DR

| | Python `pynescript` | TypeScript `@hoox-sh/pyne-ts` | Rust `pyne` |
|---|---|---|---|
| Version | **0.7.6** | **0.12.1** | **0.1.0** (`v0.1.0`) |
| Runtime | CPython 3.14.10 + Numba 0.65.1 | Bun 1.4.4 | rustc 1.100.1 |
| Warm engine | interpret / Numba compile | interpret / JS compile | VM / IR / JIT (experimental) |
| Warm rank (2k, 18 scripts) | 6th / 2nd | 4th / **1st** | 5th / 3rd |
| Cold-start rank | 5th / 6th | 3rd / 4th | **2nd / 1st** |
| Peak RSS (10k, single script) | 46 MB / 200 MB | 100–125 MB | **18–21 MB** |
| Install footprint | 15 MB | 3.4 MB dist (+3.3 MB ANTLR) | **2.8 MB binary** |
| Startup | 121 ms CLI / 15 ms import | 75 ms CLI | **1.0 ms** |
| Correctness vs Python (18 scripts) | reference / 18/18 | 18/18 / **17/18** | **17/18** / **17/18** |

**Warm speed:** TypeScript `compile` is the fastest warm path on this corpus;
Python `compile` is second, Rust IR third, TypeScript interpret fourth, Rust VM
fifth, Python interpret sixth. **Cold start and memory:** Rust wins by a wide
margin. **Correctness:** two edge-case defects were found — one in Rust's
series-valued array reducers, one in the TypeScript JS compiler's handling of a
UDF that closes over `close`.

> **Read this before picking a winner.** "Best" depends on the axis. TypeScript
> `compile` wins the **warm aggregate** on this 18-script corpus, but Python
> `compile` wins pure numeric TA, and Rust wins **cold start, memory, and
> deployment footprint**. The Rust rows in this table are the **Rust VM and the
> Rust IR bytecode VM — not the native Cranelift JIT**. The JIT is experimental,
> default-off, and the shipped `pyne` CLI never selects it. That is why Rust
> looks slow in the warm column despite having the smallest and fastest-starting
> binary. See [Which engine is "best"?](#which-engine-is-best) and
> [Why Rust looks slow here](#why-rust-looks-slow-here).

## Which engine is "best"?

| If "best" means… | Winner | Why |
|---|---|---|
| Warm aggregate on this corpus | **TypeScript `compile`** | 31.4 ms for 2k × 18 scripts; consistent across TA, collections, and strategy |
| Pure numeric TA (SMA/EMA/RSI) | **Python Numba `compile`** | 0.23–0.50 ms vs TS compile 1.19–2.10 ms; Numba emits native code |
| Collections/strategy warm | **TypeScript `compile`** | array 1.50 ms vs Python 12.76 ms; strategy 1.82 ms vs Python 10.07 ms |
| Cold start | **Rust IR** (5–24 ms), then Rust VM (25–123 ms) | No Numba/JS warmup; static binary starts in ~1 ms |
| Memory | **Rust IR/VM** (18–21 MB) | Python interpret ~46 MB, TS 100–125 MB, Python compile ~200 MB |
| Binary/install size | **Rust** (2.8 MB) | TS 3.4 MB dist + 3.3 MB ANTLR; Python 15 MB site-packages |
| Correctness reference + tooling | **Python** | SoT; LSP, Pro API, MCP, Workers/Pyodide; Numba |
| Browser/edge/JS integration | **TypeScript** | Browser bundle, `RuntimeStream`, Bun/Node |
| Native Rust speed | **Rust JIT** (not measured here) | Experimental; repo-recorded ~8–9× over the Rust VM on tier-1 scripts |
| Lowest risk of engine-specific bugs | **Python** | It is the reference; TS compile and Rust each failed one edge case in this corpus |

### Per-workload winner (2k bars)

| Workload | Fastest | Runner-up | Note |
|---|---|---|---|
| SMA / EMA / RSI | **Python compile** (0.23–0.50 ms) | TS compile (1.19–2.10 ms) | Numba native code wins pure numeric TA |
| Array / map / matrix | **TS compile** (1.50–3.23 ms) | Rust IR (6.19–6.49 ms) | Python compile is 5.65–12.96 ms in object mode |
| Strategy | **TS compile** (1.82 ms) | Rust IR (4.81 ms) | Python compile 10.07 ms |
| `for` / `while` loops | **Python compile** (0.24–0.25 ms) | TS compile (2.03–2.50 ms) | Rust IR is 12.38–20.92 ms on these loop shapes |
| Plot-heavy | **Python compile** (0.42 ms) | TS compile (1.10 ms) | Rust IR 9.55 ms |

The aggregate winner is not the per-workload winner. TypeScript `compile` wins
the aggregate because it is consistently fast across collections and strategy;
Python `compile` is faster on numeric TA but much slower when Numba falls into
object mode.

## Environment

| Item | Value |
|---|---|
| CPU | Intel Core i7-4770HQ @ 2.20 GHz, 8 threads (4 cores) |
| RAM | 15 GiB |
| OS | Linux 6.18.60-2-cachyos-lts, x86_64 |
| Python | 3.14.10, `pynescript` 0.7.6, Numba 0.65.1 |
| TypeScript | `@hoox-sh/pyne-ts` 0.12.1, Bun 1.4.4, TypeScript 5.9.3 |
| Rust | `pyne` 0.1.0, rustc 1.100.1, release profile (`lto=fat`, `codegen-units=1`) |

Notes on versions:

- Python `pynescript` is the **installed 0.7.6 package**. The local
  `pynescript` checkout is also 0.7.6, but the installed wheel's
  `pynescript.__main__` lacks the `_NOTICE` symbol that the checkout's test
  suite expects; see the test note below. The Rust and TypeScript parity
  targets are 0.7.6.
- Rust is the tagged `v0.1.0` commit (`e409398`). The `pyne` CLI is VM-only by
  design; `pyne-bench` was used for the VM and IR measurements.
- TypeScript was measured from the clean `pyne-ts` checkout at commit
  `8149757` (v0.12.1).

## Method

- **Corpus:** 18 self-contained Pine v6 scripts covering TA, scalar math,
  history, `var`, `for`, `while`, arrays, maps, matrices, UDTs, UDFs, `switch`,
  plots, and a strategy. Every script plots a titled series `out` and ends with
  a bare `out` statement, so all three engines expose the same per-bar values.
- **Bars:** deterministic OHLCV generated once and fed identically to all
  engines. 2,000 bars for the full 18-script matrix; 10,000 bars for a four-
  script subset (`sma`, `rsi`, `scalar_math`, `strategy`).
- **Timing:** each run is a full **parse + evaluate** pass, not a pre-parsed
  AST. Warmup = 2 runs; reported value = median of 5 runs. Cold = the first run
  in a fresh process.
- **Python / TypeScript:** one fresh process per script; the wrapper imports
  the engine once and then loops `Runtime.run(...)` internally, so interpreter
  startup is excluded from the warm timing.
- **Rust:** `pyne-bench` runs the whole corpus in one process per backend, with
  the same 2 warmups and 5 timed repetitions. Its timing is parse + evaluate
  per run. `pyne-bench` reports `VmHWM`; Python reports `ru_maxrss`; TypeScript
  reads `VmHWM` from `/proc/self/status`. Rust's "cold" is the first run of
  that script in the `pyne-bench` process; process startup is ~1 ms, so it is
  effectively a fresh-process engine measurement.
- **Parity:** Python `interpret` is the reference. Values are compared per bar
  with `rel_tol=1e-9, abs_tol=1e-9`; `null`/`na` matches only `null`/`na`.
- **Caveat:** warm numbers include each engine's own caches (Python's host
  compile/OHLCV caches, TypeScript's JS compile cache, etc.). Cold numbers show
  the first-run cost. This is deliberate: it measures what a user gets, not a
  cache-disabled laboratory case.

### Bars formula

For bar `i` (0-based):

```text
base  = 100 + 10*sin(i/37) + 0.002*i
close = base + 0.5*cos(i/11)
open  = base - 0.3*sin(i/17)
high  = max(open, close) + 0.7 + 0.2*sin(i/5)
low   = min(open, close) - 0.7 - 0.2*cos(i/7)
volume = 1000 + (i % 500)
time   = 1_700_000_000 + i*86_400
```

## Correctness

Python `interpret` is the reference; every other engine/mode is compared
bar-for-bar against it on all 18 scripts.

| Engine / mode | Parity | Notes |
|---|---|---|
| Python `compile` | **18/18** | Numba compile |
| TypeScript `interpret` | **18/18** | |
| TypeScript `compile` | **17/18** | `15_udf.pine` fails with `close is not defined`; `auto` falls back to interpret |
| Rust VM (`pyne-bench --backend interpreter`) | **17/18** | `10_array_ops.pine` returns `na` |
| Rust IR (`pyne-bench --backend ir`) | **17/18** | same Rust array defect |

### Finding 1 — Rust array reducers drop series elements

`10_array_ops.pine` does:

```pine
a = array.new_float(0)
array.push(a, close)
array.push(a, open)
array.push(a, high)
x = array.avg(a)
```

Python and TypeScript return the average of the three current values. Rust
returns `na` for every bar. The same happens with `array.sum`, `array.min`, and
`array.max` when the array contains series values:

```pine
a = array.from(close, open, high)
x = array.sum(a)   // Rust: na; Python/TS: numeric
```

Cause: the reducer arm uses `coerce_num`, which handles `Int`, `Float`, `Bool`,
and numeric `Str`, but not `Value::Series`. The engine already has
`numeric_values`, which snapshots a series to its current slot and is used by
`array.covariance`/`median`/etc. Using `numeric_values` in the
`array.sum|avg|min|max` arm is the likely one-line fix; it needs a regression
test with `array.from(close, open, high)`.

This is a real parity defect in the tagged `v0.1.0` engine. It was not fixed in
this measurement pass.

### Finding 2 — TypeScript compile loses `close` inside a UDF

`15_udf.pine`:

```pine
f(a) =>
    a * 2.0 + close
x = f(3.0)
```

TypeScript `interpret` returns the correct series. TypeScript `compile` throws
`close is not defined`; `auto` catches the failure and falls back to interpret
(`compile_fallback_reason: "close is not defined"`). Python compile handles the
script. This is a JS-emitter limitation for a UDF body that closes over a chart
series.

## Warm throughput

All values are **median ms for a full parse + evaluate run**; lower is better.
`us/bar` is the per-script average (total median / bars / scripts).

### 2,000 bars, 18 scripts

| Engine / mode | Total median | Avg µs/bar | Relative to Python interpret |
|---|---:|---:|---:|
| Python interpret | 1001.58 ms | 27.82 | 1.00× |
| Python compile | 51.67 ms | 1.435 | **19.4× faster** |
| TypeScript interpret | 148.02 ms | 4.112 | 6.8× faster |
| TypeScript compile | **31.43 ms** (17/18) | **0.924** | **31.9× faster** |
| Rust VM | 475.14 ms | 13.198 | 2.1× faster |
| Rust IR | 115.44 ms | 3.207 | 8.7× faster |

### 10,000 bars, 4 scripts

| Engine / mode | Total median | Avg µs/bar | Relative to Python interpret |
|---|---:|---:|---:|
| Python interpret | 861.91 ms | 21.548 | 1.00× |
| Python compile | 50.07 ms | 1.252 | 17.2× faster |
| TypeScript interpret | 107.28 ms | 2.682 | 8.0× faster |
| TypeScript compile | **23.07 ms** | **0.577** | **37.4× faster** |
| Rust VM | 491.23 ms | 12.281 | 1.75× faster |
| Rust IR | 94.76 ms | 2.369 | 9.1× faster |

### Per-script detail — 2,000 bars

Median ms per script; `—` means the engine/mode failed on that script.

| script | Py interpret | Py compile | TS interpret | TS compile | Rust VM | Rust IR |
|---|---:|---:|---:|---:|---:|---:|
| `01_sma.pine` | 37.31 | 0.24 | 5.89 | 2.10 | 23.43 | 3.61 |
| `02_ema.pine` | 33.76 | 0.23 | 4.07 | 1.19 | 23.46 | 3.61 |
| `03_rsi.pine` | 35.62 | 0.50 | 4.64 | 2.04 | 23.41 | 3.69 |
| `04_atr.pine` | 38.30 | 0.33 | 5.52 | 1.47 | 23.96 | 4.44 |
| `05_macd.pine` | 45.12 | 1.67 | 8.30 | 2.36 | 25.34 | 5.22 |
| `06_scalar_math.pine` | 49.58 | 0.51 | 5.44 | 1.85 | 26.76 | 5.89 |
| `07_history.pine` | 31.54 | 0.23 | 7.01 | 1.36 | 24.23 | 4.37 |
| `08_var_acc.pine` | 29.96 | 0.25 | 4.35 | 1.73 | 24.67 | 5.02 |
| `09_for_loop.pine` | 92.08 | 0.25 | 14.33 | 2.03 | 35.42 | 20.92 |
| `10_array_ops.pine` | 100.28 | 12.76 | 9.55 | 1.50 | 26.95 | 6.36 |
| `11_map_ops.pine` | 61.80 | 5.65 | 16.94 | 3.23 | 27.43 | 6.19 |
| `12_matrix_ops.pine` | 70.72 | 12.96 | 18.34 | 1.95 | 26.74 | 6.49 |
| `13_udt.pine` | 59.97 | 4.89 | 5.68 | 1.48 | 26.27 | 4.48 |
| `14_strategy.pine` | 52.73 | 10.07 | 8.65 | 1.82 | 24.12 | 4.81 |
| `15_udf.pine` | 46.80 | 0.23 | 6.07 | — | 25.04 | 4.30 |
| `16_while_loop.pine` | 117.97 | 0.24 | 9.60 | 2.50 | 34.34 | 12.38 |
| `17_plot_heavy.pine` | 64.86 | 0.42 | 6.86 | 1.10 | 29.42 | 9.55 |
| `18_switch.pine` | 33.17 | 0.25 | 6.79 | 1.72 | 24.17 | 4.11 |

### Per-script detail — 10,000 bars

| script | Py interpret | Py compile | TS interpret | TS compile | Rust VM | Rust IR |
|---|---:|---:|---:|---:|---:|---:|
| `01_sma.pine` | 184.70 | 0.45 | 21.00 | 4.41 | 117.57 | 19.72 |
| `03_rsi.pine` | 164.70 | 0.51 | 16.39 | 4.38 | 118.77 | 19.81 |
| `06_scalar_math.pine` | 247.35 | 0.68 | 35.35 | 8.26 | 132.19 | 30.31 |
| `14_strategy.pine` | 265.16 | 48.43 | 34.54 | 6.02 | 122.71 | 24.93 |

## Cold start and compile cost

First run in a fresh process, median across scripts (min–max in parentheses).
This is engine-internal time, not CLI startup; CLI startup is in the next table.

| Engine / mode | 2,000 bars | 10,000 bars |
|---|---:|---:|
| Python interpret | 678.4 ms (605.0–920.6) | 861.2 ms (767.1–1101.4) |
| Python compile | 1053.3 ms (338.5–4296.5) | 999.7 ms (699.1–1001.4) |
| TypeScript interpret | 252.8 ms (204.8–348.8) | 270.9 ms (241.9–370.1) |
| TypeScript compile | 217.3 ms (194.3–273.6) | 239.1 ms (197.1–320.1) |
| Rust VM | **25.4 ms** (23.3–35.0) | **122.5 ms** (120.4–133.6) |
| Rust IR | **5.1 ms** (3.8–22.5) | **24.2 ms** (20.7–32.1) |

Representative cold runs:

| Script / mode | Py interpret | Py compile | TS interpret | TS compile | Rust VM | Rust IR |
|---|---:|---:|---:|---:|---:|---:|
| `01_sma` 2k | 647.8 | 1367.3 | 204.8 | 215.8 | 23.8 | 4.2 |
| `03_rsi` 2k | 635.4 | 3342.4 | 241.2 | 239.3 | 26.0 | 3.8 |
| `14_strategy` 10k | 931.2 | 699.1 | 298.7 | 260.4 | 123.5 | 25.1 |

Python's cold penalty is dominated by first-run interpreter/host setup and, in
`compile` mode, Numba compilation (up to ~4.3 s for MACD). TypeScript's cold
penalty is Bun module load plus first transpile. Rust's cold penalty is parse +
IR lowering; the native binary starts in ~1 ms.

## Memory

Peak RSS (`VmHWM` / `ru_maxrss`) for a single 10,000-bar script in a fresh
process. This is apples-to-apples across engines; the 18-script corpus maxima in
the raw JSON are process-level and less comparable.

| Engine / mode | RSI (10k) | Strategy (10k) |
|---|---:|---:|
| Python interpret | 46.1 MB | 45.6 MB |
| Python compile | 207.4 MB | 198.0 MB |
| TypeScript interpret | 125.1 MB | 111.3 MB |
| TypeScript compile | 103.8 MB | 99.8 MB |
| Rust VM | **21.1 MB** | **21.2 MB** |
| Rust IR | **18.2 MB** | **18.9 MB** |

Rust is roughly 2–11× smaller than the other engines depending on mode. Numba
is the heaviest: ~200 MB for a compiled run.

## Startup and footprint

| Metric | Python | TypeScript | Rust |
|---|---:|---:|---:|
| CLI version/info | 120.7 ms (`pyne --version`) | 74.9 ms (`bun src/cli.ts info`) | **1.0 ms** (`pyne --version`) |
| Library import | 14.9 ms (`import pynescript`) | 2.3 ms (`bun --version`) | ~0 ms (static binary) |
| Installed/built size | 15 MB site-packages | 3.4 MB `dist/` + 3.3 MB `antlr4` | **2.8 MB** `pyne` binary |

TypeScript bundle sizes: `dist/index.js` 1.3 MB, `dist/browser.js` 760 KB,
`dist/parse.js` 588 KB. The Rust `pyne-bench` binary is 3.2 MB.

## Feature and test coverage

| | Python | TypeScript | Rust |
|---|---|---|---|
| Registered builtins | **942/942** | **942/942** | **942/942** |
| Namespace coverage | 100% | 100% | 100% |
| Engines | interpret, Numba compile | interpret, JS compile, auto | VM, IR, JIT (experimental, default-off) |
| CLI | `check`, `format`, `lint`, `compile`, `run`, `execute`, `data`, `prewarm`, `mcp` | `check`, `format`, `run`, `dump`, `info` | `check`, `eval` |
| Surfaces | LSP, Pro API, MCP, Workers/Pyodide | library, CLI, stream, browser | library, CLI |
| Test suite | 5,726 collected; CI core: **1,055 passed, 1 skipped, 17 deselected** | **1,471 tests: 1,324 pass, 147 skip, 0 fail** | **3,154 default / 3,234 all-features, 0 fail** (3 ignored timing gates) |

Python test notes: the local checkout is 0.7.6 and the measured runtime is
the installed 0.7.6 wheel. `pytest --collect-only` finds 5,726 tests; one file
(`test_cli_notice.py`) fails collection because the installed wheel's
`pynescript.__main__` does not export `_NOTICE` (the checkout's does). The CI
core runtime command from the repo passed 715/715 (1 skipped, 17 deselected),
and the core unit command passed 340/340.

## What the numbers mean

1. **These are not all native-code engines.** Python `compile` is Numba native
   code. TypeScript `compile` emits JavaScript that Bun's JIT optimizes. Rust
   `IR` is a verified **bytecode stack VM**, not machine code. Rust's Cranelift
   JIT (`jit` feature) is experimental, default-off, and the CLI never selects
   it; it was **not measured here**. The repo's own JIT benchmarks report
   ~8–9× over the Rust VM on tier-1-eligible scripts, which would put a native
   Rust row in the same class as Numba/JS compile, but those numbers are from a
   different run and are not mixed into this table.
2. **Warm rankings favor the JIT/compiled paths.** TypeScript `compile` is the
   fastest warm engine on this corpus (0.58–0.92 µs/bar), with Python `compile`
   second (1.25–1.44 µs/bar) and Rust IR third (2.37–3.21 µs/bar). The two
   tree-walking interpreters are slower: TypeScript interpret (2.68–4.11
   µs/bar), Rust VM (12.3–13.2 µs/bar), Python interpret (21.5–27.8 µs/bar).
3. **Cold start flips the ranking.** Rust IR starts in 5–24 ms and Rust VM in
   25–123 ms; TypeScript needs ~200–270 ms; Python needs ~0.7–1.1 s before the
   first useful result (and up to ~4.3 s for a Numba compile). For a CLI that
   runs one short script, Rust wins by a wide margin even though its warm VM is
   not the fastest.
4. **Memory is Rust's strongest result.** A 10k-bar run peaks at ~18–21 MB for
   Rust, ~46 MB for Python interpret, ~100–125 MB for TypeScript, and ~200 MB
   for Python compile.
5. **Correctness is close but not identical.** Python and TypeScript interpret
   matched on all 18 scripts. TypeScript compile failed one UDF-closure case;
   Rust VM/IR failed one series-valued array-reducer case. Both are real bugs,
   not measurement noise.

### Why Rust looks slow here

The Rust rows are:

| Row | What it actually is | Native machine code? |
|---|---|---|
| Rust VM | Tree-walking AST interpreter (`eval_bars_full`) | No |
| Rust IR | Verified stack-bytecode VM (`ir::eval_bars_ir`) | No |
| Rust JIT | Cranelift tier-1 compilation (`jit` feature) | **Yes — not measured here** |

The shipped `pyne` CLI is VM-only by design; it never selects the JIT. The
`jit` feature is experimental, default-off, and limited to tier-1-eligible
modules (the repo documents whole-module fallback for ineligible scripts). So
the table compares Python's native Numba path and TypeScript's JS-JIT path
against Rust's **interpreters**, not against Rust's native path.

If the repo-recorded JIT speedup (~8–9× over the Rust VM on eligible scripts)
holds on this host, native Rust would be roughly **1.5–1.6 µs/bar** on the
eligible workloads — in the same class as Numba (1.25–1.44 µs/bar) and JS
compile (0.58–0.92 µs/bar), and faster than the Rust IR (2.37–3.21 µs/bar).
That row is not in the table because it was not re-measured; mixing a different
run's numbers into this table would be dishonest.

Two other effects matter:

- The Rust VM is built for semantic coverage and parity, not raw speed. It
  boxes `Value`s, walks the AST, and does per-bar environment bookkeeping. The
  IR path is already ~4× faster than the VM on this corpus, which is why the
  IR exists.
- TypeScript's interpreter runs inside Bun/JavaScriptCore, whose JIT compiles
  the interpreter's hot loops. That makes "TS interpret" faster than "Rust VM"
  even though both are interpreters. It is a host-runtime advantage, not a
  language advantage.

### Why TypeScript wins the warm aggregate

TypeScript `compile` is not faster than Python `compile` on pure numeric TA —
Python wins SMA/EMA/RSI by 4–9×. TypeScript wins the aggregate because Python's
Numba path falls into slow object mode for arrays, maps, matrices, and the
strategy ledger (5.6–13.0 ms vs TypeScript's 1.5–3.2 ms). If your scripts are
mostly `ta.sma`/`ta.ema`/`ta.rsi`, Python `compile` is the faster choice. If
they mix collections, UDTs, and strategy state, TypeScript `compile` is the
better aggregate bet.

## Findings to act on

| # | Engine | Finding | Suggested fix |
|---|---|---|---|
| 1 | Rust | `array.sum/avg/min/max` return `na` when the array contains `Value::Series` (e.g. `array.from(close, open, high)`) | Use the existing `numeric_values` helper in the reducer arm; add a regression test |
| 2 | TypeScript | `compile` throws `close is not defined` for a UDF body that closes over a chart series; `auto` falls back to interpret | Capture chart series in the emitted function scope; add a compile test |
| 3 | Python (repo) | `test_cli_notice.py` collection error against the installed 0.7.6 package (`_NOTICE` missing) | Align the test with the installed CLI surface or run against the matching checkout |

## Reproduction

The measurement harness lived at `/tmp/opencode/pyne-engines`:

```sh
python3 run_bench.py bars-2000.json     # all 18 scripts
python3 run_bench.py bars-10000.json    # 4-script subset
```

Per-engine commands:

```sh
# Python (interpret or compile)
python3 bench_py.py --script corpus/01_sma.pine --bars bars-2000.json \
  --mode interpret --warmup 2 --repeat 5

# TypeScript (interpret, compile, or auto)
bun run bench_ts.ts --script corpus/01_sma.pine --bars bars-2000.json \
  --mode interpret --warmup 2 --repeat 5

# Rust VM or IR
pyne-bench --corpus corpus --bars bars-2000.json --backend interpreter \
  --warmup 2 --repeat 5 --json results.json
pyne-bench --corpus corpus --bars bars-2000.json --backend ir \
  --warmup 2 --repeat 5 --json results.json
```

### Corpus

| # | File | Core expression |
|---|---|---|
| 01 | `01_sma.pine` | `ta.sma(close, 20)` |
| 02 | `02_ema.pine` | `ta.ema(close, 20)` |
| 03 | `03_rsi.pine` | `ta.rsi(close, 14)` |
| 04 | `04_atr.pine` | `ta.atr(14)` |
| 05 | `05_macd.pine` | `ta.macd(close, 12, 26, 9)` histogram |
| 06 | `06_scalar_math.pine` | `sqrt(close² + open²) + sin(bar_index/10) + cos(close/100)` |
| 07 | `07_history.pine` | `close[1] + close[2] + close[3]` |
| 08 | `08_var_acc.pine` | `var float acc; acc += close` |
| 09 | `09_for_loop.pine` | `for i = 0 to 9: x += close[i]` |
| 10 | `10_array_ops.pine` | `array.new_float` + `push` + `avg` |
| 11 | `11_map_ops.pine` | `map.new<string,float>` + `put` + `get` |
| 12 | `12_matrix_ops.pine` | `matrix.new<float>(2,2)` + `set` + `get` |
| 13 | `13_udt.pine` | `type Point` + field access |
| 14 | `14_strategy.pine` | `strategy.entry` / `strategy.close` / `position_size` |
| 15 | `15_udf.pine` | UDF `f(a) => a*2 + close` |
| 16 | `16_while_loop.pine` | `while i < 5: x += close[i]` |
| 17 | `17_plot_heavy.pine` | 5 plots + `out` |
| 18 | `18_switch.pine` | `switch bar_index % 3` |

Every script starts with `//@version=6` and `indicator(...)`, plots `out`, and
ends with a bare `x`/`out` expression.

## Non-claims and limits

- Single host, single measurement session; no CPU pinning, no repeated
  interleaved rounds, no confidence intervals. Treat the numbers as a
  reproducible snapshot, not a benchmark record.
- Warm timings include each engine's caches and exclude process startup;
  cold timings include first-run compilation/setup but exclude process startup.
- Python/TypeScript were measured with one process per script; Rust with one
  process per corpus/backend. RSS is reported from the most comparable
  single-script 10k runs.
- Rust `JIT` is not in the table. It is experimental, default-off, and the
  shipped CLI is VM-only. The repo's recorded JIT numbers are not mixed in.
- Python's test counts are from the 0.7.6 checkout; the measured runtime is
  the installed 0.7.6 wheel, whose `__main__` lacks `_NOTICE`.
- This document is not a claim of TradingView compatibility. All three engines
  are independent, unofficial implementations.
