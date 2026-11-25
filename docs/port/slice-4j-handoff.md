# Slice 4j handoff — plot family (recording stubs), request.security stub, library/export registration

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 4k prep)
card: pyne-rust slice 4j: plot family + request stub + library/export registration
objective: the Pine plot family as recording stubs (values captured per bar, nothing rendered), a `request.security` stub, and `library`/`export` registration — enough for headless/test runs of typical Pine scripts.
artifacts:
  - src/eval/plots.rs — `PlotRecord`, `PlotKind`, `LibraryInfo`, `ExportRecord`, arg validation, `library`, `request.security`
  - src/eval/mod.rs — `eval_bars_full` (`EvalOutput { values, plots, library, exports }`), `eval_bars` now a wrapper; `export` on function/type/variable registers instead of erroring; import error names slice 5
  - src/eval/builtins.rs — `request` namespace (`security` only)
  - tests/eval_plots.rs — 44 tests
  - GLOSSARY.md — `Plot record`, `Plot handle`, `Library export`

## Plot records

`eval_bars_full(script, bars) -> EvalOutput { values, plots, library, exports }`.
`eval_bars` is unchanged for existing callers (`Ok(eval_bars_full(..)?.values)`).

Each plot-family call records **one `PlotRecord` per execution** (per bar):

```rust
pub struct PlotRecord {
    pub kind: PlotKind,    // Plot | PlotShape | PlotChar | PlotCandle | PlotBar | HLine | Fill | BgColor | BarColor
    pub bar: usize,        // bar index of the call
    pub handle: usize,     // index into the run's plot vector
    pub title: Option<String>,   // positional or named `title`, if given
    pub values: Vec<Value>,      // positional arguments, verbatim (series stay series)
    pub options: Vec<(String, Value)>, // named arguments, validated, in written order
}
```

- Handles are per-run `usize` indices into the run's plot vector. `plot*`/`hline`/`fill` return them as `Int`.
- `eval_bars_full` unboxes output `values` as before (series → float, na → `na`); `plots` keep rich values.
- `bgcolor`/`barcolor` return `na` (Pine returns void). `library()` returns `na`.

## Semantics and validation (all errors carry spans)

- Arity: too many positional args → error ("`plot` takes at most 6 positional argument(s)…" per signature). Missing required → error naming the missing argument.
- Named args: unknown name → error listing the allowed names; duplicates a positional → error; wrong type → error naming the argument and expected type. Positional fills by parameter order (`plot(close, "title", #ff0000, 2)` = title/color/linewidth).
- Type checks: `title` must be a string; `linewidth`/`offset`/`show_last`/`step` must be integral (`2.0` ok, `2.5` rejected); `join`/`trackprice`/`editable`/`fillgaps` must be bool; `style`/`location`/`linestyle`/`size`/`display`/`format`/`scale` accept int or string; `text`/`char` must be strings; `plotchar` `char` must be exactly one character.
- `values` keeps positional args verbatim including a positional `title`; `options` keeps named args; `title` is lifted from either.
- `fill(h1, h2, …)`: both handles must be `Int`, within the run's recorded plots, and reference only `plot`/`plotshape`/`plotchar`/`plotcandle`/`plotbar`/`hline` records (i.e. `Plot`/`HLine` kinds). Out-of-range or wrong kind → span error.
- `plotshape`/`plotchar` accept `text`, `location`, `show_last`, `size`; `plotcandle` requires the four OHLC args; `plotbar` like candle minus wick/border colors; `hline(price, …)` requires a number-ish price (`int`/`float`/series/`na`).
- `request.security(symbol, timeframe, expression, gaps?, lookahead?, currency?, ignore_invalid_symbol?, calc_bars_count?)`: validates types (symbol must be string, timeframe string-or-int) then returns a **series of na** (the same site-keyed mechanism as derived series, so `x[1]`, `nz(x, …)` etc. all work). It does NOT fetch anything. Every other `request.*` member errors with: `unknown member 'request.<name>' (only 'request.security' is supported; it is a stub that returns an na series)`.
- `library("name", shorttitle?, overlay?, format?, scale?, explicit_plot_zorder?)`: records at most one `LibraryInfo` per run. The statement re-executes every bar, so an identical re-declaration is tolerated; a different second declaration errors ("may only be declared once per script").
- `export` on a function/type/variable declaration registers `ExportRecord { name, kind }` in the run output (deduped; the statement re-executes per bar). `export` on anything else (e.g. attribute target) errors. **Enums are still not supported** (`enum is out of scope`) — nothing new.
- `import` remains an error: "import resolution is out of scope (slice 5) …".

## Not done / known limits

- No rendering, no color math beyond storing the literal (`#rrggbb` passes through as `Value::Color`; `color.*` constants and `color.new(...)` are not in the evaluator yet).
- `display`/`style` etc. are validated only to int-or-string, not against Pine's constant tables.
- `library`/`export` check nothing about library structure (no `@version` gate, no per-file uniqueness beyond the one-per-run rule).
- Plots recorded on erroring bars are discarded (the whole run aborts on error, as before).
- `request.security` does not consume its `expression` for anything — no history alignment, no gaps handling; always na.
- `barstate.isfirst` gating of plots, `force_overlay`, `display` bitmask semantics: not interpreted.

## 4k / 5 boundary

- **4k** (proposed): remaining `ta.*` — `highestbars`, `lowestbars`, `wma`, `bb*`, `macd`, `stoch`, `dmi`, `linreg`, `kc`, `kcw`, `kcw dev`… whatever the signed-off 4k card lists; nothing in this slice touches them.
- **5**: real `import` resolution (library registry, namespace binding, circular detection), chart hosting/rendering of plot records, real `request.*` data plumbing, input UI, library packaging.

## Verify (2026-11-25)

    cargo fmt --check                         # clean
    cargo clippy --all-targets -- -D warnings # clean
    cargo test                                # 629 tests green (44 in tests/eval_plots.rs)
    python3 scripts/eval_golden.py --check    # OK_eval_goldens cases=169
    python3 scripts/builtin_golden.py --check # OK_builtins_goldens cases=135
    python3 scripts/ast_dump.py --check       # OK_ast_dumps fixtures=30
    ./scripts/verify.sh all                   # all passed (5 passed, 1 skipped)
