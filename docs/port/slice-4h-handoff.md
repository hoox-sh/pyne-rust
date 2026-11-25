# Slice 4h handoff — `ta.*` core set with per-call-site state

from: oo-rust
to: oo-checker (review), oo-spec-2 (next slice)
objective: the Pine v6 technical-analysis builtins, evaluated once per bar, with state keyed per call site.
card: pyne-rust-slice-4h-ta-core-set-w-11fb650d
artifacts:
  - src/eval/ta.rs — TA engine (`TaState`, per-call-site state, §semantics below)
  - src/eval/mod.rs — `BarSession.ta` (call-site state + per-bar memo), `call` dispatch in the `Call` arm, `ta.stdev.p` attribute, `input.source`
  - src/eval/builtins.rs — `ta` namespace member tagging (`ta.<name>` builtins), `input.source` registration
  - tests/eval_ta.rs — 42 tests
  - GLOSSARY.md — `TA state`, `Call site`

## Supported functions

`ta.sma`, `ta.ema`, `ta.rma`, `ta.stdev`, `ta.stdev.p`, `ta.highest`, `ta.lowest`,
`ta.change`, `ta.mom`, `ta.crossover`, `ta.crossunder`, `ta.cross`, `ta.barssince`,
`ta.valuewhen`, `ta.rising`, `ta.falling`, `ta.atr`, `ta.tr`, `ta.rsi`, `input.source`.
Any other `ta.*` member is an `EvalError` (`unknown ta function 'ta.x'`) naming
the member and span. No other `ta.*` names exist.

## Call-site identity and state

- State is keyed by the call expression's **span start** (`Call` node), stored in
  `BarSession.ta: HashMap<u64, TaState>`. `BarSession` is created fresh per
  `eval_bars` run → state never leaks across runs; within a run, each call site
  evolves independently of every other call site, even with identical arguments.
- **Per-bar memo**: a call site evaluated twice in one bar (e.g. inside both
  branches of an `if`, or called from two functions in one bar) returns the
  memoized value for that bar and never advances its state twice. Memo key = span
  start + bar index.
- Pine's "call `ta.*` unconditionally" idiom is therefore honored: conditional
  extra evaluations do not corrupt windows.

## Per-function semantics (na policy unless noted)

All functions take `na`-aware float inputs internally (`NaN`); `na` in → `na` out
or na-safe skip, per row:

| Function | Output | Warm-up | Seeding / window rule |
| --- | --- | --- | --- |
| `sma(src, n)` | mean of last `n` | bar `n-1` | any `na` in window → `na`; resumes once window clears |
| `ema(src, n)` | `x*α + prev*(1-α)`, α=2/(n+1) | bar `n-1` | seed = SMA of first `n` non-na samples |
| `rma(src, n)` | same with α=1/n | bar `n-1` | same SMA seed (Wilder) |
| `stdev(src, n [, biased])` | σ of last `n` | bar `n-1` | **population (biased=true) default — PYNE parity**; `biased=false` → n-1 denominator; default differs from Pine docs (`biased=false` default); any na in window → na |
| `stdev.p(src, n)` | alias for `stdev(…, biased=true)` | bar `n-1` | — |
| `highest(src, n)` / `lowest(src, n)` | max/min of last `n` | bar `n-1` | na samples skipped; `na` only if window all-na |
| `change(src)` | `src - src[1]` | bar 1 | na if either side na; state keeps last non-na sample |
| `mom(src, n)` | `src - src[n]` | bar `n` | last `n+1` raw values |
| `crossover(a, b)` | `prev(a) <= prev(b) and a > b` | bar 1 | false on any na side (current or previous) |
| `crossunder(a, b)` | mirror | bar 1 | same |
| `cross(a, b)` | either direction | bar 1 | Pine semantics (PYNE returns false always — see divergences) |
| `barssince(cond)` | bars since last truthy cond | — | `na` until first true; `0` on the true bar; else `bar - last_true_bar` (Int) |
| `valuewhen(cond, src, occurrence=0)` | src at occurrence-th most recent true bar | — | `na` until enough occurrences; `0` = most recent |
| `rising(src, n)` / `falling(src, n)` | strictly increasing/decreasing over last `n+1` | bar `n` | false until window full; ties → false |
| `tr()` | `max(h-l, \|h-prev_c\|, \|l-prev_c\|)` | bar 0 (`h-l`) | prev close from OHLCV series history |
| `atr(n)` | `rma(tr, n)` | bar `n-1` | RMA seeding of TR (SMA of first n TRs) |
| `rsi(src, n)` | `100 - 100/(1+RS)`, RS = avgGain/avgLoss | bar `n+1` | gains/losses from consecutive changes; seed = SMA of first `n` gains/losses; both-zero → 50; avgLoss=0 → 100 |

`na` input never advances `ema/rma/atr/rsi` recursion state; windows that
contain `na` report `na` and simply wait for clean samples.

## `input.source`

`input.source(defval?)` returns the source series itself — `input.source(close)`
yields the `close` series (so `ta.sma(s, …)` sees live history). No argument →
`close`. Named UI arguments are accepted and ignored (headless). No new series
are minted; `s` is an alias, not a copy.

## Semantics vs Pine docs / PYNE (divergences to know)

1. **`ta.stdev` default is population (biased), like PYNE** — Pine v6 documents
   `biased=false` (sample) as default. We keep PYNE parity; pass an explicit
   `biased` third argument (or use documented intent) when matching TV charts.
2. **`ta.barssince` / `ta.valuewhen` reimplemented to Pine semantics.** PYNE's
   evaluator yields `None` after the first true bar (broken); we implement the
   documented behavior (0 on the true bar, increments after; `valuewhen`
   occurrence indexing). Covered by tests.
3. **`ta.cross` implements Pine semantics** (either direction). PYNE's evaluator
   always returns false here.
4. **`ta.crossover`/`crossunder` with `na` previous**: false (PYNE-style
   comparison semantics); matches Pine's `na` propagation through booleans.
5. ~~**Only OHLCV + named source arg flows into `ta.*`**~~ — **superseded by slice 4i**:
   any expression with a series operand now evaluates to a series, so
   `x = close * 2` feeds `ta.*` with full history, and `ta.*` results are
   themselves series (`y = ta.sma(close, 2)`, `y[1]` works). See
   `docs/port/slice-4i-handoff.md`.
6. `input.source` is a headless alias; there is no UI to pick sources.

## Oracle notes (how values were pinned)

PYNE (`pynescript`) cannot be used as a blanket oracle: its `ta.*` evaluators
have per-bar call-counter keys for cross state (must be reset per bar) and the
`barssince`/`valuewhen` breakage above. Used PYNE where it agrees with the docs
(sma/ema/rma/stdev/atr/rsi/crossover/change/mom — values cross-checked by hand
from the OHLC fixture `close = [10,20,30,40,35,15,25,30]`); hand-derived
fixtures elsewhere. All 42 tests pin exact values on that fixture.

## Out of scope (→ 4i/5, rejected loudly or absent)

`plot*`, `hline`, `fill`, `request.*`, `library`/`import`/`export`, `highestbars`,
`lowestbars`, `barssince` variants, `dmi`/`macd`/`stoch` and all other `ta.*`
(each rejected with `ta.<name>` span error), `varip` rollback, intrabar/tick
semantics, `ta.wma`, `ta.bb*`.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # all green (42 new in tests/eval_ta.rs)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)
