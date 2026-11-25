# Slice 5g handoff — IR series / ta.* / plot / request.security

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 5h prep)
card: pyne-rust slice 5g: IR series/bar loop + ta.* + plot/request reuse
plan: docs/port/slice-5a-compiler-plan.md §11
artifacts:
  - src/eval/mod.rs — `BarSession::{pad_series_sites, persist_get, persist_set}`,
    `BarMeta::new`, `Env::{set_session, set_bar_meta, session_rc}`, shared kernels
    exported to the IR (`make_series`, `maybe_wrap_series`, `unbox_series`,
    `scalar_snapshot`, `value_is_series`, `value_is_nan`, `index_value`,
    `wrap_index`, `builtins::call_builtin`, `ta::call`, `plots::{call, plot_tag,
    tag_is_plot, request_security}`)
  - src/ir/mod.rs — `eval_bars_ir` (full `EvalOutput`: values, plots, library,
    exports), ops `PersistCheck/PersistTake/PersistDefine` (var/varip),
    `BoolChainStart/BoolAndJump/BoolOrJump/BoolFold` (series-correct
    short-circuit), `RecordExport`; verifier covers all of them
  - src/ir/vm.rs — `Cx { env, bar_index, bar_total }` threaded through; OHLCV
    seed slots (10..=14) overwrite per bar; barstate from bar context;
    series wrapping at every numeric site (binops, unary, compare, calls);
    `ArrayIdx` handles series receivers; `Store`/`StoreGlobal` write-through
    for persisted slots; persist map is per-frame (dropped on return, so
    frame-local vars cannot alias a stale slot)
  - src/ir/lower.rs — bool chains lower to the new fold ops; `var`/`varip`
    lowering (persist-check + restore path + write-through); `export x = …`
    and `export fn …` emit `RecordExport` (deduplicated like the interpreter);
    `eval_script_bars` bar-mode globals
  - tests/ir_series.rs — 21 tests, incl. a ~70-case curated parity battery
    (values, plots, errors and error spans) covering bars/ohlcv/var/varip,
    ta.sma/ema/rma/stdev(.p)/highest/lowest/change/mom/crossover/crossunder/
    cross/barssince/valuewhen/rising/falling/tr/atr/rsi/bb/macd/wma/
    highestbars/lowestbars, per-call-site state, memoization, na propagation,
    plots, request.security, exports, error-span parity, and the 5f/5g loose
    ends (re-entrant function frames, zero-bar runs, nested and/or in conditions)
  - tests/ir_series_smoke.rs — 10-test smoke battery (fast path for the loop)

## Semantics (all measured, see the battery)

**Bar loop.** `eval_bars_ir` mirrors `eval_bars_full` exactly: per bar it
(1) pads every series site buffer to the current bar, (2) pushes the OHLCV
columns, (3) builds a fresh `Env` (per-bar = interpreter semantics; the
`BarSession` is shared, so ta state, series sites and the var persist map
carry across bars), (4) re-seeds the globals `open..volume/time/bar_index`,
(5) runs the module, (6) unboxes the result per bar. Errors are wrapped with
`bar N: ` exactly like the interpreter, and span-preserving.

**var/varip.** `var x = e` emits: `PersistCheck` (session hit?) → restore path
(`PersistTake` → store → snapshot-write-back) or init path (evaluate `e`,
store, snapshot into the slot and the session's persist map). The slot holds
the **scalar snapshot** — Pine's `var` never holds a live series. Stores to any
tracked slot write through to the session (per-frame `persist_keys`, dropped
on frame exit — frame-local `var` in callees works and cannot alias).
Statement value of the var statement is the original (series) value, as in
the interpreter.

**Series in expressions.** Numeric binops/unary/compares wrap results in a
series when any operand is a series (same `maybe_wrap_series` kernel the
interpreter uses, keyed to the instruction's span). `close[1]` produces a
series at the subscript site. Series survive stores, loads, calls and returns.

**Bool ops.** `and`/`or` lower to `BoolChain*` ops implementing the
interpreter's Kleene semantics: series-na is never decisive; if no operand was
decisive, the folded value is `na` when some operand was na, else `false`
(`and`) / `true`-equivalent `-1` (`or`) — always a series if any evaluated
operand was a series. Verified by nested `and`/`or` cases in series conditions.

**ta.\*.** Dispatched to the interpreter's `ta::call` kernel with the shared
`BarSession` (per-call-site state keyed by call-site span, per-bar memo) — zero
ta logic is duplicated. `math.*`/`str.*`/etc. go through the shared
`call_builtin`. `request.security` reuses the interpreter's validating stub
(returns an na series). `input.source` returns its positional arg, else
`close`, else `na` (headless parity). Plot-family (`plot/hline/…`) resolves via
the same `plot_tag` table the interpreter uses and records into the shared
session — `plots` output is byte-identical (see battery).

**Exports.** `export x = …`, `export f(…) => …`, `export method m(…)` record
`ExportRecord`s into the session (deduplicated), matching the interpreter.
`export type` remains rejected (5f review ruling). `library(...)` records
through the same `plots::call` path as the interpreter.

## Parity results

`cargo test --test ir_series` — 21 tests, ~70 case battery: all pass.
values + error messages + error spans match exactly (`eval_bars` vs
`eval_bars_ir`, including `bar N:` prefixes). Full suite: **981 passed**.

## Divergences vs interpreter (documented, intentional)

1. Field defaults, function semantics, etc. unchanged from 5f.
2. Exports: IR records `Function`/`Variable` exports but not `export type`
   (rejected with an error).
3. `input.source` in a headless run returns `close` only when a bar loop is
   active; outside it returns the passed default or `na` — same as the
   interpreter's headless behavior.
4. Series buffers are rebuilt per bar-frame run of the module (locals are
   re-created per bar); series sites persist via the shared session exactly as
   in the interpreter.

## Bugs found by the battery (fixed, with tests)

1. **`var` held the live series on the defining bar** — `var x = close * 2`
   bound `x` to the series instead of the scalar snapshot, so `x[1]` failed to
   error on bar 0. `PersistDefine` now rebinds the slot to the snapshot.
2. **`ta.stdev.p` unsupported** — the `Value::Builtin("ta.stdev")` + `.p`
   attribute fell into the generic "member access on builtin" arm; now resolves
   to `ta.stdev.p` (interpreter parity).
3. **Verifier rejected valid bool chains** — `BoolFold` had stack delta 0 but
   pushes a value; delta fixed to +1 (this was the "stack underflow at
   instruction N" on `a and b` in the golden parity battery).
4. **`input.*` named args leaked into the builtin kernel** — named args are
   now dropped for `input.*` (interpreter behavior) instead of shifting the
   positional vector. Covered by `input_builtins_named_args_match_interpreter`
   in tests/ir_series.rs (`input.int(10, title='T', minval=1)` et al.,
   `eval_bars` vs `eval_bars_ir` parity).

## 5h boundary (next)

- Full parity sweep across all 195 reference cases from `eval_bars`,
  `eval_ta`, `eval_ta_extra`, `eval_series_history`, `eval_plots` (the 5g
  battery samples ~70), fuzzing, performance comparison (VM vs interpreter)
  and the interpreter→IR cutover decision.
- Export of types (`export type`) still rejected pending an export machinery
  decision; `import` remains unimplemented.
- `barstate` has no bar_index-aware `isconfirmed`; OHLCV only; no `timeframe`
  seeding (request.security is a stub by design).
