# IMPLEMENTATION-PLAN.md — closing the PYNE parity gap

Status: **proposed / in progress** · 2026-11-30 · Base: `PARITY.md` (audit) + `parity/gaps.json` (machine-checked classification) · HEAD `1d89a60` + working-tree audit fixes.
Owner: `oo-rust`. This document names the work; cards live on the board.

## Objective and definition of done

**Every PYNE 0.7.6 registered builtin is classified** as `implemented` / `stub` / `missing` in `parity/gaps.json` (owner ruling 2026-12-01: there is no `out_of_scope` and no `host_dependent` — every name is in scope; host-backed features get provider/record implementations, not stubs). The classification is *enforced* by `python3 scripts/parity_manifest.py --check` in `./scripts/verify.sh`. Zero unclassified names; zero un-owned `missing` rows without a phase.

**Full behavioral parity is a multi-phase effort, not a single slice.** The release bar (see bottom) decides when the public 0.1.0 may be tagged. A name moving to `implemented` means: resolves in both engines (interpreter and IR/VM), error/`na` semantics match PYNE or are documented, tests exist in both engines, and `PARITY.md` + `parity/` counts are regenerated in the same change.

Non-goals: bit-exact reproduction of PYNE internals (e.g. its Python object model), the LSP, charts/backends, the package registry (see `docs/port/PLAN.md`), and PYNE's proprietary extension-indicator library (the `*_signal`/`*_score` family — in scope per the 2026-12-01 owner ruling; phased like everything else).

## Baseline (as of this audit, 2026-11-30)

| Measure | Value |
|---|---|
| PYNE registered builtins (pynescript 0.7.6, `BuiltinEvaluator._build_builtin_map()`) | 942 |
| Implemented | 880 (as of slices 38a/38b/38c; includes `time`, provided as a bar-seeded series global) |
| Stub | 0 |
| Missing (phased 1–7) | 62 |
| Host-dependent | 0 — provider/record implementations, not stubs (owner ruling 2026-12-01) |
| Out of scope | 0 — owner ruling 2026-12-01: all 942 names are in scope; the 116 formerly-`out_of_scope` and 25 formerly-`host_dependent` names are plain `missing` and phased |
| Check: 880 + 0 + 62 + 0 + 0 = 942 | machine-checked by `parity_manifest.py --check` |
| Test suite | `cargo test` 2909 passed/0 failed; `--all-features` 2980/0/3 ignored (timing gates) |
| Smoke corpus | not runnable here (`/tmp/pyne-libs` absent); last recorded 19/20 |

Verification gates that must stay green on every slice:
`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo test --all-features`, `./scripts/verify.sh all`, `python3 scripts/parity_manifest.py --check`, plus goldens (`lexer_golden.py --check`, `ast_dump.py --check`, `eval_golden.py --check`, `builtin_golden.py --check`).

### Accounting note

`PARITY.md` originally counted 287 "supported" including 4 stubs. The manifest splits stubs out (`implemented` vs `stub`) and also counts `time` (engine provides it as a bar-seeded series global, not a registered builtin — +1). After slice 29a the counts are the ones in the table above; `parity/gaps.json` is the single source of truth and `parity_manifest.py --check` keeps the three artifacts (registry snapshot, `engine_supported.txt`, `gaps.json`) consistent.

## Priority method

1. **Corpus frequency** — token scan of `pynescript/tests/data/**/*.pine` (25,533 files, 2026-11-30; `parity/corpus-counts.tsv`). Counts are *file hits*, a robustness signal, not usage truth. Dotted names (`ta.rsi`, `map.new`) are reliable; bare-name counts are inflated by type annotations (`string` as a type keyword) and identifiers (`offset=` kwarg) and are treated as upper bounds only.
2. **Pine v6 reference frequency** — used as a tiebreaker among same-tier names (e.g. `ta.vwap` before `ta.klinger`).
3. **Dependency order** — object models before their members (`chart.point` before `line.set_first_point`), engine state before accessors (`strategy` closed-trade state before `closedtrades.*`), enums before `input.enum`.

Priority buckets (from corpus file-hits): **P0** ≥ 1000, **P1** 100–999, **P2** 1–99, **P3** 0. Bare-name P0s (`string` 2957, `offset` 1763) are annotated P0-with-caveat in `gaps.json` and sequenced in Phase 1/2 explicitly.

Highest-frequency *missing* names (corpus file-hits, dotted first):
`map.new` 1024 · `map.put` 810 · `runtime.error` 783 · `box.new` 555 · `matrix.new` 362 · `map.get` 342 · `array.new_line` 269 · `box.delete` 258 · `ta.vwap` 258 · `alert.freq_once_per_bar_close` 257 · `color.from_gradient` 238 · `ta.cum` 238 · `ta.hma` 191 · `array.new_label` 185 · `array.sort` 182 · `ta.cci` 168 · `input.session` 207 · `str.format_time` 156 · `str.join`/`math.round_to_mintick` …, `ta.percentrank` 70 · `ta.roc` 104 · `ta.correlation` 85 · `ta.obv` 76.

## Phases

Each phase lists scope / names / dependencies / acceptance / slice estimate. All counts from `parity/gaps.json`.

