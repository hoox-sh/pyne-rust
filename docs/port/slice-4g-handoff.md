# Slice 4g handoff — series/history engine + bar loop + var/varip

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4h prep)
objective: per-bar evaluation of a script over OHLCV bars, with `close[1]`-style history, scalar/series coercion, and cross-bar `var`/`varip` persistence.
card: pyne-rust-slice-4g-series-histor-76f2719f
artifacts:
  - src/eval/mod.rs — `Value::Series`, `Series { current, history }`, `Bar`, `eval_bars`, `BarSession`/`BarMeta` on `Env`, series-aware coercion in arithmetic/comparison/truthiness/builtins
  - tests/eval_bars.rs — 42 tests
  - GLOSSARY.md — Bar, Series, History, Persisted variable

## Bar model

- `eval_bars(script, bars: &[Bar]) -> Result<Vec<Value>, EvalError>`; `Bar { open, high, low, close, volume, time }` (time = epoch seconds, i64).
- Each bar runs the whole script once, in a fresh `Env` seeded with: `open/high/low/close/volume` (**series**), `time` (Int), `bar_index` (Int, 0-based), `barstate` namespace (`isfirst`, `islast` only), plus the usual namespaces (`math`, `str`, `input`, `array`) and `na`.
- Each bar returns the last statement's value; series values are unboxed to their current `Float` in the output vector.
- Any error aborts the run: message is prefixed `bar N:` (0-based) and the span is preserved.

## Series semantics

| Rule | Behavior |
| --- | --- |
| binding | `close` (and OHLCV) binds to a fresh `Series` per bar: `current` = this bar's value, `history` = prefix of prior bars |
| scalar coercion | any scalar position (arithmetic, comparison, builtins, `if` tests, `str.*`, `nz`) sees the **current** value; `close + 1` → `Float` |
| aliases | `c = close` keeps `c` a series: `c[1]` works |
| `x = close * 2` | `x` is a **plain float** (histories are only carried by the built-in OHLCV series); `x[1]` → error "subscripting float" — documented |
| `s[0]` | current bar's value |
| `s[n]` | n bars back; OOB (too far back, or negative index) → `na` |
| `var s = close` | the series itself is persisted... no — see var rule: the *current value* persists across bars, not the series |
| series → `str` | `str.tostring(close)` → current value with `py_repr_float` formatting (`"11.0"`) |
| equality | series compares by current value; series vs `na` → false |

## `var` / `varip` persistence

- Persisted by **declaration span** (`stmt.span().start`), inside a per-`eval_bars` `BarSession`.
- First execution of the statement evaluates the initializer and records the value; later executions (later bars **and later calls within a bar**) skip the initializer and re-bind the persisted value.
- Writes are **write-through**: `:=`/re-`=`/augmented assignment on a persisted binding also update the session immediately, so no end-of-bar sync is needed and function frames are covered even though function-local bindings die at return.
- This holds inside function bodies too: Pine v6 — "local variables declared with `var` persist across bars" — so a function called once per bar sees the persisted value each call, and multiple calls within one bar share and advance it (see `var_inside_function_persists_across_bars_and_calls`, `varip_inside_function_persists`, `function_local_vars_do_not_collide`). Scoping remains correct because the persisted value is re-bound fresh in the frame at each execution of the declaring statement.
- Reference values persist by reference: `var xs = array.new<int>()` then `array.push(xs, ...)` per bar — one array, shared across all bars (test-verified).
- Outside `eval_bars` (plain `eval_script`), `var` is a plain binding (no persistence), as before.
- `var` declared inside an `if` branch that never runs on a bar does not leak; on later bars with a different path, it still initializes on first execution.

## Series in expressions — coverage

- Arithmetic/comparison/bool ops: series coerce via `as_num`/`cmp_ord` (documented matrix: series×series, series×scalar, series×na → false for comparisons).
- Builtins (`math.*`, `str.*`, `input.*`, `nz`/`na`): series coerced (current value) — `math.abs(close)`, `str.tostring(close)`, `math.max(open, close)` all work.
- UDT method dispatch, `str.tostring`, concat — series display as `series(<current>)`.

## Not in this slice (all → `EvalError`, named)

- `ta.*` (needs call-site state), `plot`/`plotshape`/`hline`/`fill`, `request.*`, `barstate.isconfirmed`/`isnew`/etc., `var`/`varip` intrabar semantics (rollback), `time_close`, indexing `var`-persisted **user** series (no user series across bars), UDT series, broadcasting arrays over bars.
- `input.source` — no series-valued inputs yet.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 508 passed (42 eval_bars)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)

## Slice 4h scope

- `ta.*` with call-site-keyed state: `na`-aware rolling windows (`sma`, `ema`, `rma`, `stdev`, `stdev.p`), crosses (`crossover`, `crossunder`, `cross`), `barssince`, `valuewhen`, `highest`/`lowest`, `highestbars`/`lowestbars`, `rising`/`falling`; `input.source`.
- Design input: key state by `call.span` (stable per call-site per run); state lives in `BarSession` keyed by span → flushed per bar; series history retention required for `ta.*` (already have it for OHLCV; user series via `var`-like pinning of derived expressions is out of scope).

## Slice 4i scope

- `plot`, `plotshape`, `hline`, `bgcolor`, `barcolor`, `plotchar`, `plotcandle`, `fill` as recording builtins (values captured per bar for the host to render); `request.security` stub (deterministic no-op or documented error); `library()`/`export` semantics if needed for ta smoke tests.
