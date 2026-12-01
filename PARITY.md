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
| pyne-rust builtins resolving to an implementation | 416 (44.2%) = 416 implemented + 0 stubs |
| pyne-rust builtins missing | 379 (40.2%) |
| classified host_dependent / out_of_scope | 25 / 122 (corpus counts in `parity/gaps.json`) |
| stubbed (resolve, but na/error by design) | 0 — `strategy.order`/`cancel`/`cancel_all` implemented in slice 30a |
| `ta.*` builtins | 43 of 165 implemented (29a: `cum`, `roc`; 29i: `dema`, `tema`, `hma`, `cci`, `willr`; engine also ships `ta.stdev.p`, which PYNE does not register) |
| `strategy.*` namespace | 35 of 94 implemented (`order`/`cancel`/`cancel_all` implemented in 30a; remaining = declaration constants + trade-state reads) |
| `request.*` namespace | 10 of 11 implemented (only `request.footprint` stays host_dependent: no footprint object model) |
| Test suite | default: **2154 passed / 0 failed / 0 ignored**; `--all-features`: **2225 passed / 0 failed / 3 ignored** (all three are opt-in timing gates) |
| `./scripts/verify.sh all` | exit 0 (fmt, clippy `-D warnings`, okf, artifact goldens, `cargo test`) |
| Golden builtin corpus | `tests/golden/eval/builtins.tsv` — 244 rows (PYNE-generated) |
| Smoke corpus (`/tmp/pyne-libs`) | **NOT RUNNABLE in this environment** (directory absent); last recorded run **19/20** (2026-11-30, slice 28a) — see "Smoke corpus" |
| LOC (`src/`) | ~34,900 |

## Verification (commands and exact results)

Run 2026-11-30 on this checkout:

