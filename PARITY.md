# PYNE parity — what pyne-rust implements today

**Status (2026-11-30):** partial. pyne-rust `0.1.0` is a working Pine Script v6 front
end + interpreter + IR/VM + optional experimental JIT, with a large, enumerated gap to
the PYNE source of truth (`pynescript` 0.7.6). It is **not** feature-complete and is
not drop-in compatible with PYNE for real scripts. This file is the honest map of what
is done, what is partial, and what is missing. It is maintained as an audit artifact;
update it when slices land.

- SoT: the PYNE Python package (`pynescript` 0.7.6, `BuiltinEvaluator._build_builtin_map()` — 942 registered builtins) and its ANTLR grammar. Where this engine and PYNE disagree, that is a bug or a *documented deliberate divergence* (see "Deliberate divergences").
- Implementation roadmap: `IMPLEMENTATION-PLAN.md`. Machine-checked classification of all 942 registered builtins: `parity/gaps.json` (gate: `scripts/parity_manifest.py --check`, wired into `verify.sh`).
- This audit: HEAD `1d89a60` (+ pre-existing uncommitted SPDX-header sweep in the working tree, owned by another seat) plus one test-only race fix in `tests/jit_strategy_parity.rs` (see "Verification").
- Method: module-by-module read of `src/`, builtin inventory computed from `pynescript` 0.7.6 vs. the engine's own member tables (`src/eval/builtins.rs`, `src/eval/ta.rs`, etc.); test/golden counts from the commands below. Nothing in this file is aspirational.

## Headline numbers