### Phase 0 — manifest + gate (DONE, this slice)
`scripts/parity_manifest.py`, `parity/{pyne-builtins-0.7.6.txt, engine_supported.txt, overrides.tsv, corpus-counts.tsv, gaps.json}`, wired into `verify.sh`. Counts above. Gate: `--check` exit 0.

### Phase 1 — core builtin tail (complete: 0 missing after slice 29c)
Scope: `math` (3: `isfinite`, `round_to_mintick`, `tan`), `str` (6: `format_time`, `join`, `match`, `pos`, `repeat`, `trim`), `color` (5: `r`, `g`, `b`, `t`, `from_gradient`), `input` (5: `enum`, `price`, `session`, `symbol`, `text_area`), `plot` (3: `linestyle_dashed/dotted/solid`), `runtime` (1: `runtime.error`), `str` already counted, bare v6 names (16: `time_close`, `time_tradingday`, `timenow`, `year`, `month`, `weekofyear`, `dayofyear`, `dayofmonth`, `dayofweek`, `hour`, `minute`, `second`, `last_bar_index`, `last_bar_time`, `iff`, `string`).
Dependencies: none. `input.enum` blocked on enum support — defer to Phase 7 unless enums land earlier.
Acceptance: both-engine tests, golden TSV rows, `verify.sh` green, manifest counts move.
Slices: 29a (delivered), 29b (delivered: the 14 bare time intrinsics), **29c (delivered 2026-11-30: `input.session/symbol/text_area/price/enum`, `plot.linestyle_dashed/dotted/solid`, bare `iff` + `string`)** — phase complete. 29g folded in.

**Delivered in 29b** (14 names): `timenow`, `time_close`, `time_tradingday`, `year`, `month`, `weekofyear`, `dayofyear`, `dayofmonth`, `dayofweek`, `hour`, `minute`, `second`, `last_bar_index`, `last_bar_time` — all full-history `Int` series seeded per bar in both engines (IR via appended `GLOBAL_SEEDS`), epoch seconds, UTC calendar (`dayofweek` Pine 1=Sun…7=Sat), `time_close` = next bar open (last bar + 86400 s), `timenow` = host wall clock (run-constant). Headless `Int(0)` placeholders. Divergences documented (seconds not ms; no `year(time[, tz])` call form yet).

**Delivered in 29a** (17 names): `math.tan`, `math.isfinite`, `math.round_to_mintick`, `str.trim`, `str.repeat`, `str.pos`, `str.join`, `str.format_time`, `str.match` (literal-pattern support; regex metacharacters → spanned error, documented divergence), `color.r/g/b/t`, `color.from_gradient`, `runtime.error`, plus first `ta.*` (`ta.cum`, `ta.roc`).

### Phase 2 — `ta.*` (123 missing after slice 29i delivered `dema`/`tema`/`hma`/`cci`/`willr`)
Wave 2a (standard v6, corpus-backed): `vwap`, `hma`, `cci`, `mfi`, `obv`, `ad`/`accdist`, `dema`, `tema`, `kama` (`ta.cum` and `ta.roc` landed in 29a).
Wave 2b (statistics): `percentrank`, `variance`, `kurtosis`, `skewness`, `correlation`, `r_squared`, `percentile_linear_interpolation`, `percentile_nearest_rank`, `cum` variants, `cog`.
Wave 2c (oscillators/trend): **complete** — `ta.adx`, `ta.ao`, `ta.aroon`, `ta.uo`, `ta.vpt`, `ta.cmf`, `ta.dpo`, `ta.kst`, `ta.sum`/`range`/`max`/`min` (32a); bare legacy `donchian`/`ichimoku`/`cmf`/`garman_klass`/`parkinson`/`atr_normalized`/`sma_weighted`/`beta`/`r_squared`/`kurtosis`/`skewness`/`expected_value` (32b); `ta.apo`, `ta.bb_pct`, `ta.donchian`, `ta.emv`, `ta.ichimoku`, `ta.stochrsi`, `ta.klinger`, `ta.garman_klass`, `ta.parkinson`, `ta.atr_normalized`, `ta.sma_weighted`, `ta.beta`, `ta.r_squared`, `ta.kurtosis`, `ta.skewness` (33a); bare legacy `stoch_smooth`/`rsi_divergence`/`momentum_divergence`/`fractal`/`zigzag`/`engulfing`/`hammer`/`inside_bar_pattern`/`double_top_bottom`/`gap_detector`/`cumulative_delta`/`atr_stop` (33c). Remaining oscillator-family gaps are PYNE extensions (`ta.macd_signal`, …), not committed scope.
Wave 2d (patterns/pivots/misc standard): `pivot_point_levels`, `pivotlow/high` ✔, `inside_bar_pattern`, `double_top_bottom`, `engulfing`, `gap_detector`, `zigzag`, `supertrend` ✔, `vwma` ✔, `alma` ✔.
Wave 2e — **PYNE extension library, deprioritized** (`*_signal`, `*_score`, `smart_money_flow`, `fear_greed_index`, `gamma_levels`, `market_*`, `volatility_*`, `trend_*`, …, ≈60 names): not part of the Pine v6 reference; implement only if the product explicitly wants PYNE superset parity. Until then they stay `missing` with notes.
Per-slice acceptance: names resolve error-free in both engines; na/edge semantics pinned by tests derived from `builtins.tsv` conventions; IR via shared `CallDyn`; `ta.*` windowed functions must carry `TaState` and pass the 195-case IR parity battery; fuzz arm coverage where cheap. Estimated 8–10 slices.

