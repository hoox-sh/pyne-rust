# Slice 4l handoff — remaining `ta.*` (stoch, dmi, supertrend, kc/kcw, linreg, vwma, alma, swma)

from: oo-rust
to: oo-checker (review), oo-spec-2 (next slice)
card: pyne-rust-slice-4l-tail-remainin-84101aa2
objective: the last nine `ta.*` builtins, behavior-identical to the PYNE Python SoT (bar-mode incremental kernels), with tests, IR parity coverage and proof.
artifacts:
  - src/eval/ta.rs — `TaState` variants `Stoch`, `Dmi` (boxed `DmiLeg`/`AdxLeg`), `Supertrend`, `Kc`, `Linreg`, `Alma`, `Vwma`, `Swma`; `RmaSeed` (PYNE `_rma_state_step`); dispatch arms; `TA_MEMBERS` extended
  - tests/eval_ta_tail.rs — 50 tests (oracle-derived expectations, na-window cases, arity/type errors, multi-output destructure, memo/independence)
  - tests/ir_series.rs — `ta_extra_parity` battery extended to the 9 new tags
  - tests/ir_parity_full.rs — `CASES_EVAL_TA_EXTRA` extended (new valid + error cases)
  - okf/log.md — slice entry
  - no GLOSSARY change (no new domain terms; reuses TA state / call site / multi-output ta.* vocabulary)

## Function table

All follow the 4h/4k rules: state keyed by call-site span, per-bar memo, na propagates, multi-output returns `Array` of `Float`/`Na` (supertrend direction is `Int`), output boundary unboxes series. Series args must be series; lengths must be integral (`Int`/integral `Float`, bool rejected unless noted).

| Function | Output | Warm-up | Formula / na rule |
| --- | --- | --- | --- |
| `ta.stoch(length)` · `ta.stoch(kLength, dPeriod)` · `ta.stoch(source, high, low, length)` | Float | `length` bars | `%K = 100·(c − ll) / (hh − ll)` over the high/low window; na in window or na source → na; `hh == ll` → **50.0**. 2-arg form: both args must be period-like; `dPeriod` accepted and **ignored** (PYNE returns %K only). Length < 1 → na (not an error). 1/2-arg forms read `close`/`high`/`low` from the bar context. |
| `ta.dmi(diLength, adxSmoothing)` (2-arg) | `[+DI, −DI, ADX]` | DI: bar `di_len`; ADX: bar ≈ `2·adx_len` | Wilder. Bar 0 → DM = 0 (DI leg) / na (ADX leg). TR unseeded → both DI na; ADX reports **0.0** (not na) until `n ≥ adx_len` and its TR-RMA is seeded, then RMA of DX, `DX = 100·\|+DI−−DI\| / (+DI + −DI)` (denom 0 → 0). ATR = 0 → DI 0.0; ATR na/unseeded → DI na. Legacy 4-arg `(high, low, close, length)`: `adxSmoothing := di_len`. Any period < 1 or non-integral → `[na, na, na]` (PYNE soft-na). Wrong arity → span error. |
| `ta.supertrend(factor, atrPeriod)` (2-arg) | `[supertrend, direction]` | ATR after `atrPeriod` bars | PYNE "simplified" (not the TV ratchet): `mid = (h+l)/2`, `direction = −1` if `close ≥ mid` else `+1`; `supertrend = mid − factor·ATR` if up else `mid + factor·ATR`. ATR na → `atr = 0` → band collapses to mid. 2-arg factor must be int/float non-bool; 4-arg legacy `(high, low, length[, mult])` (mult defaults 3.0). `atrPeriod < 1` → span error. |
| `ta.kc(source, length, mult)` · legacy `(high, low, close, length[, mult])` | `[middle, upper, lower]` | bar `length−1` | `middle = EMA(source, length)` (SMA-seeded); ATR = RMA of TR **using the source as the ATR close leg** (context `high`/`low` for the 3-arg form); `upper/lower = middle ± mult·ATR`. Warm-up: atr not seeded → band width **0** (upper == lower == middle), not na. Middle na → all three na. `mult` default 1.0 (legacy); non-numeric mult → span error (see divergences). |
| `ta.kcw(source, length, mult)` | Float | same | `upper − lower`; na while kc is na. Independent call-site state (its own kc kernel), same as PYNE's inner call. |
| `ta.linreg(source, length)` · `(source, length, offset)` | Float | `length` bars | OLS over the window; **skip-na with compressed x** (`x = 0..n-1` over valid samples); `< 2` valid → na; `length < 2` → na; result at `x = n−1−offset`. `offset`: int/integral float (trunc toward 0); na → 0; else span error. |
| `ta.vwma(source, length)` · `ta.vwma(length)` · `ta.vwma(source, volume, length)` | Float | `length` bars | `Σ(src·vol) / Σ(vol)`; any na in src **or** vol window → na (eviction-tracked na counter); `Σvol == 0` → na. 1-arg form: source = `close`, volume = context. 3-arg: a period-like 2nd arg means "context volume". Missing volume context → span error. |
| `ta.alma(source, length)` · `(source, length, offset, sigma)` | Float | `length` bars | `w_i = exp(−(i−m)² / 2s²)`, `m = offset·(length−1)`, `s = length/sigma` (sigma = 0 → uniform weights); normalized. na in window → na. Defaults: offset **0.85**, sigma **6**. Defaults apply for na/non-numeric offset/sigma (PYNE silent-default, kept deliberately). `length < 1` → na (not an error). |
| `ta.swma(source)` | Float | 4 bars | `(x0 + 2·x1 + 2·x2 + x3) / 6` over the last 4 bars; na in window → na. One-arg only. |