```text
cargo test                          → 2154 passed; 0 failed; 0 ignored   (log: default features)
cargo test --all-features           → 2225 passed; 0 failed; 3 ignored   (all three ignored tests are #[ignore]d timing gates:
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
| Strategy engine (`src/eval/strategy.rs`) | **Partial** | Market orders only: `entry`/`close`/`close_all`/`exit` (qty/qty_percent/limit/stop on entry rejected; `trail_*` rejected). Closed-trade ledger and equity curve: implemented and parity-tested. Commissions/slippage/margin: not applied (declaration kwargs recorded, never modelled). **Not implemented:** `strategy.order`, `strategy.cancel`, `strategy.cancel_all` (registered, hard error), all `strategy.closedtrades.*`/`opentrades.*` sub-members, `avg_trade*`, `grossprofit/loss[_percent]`, `netprofit_percent`, `max_drawdown/runup[_percent]`, `leverage`, `max_contracts_held_*`, `margin_liquidation_price`, `position_entry_name`, `default_entry_qty`, `convert_to_account/symbol`, all `strategy.risk.*`, `strategy.eventrades`, percent-of-equity/risk sizing. See builtin table. |
| Drawing: `line` (`src/eval/lines.rs`) | **Partial** | `new`/`delete`/`set_*`/`get_*` implemented; records only (no rendering). Missing: `line.copy`, `line.all`, `line.set_first_point/second_point` (needs `chart.point.*`), `line.fill`, `force_overlay`. Known divergences: errors (not silence) on bad/deleted handles; `set_*` returns `na`. |
| Drawing: `label` (`src/eval/labels.rs`) | **Partial** | `new`/`delete`/`set_*`/`get_*` implemented; records only. Missing: `label.copy`, `label.all`, `label.set_point` (needs `chart.point.*`). |
| Drawing: `table` (`src/eval/tables.rs`) | **Partial** | `new`/`delete`/`cell`/`cell_set_*`/`clear`/`cell_get_text`/`set_*` implemented; records only. Missing: `table.copy`, `table.all`, `table.merge_cells`. Unknown-handle is a hard error (PYNE silently no-ops); column/row bounds enforced (PYNE clamps). No GC cap (`max_tables_count` not modeled). |
| Plot family (`src/eval/plots.rs`) | **Implemented (recording only)** | `plot`, `plotshape`, `plotchar`, `plotcandle`, `plotbar`, `hline`, `fill`, `bgcolor`, `barcolor`, `alertcondition` — all **record-only**; nothing is rendered. `plotarrow` and `plot.linestyle_dashed/dotted/solid` missing. |
| Requests (`src/eval/request.rs`) | **Implemented (provider contract)** | All 10 implemented `request.*` names route through `RequestProvider` (default `NoopRequestProvider` → `na`); barmerge alignment for `security`, per-bar arrays for `security_lower_tf`, `FundamentalKind` scalars, `seed`. `footprint` is `na` (host_dependent). Both engines. |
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

**Totals: 416 / 942 names implemented (44.2%); 0 stubs; 379 missing, 25 host_dependent, 122 out_of_scope. 942 = 416 + 0 + 379 + 25 + 122. `parity/gaps.json` is the authoritative machine-readable classification; `parity_manifest.py --check` enforces it.**

Counting includes PYNE's namespace tokens where the engine registers the same namespace (e.g. bare `ta`, `strategy`); the engine's own extras (e.g. `ta.stdev.p`, `hline.style_*`, the `shape`/`location`/`size`/`text`/`display`/constant namespaces, which PYNE folds at compile time and never registers) are not counted. The four registered-but-unimplemented entries above count as supported; treat them as missing in practice.

| Namespace / group | PYNE | Engine | Missing |
|---|---:|---:|---:|
| `<bare>` (PYNE bare aliases) | 240 | 115 | 125 |
| `ta` | 165 | 43 | 122 |
| `strategy` | 94 | 35 | 59 |
| `matrix` | 74 | 0 | 74 |
| `array` | 68 | 32 | 36 |
| `box` | 31 | 0 | 31 |
| `label` | 28 | 25 | 3 |
| `table` | 26 | 24 | 2 |
| `color` | 25 | 25 | 0 |
| `math` | 25 | 25 | 0 |
| `line` | 23 | 18 | 5 |
| `str` | 19 | 19 | 0 |
| `timeframe` | 15 | 15 | 0 |
| `plot` | 14 | 14 | 0 |
| `polyline` | 14 | 0 | 14 |
| `input` | 13 | 13 | 0 |
| `map` | 11 | 0 | 11 |
| `request` | 11 | 10 | 1 |
| `footprint` | 9 | 0 | 9 |
| `ticker` | 9 | 0 | 9 |
| `volume_row` | 8 | 0 | 8 |
| `linefill` | 6 | 0 | 6 |
| `chart` | 5 | 0 | 5 |
| `alert` | 3 | 0 | 3 |
| `log` | 3 | 0 | 3 |
| `syminfo` | 2 | 2 | 0 |
| `runtime` | 1 | 1 | 0 |

Namespaces not listed in the table (`hline`, `shape`, `location`, `size`, `text`, `display`,
`xloc`, `yloc`, `extend`, `position`, `format`, `currency`, `barstate`) are not registered as
PYNE *builtins* either — PYNE folds them at compile time — so they contribute zero to the
942. The engine implements them (e.g. `barstate.*` 7 flags, `timeframe.*` 15 members,
open-ended `currency.*`) and they are not counted in the supported total above.

Slice 31a (2026-11-30, cherry-picked `a11ad50`) added 67 bare v3/v4 aliases for existing builtins (`sma`→`ta.sma`, `tostring`→`str.tostring`, `security`→`request.security`, …), moving them from `out_of_scope` to `implemented`; the aliases for not-yet-implemented targets stay `out_of_scope` (128) and flip when the targets land.
Slice 31b (2026-11-30, cherry-picked `6956a87`) added the six bare legacy indicators `ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev` (PYNE bare technical indicators with no namespaced form) — **interpreter-only**: the IR has no `legacy.*` lowering (unknown-function error, never a wrong value). PARITY counts them implemented; IR parity is pending.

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

### Deliberately absent, by group (not exhaustive of individual names)

- **Drawing/object model**: `box.*` (32), `polyline.*` (14), `linefill.*` (6), `chart.point.*` (5), `array.new_box/line/label/table/polyline/chart.point/*new*`, `label.set_point`, `line.set_first/second_point` — the engine has no chart-point or box model. `line.fill`, `line.all`, `label.all`, `table.all`, `table.merge_cells`, `line.copy`, `label.copy`, `table.copy` also absent.
- **Data-window/derived data**: `map.*` (11), `matrix.*` (74) — no map/matrix values exist.
- **Request**: all 10 remaining members implemented in 29h (`security`, `security_lower_tf`, `dividends`, `earnings`, `splits`, `financial`, `quandl`, `economic`, `currency_rate`, `seed`) via a host `RequestProvider` contract (default: `NoopRequestProvider` → `na`). `request.footprint` stays absent (no footprint object model). No network/IO of any kind in the engine itself.
- **Order flow**: `footprint.*` (9), `volume_row.*` (8) — absent.
- **Tickers/symbols**: `ticker.*` (9: `heikinashi`, `kagi`, `linebreak`, `modify`, `pointfigure`, `renko`, `standard`) — absent; `syminfo.*` is static host defaults (`AAPL`), not a live symbol source.
- **Logging/alerts**: `log.*` (incl. `log.error`), `alert()` and `alert.freq_*` — absent (host-dependent, Phase 6); `alertcondition` is recorded but never fires. `runtime.error` is implemented (raises a spanned `EvalError`).
- **Bare v3/v4 aliases** — implemented for every namespaced builtin that exists (67 aliases in slice 31a: `sma`, `rsi`, `stdev`, `tostring`, `security`, …). The remaining 122 remain `out_of_scope` until their target namespaced builtin ships (e.g. `adx`, `kama`, `percentrank`); 2 are `missing` (`offset`, `max_bars_back`) and 1 is `host_dependent` (`alert`).
- **Bare legacy indicators** (`ao`, `apo`, `aroon`, `bb_pct`, `cmo`, `dev`, slice 31b) — **interpreter-only**. The interpreter resolves them (`legacy.*` tags dispatched after `ta.*`) with full tests; the IR has no `legacy.*` lowering, so `ao(...)` in the IR is an unknown-function error, never a wrong value. IR lowering for `legacy.*` is pending (out of scope for slice 31b).
- **`ta.*`** — 43 of 165 present: `sma ema rma stdev stdev.p highest lowest change mom crossover crossunder cross barssince valuewhen rising falling atr tr rsi highestbars lowestbars wma bb bbw macd stoch dmi supertrend kc kcw linreg vwma alma swma sar pivotlow pivothigh cum roc dema tema hma cci willr`.
  Missing 122, including **standard technical indicators** (`adx`, `kama`, `mfi`, `obv`, `vwap`, `percentrank`, `variance`, `ta.bb_pct` (the bare `bb_pct` is implemented as a legacy indicator), `kcw`…) and **a large PYNE-specific extension library** (`*_signal`, `*_score`, `smart_money_flow`, `fear_greed_index`, `gamma_levels`, …). Supporting the PYNE extension library is **not** committed scope; supporting the standard Pine v6 `ta.*` surface is the honest gap.
- **`strategy.*`** — implemented: `entry`, `close`, `close_all`, `exit`, `order`, `cancel`, `cancel_all` (market orders), `position_size`, `position_avg_price`, `equity`, `netprofit`, `openprofit`, `closedtrades`, `opentrades`, `wintrades`, `losstrades`, `initial_capital`, `account_currency`, declaration constants (`long/short/cash/fixed/percent_of_equity/avg_price_*`, `oca.*`, `direction.*`, `commission.*`). Missing: all trade-detail accessors (`closedtrades.*`/`opentrades.*` ~35), aggregate diagnostics (`avg_trade*`, `grossprofit*`, `netprofit_percent`, `max_drawdown*`, `max_runup*`, `leverage`, `margin_liquidation_price`, `max_contracts_held_*`, `eventrades`), sizing/risk (`risk.*` 6 members, `default_entry_qty`), conversion (`convert_to_account/symbol`), `qty_percent`/`limit`/`stop` on `strategy.entry`, and `trail_*` on `strategy.exit` — all hard errors with spans, never silent misbehavior.
- **`array.*`**: missing `abs`, `binary_search*`, `concat`, `every`, `fill`, `first`, `includes`, `indexof`/`lastindexof`, `last`, `percentile_*`, `percentrank`, `range`, `reverse`, `slice`, `sort(+indices)`, `some`, `standardize`, `variance`, object-typed constructors (`new_box/label/line/table/polyline/chart.point/*new*`).
- **`input.*`**: missing `input.enum`, `input.price`, `input.session`, `input.symbol`, `input.text_area` (`src/eval/builtins.rs:2556`).
- **Declarations**: `input.price` etc. — same; script declarations `indicator/study/strategy/library` parse and are recorded, not executed.
- **`plot` family**: recording only; `plot.linestyle_*` constants absent; `plotarrow` absent; multi-format styles accepted-but-unvalidated are stored verbatim.
- **`runtime.error`**: implemented (raises a spanned `EvalError`).

## Missing features (engine level, not builtin-by-builtin)

1. **`request.*` data**: implemented via `RequestProvider` (see module docs) — but there is no production provider in-tree (hosts wire one; tests use a mock). Without a provider every request is `na`. `security_lower_tf` is untested against real LTF data; HTF resampling of arbitrary expressions (PYNE's HTF re-eval) is not implemented (field strings and same-symbol passthrough only).
2. **Strategy exits**: no stop/limit/trailing orders, no `qty_percent` entry sizing, no bracket OCA engine, no commission/slippage/margin application (declaration kwargs are recorded, never applied), no `strategy.risk.*`, no per-trade detail accessors. `max_bars_back` etc. not modeled.
3. **Collections beyond arrays**: no maps, no matrices (Pine v6 has both; PYNE implements both).
4. **Drawing objects**: no box/polyline/linefill/chart.point; drawing records are recorded but there is no renderer (by design — host concern), and no `max_*_count` GC.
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
| `request.footprint` — no footprint object model, always `na` | `src/eval/request.rs` (`call_footprint`); classified `host_dependent` in `parity/gaps.json` |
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
| No `matrix`, `map`, `box`, `polyline`, `linefill`, `chart.point`, `footprint`, `volume_row` | no implementation anywhere under `src/` |
| `alert` / `alert.freq_*` / `log.*` absent | no implementation under `src/` |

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
| `cargo test` (default features) | **2154 passed, 0 failed, 0 ignored** |
| `cargo test --all-features` | **2225 passed, 0 failed, 3 ignored** (all 3 are `#[ignore]` timing gates: `parallel_scaling_100x10k`, `phase7b_probe_3x3_10k_bars`, `phase7c_probe_3x3_10k_bars`) |
| `cargo test --all-features --test jit_strategy_parity` (×3 after fix) | 5 passed each |
| `./scripts/verify.sh all` | exit 0 — 5 steps passed, 1 skipped (no typecheck command configured) |

Before the test-only mutex fix, one `--all-features` run observed `jit_strategy_parity` fail with `left: 2, right: 1` (see "Verification"). The failure was a shared-counter race, not a JIT defect.

## Top follow-ups (suggested cards, not started)

1. **Strategy remainder**: stop/limit/trailing exits, trade-detail accessors, risk sizing, commissions/slippage/margin (`order`/`cancel`/`cancel_all` done in 30a).
2. **`request.footprint`**: implement the footprint/`volume_row` object model (Phase 6) or scope it out explicitly; everything else in `request.*` shipped in slice 29h.
3. **`ta.*` standard-indicator gap** (`adx`, `kama`, `mfi`, `obv`, `vwap`, …) — pick the TradingView-documented v6 set. (`cum`/`roc` landed in 29a; `dema`/`tema`/`hma`/`cci`/`willr` in 29i.)
4. **`array.*` completion**: `sort/sort_indices/slice/range/indexof/lastindexof/binary_search/every/some/concat/reverse/percentile_*`, `abs`.
5. ~~**`str.*` tail**~~ — done in slice 29a (`format_time`, `join`, `pos`, `repeat`, `trim`, `match` literal-only).
6. ~~**`input.*` tail**~~ — done in slice 29c (`enum`, `price`, `session`, `symbol`, `text_area`).
7. **Drawing**: decide on `chart.point` + `box`/`polyline`/`linefill` or explicitly drop them from the public surface; `*.all`/`*.copy` are cheap wins.
8. **`map`/`matrix`**: big-ticket items; gate on a product decision (they are real Pine v6 surface).
9. **`alert()` + frequency gating**, `log.*`. (`runtime.error` landed in slice 29a.)
10. **Parser**: `enum` declarations; **IR**: `enum`, `export type`, for-in destructuring, `array<T>` element checking.
11. **Smoke corpus** re-run once `/tmp/pyne-libs` (or a checked-in corpus manifest) is available; pin the corpus in-repo or in CI.
12. **Flaky global-state pattern**: audit other `jit_stats()`/process-global counters under parallel tests (`alloc` counters are already isolated per-binary).

## Maintenance

Update this file in the same change that moves any row of the module table or builtin counts. Re-run `cargo test --all-features` and refresh the counts. Do not widen a row to "Implemented" without naming the tests that prove it.