### Phase 3 — `strategy.*` (59 missing)
Wave 3a (state prerequisites — not builtin-countable but blocking): expose closed-trade records (`id`, entry/exit id/price/time/bar_index/comment, commission, profit, size) and opentrades snapshots from `StrategyState`; add `max_drawdown`/`max_runup` tracking; commission application per declaration (`cash_per_order`/`cash_per_contract`/percent) — currently recorded-not-applied.
Wave 3b: trade-detail accessors (~35 of the 59): `closedtrades.entry_*/exit_*`, `opentrades.*`, `first_index`, `eventrades`.
Wave 3c: aggregates: `avg_trade`, `avg_trade_percent`, `avg_winning/losing_trade[_percent]`, `grossprofit(_percent)`, `grossloss(_percent)`, `netprofit_percent`, `openprofit_percent`, `max_drawdown(_percent)`, `max_runup(_percent)`, `leverage`, `margin_liquidation_price`, `max_contracts_held_*`.
Wave 3d: order engine: `order`, `cancel`, `cancel_all` (real OCA semantics), `qty_percent` in `entry`, `limit`/`stop` entries, `trail_*` in `exit`.
Wave 3e: risk: `strategy.risk.*` (6), `default_entry_qty`, `convert_to_account/symbol`, `position_entry_name`.
Depends on: 3a before everything. Acceptance: strategy golden scenarios (multi-bar synthetic bars) asserting ledger equality interpreter↔IR; `cargo test --features jit` unaffected (tier-1 stays entry/close-only). ≈6–8 slices.

### Phase 4 — collections (121 missing)
Wave 4a: `array` remainder (36): `sort`, `sort_indices`, `slice`, `range`, `indexof`, `lastindexof`, `binary_search*`, `every`, `some`, `concat`, `reverse`, `abs`, `fill`, `first`, `last`, `percentile_*`, `percentrank`, `standardize`, `variance`, object arrays (`new_line/label/box/...`, needs Phase 5 objects) — unblocks corpus-heavy `array.new_line` (269).
Wave 4b: `map` (11): new `Value::Map` (`Rc<RefCell<…>>`, insertion-ordered); `map.new`, `map.get/put/put_all/remove/size/keys/values/contains/clear/copy`.
Wave 4c: `matrix` (74): new `Value::Matrix`; storage (rows×cols f64 grid), `new/get/set/rows/columns/copy/add_row/col/remove_*/submatrix/reshape/transpose/sort*`, arithmetic (`add/sub/mult/pow`), statistics (`avg/sum/min/max/mode per row/col/all`), predicates (`is_*`), `eigen*`(num-traits-free Jacobi — needs care), `det`, `inv`, `pinv`, `rank`, `kron`, `fill*`, `swap_*`, `concat`, `reverse`. This is the largest single wave; split into 3–4 slices.
Dependencies: none for array/map; matrix needs a numeric kernel decision (hand-rolled vs minimal dep — Cargo.toml is owned, so hand-rolled).

### Phase 5 — drawing objects (66 missing) and `chart.point` (5)
Wave 5a: `chart.point` model (+ `chart.point.new/now/from_index/from_time/copy`), then `line.set_first_point/second_point`, `label.set_point`, `array.new_chart.point`.
Wave 5b: `box` (31): `box.new/delete/get_*/set_*`, `array.new_box`, `box.copy`.
Wave 5c: `polyline` (14) + `linefill` (6) + `line.fill`.
Wave 5d: small gaps: `line.all/copy`, `label.all/copy`, `table.all/merge_cells`, `chart.point` consumption, `linefill.get_line1/2`.
Acceptance: record-model parity with line/label/table discipline (records in `EvalOutput`, no rendering), unknown-handle hard errors. ≈5–7 slices.

### Phase 6 — host-dependent & host-adjacent (34 + 9 `ticker`)
- `ticker.*` (9): **pure string builders** (`ticker.new/modify/heikinashi/renko/kagi/linebreak/pointfigure/standard/inherit`) — implementable now; not actually host-dependent. Pulled first.
- `runtime.error` — done in 29a.
- `log.*` (3) and `alert` (+ `alert.freq_*`, 4): decide with owner — either (a) record into `EvalOutput` like `alertcondition` (implementable now, ~1 slice), or (b) leave `host_dependent`. **Recommendation: (a)** — record-only is consistent with the plotting model; `alert()` frequency gating stays a host concern and is documented.
- `request.*`: **delivered in slice 29h.** `RequestProvider` trait on `EvalOptions::request_provider` (default `NoopRequestProvider` → `na`); `request.security` implements HTF barmerge alignment (`gaps_on/off`, `lookahead_on/off`, same-TF passthrough, same-symbol chart resampling, foreign symbols via provider bars, bucket alignment); `request.security_lower_tf` returns per-bar arrays; fundamentals map to `FundamentalKind` scalars; `request.seed` reseeds the run PRNG; `request.footprint` stays `host_dependent` (no footprint object model). Divergences: no HTF expression re-evaluation (field strings + same-symbol passthrough only), seconds not milliseconds, `lookahead_on` requires a field string.
- `footprint.*`, `volume_row.*` (17): require a footprint/bid-ask feed; without it, nothing honest to compute. Stay `host_dependent`.

