# Bundle Update Log

## 2026-11-24

- **Initialized**: Created the OpenOrchestrate setup, project scaffold, hooks,
  and knowledge bundle.

## 2026-11-25

- **Slice 3a (unparser, expressions)**: `pyne::unparse` prints the expression subset;
  oracle is `dump(parse(unparse(ast))) == dump(ast)`.
- **Slice 3b (blocks, annotations, full corpus)**: block/INDENT synthesis (4 spaces),
  `if`/`else if`/`else`, `for to|in`, `while`, `switch`, `once`, function/type/enum
  blocks, `export`, annotation emission at every position the AST stores them.
  Parser fix: annotations now attach across the whole tree (nested blocks included),
  matching PYNE's statement collector; previously nested `//@variable` was dropped.
- **Slice 4a (scalar evaluator)**: `pyne::eval` — `Value` (int/float/bool/str/color/na), `Env` scope stack, `eval_expr`/`eval_stmt`/`eval_script`, `EvalError`. Oracle: PYNE `literal_eval`; `scripts/eval_golden.py` generates `tests/golden/eval/scalar.tsv` (169 cases, 163 checked + 6 `unsupported_by_pyne` bitwise). Control flow, calls, member access, series: out (4b/4c).
- **Slice 4b (control flow)**: `if`/`elif`/`else` (statement and expression), `for … to/by` (inclusive, dynamic bounds re-evaluated per iteration, default ±1 step), `while`, `switch` (subject/no-subject/default/multi-value arms/block arms), `once` (per eval call), `break`/`continue` (span errors outside loops), block scoping via `push_scope`/`pop_scope`, 1M-iteration step guard.
- **Slice 4c (functions + tuples)**: `Value::Function`/`Value::Tuple`; call frames parent to global (caller locals invisible); defaults evaluate in callee frame after binding (PYNE-compatible); 256-deep call guard; arity/duplicate/unknown-arg errors with spans; tuple destructuring (arity-exact, `=`/`:=`), nested targets rejected by parser.
- **Slice 4d (builtins)**: `math.*`, `str.*`, `na`/`nz`, `input.*` scalar builtins; namespace resolution as values; 135-case PYNE-derived golden (131 checked; 4 unsupported-by-pyne pinned by unit tests); divergences documented (pow/exp → na on domain error, string→number operands coerced or `EvalError`, half-even rounding via exact-decimal formatting).
- **Slice 4e (UDTs)**: `Value::Type`/`Object`/`BoundMethod`; `Point.new(...)` construction (fresh defaults per construction, missing-no-default → na); fields read/write (`p.x`, both `=` and `:=`); methods registered at top level (typed `self` wins over untyped); reference semantics via `Rc<RefCell<…>>`; field/method same-name → method wins on access (PYNE order); constructor arity/unknown-arg errors; export on types still rejected.
- **Slice 4f (arrays)**: `Value::Array` (unified the 4c tuple value) with reference semantics; subscripts (`x[i]` read/write, negative wrap, OOB→na/pad); `for … in` with snapshot semantics; `array.*` namespace builtins (new/from/size/get/set/push/pop/clear/remove/insert/copy/sum/avg/min/max); `.copy()` on arrays and UDTs (shallow); collection/qualifier annotations accepted as no-ops.
- **Slice 4k (remaining ta core)**: `ta.highestbars`/`ta.lowestbars` (offset 0/negative, ties rightmost, na-skipping, 1-arg high/low default), `ta.wma` (full-window, na-blocked), `ta.bb`/`ta.bbw` (SMA ± mult·population-stdev bands; bb returns tuple), `ta.macd` (EMA(fast)−EMA(slow), signal = EMA of macd, tuple output; na until slow EMA and `signal`-many macd samples seed). Multi-output ta calls return `Array`; memo clones arrays per bar. 32 tests in tests/eval_ta_extra.rs.
- **Slice 4j (plot family + request/export stubs)**: `plot/plotshape/plotchar/plotcandle/plotbar/hline` record `PlotRecord`s (handle, bar, title, verbatim args, validated named args) and return int handles; `fill(h1, h2)` validates both are plot/hline handles; `bgcolor`/`barcolor` record + return na; `request.security` is a validating stub returning an `na` series; `library()`/`export` register in `EvalOutput` (`library`, `exports`); `eval_bars_full` returns values+plots+library+exports. No rendering anywhere; import still a slice-5 error. 44 tests in tests/eval_plots.rs.
- **Slice 4i (user-series history)**: derived series everywhere an operand is a series — absolute-bar-indexed shared buffers keyed by `(start,end)` span, NaN-padded per bar, last-write-wins per slot; `x[1]` works on any series (incl. call results and subscripts); aliases share buffers; `var`/`varip` persist a scalar snapshot of a series (never the series object); bool series → 1.0/0.0 unboxed at the boundary; `nz`/`na` are series-aware; output unboxes series recursively; loop last-write-wins. 35 tests in tests/eval_series_history.rs.
- **Slice 4h (ta.* core + per-call-site state)**: `ta.sma/ema/rma/stdev/stdev.p/highest/lowest/change/mom/crossover/crossunder/cross/barssince/valuewhen/rising/falling/atr/tr/rsi` + `input.source`; `BarSession.ta` keyed by call span with a per-bar memo; `barN:`-prefixed errors; divergences vs PYNE documented (stdev biased default, cross, barssince, valuewhen); 42 tests in tests/eval_ta.rs.
- **Slice 4g (series/bar loop)**: `eval_bars` runs a script once per `Bar`; OHLCV/`time`/`bar_index`/`barstate.isfirst|islast` seeded per bar; `Series` values carry `current` + `history`; `close[n]` subscript reads history (OOB → na, negative → na); scalar contexts coerce to current value; `var`/`varip` persist across bars keyed by declaration span (global scope only); errors carry `bar N:` prefix.
