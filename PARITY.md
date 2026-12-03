# PYNE parity — completion audit

**Status (2026-12-03): complete — 942/942.** All PYNE 0.7.6 registered builtin
names are implemented: **0 missing**, **0 stubs**, **0 out-of-scope**, and
**0 host-dependent**. Every namespace is at 100%. This file records the
completion state and the behavioral limits that remain; it is not a missing-name
list.

- SoT: the PYNE Python package (`pynescript` 0.7.6,
  `BuiltinEvaluator._build_builtin_map()` — 942 registered builtins) and its
  ANTLR grammar. Where this engine and PYNE disagree, that is a bug or a
  documented deliberate divergence (see **Known divergences**).
- Machine-checked classification: `parity/gaps.json`, gated by
  `scripts/parity_manifest.py --check` (wired into `scripts/verify.sh`).
- Implementation roadmap: `IMPLEMENTATION-PLAN.md`.

## Headline numbers

| Metric | Value |
|---|---|
| PYNE 0.7.6 registered builtins | **942** |
| pyne-rust implemented | **942 of 942 — 100%** |
| Missing | **0** |
| Stubs | **0** |
| Out of scope | **0** |
| Host-dependent | **0** |
| `ta.*` | **165 of 165** |
| `strategy.*` | **94 of 94** |
| `map.*` / `matrix.*` | **11 of 11** / **74 of 74** |
| `request.*` | **11 of 11** (host `RequestProvider`) |
| Test suite | default **3,154 passed / 0 failed / 0 ignored**; `--all-features` **3,234 passed / 0 failed / 3 ignored** (opt-in timing gates) |
| Golden builtin corpus | `tests/golden/eval/builtins.tsv` — **244** rows |
| Smoke corpus | last recorded **19/20** (2026-11-30); one failure is a Markdown document; durable corpus **19/19** |

## Verification

Run 2026-12-03 on this checkout:

```text
cargo test                          → 3154 passed; 0 failed; 0 ignored
cargo test --all-features           → 3234 passed; 0 failed; 3 ignored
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

## Maintenance

Update this file in the same change that moves a registry count or a known
divergence. Re-run `cargo test --all-features` and refresh the counts. Do not
reintroduce a missing-name section: registry coverage is complete.
