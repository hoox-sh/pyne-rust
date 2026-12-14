# PYNE parity — completion audit

**Status (2026-12-14): complete — 942/942.** All PYNE 0.7.7 registered builtin
names are implemented: **0 missing**, **0 stubs**, **0 out-of-scope**, and
**0 host-dependent**. Every namespace is at 100%. The 0.7.7 SoT release
(`_build_builtin_map()` re-counted 2026-12-14: **942 registered builtins,
byte-identical name set to 0.7.6**) adds no new registry entries — it adds a
new *context surface* and two call-level arguments, all ported here:

- `time(timeframe, session, timezone, bars_back, timeframe_bars_back)` and
  `time_close(...)` — the SoT's `time()`/`time_close()` call surface
  (chart-bar `bars_back` shift applied first, then a `timeframe_bars_back`
  shift of the selected bucket; `session`/`timezone` accepted and ignored).
  Interpreter and IR/VM implement it in `src/eval/timeframe.rs`
  (`time_call`); both honor the `time() cannot use … on this bar feed`
  error text.
- `aggressor_side` (bare series, `na` by default, gated to the `1T`
  timeframe, values `1`/`2` only) with the `aggressor.buy` / `aggressor.sell`
  constant namespace (`1` / `2`).
- `bid` / `ask` (bare float series, any timeframe; carry-forward across
  missing keys, reset to `na` on a non-numeric or null key).

This file records the
completion state and the behavioral limits that remain; it is not a
missing-name list.

- SoT: the PYNE Python package (`pynescript` 0.7.7,
  `BuiltinEvaluator._build_builtin_map()` — 942 registered builtins, verified
  identical to the 0.7.6 snapshot `parity/pyne-builtins-0.7.6.txt`) and its
  ANTLR grammar. Where this engine and PYNE disagree, that is a bug or a
  documented deliberate divergence (see **Known divergences**).
- Machine-checked classification: `parity/gaps.json`, gated by
  `scripts/parity_manifest.py --check` (wired into `scripts/verify.sh`).
- Implementation roadmap: `IMPLEMENTATION-PLAN.md`.

## Headline numbers

| Metric | Value |
|---|---|
| PYNE 0.7.7 registered builtins | **942** |
| pyne-rust implemented | **942 of 942 — 100%** |
| Missing | **0** |
| Stubs | **0** |
| Out of scope | **0** |
| Host-dependent | **0** |
| `ta.*` | **165 of 165** |
| `strategy.*` | **94 of 94** |
| `map.*` / `matrix.*` | **11 of 11** / **74 of 74** |
| `request.*` | **11 of 11** (host `RequestProvider`) |
| Test suite | default **3,184 passed / 0 failed / 0 ignored**; `--all-features` **3,264 passed / 0 failed / 3 ignored** (opt-in timing gates) |
| Golden builtin corpus | `tests/golden/eval/builtins.tsv` — **244** rows |
| Smoke corpus | last recorded **19/20** (2026-11-30); one failure is a Markdown document; durable corpus **19/19** |
| Host columns | `aggressor_side` / `bid` / `ask` — interpreter and IR/VM identical (1T gate, carry-forward, `1`/`2`-only) |
| `time()` / `time_close()` | `bars_back` + `timeframe_bars_back` on both hosts; chart, coarser-bucket and clamping cases pinned by `tests/eval_time_bars_back.rs` |

## Verification

Run 2026-12-14 on this checkout:

```text
cargo test                          → 3184 passed; 0 failed; 0 ignored
cargo test --all-features           → 3264 passed; 0 failed; 3 ignored
./scripts/verify.sh all             → exit 0 — fmt, clippy -D warnings, okf,
                                      artifact goldens, tests
```

## Known divergences

| Area | Divergence | Behavior |
|---|---|---|
| JIT tier-1 eligibility | Array/string/bool legacy and non-const strategy arguments are not compiled | `Auto` falls back whole-module to the VM; `Compiled` returns a hard error. The VM covers them |
| `strategy.entry` OCA | No `oca_name` | Entry does not accept `oca_name`; OCA is modeled by the `strategy.exit` bracket |
| Strategy processing | `calc_on_order_fills` and `calc_on_every_tick` are unimplemented | The declaration kwargs are not acted on; processing remains bar-close |
| Margin calls | OHLC-approximate | Liquidation is derived from the bar's OHLC, not a tick-level path |
| Alerts | `alert_profit` and `alert_loss` are validated but not delivered | Values are validated and recorded; firing and delivery are host concerns |
| `log.*` / `runtime.error` formatting | No PYNE varargs formatting | `log.*` takes exactly one string message; `runtime.error` space-joins its arguments. PYNE/Python also supports `str.format` (`{0}`) and printf (`%s`) varargs and coerces non-string messages |
| Market data | No bundled feed or network | `request.security` uses a host `RequestProvider`; the default no-op provider returns `na` |
| Smoke corpus | **19/20** recorded | One failure is a Markdown document in the corpus; the durable corpus is **19/19** |
| Host columns: bool inputs | This engine rejects bools on **all three** columns (`aggressor_side`, `bid`, `ask`) — a uniform, deliberate rule that is stricter than the SoT. The SoT admits a bare `True` as `1` for `aggressor_side` on **both** paths (`raw in (1, 2)` admits Python `True`, since `True == 1` — the per-bar interpret loop and `_host_extra_columns` alike) and for `bid`/`ask` on the interpret path; only `bid`/`ask` on the SoT *compile* path rejects bools (explicit non-bool `isinstance`) | bool → `na` / carry-forward reset on every column, both engines |
| `bars_back` / `timeframe_bars_back` non-finite | SoT raises (`OverflowError` via `int(float('inf'))`) | treated as `na` (ignored) |
| `time()`/`time_close()` series history | SoT `time`/`time_close` history is a ring capped at ~1000 samples (`DEFAULT_PINESERIES_HISTORY`); this engine keeps full-history series | On feeds longer than ~1000 bars, an out-of-range `bars_back` clamps to the oldest *available* sample in each — they can disagree on which bar that is |
| JIT (`--features jit`) | tier-1 does not model `aggressor_side`/`bid`/`ask` loads or the `time()`/`time_close()` builtin | `backend=auto` falls back to the VM; `backend=compiled` hard-errors instead of miscompiling |
| Bare time intrinsics with arguments | PYNE accepts `year(time)` etc. (optional time arg) | this engine implements the bare zero-arg forms only (`year`, `month`, …); `time()`/`time_close()` are new in 0.7.7 and fully supported — the optional-arg forms of the *intrinsics* remain unimplemented (follow-up card) |

## Maintenance

Update this file in the same change that moves a registry count or a known
divergence. Re-run `cargo test --all-features` and refresh the counts. Do not
reintroduce a missing-name section: registry coverage is complete.
