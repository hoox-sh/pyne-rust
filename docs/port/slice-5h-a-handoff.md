# Slice 5h-a handoff — full interpreter/IR parity sweep + bounded differential fuzz

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5h-b prep)
card: pyne-rust slice 5h-a: full interpreter/IR parity sweep (195 cases + fuzz)
note: the card title says 195; the delivered sweep is 215 cases.
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - tests/ir_parity_full.rs — 215-case sweep ported verbatim from the five
    reference suites (eval_bars/eval_series_history/eval_ta/eval_ta_extra/
    eval_plots), case order preserved, each tagged `CASES_<SUITE>`; compares
    values, plots, library/exports, error messages AND error spans
    (span equality asserted on every erroring case).
  - tests/ir_fuzz.rs — seeded xorshift generator (`SEED = 0x9E3779B97F4A7C15`),
    ~120 scripts from a small grammar (arithmetic, comparisons, and/or/not,
    if/else, for-to, UDT construction+field access, array.from/get, method-free
    calls, plot, ta.*); every script runs through `eval_bars` and
    `eval_bars_ir`; values/plots/library/exports/errors/spans compared.
  - docs/port/slice-5h-a-handoff.md — this file

## Extraction discipline

Cases were extracted mechanically from the reference suites (237 call sites →
217 unique (source × fixture) pairs → 215 kept after 2 documented exclusions),
not hand-copied; each battery function runs its whole case list through both
backends and `norm_out` (values as Display strings, plots via Debug,
library/exports via Debug) must match exactly.

Excluded (2, intentional):
1. `export type T` — IR rejects by design (5f review ruling); interpreter
   accepts and records. Pinned by `intentional_divergences_documented`.
2. `import foo/bar/1` — both backends error; message texts differ. Pinned by
   the same test (both-must-error; message drift tolerated).

## Results

| Suite (source) | cases | result |
| --- | --- | --- |
| eval_bars | 50 | pass |
| eval_series_history | 37 | pass |
| eval_ta | 44 | pass |
| eval_ta_extra | 38 | pass |
| eval_plots | 46 | pass |
| total | **215** | **all pass** |

Fuzz (`SEED = 0x9E3779B97F4A7C15`, 120 generated scripts, 3-bar fixture):
**109 valid executions, 11 both-error cases, 0 mismatches.** Both-error cases
are scripts the generator produced that both backends reject identically
(e.g. out-of-range array index in a callee position); they assert
message+span equality too.

## Mismatches found and fixed (all fixed in this sweep)

1. **IR read-before-definition of a global returned `na` instead of erroring.**
   `x = x` / forward references to a global that is assigned later in the
   script silently produced `na` on the IR (the final globals table made the
   slot "exist"), while the interpreter raises `undefined name \`x\``.
   Fix: per-global bound bits tracked at run time (`StoreGlobal`, seeds,
   `PersistDefine` set them; seeds start bound). `LoadGlobal`, `LoadNamed` and
   `LoadFnName` check the bit — identical message to the interpreter, span =
   use site. Local-slot reads need no check (frame-local slots are always
   Na-initialized and the lowerer never references an unresolvable local).
2. `once` relied on Na-init slot reads — kept, but the fix above was scoped to
   globals precisely so this stays valid; the IR `once` behavior now matches
   the interpreter per bar.

No reference-case mismatch survived the fixes; no divergences were papered
over with `#[ignore]`.

## Fuzz design notes

- Deterministic: fixed seed, no wall clock, runs in ~0.1 s.
- The grammar deliberately emits UDT construction/field access, function
  calls, arrays, plots and ta calls, not just scalars.
- Both-error scripts compare message AND span; success values compared via
  normalized Display strings (cross-backend for series/array/etc.).

## 5h-b scope (next)

- Perf: benchmark IR vs interpreter on the same scripts (bars/second,
  allocation profile).
- Cutover decision: flip `eval_bars` default or ship `eval_bars_ir` as an
  opt-in `backend` flag once 5h-a + perf data support it.
- Remaining known gaps: `export type` machinery, import resolution,
  `barstate` beyond isfirst/islast, exhaustive fuzzing across ta functions.
