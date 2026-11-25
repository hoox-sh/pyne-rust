# Slice 5h-b handoff — interpreter vs IR perf comparison + cutover recommendation

from: oo-rust
to: oo-checker (review), oo-spec-2 (5h-b close / future work)
card: pyne-rust slice 5h-b: interpreter/IR perf benchmark + cutover recommendation
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - tests/perf_compare.rs — std-only benchmark (no external crates, `std::time::Instant`,
    1 warmup + 3 timed runs, median reported, parity asserted before timing)
  - docs/port/slice-5h-b-handoff.md — this file
  - okf/log.md

## Method

Every workload first asserts **exact output parity** between `eval_bars_full`
(interpreter) and `eval_bars_ir` (values/plots/library/exports via a normalized
rendering), then times both. No timing assertions — ratios vary by machine and
load; this table is illustrative, not a gate. Release build (`--release`).
OHLCV fixture: deterministic sine wave (`100 + 20*sin(i*0.05) + (i%7) - 3`,
vol `100 + i%50`), so repeated runs and CI machines agree.

## Results (this machine, release build, 3-run median after 1 warmup)

```
workload                                    bars    interp ms     IR ms  speedup
--------------------------------------------------------------------------------
scalar arithmetic (10k bars)                10000        35.91     40.78    0.88x
control-flow loop (nested for)              2000         21.31     25.06    0.85x
ta-heavy sma/ema/rsi                        2000          9.89      9.67    1.02x
arrays (from/get/loop)                      2000         17.60     17.32    1.02x
UDTs (construct + 2 field reads)            2000          7.46      8.88    0.84x
plot-heavy (plot+hline+bgcolor)             1000          4.14      4.49    0.92x
switch + series compare                      5000         17.52     25.47    0.69x
corpus (10 scripts x 200 bars)               200          5.51      6.89    0.80x
```

Ratios vary by ±0.1–0.2 between runs on this machine (e.g. the first pass of
this benchmark printed 0.69–1.02x with a different ordering of wins/losses);
direction and rough magnitude are stable: **the IR is at parity or slower on
every workload**, never ahead.

Run: `cargo test --release --test perf_compare -- --nocapture` → `OK_perf_compare`.
Debug mode runs the same assertions (~12 s) in the normal test suite; numbers
there are not representative of either backend's peak and are not published.

## Why the IR is not faster (yet)

The IR eliminates *name resolution* (slot addressing instead of HashMap scope
walks) but shares nearly everything else with the interpreter:

- identical `Value` representation (`Rc<RefCell<…>>` everywhere; clones dominate),
- identical kernels (`binop`/`compare`/`ta::*`/`builtins`) — the VM can only
  shave call overhead, not kernel cost,
- per-instruction `span` table lookups in the VM loop (the interpreter
  precompiles spans into its AST nodes),
- no specialization: no integer fast path, no series/scalar dispatch hoisting.

The win the IR *should* eventually deliver is instruction-level: no tree-walk
overhead, no per-statement `Flow` wrapping, no re-dispatch of builtins by name,
and (future) inlined compare/branch ops. That requires a dedicated perf slice
(hoisted span indices out of the hot loop, avoiding `RefCell` clones in the
common scalar case, maybe a small-value optimization). None of that is in
scope here.

## Cutover recommendation

**Do not flip the default.** Keep `eval_bars` (interpreter) as the default and
the IR as an opt-in path (`PYNE_IR=1` or an equivalent `backend` flag — flag
shape is an operator decision, out of scope for this slice). The IR currently
measures **parity in output and slightly worse wall-clock (0.7–1.0x)**, with
full functional coverage (215/215 parity battery + seeded fuzz + this corpus).
Cutover is justified only after:

1. a dedicated IR-perf pass makes it no slower on these exact workloads
   (target: ≥1.3x on scalar + control-flow, ≥1.0x on UDT/plot paths);
2. the 5h-b numbers are reproduced on the target deployment machine;
3. `PYNE_IR` has been exercised in a staging run with plots + var/varip + ta.

In short: the port's value today is **semantic fidelity** (one implementation
now serves as the reference the interpreter is checked against), not speed.
Treat it as such until (1)–(3).

## Verdict on the port so far

- 5a–5h-a shipped: lexer/parser/AST/eval → bytecode IR + verifier + VM,
  functions/calls/tuples, arrays/subscripts/for-in, UDTs/methods, bar loop +
  series + ta + plots via shared kernels, 215-case parity battery, seeded
  differential fuzz, 989 tests.
- Two real bugs found by the sweep (global read-before-assignment binding;
  `once` flag slot init) — both fixed with regression coverage.
- The IR path is now the *second implementation* proving the semantics; it is
  not yet a *faster implementation*.

## Open items after 5h

- Perf pass on the IR (see above); then re-benchmark and reconsider cutover.
- `export type` machinery / `import` resolution (still rejected by the IR).
- `barstate` beyond isfirst/islast; `timeframe` seeding.
- Remaining interpreter slices: 4l (ta tail), plot rendering (never in scope).
- The interpreter remains the reference for `eval_bars` semantics until cutover.
