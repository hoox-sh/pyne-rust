# Slice 4i handoff — user-defined (derived) series history

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4j prep)
card: pyne-rust-slice-4i-user-series-h-eb1bda40
objective: any expression whose operands include a series evaluates to a series, with per-bar history; series flow through assignments, aliases, function returns, `var` snapshots, and `ta.*` arguments.

artifacts:
  - src/eval/mod.rs — `Series { buf: Rc<RefCell<Vec<f64>>> }` (absolute bar index, `NaN` = `na`), `BarSession::series_sites`, `make_series`/`maybe_wrap_series`/`unbox_series`/`scalar_snapshot`, series-aware Unary/Binary/Compare/BoolOp arms, series-producing subscript (`s[n]` is a series), Call-arm wrapping for builtins/`ta.*`, padded site buffers
  - src/eval/builtins.rs — `na`/`nz` detect series-with-NaN-current (`is_na_value`)
  - src/eval/ta.rs — `tr_of_bar` reads `Series::at` (history API)
  - tests/eval_series_history.rs — 35 tests
  - GLOSSARY.md — `Derived series`, `Series buffer`, History line updated
  - tests/eval_bars.rs — one expectation changed (`nz` of a series is a float series)

## Model

- `Series` is a shared, absolute-bar-indexed buffer of `f64` (`NaN` = `na`).
  Clones (aliases, bindings, function results) share the buffer. Slot `k` is
  bar `k`; buffers are NaN-padded to the current bar at every bar start, so
  `buf.len() - 1` is always the current bar, and a series skipped this bar
  reads as `na`, never as a stale value.
- **Site buffers**: every expression node that *produces* a series value owns a
  buffer keyed by the node's full span `(start, end)`. A site's buffer is
  written on every evaluation, in bar order; several evaluations within one
  bar overwrite the same slot — **last write wins** (loop-carried rebinding:
  `for i = 1 to 2: t := close * i` leaves `close * 2`).
- **No hash collision**: `(start, end)`, not span start alone — parents and
  first children share a start offset (`close[1] + 1`), which corrupted
  buffers until keyed by the pair (regression test included).
- Output: `eval_bars` unboxes series recursively to floats (`NaN` → `na`),
  including inside arrays.

## Propagation rules

| Expression form | Series? | Notes |
| --- | --- | --- |
| `close * 2`, `close + 1` (any arith op) | yes, if any operand is a series | scalars stay scalar |
| unary `-x` / `+x` / `not x` | yes if operand series | `not` on NaN series → na |
| `a > b`, `a < b`, `==` … | yes if any operand is a series | na operand → na (NaN slot); `1.0`/`0.0` otherwise |
| `and` / `or` (Kleene) | yes if any operand is a series | na series is *not* decisive; `true and na-series` → na; scalar na stays plain falsy (PYNE golden) |
| `s[i]` where `s` is a series | **yes** (shifted series) | `close[1][1]` works; index -1 / >len → na slot |
| `ta.*` call with a series argument | yes (result wrapped at the call) | `y = ta.sma(close,2)` → `y` is series; `y[1]` works |
| builtin with a series argument (e.g. `math.abs`, `nz`) | yes (numeric results) | string-producing builtins stay scalar today |
| `input.source(...)` | the aliased series itself | unchanged |
| user function returning a series (`f() => close * 2`) | yes | the result of the body's site; `f()[1]` works |
| `var`/`varip` declaration | **snapshot, never a series** | see below |
| string results of anything | no | no string series (see limits) |

## `var`/`varip`: scalar snapshot rule

`var`/`varip` persistence stores the **scalar snapshot of the current value**
(`Float`/`Int`/`Bool`/`Na`), never the series object:

- `var x = close * 2` → `x` is a `Float` frozen at the first executing bar's
  value (`Float(22.0)` in the 4i fixture; the locked 4g expectation of
  `[110, 110, 110]` for its fixture confirms the same rule).
- `var total = 0` then `total := total + close` → the RHS is a fresh series
  every bar; `total` rebinds to it; the persisted snapshot is written back on
  every assignment. Result `[11, 25, 38]` (accumulates) — test-pinned.
- Rebinding a var to a series inside one bar still works; the snapshot happens
  at persist time (bar end of statement).
- A var-snapshot is a plain scalar on later bars: `x[1]` on it errors
  (`subscripting float`) by design. Plain `=` / `:=` never snapshots; the
  binding keeps the live series.

## Bool series

`close > 12` is a series of `1.0`/`0.0` (na → NaN). Emitted bool series unbox
to `float:1.0`/`float:0.0` at the output boundary (never `bool:`). `if x` on a
series works via truthiness (`NaN` is falsy). `and`/`or` use three-valued
logic only when a series operand is present; scalar `na` keeps PYNE's
"na is falsy" rule exactly (golden vectors unchanged).

## Function and call details

- Ta sites are still memoized per bar; the wrapping into a series is idempotent
  (last write wins at the same slot).
- Functions returning series: the *body site* buffer is shared, so two calls in
  one bar return consistent values (`f() + f()` is deterministic).
- Series passed as parameters are read by value-of-reference — the same shared
  buffer, so history is intact regardless of aliasing.

## Known limits / out of scope (4j / 5)

- No string series (string builtins with series args return scalar current values).
- Series values inside arrays are stored as frozen views (documented; excluded from tests).
- `ta.*` state advances only where the site executes (Pine's rule); series-wrapping does not change that.
- site buffers grow with bar count (O(bars) per site) — fine at current scale; no compaction.
- Subscript on a plain float/string/bool errors with span (as before: "subscripting X is out of scope").
- Still out of scope: `plot*`/`hline`/`fill`/`bgcolor`, `request.*`, `import`/`library`/`export`, remaining `ta.*` (`highestbars`, `lowestbars`, `wma`, `bb*`, `macd`, …), intrabar semantics.

## 4j / 5 boundary

- **4j**: plot/plotshape/hline/fill as recording builtins; `request.*`; any remaining ta functions in scope of the signing-off card; `input.*` upgrades.
- **5**: library/import/export, full input system, emitted-series consumption by a host.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # all suites green
    python3 scripts/eval_golden.py --check    # OK_eval_goldens
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens
    python3 scripts/ast_dump.py --check       # OK_ast_dumps
    ./scripts/verify.sh all                   # see card proof