### Phase 7 — IR/JIT, language residue, release
- IR/VM parity for all newly-lowered constructs (already required per-slice).
- `enum` declarations; `export type` in IR; `for...in` destructuring; `array<T>` element checking; monomorphized `f<T>(…)`.
- JIT tier-1 extension (opt-in per-op promotion only after IR parity proves out; still `jit`-default-off).
- Docs/GLOSSARY sync; release notes (owned by docs seat).

## Risks and decisions

1. **`request.*` has no honest local implementation.** Decision needed: provider trait + a default "empty provider" (na series) that at least *records* the request, vs. keeping the stub. Until decided, Phase 6 request items stay `host_dependent` and out of 0.1.0's supported set.
2. **PYNE extension library** (`*_signal`, `*_score`, ≈60 `ta.*` names): superset of Pine v6; not reference behavior. Decide explicitly whether we chase it; default: no.
3. **Bare-alias layer** (~130 out_of_scope at the time of writing; 61 after slices 31c–33c — all 100 alias rows in `parity/bare-aliases.tsv` resolve): Pine v6 proper does not require them, but as of the 2026-12-01 ruling nothing is out of scope; unresolved bare names are simply missing and in scope.
4. **`math.random` already diverges deterministically** (seeded PRNG) — deliberate; do not "fix".
5. **`matrix`** needs a numeric kernel; no new dependencies without owner's Cargo.toml decision; plan is a small hand-rolled module (jacobi eigenvalue for `eigen*`, Gaussian elimination for `inv`/`det`/`rank`), each with tests. Risk: numerical edge cases; mitigate with property tests vs known-answer matrices.
6. **Smoke corpus absent** in this environment; all slice gates are unit/integration/golden based until the corpus is re-materialized (needs owner decision on fetching; see follow-up F11).
7. **Counting honesty**: `parity/gaps.json` counts PYNE-registered names only; engine extras (e.g. `ta.stdev.p`) are documented in PARITY.md, never counted toward 942.

## Slice template (every slice)

1. Implement in both engines (interpreter + `CallDyn` shared path; IR-native only where a fused op pays off).
2. Unit + integration tests; both engines; error/na edge cases; span checks.
3. Golden TSV rows where the harness covers the builtin (`scripts/builtin_golden.py --write`, then `--check`).
4. `python3 scripts/parity_manifest.py --write` — statuses flip; PARITY.md counts updated in the same change.
5. `./scripts/verify.sh all` green + `cargo test --all-features` green.
6. No new dependencies; no edits to owned files (`Cargo.toml`, `docs/`, `README.md`, `CHANGELOG.md`, `.github/`, `scripts/check-license-headers.sh`).
7. Card to Ready for Review with proof; `okf/log.md` entry.

## First 10 slices (priority-ordered)