## Oracle method

Expected values were generated with the PYNE SoT at the repo pin
(`pynescript`, read-only), driving the **bar-mode incremental kernels**
(`_pine_bar_mode = True`, `_pine_ta_incremental = True`, fresh
`_ta_inc_state` per run, `_ta_call_i` reset per bar, `current_series` fed
cumulatively per bar). Fixture: close `[10,20,30,40,35,15,25,30]`, high = close+1.5,
low = close−1.5, volume `[100…800]`. na-window cases use `x = bar_index == 4 ? na : …`
(or a passing `hh/ll/xx` series for the 4-arg forms), matching what Pine scripts can express.
Two oracle subtleties were pinned by direct state inspection: (1) PYNE na is Python
`None`, not float NaN — a float NaN in a source list poisons `_vwma_inc_update`'s
running sums permanently (not replicated; we treat NaN as na like everywhere else);
(2) `_rma_state_step` pre-seed na → skip, post-seed na → hold previous value;
`_atr_inc_update` instead returns na for the whole bar. DMI/KC pin these exactly.
All 50 Rust tests assert the oracle values (±1e-6).

## Divergences (all deliberate)

1. **Two RMA kernels coexist on purpose.** The 4h kernels (`ema/rma/atr/rsi/macd`)
   keep their documented contract (na in → na out, state frozen). The *new*
   dmi/dmi-adx/kc/supertrend kernels use a new `RmaSeed` that mirrors PYNE
   `_rma_state_step` exactly (pre-seed na skipped; post-seed na holds previous).
   With finite OHLC bars (always true under `eval_bars`) the two agree; they
   differ only on na-laced 4-arg/source inputs, where the new kernels match
   PYNE bar-for-bar (verified against the probes above).
2. **kc/supertrend ATR na bars**: PYNE `_atr_inc_update` returns na for the whole
   bar without stepping its RMA. Implemented as `step_skip_nan`; `ta.atr` itself is
   unchanged (4h semantics).
3. **kc `mult`**: PYNE silently coerces a non-numeric `mult` to 1.0 (bool excluded).
   We span-error (bool/string/other). `na` → NaN multiplier (bands na), matching
   PYNE's `float(nan)` path. No `useTrueRange` exists anywhere in PYNE — kc always
   uses True Range. The 3-arg source is *also* the ATR close leg (context
   `high`/`low` only) — passing `hl2` etc. changes the ATR accordingly, as in PYNE.
4. **dmi**: ADX reports **0.0** during warm-up (PYNE behavior), DI is na until the
   ATR seeds (bar `di_len`); 4-arg legacy sets `adxSmoothing := diLength`. na in a
   current-bar OHLC → DI leg coerces to 0.0 (computes a real bar), ADX leg skips
   (na DM → RMA hold); a na *previous* bar skips both. These are PYNE's exact
   asymmetries, pinned by tests.
5. **stoch** `%K`-only output (no %D anywhere — PYNE's 2-arg form discards dPeriod).
6. **alma**: na/non-numeric `offset`/`sigma` silently take the defaults (0.85/6.0)
   — PYNE behavior kept; bool offset/sigma accepted (Python bool ⊂ int).
   `sigma == 0` → uniform weights (PYNE incremental path). `length < 1` → na.
7. **linreg**: `offset` na → 0 (PYNE); other non-integral offsets: PYNE `int()`
   truncates toward zero — we do the same for float, reject strings (span error).
8. **Three-arg `ta.kc` with non-period-like arg 2** is a span error; PYNE would
   fall back to the legacy form with `length = 20`. The silent 20 is a footgun;
   erroring beats surprising 20-period bars.
9. **vwma** requires the `volume` series for 1/2-arg forms (span error outside
   `eval_bars`); there is no volume-less fallback to SMA (PYNE's full-recompute
   fallback never runs in bar mode).
10. PYNE's full-recompute vs incremental kernels were not cross-checked for every
    function (e.g. stoch full-path tolerates na windows differently); we port the
    **incremental (bar-mode)** semantics, which is what PYNE's Runtime executes.
11. Golden harness has no ta cases (literal_eval is scalar-only); IR parity
    batteries (`tests/ir_series.rs`, `tests/ir_parity_full.rs`) carry the IR-side
    coverage. No goldens were added or regenerated.

## Out of scope

wpr/cci/roc/sar/stoch-smooth (other slices), `ta.adx` standalone, `request.*`, `import`.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 1040 passed, 0 failed
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    ./scripts/verify.sh all                   # 5 passed, 1 skipped (typecheck: not configured)

IR coverage: `tests/ir_series.rs::ta_extra_parity` and `tests/ir_parity_full.rs::eval_ta_extra_battery` now exercise all nine tags (including error cases); the IR reuses the interpreter's `ta::call`, so no IR-specific implementation was needed.
