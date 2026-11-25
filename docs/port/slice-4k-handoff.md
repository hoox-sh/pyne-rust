# Slice 4k handoff — remaining ta.* core (highestbars/lowestbars, wma, bb/bbw, macd)

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4l prep)
card: pyne-rust-slice-4k-remaining-ta--e947b479
objective: six more ta.* builtins with 4h-style per-call-site state, with PYNE-derived formulas.
artifacts:
  - src/eval/ta.rs — `ExtremeIdx`, `Wma`, `Bb`, `Macd` state variants; `EmaSeed`; deep-clone memo; arg helpers
  - tests/eval_ta_extra.rs — 32 tests
  - GLOSSARY.md — `Multi-output ta.*`

## Function table

All six follow the 4h rules: state keyed by call-site span, memoized per bar,
`na` propagates; results with any series operand are series (series of whole
floats for `*bars` — output boundary unboxes to Float).

| Function | Output | Warm-up | Formula / rule |
| --- | --- | --- | --- |
| `ta.highestbars(src, len)` / `ta.lowestbars(src, len)` | series (float, integral) | `len` bars | offset of the extreme in the window: `0` = current bar, negative = bars ago. Ties → **rightmost** (most recent). `na` samples are skipped; all-na window → `na`; window not full → `na`. One-arg form `ta.highestbars(len)` sources `high`/`low`. |
| `ta.wma(src, len)` | Float series | `len` clean bars | `Σ (i+1)·x[i] / (n(n+1)/2)`, oldest→newest; **any** `na` in window → `na` (stricter than sma; matches PYNE/reference) |
| `ta.bb(src, len, mult)` | `[middle, upper, lower]` tuple | `len` clean bars | `middle = sma`; population stdev (ddof=0) over window; `upper/lower = middle ± mult·sd`; `mult` may be scalar, series, or `na` (→ all-na). Any `na` in window → all three `na`. |
| `ta.bbw(src, len, mult)` | Float series | same | `(upper − lower) / middle`; `middle == 0` → `na` |
| `ta.macd(src, fast, slow, signal)` | `[macd, signal, hist]` tuple | see below | `macd = ema(fast) − ema(slow)`; `signal = ema(macd, signal)`; `hist = macd − signal`. EMAs seeded with SMA of first `length` non-na samples (same as 4h). `macd` is `na` until both EMAs seeded (i.e. after `slow` non-na samples); `signal` seeds after `signal` non-na macd values; `hist` once both exist. |

`mult` accepts Int/Float/Series/na; non-numeric (bool/string) → span error `ta.bb argument #3 must be a number`. Lengths must be positive integers (Int or integral Float); anything else → span error.

## Multi-output calls

`ta.bb` and `ta.macd` return an **Array** of three values (Pine multireturn). Destructure (`[m, u, l] = ta.bb(...)`) or subscript (`x = ta.macd(...); x[0]`). The per-bar call-site memo deep-clones arrays, so two references never alias. Output boundary unbox converts series elements / NaN → `na` as usual.

## Divergences / notes

- **bb std-dev is population (ddof=0)**, same decision as `ta.stdev` in 4h (PYNE + Pine reference treat ddof=0 here). If the 4k reviewer finds TradingView uses `biased=false` here, flip both together and adjust fixtures.
- **higherbars ties → rightmost** matches PYNE (`>=`/`<=` scan) and the Pine docs' "most recent".
- `*bars` one-arg form reads `high`/`low` from the bar context (errors outside `eval_bars`).
- `na` sampling in `highestbars`/`lowestbars` skips `na` (window may still produce a value); `wma`/`bb` require a fully clean window. This asymmetry is deliberate (it matches PYNE and Pine's `na` skipping in highest/lowest).
- `ta.macd` seeds only on **non-na** samples — a `na` bar delays seeding and does not advance EMA state (same as `rma_seed`).
- Tuples of na: `[na, na, na]` before seeding; destructuring binds `na`s, no error.

## Out of scope (→ 4l / 5)

`stoch`, `dmi`/`adx`, `linreg`, `kc*`, `supertrend`, `vwma`, `alma`, `swma`, `wpr`,
`cci`, `roc`, `sar`; plot/request/library work (4j); import resolution (5); intrabar semantics.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 661 tests (32 new in tests/eval_ta_extra.rs)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)