| # | Slice | Contents | Gate |
|---|---|---|---|
| 1 | **29a (delivered 2026-11-30)** | math.tan/isfinite/round_to_mintick; str.trim/repeat/pos/join/format_time/match*; color.r/g/b/t/from_gradient; runtime.error; ta.cum, ta.roc (*literal-only match) | both engines green; goldens 204→244 rows; 301/942 implemented |
| 2 | **29b (delivered 2026-11-30)** | bare time intrinsics: `timenow`, `time_close`, `time_tradingday`, `year`, `month`, `weekofyear`, `dayofyear`, `dayofmonth`, `dayofweek`, `hour`, `minute`, `second`, `last_bar_index`, `last_bar_time` | both engines; bar-time semantics tests; 315/942 implemented |
| 3 | **29c (delivered 2026-11-30, worktree `7c97e3d`)** | `input.session`, `input.symbol`, `input.text_area`, `input.price`, `input.enum`; `plot.linestyle_dashed/dotted/solid`; bare `iff`, bare `string` | both engines; tests green |
| 4 | 29d | `ta.vwap` (anchored), `ta.cum` follow-ups, `ta.obv`, `ta.accdist`/`ad` | both engines; IR battery |
| 5 | **29i (delivered 2026-11-30, worktree `f90072b`)** | `ta.hma`, `ta.dema`, `ta.tema`, `ta.cci`, `ta.willr` | both engines |
| 6 | 29f | `ta.cci`, `ta.mfi`, `ta.roc` follow-ups: `ta.percentrank`, `ta.variance`, `ta.correlation` | both engines; corpus ranking |
| 7 | 29g | ~~bare `iff`, `string`~~ (delivered in 29c), `offset` | golden rows; docs |
| 7a | **29h (delivered 2026-11-30)** | `request.*` provider contract + full namespace (`security` with HTF barmerge (`gaps`/`lookahead`), `security_lower_tf`, `dividends`/`earnings`/`splits`/`financial`/`quandl`/`economic`/`currency_rate`, `seed`; `footprint` stays host_dependent) | both engines; mock provider; 10/11 implemented |
| 8 | 30a (delivered 2026-11-30, worktree `50c2822`) | `strategy.order`, `strategy.cancel`, `strategy.cancel_all` implemented (market orders; OCA grouping); Wave 3a plumbing still open | both engines; strategy tests green |
| 9 | **31a (delivered 2026-11-30, worktree `a11ad50`)** | 67 bare v3/v4 aliases (`sma`→`ta.sma` … `security`→`request.security`) | both engines; `tests/eval_bare_aliases_31a.rs` |
| 10 | **31b (delivered 2026-11-30, worktree `6956a87`)** | bare legacy indicators `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev` — **interpreter-only** (IR has no `legacy.*` lowering; IR: unknown-function error) | both engines covered by design except IR (documented); `tests/eval_legacy_31b.rs` |
| 11 | **31c (delivered 2026-12-01, cherry-picked `be929ce`)** | 25 `ta.*` alias targets (`ta.accdist` … `ta.wvad` incl. `ta.cmo`/`ta.dev`, bit-compatible ports of the 31b legacy implementations) + 5 `ticker.*` constructors; all 100 `parity/bare-aliases.tsv` rows now resolve | both engines; `tests/eval_alias_targets_31c.rs` |
| 12 | **31d (delivered 2026-12-01, cherry-picked `5c16f6a` + `2b8e219`)** | bare legacy indicators `dpo`, `emv`, `stochrsi`, `uo`, `kst`, `klinger`; Klinger uses the canonical DM/CM ratio — **interpreter-only** (IR: unknown-function error) | IR pending; `tests/eval_legacy_31d.rs` |
| 13 | **32a (delivered 2026-12-01, cherry-picked `9b9e91f`)** | `ta.sum`, `ta.range`, `ta.max`, `ta.min`, `ta.adx`, `ta.ao`, `ta.aroon`, `ta.uo`, `ta.vpt`, `ta.cmf`, `ta.dpo`, `ta.kst` — closes the standard `ta.*` wave-2c gap | both engines; `tests/eval_ta_32a.rs` |
| 14 | **32b (delivered 2026-12-01, cherry-picked `1fb981a`)** | 12 more bare legacy indicators: `donchian`, `ichimoku`, `cmf`, `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`, `skewness`, `expected_value` — **interpreter-only** (IR: unknown-function error) | IR pending; `tests/eval_legacy_32b.rs` |
| 15 | **32c (delivered 2026-12-01, cherry-picked `199b1dd`)** | `strategy.*` trade details + performance reads + risk gates: all `closedtrades.*`/`opentrades.*` accessors (+ `first_index`), `grossprofit(_percent)`, `grossloss(_percent)`, `netprofit_percent`, `openprofit_percent`, `avg_trade(_percent)`, `avg_winning/losing_trade(_percent)`, `eventrades`, `max_drawdown(_percent)`, `max_runup(_percent)`, `max_contracts_held_*`, `leverage`, `margin_liquidation_price`, `position_entry_name`, `risk.allow_entry_in`/`max_position_size`/`max_drawdown`/`max_intraday_loss`/`max_intraday_filled_orders`/`max_cons_loss_days` | both engines; `tests/eval_strategy_32c.rs` |
| 16 | **33a (delivered 2026-12-01, cherry-picked `6b7ad56`)** | `ta.apo`, `ta.bb_pct`, `ta.donchian`, `ta.emv`, `ta.ichimoku`, `ta.stochrsi`, `ta.klinger`, `ta.garman_klass`, `ta.parkinson`, `ta.atr_normalized`, `ta.sma_weighted`, `ta.beta`, `ta.r_squared`, `ta.kurtosis`, `ta.skewness` | both engines; `tests/eval_ta_33a.rs` |
| 17 | **33b (delivered 2026-12-01, cherry-picked `eacf77c`)** | `array.sort`/`sort_indices`/`indexof`/`lastindexof`/`includes`/`slice`/`fill`/`concat`/`first`/`last`/`reverse`/`percentrank`/`percentile_linear_interpolation`/`binary_search`/`binary_search_leftmost`/`range`/`variance` | both engines; `tests/eval_array_33b.rs` |
| 18 | **33c (delivered 2026-12-01, cherry-picked `95abe12`)** | 12 more bare legacy indicators (`stoch_smooth`, `rsi_divergence`, `momentum_divergence`, `fractal`, `zigzag`, `engulfing`, `hammer`, `inside_bar_pattern`, `double_top_bottom`, `gap_detector`, `cumulative_delta`, `atr_stop`); the 3 survey candidates now implemented — **interpreter-only** | IR pending; `tests/eval_legacy_33c.rs` |
| 19 | **34a (delivered 2026-12-01, cherry-picked `5c82a4c`)** | `matrix.*` core: value type + 20 builtins (`new`, `row`, `col`, `get`, `set`, `rows`, `columns`, `elements_count`, `copy`, `fill`, `sum`, `avg`, `min`, `max`, `diff`, `mult`, `transpose`, `is_square`, `is_zero`, `is_identity`); both engines + IR | both engines; `tests/eval_matrix_34a.rs` |
| 20 | **34b (delivered 2026-12-01, cherry-picked `d4310c6`)** | remaining v6 `ta.*` names: `ad`, `zigzag`, `fractal`, `engulfing`, `hammer`, `stoch_smooth`, `atr_stop`, `double_top_bottom`, `inside_bar_pattern`, `gap_detector`, `cumulative_delta`, `expected_value`, `macd_signal`, `volume_momentum`, `volume_thrust` — v6-documented `ta.*` surface complete (110/165) | both engines; `tests/eval_ta_34b.rs` |
| 21 | **34c (delivered 2026-12-01, cherry-picked `abf04bc`)** | numeric `array.*` tail (`abs`, `every`, `some`, `standardize`, `percentile_nearest_rank`, `binary_search_rightmost`) and `strategy.*` tail (`convert_to_account`, `convert_to_symbol`, `default_entry_qty`, `opentrades.capital_held`) — `strategy.*` now 94/94 | both engines; `tests/eval_array_34c.rs`, `tests/eval_strategy_34c.rs` |
| 22 | **35a (delivered 2026-12-01, cherry-picked `b91c656`)** | `matrix.*` remainder: `add_row`, `add_col`, `remove_row`, `remove_col`, `swap_rows`, `swap_columns`, `reshape`, `concat`, `submatrix`, `reverse`, `sort`, `median`, `mode`, `trace`, `det`, `inv`, `pinv`, `rank`, `kron`, `pow` — matrix now 40/74 | both engines + IR; `tests/eval_matrix_35a.rs` |
| 23 | **35b (delivered 2026-12-01, cherry-picked `be4356a`)** | `map.*` value type + full namespace (11: `new`, `put`, `get`, `remove`, `clear`, `copy`, `contains`, `keys`, `values`, `size`, `put_all`) | both engines + IR; `tests/eval_map_35b.rs` |
| 24 | **35c (delivered 2026-12-01, cherry-picked `3118d29`)** | `box.*` drawing-handle value type + 15 builtins (`new`, `get_top/right/bottom/left`, `set_top/right/bottom/left/bgcolor/border_color/border_width/extend`, `copy`, `delete`); text/positional members stay missing | both engines + IR; `tests/eval_box_35c.rs` |
| 25 | **36a (delivered 2026-12-01, cherry-picked `bd2ddc3`)** | matrix reductions/predicates: `sum_all`, `avg_all`, `min_all`, `max_all`, `sum_row`, `sum_col`, `variance`, `stdev`; predicates `is_antidiagonal`, `is_antisymmetric`, `is_binary`, `is_diagonal`, `is_stochastic`, `is_symmetric`, `is_triangular` — matrix now 55/74 | both engines; `tests/eval_matrix_36a.rs` |
| 26 | **36b (delivered 2026-12-01, cherry-picked `14c8d33`)** | `polyline.*` (14: `new`/`delete`/`copy`/`all`/`get_points`/`set_points`/`set_closed`/`set_curved`/`set_fill_color`/`set_force_overlay`/`set_line_color`/`set_line_style`/`set_line_width`/`set_xloc`) and `linefill.*` (6: `new`/`delete`/`set_color`/`get_line1`/`get_line2`/`all`) | both engines + IR; `tests/eval_polyline_36c.rs`, `tests/eval_linefill_36c.rs` |
| 27 | **36c (delivered 2026-12-01, cherry-picked `c21699c`)** | `chart.point.*` (`new`/`now`/`from_index`/`from_time`/`copy`) and the remaining 16 `box.*` members — `box.*` complete (31/31) | both engines + IR; `tests/eval_chartpoint_36b.rs`, `tests/eval_box_35c.rs` |
| 28 | **37a (delivered 2026-12-01, cherry-picked `8ece1a5`)** | 20 PYNE-extension `ta.*` names (`ta.acceleration_factor` … `ta.volatility_regime`) — PYNE-heuristic parity, both engines | both engines; `tests/eval_ta_37a.rs` |
| 29 | **37b (delivered 2026-12-01, cherry-picked `6baf865`)** | 20 bare extension names as bare legacy heuristics (`alert`, `box`, `adx`, `fixnan`, `tickerid`, `macd_signal`, `trend_strength`, `risk_reward_ratio`, `liquidity_score`, `volume_momentum`, `momentum_filter`, `kelly_criterion`, `position_sizing`, `order_flow_imbalance`, `profit_lock_level`, `probability_of_movement`, `mean_reversion_score`, `fear_greed_index`, `gamma_levels`, `acceleration_factor`) | both engines; `tests/eval_legacy_37b.rs` |
| 30 | **37c (delivered 2026-12-01, cherry-picked `4b96dcd`)** | host provider surface (25): `alert()` records per-bar `AlertEventRecord`s (zero-arg = PYNE-parity soft no-op), `log.*` records, `footprint.*` (9) + `volume_row.*` (8) via `FootprintProvider` seam (default `DerivedFootprintProvider`, deterministic from OHLCV+volume), `request.footprint` implemented on top of it; host deliverables on `EvalOutput` (`alert_events`, `logs`); no I/O | both engines; `tests/eval_host_37c.rs` |
| 31 | **38a (delivered 2026-12-01, cherry-picked `d293501`)** | 18 PYNE-extension `ta.*` names (`breakeven_level` … `pullback_bounce_level`), PYNE-heuristic parity | both engines; `tests/eval_ta_38a.rs` |
| 32 | **38b (delivered 2026-12-01, cherry-picked `69fee595`)** | 22 bare extension names as PYNE-parity bare legacy heuristics (`bid_ask_imbalance` … `volatility_regime`) | both engines; `tests/eval_legacy_38b.rs` |
| 33 | **38c (delivered 2026-12-01, cherry-picked `744bb53`)** | drawing surface completed: 13 `array.new_*` object constructors (`new_box`/`new_line`/… + `newbox`-style aliases), `line.*` (all/copy/fill/set_first_point/set_second_point), `label.*` (all/copy/set_point), `table.*` (all/merge_cells) | both engines; `tests/eval_drawing_38c.rs` |
| 9 | 30b | strategy Wave 3b: `closedtrades.*`/`opentrades.*` accessors (~18 names) | both engines |
| 10 | 30c | strategy Wave 3c: aggregates (`avg_trade*`, `grossprofit*`, `grossloss*`, `netprofit_percent`, `max_drawdown*`, `max_runup*`, `leverage`) | both engines |