| Metric | Value |
|---|---|
| PYNE (0.7.6) registered builtins | 942 |
| pyne-rust builtins resolving to an implementation | 880 (93.4%) = 880 implemented + 0 stubs |
| pyne-rust builtins missing (everything not implemented; nothing is out of scope) | 62 (6.6%) |
| out of scope / host_dependent | **0 / 0** — owner ruling 2026-12-01: every PYNE 0.7.6 name is in scope |
| stubbed (resolve, but na/error by design) | 0 — `strategy.order`/`cancel`/`cancel_all` implemented in slice 30a |
| `ta.*` builtins | 130 of 165 implemented (29a: `cum`, `roc`; 29i: `dema`, `tema`, `hma`, `cci`, `willr`; 31c: 25 alias targets incl. `cmo`, `dev`; 32a: `sum`, `range`, `max`, `min`, `adx`, `ao`, `aroon`, `uo`, `vpt`, `cmf`, `dpo`, `kst`; 33a: `apo`, `bb_pct`, `donchian`, `emv`, `ichimoku`, `stochrsi`, `klinger`, `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`, `skewness`; 34b: `ad`, `zigzag`, `fractal`, `engulfing`, `hammer`, `stoch_smooth`, `atr_stop`, `double_top_bottom`, `inside_bar_pattern`, `gap_detector`, `cumulative_delta`, `expected_value`, `macd_signal`, `volume_momentum`, `volume_thrust`; 37a: `acceleration_factor`, `comovement`, `crowd_sentiment`, `fear_greed_index`, `gamma_levels`, `kelly_criterion`, `liquidity_score`, `market_condition`, `max_loss_level`, `mean_reversion_score`, `momentum_filter`, `order_flow_imbalance`, `position_sizing`, `profit_lock_level`, `risk_reward_ratio`, `rsi_divergence`, `smart_money_flow`, `trend_strength`, `voi`, `volatility_regime`; engine also ships `ta.stdev.p`, which PYNE does not register) |
| `ticker.*` builtins | 5 of 9 implemented (31c: `heikinashi`, `kagi`, `linebreak`, `pointfigure`, `renko` — pure symbol-string builders) |
| `strategy.*` namespace | **94 of 94 implemented** (`order`/`cancel`/`cancel_all` in 30a; 32c added all `closedtrades.*`/`opentrades.*` trade-detail accessors, performance reads incl. percent variants, and the six `risk.*` gates; 34c added `convert_to_account`/`convert_to_symbol` (identity, as PYNE's mocks), `default_entry_qty`, `opentrades.capital_held`) |
| `request.*` namespace | 11 of 11 implemented (29h: ten; 37c: `request.footprint`, provider-backed with `DerivedFootprintProvider` fallback) |
| Test suite | default: **2909 passed / 0 failed / 0 ignored**; `--all-features`: **2980 passed / 0 failed / 3 ignored** (all three are opt-in timing gates) |
| `./scripts/verify.sh all` | exit 0 (fmt, clippy `-D warnings`, okf, artifact goldens, `cargo test`) |
| Golden builtin corpus | `tests/golden/eval/builtins.tsv` — 244 rows (PYNE-generated) |
| Smoke corpus (`/tmp/pyne-libs`) | **NOT RUNNABLE in this environment** (directory absent); last recorded run **19/20** (2026-11-30, slice 28a) — see "Smoke corpus" |
| LOC (`src/`) | ~34,900 |

## Verification (commands and exact results)

Run 2026-12-01 on this checkout:

```text
cargo test                          → 2909 passed; 0 failed; 0 ignored   (log: default features)
cargo test --all-features           → 2980 passed; 0 failed; 3 ignored   (all three ignored tests are #[ignore]d timing gates:
                                      sweep::parallel_scaling_100x10k, sweep_compiled phase7b/7c probes)
./scripts/verify.sh all             → exit 0 — fmt ✔ clippy ✔ okf ✔ artifact (license headers + lexer/ast/eval/builtin goldens) ✔ tests ✔
cargo test --all-features --test jit_strategy_parity  → 5 passed (3 consecutive runs)
```

**Flaky-test fix in this audit.** `tests/jit_strategy_parity.rs::strategy_ineligible_falls_back_under_auto_and_errors_under_compiled` asserts on the process-global `eval::jit_stats().vm_fallbacks` counter and raced with `strategy_non_const_arg_falls_back_and_errors` (both run in one test binary; both bump the counter). Observed failure: `left: 2, right: 1`. Fix: a shared `static AUTO_FALLBACK_LOCK: Mutex<()>` held across the reset→run→assert window in both tests (test-only; no production code touched). Three consecutive `cargo test --all-features --test jit_strategy_parity` runs pass; full `--all-features` suite passes after the fix. **This is a test-infrastructure fix, not a JIT behavior change.**

## Module status

| Module | Status | Evidence / notes |
|---|---|---|
| Lexer (`src/lexer/`) | **Implemented** | Hand-written; golden parity vs PYNE token streams (`tests/lexer_parity.rs`, 14 lexer fixtures, `tests/golden/lexer/*.json`). Channels/INDENT/DEDENT handled. |
| Parser / AST (`src/parser/`, `src/ast/`) | **Implemented** | Recursive descent + Pratt; AST dump byte-parity vs PYNE (`tests/ast_parity.rs`, 30 golden dumps); dump/`dump_check` gates (`ast_dump --check`). |
| Unparser (`src/unparse/`) | **Implemented** | Round-trip fixtures (`tests/unparse_*.rs`); unsupported nodes must error, not mis-emit. |
| Evaluator (interpreter) (`src/eval/`) | **Implemented, partial language coverage** | Bar loop, series/history model, UDTs, methods, arrays, `var`/`varip`, closures-ish function values, series `time`/`bar_index`. Missing language/runtime surface listed under "Missing features". |
| IR / VM (`src/ir/`) | **Implemented, partial** | `verify` + VM; parity battery interpreter↔IR (195-case sweep + fuzz, `tests/ir_parity_full.rs`, `tests/ir_fuzz.rs`). Gaps: `export type` (`src/ir/lower.rs`), `enum` declarations (`lower.rs`), for-in destructuring (`lower.rs`), `for-in` over non-array errors at runtime (`src/ir/vm.rs`). Types not monomorphized; `array<T>` shape unchecked. |
| JIT (Cranelift, `src/jit/`, `jit` feature, **default off**) | **Partial / experimental** | Tier-1 whitelist only (constants, lane-typed arithmetic, `ta.ema/rsi/sma/crossover/crossunder` fused ops, entry/close strategy calls, CFG). Ineligible ⇒ whole-module fallback to VM (`Auto`) or hard error (`Compiled`). Not for untrusted input. Not set for production. |
| Strategy engine (`src/eval/strategy.rs`) | **Implemented (all 94 names)** | Market orders, `entry`/`close`/`close_all`/`exit`/`order`/`cancel`/`cancel_all`, closed/open-trade accessors (`closedtrades.*`/`opentrades.*`), performance reads, percent-of-initial-capital aggregates, the six `risk.*` gates, `convert_to_account`/`convert_to_symbol` (PYNE-mock identities), `default_entry_qty`, `opentrades.capital_held`. Commissions/slippage/margin not applied (declaration kwargs recorded, never modelled). `qty_percent`/`limit`/`stop`/`trail_*`: hard errors with spans. JIT tier-1 covers `entry`/`close` only. |
| Drawing: `line` (`src/eval/lines.rs`) | **Partial** | `new`/`delete`/`set_*`/`get_*` implemented; records only (no rendering). Missing: `line.copy`, `line.all`, `line.set_first_point/second_point` (needs `chart.point.*`), `line.fill`, `force_overlay`. Known divergences: errors (not silence) on bad/deleted handles; `set_*` returns `na`. |
| Drawing: `label` (`src/eval/labels.rs`) | **Partial** | `new`/`delete`/`set_*`/`get_*` implemented; records only. Missing: `label.copy`, `label.all`, `label.set_point` (needs `chart.point.*`). |
| Drawing: `table` (`src/eval/tables.rs`) | **Partial** | `new`/`delete`/`cell`/`cell_set_*`/`clear`/`cell_get_text`/`set_*` implemented; records only. Missing: `table.copy`, `table.all`, `table.merge_cells`. Unknown-handle is a hard error (PYNE silently no-ops); column/row bounds enforced (PYNE clamps). No GC cap (`max_tables_count` not modeled). |
| Plot family (`src/eval/plots.rs`) | **Implemented (recording only)** | `plot`, `plotshape`, `plotchar`, `plotcandle`, `plotbar`, `hline`, `fill`, `bgcolor`, `barcolor`, `alertcondition` — all **record-only**; nothing is rendered. `plotarrow` and `plot.linestyle_dashed/dotted/solid` missing. |
| Requests (`src/eval/request.rs`) | **Implemented (provider contract)** | All 11 `request.*` names; `footprint` (37c) is provider-backed (`FootprintProvider` seam, `DerivedFootprintProvider` default derives OHLCV-based footprints — never fabricated `na` when no provider is wired; PYNE-parity record semantics). Both engines. |
| Library/imports (`src/library.rs`, slice 9a) | **Implemented, local-FS only** | `import ns/name/version [as alias]` resolved from `EvalOptions::library_paths` as `<path>/<ns>/<name>/<version>.pine`; first match wins; no registry, no network. `export` functions/types/variables round-trip through `EvalOutput.exports`. Library `var` state is per-import via the caller's session. Documented divergences (na propagation, etc.) in GLOSSARY/okf log. |
| Parameter sweeps (`src/sweep.rs`) | **Implemented** | `sweep_ir` (sequential) and `sweep_ir_parallel` (rayon, `parallel` feature); input overrides keyed by title; parity with sequential path tested (`tests/sweep*.rs`). |
| JIT strategy shim | **Partial** | `entry`/`close` only in tier 1; `exit` forces VM (by design). `strategy.*` reads are VM-side. |
| Sweep/bench tooling (`pyne-bench`) | Implemented | `pyne-bench` harness with parity gate (echo/baseline baseline); timing numbers exist but are **not** a correctness oracle. |

Legend: Implemented = feature complete for its documented contract (not "complete vs Pine"). Partial = real subset with named gaps. Missing = not present.

## Builtin parity (vs `pynescript` 0.7.6)

Counting rule: every name registered in PYNE's `BuiltinEvaluator` map (942 unique
names) was classified against this engine's member tables and namespace registries.
A name counts as supported only if the engine resolves it to an implementation
(including namespace constants). PYNE registers many bare aliases of namespaced
names (`sma`, `abs`, …); this engine deliberately does **not** register bare aliases
(Pine v6 style namespaces required, except the bare set below). Bare `plot`/`input`/etc.
that are namespaced in PYNE-but-also-bare are counted once under their namespace.

**Totals: 880 / 942 names implemented (93.4%); 0 stubs; 62 missing, 0 host_dependent, 0 out_of_scope. 942 = 880 + 0 + 62 + 0 + 0. `parity/gaps.json` is the authoritative machine-readable classification; `parity_manifest.py --check` enforces it.**

**Scope policy (owner ruling, 2026-12-01).** No PYNE 0.7.6 name is out of scope. The former `host_dependent` class is gone: host-dependent features (footprint/volume-row/alert/log/`request.footprint`) will be implemented against provider/record interfaces — the way `request.*` already works — not stubbed and not excluded. PYNE heuristic/mock handlers are ported as PYNE-parity behavior. The former 116 `out_of_scope` names (the PYNE extension-library indicators and extension `ta.*` names) are in scope and are simply `missing`; they are phased, not excluded.

Counting includes PYNE's namespace tokens where the engine registers the same namespace (e.g. bare `ta`, `strategy`); the engine's own extras (e.g. `ta.stdev.p`, `hline.style_*`, the `shape`/`location`/`size`/`text`/`display`/constant namespaces, which PYNE folds at compile time and never registers) are not counted. The four registered-but-unimplemented entries above count as supported; treat them as missing in practice.

| Namespace / group | PYNE | Engine | Missing |
|---|---:|---:|---:|
| `<bare>` (PYNE bare aliases) | 240 | 218 | 22 |
| `ta` | 165 | 148 | 17 |
| `strategy` | 94 | 94 | 0 |
| `matrix` | 74 | 55 | 19 |
| `array` | 68 | 68 | 0 |
| `box` | 31 | 31 | 0 |
| `label` | 28 | 28 | 0 |
| `table` | 26 | 26 | 0 |
| `color` | 25 | 25 | 0 |
| `math` | 25 | 25 | 0 |
| `line` | 23 | 23 | 0 |
| `str` | 19 | 19 | 0 |
| `timeframe` | 15 | 15 | 0 |
| `plot` | 14 | 14 | 0 |
| `polyline` | 14 | 14 | 0 |
| `input` | 13 | 13 | 0 |
| `map` | 11 | 11 | 0 |
| `request` | 11 | 10 | 1 |
| `footprint` | 9 | 0 | 9 |
| `ticker` | 9 | 5 | 4 |
| `volume_row` | 8 | 0 | 8 |
| `linefill` | 6 | 6 | 0 |
| `chart` | 5 | 5 | 0 |
| `alert` | 3 | 0 | 3 |
| `log` | 3 | 0 | 3 |
| `syminfo` | 2 | 2 | 0 |
| `runtime` | 1 | 1 | 0 |

Namespaces not listed in the table (`hline`, `shape`, `location`, `size`, `text`, `display`,
`xloc`, `yloc`, `extend`, `position`, `format`, `currency`, `barstate`) are not registered as
PYNE *builtins* either — PYNE folds them at compile time — so they contribute zero to the
942. The engine implements them (e.g. `barstate.*` 7 flags, `timeframe.*` 15 members,
open-ended `currency.*`) and they are not counted in the supported total above.

Slice 31a (2026-11-30, cherry-picked `a11ad50`) added 67 bare v3/v4 aliases for existing builtins (`sma`→`ta.sma`, `tostring`→`str.tostring`, `security`→`request.security`, …), moving them from `out_of_scope` to `implemented`; the aliases for not-yet-implemented targets stayed `out_of_scope` until their targets landed — all 100 alias rows resolve as of slice 31c (see below).
Slice 31b (2026-11-30, cherry-picked `6956a87`) added the six bare legacy indicators `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev` (PYNE bare technical indicators with no namespaced form) — **interpreter-only**: the IR has no `legacy.*` lowering (unknown-function error, never a wrong value). PARITY counts them implemented; IR parity is pending.
Slice 31c (2026-12-01, cherry-picked `be929ce`) added the remaining bare-alias targets: 25 `ta.*` implementations (`ta.accdist`, `ta.cmo`, `ta.cog`, `ta.correlation`, `ta.dev`, `ta.iii`, `ta.kama`, `ta.median`, `ta.mfi`, `ta.mode`, `ta.nvi`, `ta.obv`, `ta.percentile_linear_interpolation`, `ta.percentile_nearest_rank`, `ta.percentrank`, `ta.pivot_point_levels`, `ta.pvi`, `ta.pvt`, `ta.rci`, `ta.tsi`, `ta.variance`, `ta.vwap`, `ta.wad`, `ta.wpr`, `ta.wvad`) and five `ticker.*` constructors (`ticker.heikinashi`, `ticker.kagi`, `ticker.linebreak`, `ticker.pointfigure`, `ticker.renko`). The remaining 33 bare aliases now resolve (33 = 100 total alias rows − 67 from 31a), so the 31 previously `out_of_scope` of those flip to `implemented`, as do the 30 namespaced targets (25 `ta.*` + 5 `ticker.*`, previously `missing`). `ta.cmo`/`ta.dev` are deliberate, bit-compatible ports of the 31b legacy implementations (PYNE's bare `cmo`/`dev` *are* the `ta.*` implementations — see `parity/bare-aliases.tsv`), so bare `cmo`/`dev` resolve through `bare_alias` to them and IR parity holds for those two. Slice 31d (2026-12-01, cherry-picked `5c16f6a` + Klinger fix `2b8e219`) added six more bare legacy indicators — `dpo`, `emv`, `stochrsi`, `uo`, `kst`, `klinger` — same interpreter-only limitation as 31b. `parity/undefined-bare-names.md` classifies the 47 remaining undefined bare names: 3 kept `out_of_scope` as future legacy candidates (`stoch_smooth`, `rsi_divergence`, `momentum_divergence`), 2 `host_dependent` (`fear_greed_index`, `gamma_levels`), 42 dropped.
Slice 32a (2026-12-01, cherry-picked `9b9e91f`) added the remaining standard `ta.*` indicators: `ta.sum`, `ta.range`, `ta.max`, `ta.min`, `ta.adx`, `ta.ao`, `ta.aroon`, `ta.uo`, `ta.vpt`, `ta.cmf`, `ta.dpo`, `ta.kst`. Slice 32b (2026-12-01, cherry-picked `1fb981a`) added twelve more bare legacy indicators — `donchian`, `ichimoku`, `cmf`, `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`, `skewness`, `expected_value` — same interpreter-only limitation as 31b/31d (`cmf` also exists as `ta.cmf`; the bare call resolves to the legacy implementation — only `cmo`/`dev` route to their `ta.*` ports). Slice 32c (2026-12-01, cherry-picked `199b1dd`) implemented the remaining `strategy.*` trade-detail accessors and performance reads: all `closedtrades.*`/`opentrades.*` member functions (`entry_*`, `exit_*`, `profit`, `size`, `commission`, `max_drawdown`, `max_runup`; `closedtrades.first_index`), aggregate reads (`grossprofit(_percent)`, `grossloss(_percent)`, `netprofit_percent`, `openprofit_percent`, `avg_trade(_percent)`, `avg_winning_trade(_percent)`, `avg_losing_trade(_percent)`, `eventrades`, `max_drawdown(_percent)`, `max_runup(_percent)`, `max_contracts_held_{all,long,short}`, `leverage`, `margin_liquidation_price`, `position_entry_name`), and the six `risk.*` gates (`allow_entry_in`, `max_position_size`, `max_drawdown`, `max_intraday_loss`, `max_intraday_filled_orders`, `max_cons_loss_days`; UTC-day roll — documented divergence vs PYNE's `syminfo.timezone`). Still deferred: `strategy.convert_to_account`/`convert_to_symbol`/`default_entry_qty` (PYNE mock stubs) and `opentrades.capital_held` (PYNE answers `na` by design — this engine answers `na` rather than fabricate a number). PYNE's `risk.*` never increments its fill counter; this engine counts every fill (documented divergence).
Slice 33a (2026-12-01, cherry-picked `6b7ad56`) completed the `ta.*` gap with the security/statistical names that had no `ta.*` form: `ta.apo`, `ta.bb_pct`, `ta.donchian`, `ta.emv`, `ta.ichimoku`, `ta.stochrsi`, `ta.klinger`, `ta.garman_klass`, `ta.parkinson`, `ta.atr_normalized`, `ta.sma_weighted`, `ta.beta`, `ta.r_squared`, `ta.kurtosis`, `ta.skewness`. Slice 33b (2026-12-01, cherry-picked `eacf77c`) added the sort/search/statistic members of `array.*`: `array.sort`, `array.sort_indices`, `array.indexof`, `array.lastindexof`, `array.includes`, `array.slice`, `array.fill`, `array.concat`, `array.first`, `array.last`, `array.reverse`, `array.percentrank`, `array.percentile_linear_interpolation`, `array.binary_search`, `array.binary_search_leftmost`, `array.range`, `array.variance`. Slice 33c (2026-12-01, cherry-picked `95abe12`) added the last 12 bare legacy indicators — `stoch_smooth`, `rsi_divergence`, `momentum_divergence` (the survey's three `implement` candidates), `fractal`, `zigzag`, `engulfing`, `hammer`, `inside_bar_pattern`, `double_top_bottom`, `gap_detector`, `cumulative_delta`, `atr_stop` — same interpreter-only limitation as 31b/31d/32b. The survey candidates (`stoch_smooth`, `rsi_divergence`, `momentum_divergence`) are now implemented as bare legacy indicators; `ta.*` namespaced forms remain missing (they are PYNE extensions, not v6 surface). Slice 34a (2026-12-01, cherry-picked `5c82a4c`) landed the **`matrix.*` foundation**: a matrix value type plus 20 core builtins — `new`, `row`, `col`, `get`, `set`, `rows`, `columns`, `elements_count`, `copy`, `fill`, `sum`, `avg`, `min`, `max`, `diff`, `mult`, `transpose`, `is_square`, `is_zero`, `is_identity` — both engines plus the IR (`src/eval/matrix.rs`); the remaining 54 (`_row`/`_col`/`_all` reductions, linalg, predicates, structural ops) are missing. Slice 34b (2026-12-01, cherry-picked `d4310c6`) added the remaining divergence/pattern and `volume_*` `ta.*` names: `ta.ad`, `ta.zigzag`, `ta.fractal`, `ta.engulfing`, `ta.hammer`, `ta.stoch_smooth`, `ta.atr_stop`, `ta.double_top_bottom`, `ta.inside_bar_pattern`, `ta.gap_detector`, `ta.cumulative_delta`, `ta.expected_value`, `ta.macd_signal`, `ta.volume_momentum`, `ta.volume_thrust` — the v6-documented `ta.*` surface is now complete (110/165); the 55 `ta.*` names that are PYNE-extension-only (none appears in the v6-surface fixture) were reclassified `missing` → `out_of_scope` in slice 35 (note: `PYNE extension-library name; absent from Pine v6 surface fixture 2502/3664 and the v6 manual scan`). Slice 34c (2026-12-01, cherry-picked `abf04bc`) closed the numeric `array.*` tail (`abs`, `every`, `some`, `standardize`, `percentile_nearest_rank`, `binary_search_rightmost` — 55/68; only object-typed constructors and `new*` remain missing) and completed `strategy.*` (94/94): the previously stubbed `convert_to_account`/`convert_to_symbol` (identity, matching PYNE's mocks), `default_entry_qty`, and `opentrades.capital_held` (read from the leg ledger). Also preserved via local branch `rescue/legacy-33c-uncommitted-tests`: two `rsi_divergence`/`momentum_divergence` tests that were left uncommitted in the 33c worktree (cherry-picked as `cf63be2`).
Slice 35a (2026-12-01, cherry-picked `b91c656`) completed the matrix structural remainder: `add_row`, `add_col`, `remove_row`, `remove_col`, `swap_rows`, `swap_columns`, `reshape`, `concat`, `submatrix`, `reverse`, `sort`, `median`, `mode`, `trace`, `det`, `inv`, `pinv`, `rank`, `kron`, `pow` — `matrix.*` is now 40 of 74 (remaining: the `_all`/`_col`/`_row` reductions, `sort_indices`, `fill_*` variants, predicates such as `is_symmetric`/`is_triangular`). Slice 35b (2026-12-01, cherry-picked `be4356a`) added a map value type and the full `map.*` namespace (`new`, `put`, `get`, `remove`, `clear`, `copy`, `contains`, `keys`, `values`, `size`, `put_all`) — `map.*` is 11 of 11. Slice 35c (2026-12-01, cherry-picked `3118d29`) added a `box.*` drawing-handle type and 15 builtins (`new`, `get_top`/`right`/`bottom`/`left`, `set_top`/`right`/`bottom`/`left`/`bgcolor`/`border_color`/`border_width`/`extend`, `copy`, `delete`) — `box.*` is 15 of 31; the `set_text*`/positional-point/`set_closed`/`set_xloc`/`box.all` members remain missing. Map+box conflict resolved by keeping both value types (Value::Map/Value::Box); no behavior change. Slice 36a (2026-12-01, cherry-picked `bd2ddc3`) completed the matrix reductions/predicates (`sum_all`/`avg_all`/`min_all`/`max_all`/`sum_row`/`sum_col`/`variance`/`stdev`, `is_antidiagonal`/`is_antisymmetric`/`is_binary`/`is_diagonal`/`is_stochastic`/`is_symmetric`/`is_triangular`) — matrix is now 55 of 74. Slice 36b (2026-12-01, cherry-picked `14c8d33`) added the `polyline.*` (14) and `linefill.*` (6) drawing namespaces. Slice 36c (2026-12-01, cherry-picked `c21699c`) added `chart.point.*` (5) and completed `box.*` (the remaining 16 members). The 36c cherry-pick conflicted with 36b in `Value`-variant code and module registration (`polyline`/`linefill` vs `chart.point` arms); both sides were kept. **Scope policy reset (owner ruling, 2026-12-01)**: the slice-35 reclassification of the 55 extension `ta.*` names to `out_of_scope` is reverted; **no name is out of scope or host_dependent**. Every formerly `out_of_scope` or `host_dependent` name is now `missing` (in scope) — see the policy note under the totals.
Slice 37a (2026-12-01, cherry-picked `8ece1a5`) implemented 20 PYNE-extension `ta.*` names (`ta.acceleration_factor`, `ta.comovement`, `ta.crowd_sentiment`, `ta.fear_greed_index`, `ta.gamma_levels`, `ta.kelly_criterion`, `ta.liquidity_score`, `ta.market_condition`, `ta.max_loss_level`, `ta.mean_reversion_score`, `ta.momentum_filter`, `ta.order_flow_imbalance`, `ta.position_sizing`, `ta.profit_lock_level`, `ta.risk_reward_ratio`, `ta.rsi_divergence`, `ta.smart_money_flow`, `ta.trend_strength`, `ta.voi`, `ta.volatility_regime`) — interpreter + IR, PYNE-heuristic parity. Slice 37b (2026-12-01, cherry-picked `6baf865`) implemented 20 bare extension names as PYNE-parity bare legacy heuristics (`alert`, `box`, `adx`, `fixnan`, `tickerid`, `macd_signal`, `trend_strength`, `risk_reward_ratio`, `liquidity_score`, `volume_momentum`, `momentum_filter`, `kelly_criterion`, `position_sizing`, `order_flow_imbalance`, `profit_lock_level`, `probability_of_movement`, `mean_reversion_score`, `fear_greed_index`, `gamma_levels`, `acceleration_factor`). Slice 37c (2026-12-01, cherry-picked `4b96dcd`) implemented the host provider surface (25 names): `alert()` records per-bar `AlertEventRecord`s (message + validated `freq`; bare zero-arg `alert()` is a PYNE-parity soft no-op — `alert()`'s message argument is optional in PYNE, and an initially-stricter error path was removed), `log.*` records `LogRecord`s, `footprint.*` (9) and `volume_row.*` (8) expose a `Footprint`/`FootprintRow` record model backed by a `FootprintProvider` seam (default `DerivedFootprintProvider` computes deterministic footprints from the bar's OHLCV+volume — never a fabricated `na`), and `request.footprint` is implemented on top of it. Host-facing deliverables land in `EvalOutput` (`alert_events`, `logs`); no I/O in the engine; both engines.
Slice 38a (2026-12-01, cherry-picked `d293501`) implemented 18 more PYNE-extension `ta.*` names (`ta.breakeven_level`, `ta.drawdown_recovery_level`, `ta.risk_reward_asymmetry`, `ta.market_timing_index`, `ta.regime_adaptive_signal`, `ta.position_sizing_score`, `ta.optimal_entry_zone`, `ta.trailing_exit_level`, `ta.mean_reversion_entry`, `ta.ema_cross_signal`, `ta.rsi_oversold_overbought`, `ta.trend_confirmation_score`, `ta.strategy_score`, `ta.probability_of_movement`, `ta.market_structure_pivot`, `ta.volatility_regime_score`, `ta.advanced_breakout_detector`, `ta.pullback_bounce_level`). Slice 38b (2026-12-01, cherry-picked `69fee595`) implemented 22 more bare extension names as PYNE-parity bare legacy heuristics (`bid_ask_imbalance`, `breakeven_level`, `pullback_bounce_level`, `risk_reward_asymmetry`, `spread_analysis`, `trailing_exit_level`, `volume_profile_high`, `volume_profile_low`, `breakout_detection`, `divergence_detector`, `ema_cross_signal`, `strategy_score`, `trend_confirmation_score`, `volume_weighted_momentum`, `volume_thrust`, `comovement`, `crowd_sentiment`, `market_condition`, `max_loss_level`, `smart_money_flow`, `voi`, `volatility_regime`). Slice 38c (2026-12-01, cherry-picked `744bb53`) completed the drawing surface: the `array.new_*` object constructors (`new_box`/`new_line`/`new_label`/`new_table`/`new_polyline`/`new_linefill`/`new_chart.point`/`newbox`/`newlabel`/`newline`/`newlinefill`/`newpolyline`/`newtable`, 13), `line.*` (5: `all`, `copy`, `fill`, `set_first_point`, `set_second_point`), `label.*` (3: `all`, `copy`, `set_point`) and `table.*` (2: `all`, `merge_cells`) — `line`, `label`, `table`, `array` are now complete.
Slice 37a (2026-12-01, cherry-picked `8ece1a5`) implemented 20 PYNE-extension `ta.*` names (`ta.acceleration_factor`, `ta.comovement`, `ta.crowd_sentiment`, `ta.fear_greed_index`, `ta.gamma_levels`, `ta.kelly_criterion`, `ta.liquidity_score`, `ta.market_condition`, `ta.max_loss_level`, `ta.mean_reversion_score`, `ta.momentum_filter`, `ta.order_flow_imbalance`, `ta.position_sizing`, `ta.profit_lock_level`, `ta.risk_reward_ratio`, `ta.rsi_divergence`, `ta.smart_money_flow`, `ta.trend_strength`, `ta.voi`, `ta.volatility_regime`) — interpreter + IR, PYNE-heuristic parity. Slice 37b (2026-12-01, cherry-picked `6baf865`) implemented 20 bare extension names as PYNE-parity bare legacy heuristics (`alert`, `box`, `adx`, `fixnan`, `tickerid`, `macd_signal`, `trend_strength`, `risk_reward_ratio`, `liquidity_score`, `volume_momentum`, `momentum_filter`, `kelly_criterion`, `position_sizing`, `order_flow_imbalance`, `profit_lock_level`, `probability_of_movement`, `mean_reversion_score`, `fear_greed_index`, `gamma_levels`, `acceleration_factor`). Slice 37c (2026-12-01, cherry-picked `4b96dcd`) implemented the host provider surface (25 names): `alert()` records per-bar `AlertEventRecord`s (`message` + validated `freq`; bare `alert()` is a PYNE-parity soft no-op — `alert()`'s message argument is optional in PYNE), `log.*` records `LogRecord`s, `footprint.*` (9) and `volume_row.*` (8) expose a `Footprint`/`FootprintRow` record model backed by a `FootprintProvider` seam (default `DerivedFootprintProvider` computes deterministic OHLCV+volume footprints, matching PYNE's derived footprint), and `request.footprint` is now implemented on top of it. Host-facing deliverables land in `EvalOutput` (`alert_events`, `logs`); no I/O in the engine. Host surface is implemented in both engines.


Slices 29c/29i/30a (2026-11-30, cherry-picked from worktree commits `7c97e3d`, `f90072b`, `50c2822`) added 18 builtins: **29c** (10): `input.session`, `input.symbol`, `input.text_area`, `input.price`, `input.enum`, `plot.linestyle_dashed`/`dotted`/`solid`, bare `iff`, bare `string`; **29i** (5): `ta.dema`, `ta.tema`, `ta.hma`, `ta.cci`, `ta.willr`; **30a** (3): `strategy.order`, `strategy.cancel`, `strategy.cancel_all`. Slices 29h (2026-11-30) added the full `request.*` namespace (10 of 11 implemented):
a provider contract (`RequestProvider` in `src/eval/request.rs`, default `NoopRequestProvider` →
`na`; tests use a recording mock). `request.security` does proper HTF/LTF barmerge alignment
(`gaps_on/off`, `lookahead_on/off`, same-TF passthrough, same-symbol chart-bar resampling,
foreign symbols via the provider); `request.security_lower_tf` returns per-bar arrays;
`dividends`/`earnings`/`splits`/`financial`/`quandl`/`economic`/`currency_rate` map to
`FundamentalKind` scalar lookups; `seed` reseeds the run PRNG; `footprint` stays `na`
(host_dependent — needs a footprint object model). Divergences: expression-style
(`request.security(..., close)`) works on chart bars only (same-symbol; foreign symbol ⇒ `na`),
`lookahead_on` with a non-field expression is `na`, bar times are epoch seconds, and PYNE's
HTF expression re-evaluation is not implemented. Slices 29a–29b (2026-11-30) added 31 builtins. 29b (14): bare v6 time intrinsics `timenow` (host wall clock, seconds), `time_close` (next bar's open; last bar + 86400 s — PYNE's documented host fallback, computed from the in-memory bars), `time_tradingday` (UTC midnight of the bar's day), `year`, `month`, `weekofyear` (ISO-8601), `dayofyear`, `dayofmonth`, `dayofweek` (Pine 1=Sunday..7=Saturday), `hour`, `minute`, `second`, `last_bar_index`, `last_bar_time` — all UTC, all full-history `Int` series in both engines (interpreter + IR `GLOBAL_SEEDS` tail), epoch **seconds** (PYNE: ms — global divergence), headless placeholder `Int(0)`. 29a (17): `math.tan`, `math.isfinite`, `math.round_to_mintick`, `str.trim`, `str.repeat`, `str.pos`, `str.join`, `str.format_time`, `str.match` (literal-pattern only — any regex metacharacter is a spanned error; no regex engine is vendored), `color.r/g/b/t`, `color.from_gradient`, `runtime.error`, `ta.cum`, `ta.roc`. Golden corpus 204→244 rows. `str.match` literal-only and the `str.format_time` single-pass tokenizer are documented divergences from PYNE (PYNE uses Python `re`; PYNE's format substitution corrupts text when a replacement contains a later trigger letter). `time` is now counted as implemented (engine provides it as a bar-seeded series global, not a registered builtin).

### Remaining gaps, by group (nothing is out of scope)

- **Drawing/object model**: complete — `box.*` 31/31, `polyline.*` 14/14, `linefill.*` 6/6, `chart.point.*` 5/5, `line.*` 23/23, `label.*` 28/28, `table.*` 26/26, `array.*` 68/68 (object constructors landed in 38c). No renderer — host concern.
- **Data-window/derived data**: `map.*` — complete (11 of 11). `matrix.*` partial (55 of 74; 34a/35a/36a: value type, core math, linalg `det`/`inv`/`pinv`/`rank`/`kron`/`pow`/`trace`, reductions `sum`/`avg`/`min`/`max` + `_all`, `sum_row/sum_col`, variance/stdev, predicates, structural ops). Still missing (19, in scope): `avg_row`/`avg_col`/`max_row`/`max_col`/`min_row`/`min_col`, `copy_col`/`copy_row`, `fill_row`/`fill_col`/`fill_diagonal`, `reverse_rows`/`reverse_cols`, `sort_indices`, `mode_all`/`mode_col`/`mode_row`, `eigenvalues`/`eigenvectors`.
- **Request**: all 11 members implemented. 37c added `request.footprint`: provider-backed (`FootprintProvider` seam on `EvalOptions`; default `DerivedFootprintProvider` derives a deterministic footprint from the bar's OHLCV+volume — no fabricated `na`, matching PYNE's derived-footprint behavior). Deliverables land on `EvalOutput` (`alert_events`, `logs` for the alert/log surface). No network/IO in the engine.
- **Order flow**: implemented (37c). `footprint.*` (9) and `volume_row.*` (8) operate on the `Footprint`/`FootprintRow` record model (provider-backed; default `DerivedFootprintProvider`). Both engines.
- **Tickers/symbols**: `ticker.*` — 5 of 9 implemented in 31c (`heikinashi`, `kagi`, `linebreak`, `pointfigure`, `renko`; pure symbol-string builders); `ticker.inherit`, `ticker.modify`, `ticker.new`, `ticker.standard` remain missing; `syminfo.*` is static host defaults (`AAPL`), not a live symbol source.
- **Logging/alerts**: `log.info`/`warning`/`error` and `alert()` are implemented (37c, provider/record surface): both engines validate `freq` against the `alert.freq_*` constants and record one `LogRecord`/`AlertEventRecord` per call on `EvalOutput` (`logs`, `alert_events`). Bare `alert()` is a PYNE-parity soft no-op. `alertcondition` is recorded but never fires. `runtime.error` is implemented (raises a spanned `EvalError`).
- **Bare v3/v4 aliases** — all 100 alias rows in `parity/bare-aliases.tsv` resolve (67 in slice 31a; 33 more in slice 31c once their targets shipped). The remaining 22 bare names are missing (all in scope): PYNE extension-library indicators (e.g. `rsi_oversold_overbought`, `market_timing_index`, `optimal_entry_zone`) plus bare `offset`, `max_bars_back`, `plotarrow`.
- **Bare legacy indicators** (`ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev` — 31b/31c; `dpo`, `emv`, `stochrsi`, `uo`, `kst`, `klinger` — 31d; `donchian`, `ichimoku`, `cmf`, `garman_klass`, `parkinson`, `atr_normalized`, `sma_weighted`, `beta`, `r_squared`, `kurtosis`, `skewness`, `expected_value` — 32b) — **interpreter-only**. The interpreter resolves them (`legacy.*` tags dispatched after `ta.*`) with full tests; the IR has no `legacy.*` lowering, so `ao(...)` in the IR is an unknown-function error, never a wrong value. `cmo`/`dev` are the exception by design: they route through `bare_alias` to the bit-compatible `ta.cmo`/`ta.dev` ports (slice 31c). `cmf` exists both as `ta.cmf` (32a) and as bare legacy `cmf` (32b); the bare call resolves to the legacy implementation. IR lowering for `legacy.*` is pending.
- **`ta.*`** — 148 of 165 present; the remaining 17 (PYNE-extension names, in scope, currently missing): `sma ema rma stdev stdev.p highest lowest change mom crossover crossunder cross barssince valuewhen rising falling atr tr rsi highestbars lowestbars wma bb bbw macd stoch dmi supertrend kc kcw linreg vwma alma swma sar pivotlow pivothigh cum roc dema tema hma cci willr accdist cmo cog correlation dev iii kama median mfi mode nvi obv percentile_linear_interpolation percentile_nearest_rank percentrank pivot_point_levels pvi pvt rci tsi variance vwap wad wpr wvad sum range max min adx ao aroon uo vpt cmf dpo kst apo bb_pct donchian emv ichimoku stochrsi klinger garman_klass parkinson atr_normalized sma_weighted beta r_squared kurtosis skewness ad zigzag fractal engulfing hammer stoch_smooth atr_stop double_top_bottom inside_bar_pattern gap_detector cumulative_delta expected_value macd_signal volume_momentum volume_thrust acceleration_factor comovement crowd_sentiment fear_greed_index gamma_levels kelly_criterion liquidity_score market_condition max_loss_level mean_reversion_score momentum_filter order_flow_imbalance position_sizing profit_lock_level risk_reward_ratio rsi_divergence smart_money_flow trend_strength voi volatility_regime breakeven_level drawdown_recovery_level risk_reward_asymmetry market_timing_index regime_adaptive_signal position_sizing_score optimal_entry_zone trailing_exit_level mean_reversion_entry ema_cross_signal rsi_oversold_overbought trend_confirmation_score strategy_score probability_of_movement market_structure_pivot volatility_regime_score advanced_breakout_detector pullback_bounce_level`. The other 17 registered `ta.*` names are PYNE-extension-only, in scope, currently missing.
  Missing 62, all in scope per the owner ruling: PYNE extension `ta.*` (17) + bare extension names (19) + bare `offset`/`max_bars_back`/`plotarrow` (3) + `matrix.*` (19: `avg`/`max`/`min` `_row`/`_col` selectors, `copy_row`/`col`, `fill_row`/`col`/`diagonal`, `reverse_rows/cols`, `sort_indices`, `mode_*`, `eigenvalues`/`eigenvectors`) + `ticker.inherit`/`modify`/`new`/`standard` (4). Nothing is out of scope; everything missing is scheduled work or an explicitly-gated product decision.

- **`strategy.*`** — implemented: `entry`, `close`, `close_all`, `exit`, `order`, `cancel`, `cancel_all` (market orders), `position_size`, `position_avg_price`, `equity`, `netprofit`, `openprofit`, `closedtrades`, `opentrades`, `wintrades`, `losstrades`, `initial_capital`, `account_currency`, declaration constants (`long/short/cash/fixed/percent_of_equity/avg_price_*`, `oca.*`, `direction.*`, `commission.*`), **slice 32c**: all trade-detail accessors (`closedtrades.*`/`opentrades.*` incl. `first_index`, `commission`, percent-of-capital aware `max_drawdown`/`max_runup` per leg), aggregate diagnostics (`avg_trade*`, `grossprofit*`/`grossloss*`, `netprofit_percent`, `openprofit_percent`, `max_drawdown*`, `max_runup*`, `leverage`, `margin_liquidation_price`, `max_contracts_held_*`, `eventrades`), and the six `risk.*` gates (`allow_entry_in`, `max_position_size`, `max_drawdown`, `max_intraday_loss`, `max_intraday_filled_orders`, `max_cons_loss_days`). 94 of 94 implemented in total (34c added `convert_to_account`/`convert_to_symbol` — PYNE mock identities — `default_entry_qty`, and `opentrades.capital_held`). Still hard errors with spans, never silent misbehavior: `qty_percent`/`limit`/`stop` on `strategy.entry`, and `trail_*` on `strategy.exit`.
- **`array.*`**: complete (68 of 68). 33b added the sort/search/statistics surface; 34c the numeric tail; 38c the object-typed constructors (`new_box`/`new_line`/`new_label`/`new_table`/`new_polyline`/`new_linefill`/`new_chart.point` + the `newbox`/`newlabel`/… spelling aliases).
- **`input.*`**: complete for the 29c-added names (`input.session`/`symbol`/`text_area`/`price`/`enum`).
- **Declarations**: `input.price` etc. — same; script declarations `indicator/study/strategy/library` parse and are recorded, not executed.
- **`plot` family**: recording only; `plot.linestyle_*` constants absent; `plotarrow` absent; multi-format styles accepted-but-unvalidated are stored verbatim.
- **`runtime.error`**: implemented (raises a spanned `EvalError`).

## Missing features (engine level, not builtin-by-builtin)

1. **`request.*` data**: implemented via `RequestProvider` (see module docs) — but there is no production provider in-tree (hosts wire one; tests use a mock). Without a provider every request is `na`. `security_lower_tf` is untested against real LTF data; HTF resampling of arbitrary expressions (PYNE's HTF re-eval) is not implemented (field strings and same-symbol passthrough only).
2. **Strategy exits**: no stop/limit/trailing orders, no `qty_percent` entry sizing, no bracket OCA engine, no commission/slippage/margin application (declaration kwargs are recorded, never applied), no `strategy.risk.*`, no per-trade detail accessors. `max_bars_back` etc. not modeled.
3. **Collections**: arrays and maps are done; `matrix.*` is partial (40/74).
4. **Drawing objects**: `box.*` is partial (15/31, 35c); no `polyline`/`linefill`/`chart.point`; drawing records are recorded but there is no renderer (by design — host concern), and no `max_*_count` GC.
5. **Enum declarations**: parse-only; the IR rejects `enum` (`src/ir/lower.rs`); enum members are not values.
6. **UDT `export type` for IR**: interpreter handles it; IR refuses (`src/ir/lower.rs`).
7. **`for...in` destructuring**: rejected in IR (`src/ir/lower.rs`); array element typing is unchecked (`array<float>` is annotation-only).
8. **Compile-time type system**: none. Type annotations are parsed and carried, never checked; `array<int>` element types are not tracked.
9. **Alerts**: `alertcondition` records; `alert()` and frequency gating do not exist.
10. **`ticker.*`, `footprint.*`, `volume_row.*`, `delta` analytics**: absent.
11. **Request/back-adjust**: no `barmerge`, no lookahead control beyond the stub signature.
12. **Table cells**: no merge; text measurement/wrapping not implemented (host concern).
13. **`strategy` report fields**: `strategy.*` aggregates beyond what's listed are absent (see builtin table).
14. **Line/label/table `*.all`, `.copy`**: not implemented.

## Deliberate divergences from PYNE (documented, intentional)

- Deterministic PRNG: `math.random` uses a seeded per-run SplitMix64 (`Run seed` in GLOSSARY; `src/eval/rng.rs`), reproducible per run; PYNE delegates to Python's unseeded `random`.
- Unknown member on a built-in scalar/series receiver is `na`, not an error (slice 25a; PYNE parity per its soft-fail rule). A member declared only for a *different* built-in type is a hard, spanned error.
- `barstate.<flag>` resolves member-first even when shadowed (PYNE's own compiler behaves this way; its interpreter does not — we follow the compiler, see GLOSSARY **Qualified-path rule**).
- `var`/`varip` and tracked-scalar history are keyed per call site (PYNE per-call-site clones); `time`/`bar_index` are full-history series here (PYNE keeps `bar_index` a scalar).
- Tracked int/bool/float scalar history, Series snapshots by span, na = NaN slots, out-of-range history read = `na` — engine-specific (documented in GLOSSARY).
- Errors are hard `EvalError` with spans where PYNE sometimes soft-fails to `na` or silently no-ops (drawings, subscript OOB reads, `max_*` errors etc.).
- `str.tonumber`: Unicode Nd digits → `na` (std-only); `str.tonumber` accepts the PYNE grammar minus Unicode categories.
- Multi-declarator line with leading `export` is rejected (`'export' applies to a single declaration`); PYNE attaches export to the first declarator (GLOSSARY **Multi-declarator line**).
- Golden seeds: library-import seeding shares the caller's `random_seed`; import-time definition pass uses a throwaway seeded session.
- `input.price`/`input.enum` absent; unknown `input.*` names are hard errors (PYNE drops unknown kwargs silently — our spec tables are explicit).
- `array.new*(na)` yields an empty array (PYNE parity); negative size is a hard error (PYNE soft-returns `[]`) — long-standing strict error.
- `request.*` is provider-based: with `NoopRequestProvider` every request is `na` (PYNE bundles a mock feed; this engine ships none). `request.security` with a field-string expression matches PYNE's HTF alignment (`gaps`/`lookahead`); arbitrary expressions work same-TF / same-symbol only; foreign-symbol expressions are `na`; `lookahead_on` needs a field-string expression. HTF expression re-evaluation is not implemented. Times are epoch seconds (PYNE ms).
- Time intrinsics (29b): engine bar time is epoch **seconds** (PYNE ms); `timenow` is host wall-clock seconds at run start (PYNE: host-seeded ms); `time_close` = next bar's open (last bar + 86400 s) instead of PYNE's host-dependent close; calendar parts are UTC (no tz database linked — PYNE falls back to UTC when `syminfo.timezone` is unset); `weekofyear` is ISO-8601; `dayofweek` uses the Pine convention (1=Sunday…7=Saturday); bare `timenow` et al. accept no arguments (PYNE also allows `year(time[, tz])` call forms — not ported yet); headless (bar-less) evaluation yields `Int(0)` placeholders.

## Deliberate limitations (file:line evidence)

| Limitation | Evidence |
|---|---|
| `request.footprint` — footprint object model exists (`Footprint`/`FootprintRow`), provider-backed (`DerivedFootprintProvider` default); no network/IO | `src/eval/host.rs`, `src/eval/request.rs` |
| `request.security` complex expressions (non-OHLCV) on HTF: `na`; same-TF/same-symbol passthrough only | `src/eval/request.rs` (`call_security`) — documented, PYNE re-evaluates on HTF bars instead |
| `strategy.exit` `trail_price`/`trail_points`/`trail_offset` rejected | `src/eval/strategy.rs:1409-1425` |
| `strategy.entry` `limit`/`stop`/`qty_percent` rejected | `src/eval/strategy.rs:1470-1485` |
| `strategy.{attr}` anything beyond the supported set → error listing supported set | `src/eval/strategy.rs:905-912` |
| unknown `input.*` kwargs hard-error | `src/eval/builtins.rs` (`input_kwarg_order`) |
| `request.*` beyond the 11 known members → unknown-member error listing the supported set | `src/eval/builtins.rs` (`namespace_member`, `request` arm) |
| IR: `export type` unsupported | `src/ir/lower.rs:731-736` |
| IR: `enum` declarations unsupported | `src/ir/lower.rs:790-795` |
| IR: for-in destructuring unsupported | `src/ir/lower.rs:1812-1818`; non-array for-in errors `src/ir/vm.rs:1495` |
| IR: type specialization (`f<T>(...)`) not monomorphized | `src/ir/lower.rs:1341` |
| JIT: tier-1 only; ineligible ⇒ VM (`Auto`) or hard error (`Compiled`); no W^X/security sandbox claims | `src/jit/compile.rs` (eligibility, `Ineligible`), GLOSSARY **Trust model** |
| Drawings: no `copy`/`all`/`set_point`/point-based APIs; no renderer | `src/eval/lines.rs:11-40`, `src/eval/labels.rs:25-45`, `src/eval/tables.rs:33-45` |
| `array.min`/`array.max` take no `nth` (no nth-order statistics) | `src/eval/builtins.rs` (`ARRAY_SPECS` comment) |
| `matrix.*` beyond the 55 implemented builtins | partial (`matrix.*` 55/74; `map` 11/11, `box` 31/31, `polyline` 14/14, `linefill` 6/6, `chart.point` 5/5, `footprint` 9/9, `volume_row` 8/8 — all implemented) |
| `alert` / `alert.freq_*` / `log.*` are record-only: nothing is delivered anywhere (no I/O by design; hosts consume `EvalOutput::alert_events`/`logs`) | `src/eval/host.rs` |

## Out of scope (project-level, per `docs/port/PLAN.md`)

- The **LSP** (language server).
- **Charts / backends / rendering** — hosts consume `EvalOutput` records; nothing here renders.
- **The package registry** — imports resolve from local `library_paths` only; no network, no registry client.
- CI/CD release engineering and docs site (tracked by other seats/cards).
- Performance claims: benchmark numbers are reproducible only on this host; no third-party perf claims are made.

## Smoke corpus

`/tmp/pyne-libs` (the library mirror used by `pyne-bench`, ~20 corpus scripts) **is absent in this environment**, so the corpus smoke **could not be run for this audit**. Last recorded result (2026-11-30, slice 28a, `okf/log.md`): **19/20 with the parity gate passing**; the sole failing script was `100_str_strategy_entry.pine` (lexer `{` at 41:77 — pre-existing, unrelated to the evaluator); `001_lib_mathcomplexevaluate.pine` passed after slice 28a (math.atan/sin/cos). Re-running requires re-materializing the corpus, which is a network/fetch step outside this card's authorization.

## Golden / regression gates in-tree

- Lexer: `tests/golden/lexer/*.json` — 14 fixtures, byte-exact token streams.
- AST: `tests/golden/ast/*` — 30 fixtures, `dump(parse(src))` byte-compare.
- Eval: `tests/golden/eval/builtins.tsv` — 244 rows, PYNE-generated.
- Interpreter↔IR parity: `tests/ir_parity_full.rs` (195 cases), `tests/ir_fuzz.rs`.
- JIT bit-exactness: `tests/jit_*_parity.rs` (x86-64; AArch64 via qemu recorded in GLOSSARY).

## Test counts (exact)

| Command | Result |
|---|---|
| `cargo test` (default features) | **2909 passed, 0 failed, 0 ignored** |
| `cargo test --all-features` | **2980 passed, 0 failed, 3 ignored** (all 3 are `#[ignore]` timing gates: `parallel_scaling_100x10k`, `phase7b_probe_3x3_10k_bars`, `phase7c_probe_3x3_10k_bars`) |
| `cargo test --all-features --test jit_strategy_parity` (×3 after fix) | 5 passed each |
| `./scripts/verify.sh all` | exit 0 — 5 steps passed, 1 skipped (no typecheck command configured) |

Before the test-only mutex fix, one `--all-features` run observed `jit_strategy_parity` fail with `left: 2, right: 1` (see "Verification"). The failure was a shared-counter race, not a JIT defect.

## Top follow-ups (suggested cards, not started)

1. **Strategy remainder**: `stop`/`limit`/`trail_*` exits and `qty_percent` on `strategy.entry`; commissions/slippage/margin (trade-detail accessors, percent-of-capital aggregates and the six `risk.*` gates landed in 32c; `order`/`cancel`/`cancel_all` in 30a; `convert_to_account`/`convert_to_symbol`/`default_entry_qty`/`opentrades.capital_held` in 34c — all 94 `strategy.*` names implemented).
2. **`request.footprint`**: implement the footprint/`volume_row` object model (Phase 6) or scope it out explicitly; everything else in `request.*` shipped in slice 29h.
3. **`ta.*` standard-indicator gap** (`donchian`, `ichimoku`, `macd_signal`, `atr_stop`, `bb_pct`, `stochrsi`, `uo`, `kst`, …) — pick the TradingView-documented v6 set. (`cum`/`roc` landed in 29a; `dema`/`tema`/`hma`/`cci`/`willr` in 29i; `cmo`, `dev` + 23 more alias targets in 31c; `sum`/`range`/`max`/`min`/`adx`/`ao`/`aroon`/`uo`/`vpt`/`cmf`/`dpo`/`kst` in 32a; `apo`/`bb_pct`/`donchian`/`emv`/`ichimoku`/`stochrsi`/`klinger`/`garman_klass`/`parkinson`/`atr_normalized`/`sma_weighted`/`beta`/`r_squared`/`kurtosis`/`skewness` in 33a. Remaining missing `ta.*` is PYNE-extension territory — not scheduled.)
4. ~~**`array.*` completion**~~ — done (68/68, slice 38c).
5. ~~**`str.*` tail**~~ — done in slice 29a (`format_time`, `join`, `pos`, `repeat`, `trim`, `match` literal-only).
6. ~~**`input.*` tail**~~ — done in slice 29c (`enum`, `price`, `session`, `symbol`, `text_area`).
7. ~~**Drawing surface**~~ — complete: box/polyline/linefill/chart.point/line/label/table, and `array.*` object constructors, all done (38c). Remaining: renderer (host concern), `max_*_count` GC.
8. **`matrix`**: `map.*` complete (35b); `matrix.*` is 55/74 — remaining: `avg/max/min_row/col`, `mode_*`, `copy_row/col`, `fill_row/col/diagonal`, `reverse_rows/cols`, `sort_indices`, `eigenvalues`/`eigenvectors`. Gate remaining work on a product decision.
9. **`alert()` + frequency gating**, `log.*`. (`runtime.error` landed in slice 29a.)
10. **Parser**: `enum` declarations; **IR**: `enum`, `export type`, for-in destructuring, `array<T>` element checking.
11. **Smoke corpus** re-run once `/tmp/pyne-libs` (or a checked-in corpus manifest) is available; pin the corpus in-repo or in CI.
12. **Flaky global-state pattern**: audit other `jit_stats()`/process-global counters under parallel tests (`alloc` counters are already isolated per-binary).

## Maintenance

Update this file in the same change that moves any row of the module table or builtin counts. Re-run `cargo test --all-features` and refresh the counts. Do not widen a row to "Implemented" without naming the tests that prove it.