## Release bar (0.1.0)

Not met yet. Required: (1) Phases 1, 2, 4 complete, 3 complete or explicitly descoped with owner sign-off; (2) zero unclassified names in `parity/gaps.json` (enforced by gate); (3) smoke corpus re-run green on ≥ 2 machines or in CI; (4) PARITY.md regenerated counts ≥ agreed bar with no `stub` outside an explicit, documented stub list; (5) `verify.sh all` + `--all-features` green on a clean clone; (6) docs (other seat) published with the same support matrix; (7) no public claim of "Pine v6 compatible" — "partial, see PARITY.md".

## Changelog

- 2026-12-01: 38a (`d293501`) delivered 18 PYNE-extension `ta.*` names; 38b (`69fee595`) delivered 22 bare extension names as PYNE-parity bare legacy heuristics; 38c (`744bb53`) completed the drawing surface (13 `array.new_*` object constructors, `line.*`/`label.*`/`table.*`; `line`/`label`/`table`/`array` all complete). Manifest: **880 implemented / 0 stubs / 62 missing / 0 host_dependent / 0 out_of_scope** (+63 from `missing`). Tests: 2909 default / 2980 `--all-features` (3 ignored timing gates).
- 2026-12-01: 37a (`8ece1a5`) delivered 20 PYNE-extension `ta.*` names; 37b (`6baf865`) delivered 20 bare extension names as PYNE-parity legacy heuristics; 37c (`4b96dcd`) delivered the host provider surface (`alert`/`log.*`/`footprint.*`/`volume_row.*` + `request.footprint`; PYNE-parity zero-arg `alert()` soft no-op). Manifest: **817 implemented / 0 stubs / 125 missing / 0 host_dependent / 0 out_of_scope** (+64 from `missing`; the `alert` registry name is implemented once and counted once — 20+20+24 new). Tests: 2828 default / 2899 `--all-features` (3 ignored timing gates).
- 2026-12-01: policy reset (owner ruling) — **no name is out of scope or host_dependent**; all 942 registered names are in scope; formerly out-of-scope/host-dependent names (incl. the 55 extension `ta.*` names and `footprint.*`/`volume_row.*`/`log.*`/`alert*`/`request.footprint`) are plain `missing`, to be built with provider/record interfaces where host-backed. 36a (`bd2ddc3`) delivered matrix reductions/predicates (55/74); 36b (`14c8d33`) delivered `polyline.*` + `linefill.*`; 36c (`c21699c`) delivered `chart.point.*` + the remaining `box.*` (box 31/31); the 36c cherry-pick conflicted with 36b and was resolved keeping both value types (`Value::Map`/`Value::Box`/`Value::Polyline`/`Value::Linefill`/`Value::ChartPoint` all coexist). Manifest: **753 implemented / 0 stubs / 189 missing / 0 host_dependent / 0 out_of_scope** (942 = 753+189). Tests: 2760 default / 2831 `--all-features` (3 ignored timing gates).
- 2026-12-01: 35a (`b91c656`) delivered the matrix remainder (40/74); 35b (`be4356a`) delivered `map.*` complete (11/11); 35c (`3118d29`) delivered the `box.*` drawing type (15/31); plus manifest reclassification: the 55 PYNE-extension `ta.*` names (none in the v6-surface fixture) moved `missing` → `out_of_scope` (note: `PYNE extension-library name; absent from Pine v6 surface fixture 2502/3664 and the v6 manual scan`). Manifest: **697 implemented / 0 stubs / 104 missing / 25 host_dependent / 116 out_of_scope** (+46 from `missing`: 20 matrix + 11 map + 15 box; 55 `ta.*` missing→out_of_scope). Tests: 2668 default / 2739 `--all-features` (3 ignored timing gates).
- 2026-12-01: 34a (`5c82a4c`) delivered the `matrix.*` core (value type + 20 builtins, both engines + IR); 34b (`d4310c6`) delivered the remaining v6 `ta.*` names (v6 surface now complete, 110/165); 34c (`abf04bc`) delivered the numeric `array.*` tail (55/68) and completed `strategy.*` (94/94; `convert_to_account`/`convert_to_symbol` as PYNE-mock identities). Rescue: two diverge-divergence tests from the 33c worktree preserved via local branch `rescue/legacy-33c-uncommitted-tests` (`cf63be2`) — not pushed separately. Manifest: **651 implemented / 0 stubs / 205 missing / 25 host_dependent / 61 out_of_scope** (+20 `matrix.*`, +15 `ta.*`, +6 `array.*`, +4 `strategy.*`, all from `missing`). Tests: 2576 default / 2647 `--all-features` (3 ignored timing gates).
- 2026-12-01: 33a (`6b7ad56`) delivered the remaining `ta.*` security/statistical names (`apo`/`bb_pct`/`donchian`/`emv`/`ichimoku`/`stochrsi`/`klinger`/`garman_klass`/`parkinson`/`atr_normalized`/`sma_weighted`/`beta`/`r_squared`/`kurtosis`/`skewness`); 33b (`eacf77c`) delivered the `array.*` sort/search/statistic surface (17 names); 33c (`95abe12`) delivered the last 12 bare legacy indicators (`stoch_smooth`, `rsi_divergence`, `momentum_divergence`, `fractal`, `zigzag`, `engulfing`, `hammer`, `inside_bar_pattern`, `double_top_bottom`, `gap_detector`, `cumulative_delta`, `atr_stop`; interpreter-only). Manifest: **606 implemented / 0 stubs / 250 missing / 25 host_dependent / 61 out_of_scope** (+15 `ta.*` + 17 `array.*` from `missing`; +12 legacy from `out_of_scope`). Tests: 2464 default / 2535 `--all-features` (3 ignored timing gates).
- 2026-12-01: 32a (`9b9e91f`) delivered the last standard `ta.*` indicators (`sum`, `range`, `max`, `min`, `adx`, `ao`, `aroon`, `uo`, `vpt`, `cmf`, `dpo`, `kst`); 32b (`1fb981a`) delivered 12 more bare legacy indicators (`donchian`, `ichimoku`, `cmf` — PYNE-style CMF, partial-window, no warm-up na — `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`, `skewness`, `expected_value`; interpreter-only; the bare call resolves to the legacy implementation, `ta.cmf` is the namespaced form); 32c (`199b1dd`) delivered `strategy.*` trade details, percent-of-capital aggregates and the six `risk.*` gates. Manifest: **562 implemented / 0 stubs / 282 missing / 25 host_dependent / 73 out_of_scope** (+12 `ta.*` +55 `strategy.*` from `missing`; +12 legacy from `out_of_scope`). Tests: 2347 default / 2418 `--all-features` (3 ignored timing gates).
- 2026-12-01: 31c delivered (`be929ce`, cherry-pick) — 25 `ta.*` alias targets (`ta.cmo`/`ta.dev` port the 31b legacy semantics bit-for-bit; bare `cmo`/`dev` route to them via `bare_alias`) and the 5 `ticker.*` constructors (`ticker.heikinashi`/`kagi`/`linebreak`/`pointfigure`/`renko`); 31d (`5c16f6a` + Klinger DM/CM fix `2b8e219`) delivered 6 more bare legacy indicators (`dpo`/`emv`/`stochrsi`/`uo`/`kst`/`klinger`, interpreter-only). `parity/undefined-bare-names.md` (`01c7118`) classifies the 47 undefined bare names (3 implement / 2 host_dependent / 42 drop; the 3 implement-candidates stay `out_of_scope` until built). Manifest: **483 implemented / 0 stubs / 349 missing / 25 host_dependent / 85 out_of_scope** (+25 `ta.*` +5 `ticker.*` from `missing`; +31 bare aliases +6 legacy from `out_of_scope`). Tests: 2198 default / 2269 `--all-features` (3 ignored timing gates).
- 2026-11-30: Phase 1 complete (29c delivered via cherry-pick `7c97e3d` — `input.session/symbol/text_area/price/enum`, `plot.linestyle_*`, bare `iff`/`string`); 29i (`ta.dema/tema/hma/cci/willr`, `f90072b`); 30a (`strategy.order/cancel/cancel_all`, `50c2822`); 31a (`a11ad50`) delivered 67 bare v3/v4 aliases; 31b (`6956a87`) delivered bare legacy `ao`/`apo`/`aroon`/`bb_pct`/`cmo`/`dev` (interpreter-only; IR lowering pending). Manifest: **416 implemented / 0 stubs / 379 missing / 25 host_dependent / 122 out_of_scope**.
- 2026-11-30: initial plan; Phase 0 delivered (manifest + gate, `verify.sh` integration). Slice 29h delivered (request.* provider contract; 10 of 11 names; `request.security` barmerge alignment; 325/942 implemented, 3 stubs, 25 host_dependent). Slice 29b delivered (14 bare time intrinsics). Slice 29a delivered (17 names): math.tan/isfinite/round_to_mintick, str.trim/repeat/pos/join/format_time/match*, color.r/g/b/t/from_gradient, runtime.error, ta.cum, ta.roc. Accounting note: `time` counted as implemented; stubs split out of "implemented". `str.match` is literal-only (regex metacharacters are a spanned error) — no regex crate is vendored. `str.format_time` uses a single-pass tokenizer (PYNE's sequential `str.replace` corrupts text when a replacement contains a later trigger letter, e.g. "April" + token `a`); documented divergence.
