# Glossary

How pyne-rust names things. Read this before naming a module, route, event,
state, or command — and add a term here in the same change that coins it.

Format: **Term** — one line. _Avoid:_ the near-synonym that causes drift.

<!-- oo:glossary-seed — delete this marker once every TODO below is filled in. -->

## Project terms

- **TODO** — replace this with the first domain term the team coins. _Avoid:_ TODO.
- **pyne-rust** — pyne-rust project
- **Product** — TODO: what the product slice owns, and what it never does.
- **Engineering** — TODO: what the engineering slice owns, and what it never does.

<!-- oo:glossary:begin -->
## Port vocabulary

Terms for the pyne-rust port. Use these exactly.

- **Source of truth (SoT)** — the pynescript Python package and its ANTLR grammar. The Rust port follows it, never leads it; divergence is a bug in Rust, not "an improvement". _Avoid:_ reference implementation (ambiguous).
- **Slice** — a numbered, gate-checked delivery unit of the port (1a contract, 1b lexer, 2 parser+AST, …). Each slice has one acceptance gate. _Avoid:_ phase, milestone.
- **Golden token dump** — the checked-in JSON array `tests/golden/lexer/<fixture>.json` holding PYNE's lexer output for a fixture (`type`, `text`, `line`, `column`, `channel`). Regenerated only via `scripts/lexer_golden.py --write`. _Avoid:_ snapshot, fixture tokens.
- **Parity stream** — the full ordered token stream — all channels, hidden and comment included, EOF included — compared element-for-element between PYNE and the Rust lexer. _Avoid:_ token list, token dump.
- **AST dump (golden)** — the single-line `pynescript.ast.helper.dump()` output for a fixture; the Rust parser must reproduce it byte-for-byte. Regenerated only via `scripts/ast_dump.py --write`. _Avoid:_ snapshot, tree print.

## Strategy vocabulary

- **Strategy result** — the `StrategyResult` attached as `EvalOutput.strategy` when a script declares `strategy(...)`: closed trades, per-bar equity curve, and final aggregates. `None` for indicators/libraries. _Avoid:_ backtest report, broker state.
- **Trade record** — one closed (or partially closed) leg: entry/exit bar, time, price, signed profit, ids. Market orders fill at the **next** bar's open (PYNE). _Avoid:_ fill, execution record.
- **Equity curve** — one mark-to-market point per bar (`initial_capital + netprofit + openprofit`, mark = bar close). _Avoid:_ net curve, balance history.
- **Exit bracket** — the stop/limit (or profit/loss) pair placed by one `strategy.exit` call as a single OCA-cancel group: the first leg to fill cancels its sibling; both legs target the same quantity. _Avoid:_ TP/SL pair, bracket order (unparameterized), OCA group.

## Drawing vocabulary

- **Line record** — one recorded `line.new` drawing object for a run: handle, creation bar, last-mutation bar, snapshotted `x1`/`y1`/`x2`/`y2` (series snapshot at call time, like PYNE `_snapshot_scalar`), `xloc`/`extend`/`style`, `width`, verbatim `color`, and a `deleted` flag. `set_*`/`delete` mutate the record in place; deleted lines keep their record. Exposed as `EvalOutput.lines`; rendering is a host concern. _Avoid:_ line object, drawing (ambiguous with the whole family).
- **Line handle** — the per-run integer `line.new` returns; indexes the run's line table inside `EvalOutput.lines`. Valid only within the run; accepted anywhere an int works (arrays, arithmetic, assignments). Not to be confused with the handle's *value*. _Avoid:_ line id (Pine's term is fine, but never use bare `id` without `line`), plot handle (that is `EvalOutput.plots`).
- **Label record** — one recorded `label.new` drawing object for a run: handle, creation bar, last-mutation bar, snapshotted `x`/`y` anchor, coerced `text`/`tooltip`, `yloc`, verbatim `color`/`textcolor`/`border_color`, validated `style`/`textalign`/`textvalign`/`border_style`/`xloc`, `size` (int points or verbatim string), the text_* / border_* extras, `force_overlay`, and a `deleted` flag. `set_*`/`delete` mutate the record in place; deleted labels keep their record. Exposed as `EvalOutput.labels`; rendering is a host concern. _Avoid:_ label object, drawing (ambiguous with the whole family).
- **Label handle** — the per-run integer `label.new` returns; indexes the run's label table inside `EvalOutput.labels`. Valid only within the run; accepted anywhere an int works (arrays, arithmetic, assignments). Not to be confused with the handle's *value*. _Avoid:_ label id (Pine's term is fine, but never use bare `id` without `label`), line handle.

## Benchmarking vocabulary

Terms for the benchmark harness. Use these exactly.

- **Bench harness** — `pyne-bench` (`src/bin/pyne-bench.rs`): runs a corpus of `.pine` files over a bar series and reports per-script timings. Timing is not correctness: results are only emitted after the parity gate passes. _Avoid:_ perf test, benchmark suite.
- **Parity gate** — the rule that no timing output is emitted unless every runnable script's per-bar values match the baseline within tolerance (default `0`, overridable with `--tol`). On the first divergent bar the harness prints the script, bar index, and both values, exits non-zero, and withholds all timing numbers. _Avoid:_ golden gate, diff check.
- **Echo baseline** — a baseline that runs this engine and echoes its per-bar values (`pyne-bench emit`); used by harness tests to exercise the parity path end to end. It is not evidence of correctness against any other engine. _Avoid:_ mock engine, reference build.
- **Baseline command** — the opaque, user-supplied executable the parity gate invokes as `<cmd> --script <file> --bars <file>`; it must print `{"values":[...]}` (one JSON value per bar, `null` for na) to stdout. The harness never names or embeds an engine; the baseline is a black box. _Avoid:_ reference engine, oracle (too strong for a pass/fail gate).

## Engineering vocabulary

Shared ground for humans and seats, adapted from the codebase-design skill.
Use these terms exactly; do not substitute near-synonyms.

- **Module** — anything with an interface and an implementation. Scale-agnostic: a function, a package, or a tier-spanning slice. _Avoid:_ unit, component, service.
- **Interface** — everything a caller must know: the signature plus invariants, ordering constraints, error modes, required configuration. _Avoid:_ API, signature (both too narrow).
- **Implementation** — what sits behind the interface. _Avoid:_ guts, internals.
- **Depth** — leverage at the interface: how much behaviour a caller exercises per unit of interface learned. A deep module hides a lot behind a small interface.
- **Seam** — where you can alter behaviour without editing in that place; the location where an interface lives. _Avoid:_ boundary (overloaded with bounded context).
- **Adapter** — a concrete thing that satisfies an interface at a seam. _Avoid:_ wrapper, shim.
- **Leverage** — what callers get from depth.
- **Locality** — what maintainers get from depth: change, bugs, and verification concentrate in one place.
- **Deep module** — small interface, large implementation. The default goal.
- **Shallow module** — the interface is nearly as complex as the implementation; complexity leaks to every caller. _Avoid:_ pass-through helpers.

- **TA state** — per-call-site mutable state held by `ta.*` builtins (window buffers, seeds, previous values), keyed by call-site span inside the run's `BarSession`; created lazily on first evaluation, freed when the run ends. Bar-keyed memo of the last computed value makes repeat evaluation in one bar free of state drift. _Avoid:_ indicator instance, ta context.
- **Call site** — the syntactic call expression node a callee resolves to (identified by its span start). Two calls with identical function and arguments at different source positions are distinct call sites with independent TA state. _Avoid:_ invocation counter, call counter (PYNE's per-bar counter scheme we deliberately did not port).
- **Tracked scalar binding** — a simple-name binding of an `Int`, `Float` or `Bool` (`x = 0.0`, `n = 0`, `b = bar_index > 0` with a scalar test) in bar-loop code: every assignment to the name writes through to a per-variable, bar-indexed history buffer keyed by the declaring statement's span, so `x[1]` reads the variable's own history even across rebindings (`x := expr`), and the history keeps the binding's type (int stays int, bool stays bool). String scalars are not tracked; `var`/`varip` stay scalar snapshots; augmented assignment writes through but never starts tracking. _Avoid:_ float series (not every float expression is a series), implicit series (this is the scoped, per-name form of "all values are series"). Supersedes the 7j-c term *tracked float binding*.

## Licensing vocabulary

- **dual-license** — the repository is offered under two licenses: `AGPL-3.0-or-later` for open-source use, or a commercial license from the copyright holder for proprietary embedding. Declared once in `Cargo.toml` as `AGPL-3.0-or-later OR LicenseRef-Commercial` and explained in [`LICENSING.md`](LICENSING.md). _Avoid:_ multi-license, relicense.
- **LicenseRef-Commercial** — the SPDX identifier for the commercial license described in [`LICENSING.md`](LICENSING.md). It is a document-local `LicenseRef-` identifier, not a registered SPDX license id, so it only resolves together with that definition. _Avoid:_ proprietary license, commercial license id.

## Maintaining this file

1. Coin the term in code and here in the same change.
2. One line per term; link the doc that owns the detail instead of growing entries.
3. If this file and the code disagree, one of them is wrong — fix it in the same change.
4. Reviewers: flag domain terms that appear without an entry here.
<!-- oo:glossary:end -->
- **Unparse** — the AST → text direction of the port: emit Pine source from an AST. Every node type that exists must either render correctly or fail with `UnparseError`; silent wrong output is a bug. _Avoid:_ pretty-print, codegen (implies evaluator).
- **Round-trip** — `dump(parse(unparse(parse(src)))) == dump(parse(src))`. The dump-level equality is the contract; text equality is not required. _Avoid:_ round-trip stability (too weak).
- **Value** — a scalar runtime value in the evaluator (`Value`): `int`, `float`, `bool`, `str`, `color` (`#rrggbb`), or `na`. Colors are a distinct variant, not a bare string. _Avoid:_ object, cell, cell-value.
- **Environment** — the evaluator's scope stack (`Env`): one global scope plus nested block scopes pushed/popped explicitly (`push_scope`/`pop_scope`). `define` binds in the innermost scope, `assign` finds the nearest existing binding, `get` reads nearest-first. _Avoid:_ context, namespace, symbol table.
- **EvalError** — the evaluator's single error type; carries a message and the source `Span` when the failure is tied to a node. Out-of-scope constructs (calls, member access, control flow, …) raise it naming the node — never a silent wrong value. _Avoid:_ runtime exception, runtime error.
- **Flow** — internal control-flow signal threaded through the evaluator (`Value` / `break` / `continue`); uncaught ones become `EvalError` at the `eval_stmt`/`eval_script` boundary. _Avoid:_ exception (it is not one; it is a value).
- **Step guard** — the 1,000,000-iteration cap on `for`/`while`; exceeding it raises `EvalError` instead of hanging (PYNE stops silently at the same count; we stop loudly). _Avoid:_ timeout (no wall clock involved).
- **Function value** — a first-class callable produced by a `FunctionDef` (`Value::Function`). Registered under the function's name; callable through any binding of that value. _Avoid:_ closure (there is no capture yet — frames chain to the global scope).
- **Function table** — `Module.functions`: the dense `Vec<Function>` a compiled module carries. Each entry stores the compiled code, param metadata and a `Rc<FunctionDef>` proto used for identity dispatch at call sites (`Value::Function(Rc)` is matched against the table by pointer equality). `call_sites` records each call's argument descriptors (positional vs named). _Avoid:_ symbol table, function registry.
- **Synthetic constructor** — the per-`type` hidden function the IR builds at registration: one parameter per field (defaults included), body is just `MakeObject`. `CallDyn` routes `Point(...)` / `Point.new(...)` to it; error messages say `field argument(s)` and `for type \`T\``; absent fields default, never error. _Avoid:_ auto-constructor, implicit ctor.
- **Bound builtin** — `Value::BoundBuiltin(recv, tag)`: a builtin with a receiver already attached; calling it prepends `recv` as the first argument (`x.copy()` → `array.copy(x)`). Same kernels as namespace calls. _Avoid:_ method, closure.
- **Bar context** — the per-run `Env` the IR VM carries while executing a bar in `eval_bars_ir`: shared `BarSession` (ta state, series sites, persist map), the bar's index/total, chart timeframe and previous bar's `time` (all via `BarMeta`) and the bar-seeded OHLCV series globals. `BarMeta` carries `index`, `total`, `timeframe` (chart timeframe, e.g. `"D"`, `"4H"`, `"15"`) and `prev_time` (epoch seconds of the previous bar, `None` on bar 0; feeds `timeframe.change`, since `time` itself is a scalar). Callers pick the chart timeframe via `eval_bars_with_timeframe` / `eval_bars_full_with_timeframe` / `eval_bars_ir_with_timeframe` (default `"D"`). The scalar path passes a headless context instead (no bar info, same session-sharing rule). _Avoid:_ bar state (that's `BarMeta`), session.
- **Chart timeframe** — the `timeframe.*` period the bars are interpreted at, chosen per run via the `timeframe` argument of `eval_bars_full_with_timeframe` (default `"D"`; empty/whitespace → `"D"`). Normalized once (`trim`, empty → `"D"`), then carried in `BarMeta` and surfaced through the `timeframe.*` namespace (`timeframe.period` keeps the as-passed string, `main_period`, `multiplier`, and the `isintraday`/`isdaily`/`isweekly`/`ismonthly`/`isseconds`/`isinseconds`/`isminutes`/`ishours`/`isdwm` flags). PYNE derives these via `_period_flags` (bare `D`/`W`/`M` and `1D`/`1W`/`1M` resolve on the calendar; numeric `60+` means hours; minutes are numeric-only). _Avoid:_ resolution, interval, `timeframe.period` as an alias for the whole namespace.
- **Timeframe bucket** — the alignment rule for `timeframe.change`: `true` on the first bar of a new period. Bare `D`/`W`/`M` (and `1D`/`1W`/`1M`) bucket on the UTC calendar (proleptic Gregorian ordinal for days, ISO week-number for weeks, `year * 12 + month` for months); every other timeframe uses a fixed-width bucket (`floor(t / in_seconds)`). Bar times are epoch seconds; values `≥ 1e11` are read as milliseconds (PYNE `_normalize_time_ms`). The port has no time-zone source, so calendar buckets are UTC always (PYNE's own fallback when `syminfo.timezone` is unset). Bar 0 is always a new period; an unusable timeframe or missing bar time yields `false`, never an error. _Avoid:_ session, calendar bucket (the D/W/M half only), period id.
- **Call frame** — the scope created per call: a frame whose parent is the *global* scope, not the caller's frame, so callees see globals + params + locals but never the caller's locals. Depth-guarded at 256 (`MAX_CALL_DEPTH`). _Avoid:_ activation record, stack frame (rust jargon).
- **Tuple value** — an ordered heterogeneous value produced by `[a, b, …]` literals; in the evaluator and the IR it is a `Value::Array` (reference-semantics `Rc<RefCell<Vec<Value>>>`) consumed by destructuring `[a, b] = expr` (arity-exact) or passed whole into calls. _Avoid:_ list, array (those are the series-like 4d/4f collections).
- **Namespace** — a builtin namespace value (`math`, `str`, `input`); resolving `ns.member` yields a `Builtin` or constant. User bindings shadow namespaces. _Avoid:_ module, object (both imply more than a lookup table).
- **Builtin** — a pure scalar function value (`Value::Builtin`) such as `math.abs`. Namespaces and builtins are values, so they can be stored, passed around and called later; they are resolved by name, not by identity. _Avoid:_ native function, intrinsic, extern.
- **Type value** — a UDT as a first-class value (`Value::Type`): the thing `Point` evaluates to. Callable as a constructor (`Point(...)` / `Point.new(...)`). _Avoid:_ class, prototype.
- **Object** — a live UDT instance (`Value::Object`). Reference semantics: binding and passing copy the reference, not the fields. _Avoid:_ struct (no layout semantics), entity.
- **Bound method** — a `Value::BoundMethod` pairing a `method` definition with its receiver; calling prepends the receiver as the first parameter (`self`). Methods win over same-named fields on attribute access (PYNE order). _Avoid:_ closure, monkey-patch.
- **Array value** — `Value::Array`: Pine's one collection (`[1, 2]` literals, `array.from`, `array.new`). Reference semantics (`Rc<RefCell<_>>`): aliasing a binding aliases the array; `array.copy`/`arr.copy()` is the shallow escape hatch. _Avoid:_ tuple (retired — the tuple value was unified into this), list (means Python lists).
- **Subscript** — `arr[i]` / `arr[i] = v`: negative indices wrap, out-of-bounds reads yield `na`, out-of-bounds writes grow the array with `na` padding. Distinct from UDT member access and from history `[]` (series, slice 4g). _Avoid:_ index operator, history operator.
- **Bar** — one OHLCV bar (`Bar`): `open`, `high`, `low`, `close`, `volume` (f64) and `time` (i64 epoch). `eval_bars(script, bars)` runs the script once per bar. _Avoid:_ candle, period.
- **Series** — a column of values across bars, current bar plus history (`Series { current, history }`). Scalar contexts coerce to the current value; `close[1]` reads one bar back. _Avoid:_ series buffer, ring buffer (storage detail).
- **History** — the `series[n]` read: `0` = current bar, `1` = previous bar, `n > available` or negative → `na`. Every series carries history — the OHLCV columns and every derived series (see below). Plain scalar expressions are not series. _Avoid:_ lookback, backpressure.
- **Derived series** — a series produced by an expression rather than a name: any expression with a series operand (`close * 2`, `ta.sma(close, 2)`, `close > 12`, `close[1] + 1`) evaluates to a `Series` with its own per-bar history. Aliases share the buffer; `x[1]` works on aliases, on subscript results, and on function results. _Avoid:_ computed series, virtual series.
- **Dynamic series index** — a history subscript whose offset is itself a series (`close[n]` with `n = bar_index % 3`, or `close[ta.highestbars(2)]`): the offset is read at the current bar only, float offsets truncate toward zero, `na`/non-finite offsets read `na`, and negative or out-of-range reads are `na`. Works for series history and array subscripts (arrays keep Python-style negative wrap). _Avoid:_ dynamic offset, runtime index.
- **Series buffer** — the span-keyed `Rc<RefCell<Vec<f64>>>` behind a derived series: absolute bar-indexed slots (`NaN` = `na`), padded with `NaN` up to the current bar at every bar start. Keyed by the expression's full span `(start, end)`; written once per evaluation (last write wins within a bar). _Avoid:_ ring buffer, sliding window.
- **Multi-output ta.*** — `ta.bb`/`ta.macd` return a tuple (an `Array` value), e.g. `[middle, upper, lower]` / `[macd, signal, hist]`. Destructure (`[m, s, h] = ta.macd(...)`) or subscript (`x = ta.macd(...); x[0]`). Each element is `Float` or `na`; `na` until the relevant window/EMA seeds. _Avoid:_ multiple return values, out-params.
- **IR** — the compiler's intermediate form (`ir::Module`): `Instr { op, a, b, c, span }` over a stack machine, plus const/span/string tables. Lowered from the AST, verified, then executed by the VM. _Avoid:_ bytecode, bytecode object (it is a data structure, not a payload).
- **Site key** — the dense per-function u32 id of an expression site that produces or consumes series state (currently `span.start` in the interpreter; the IR will assign deterministic ids). Keying state by span/id is what makes derived series, ta.* state and memoization stable across calls. _Avoid:_ call id, site index.
- **Frame** — one function activation in the VM (`base` into the value stack, callee index, return pc). The IR uses explicit frames like the interpreter's `Env` frames (globals + locals; no caller-local capture). _Avoid:_ stack frame (rust jargon), activation.
- **Jump patch** — the lowering technique of emitting a placeholder jump (`Jump(u32::MAX)`) and back-patching the real target once the target's code position is known; used for forward (`if`, `else`, loop exits) and backward (loop headers) edges. _Avoid:_ patch-up, goto fixup.
- **Loop signal** — the `Break`/`Continue` markers routed to the innermost loop's exit/continue label during lowering; unmatched signals are compile errors (`break outside of a loop`). In the VM they are plain jumps — no runtime token. _Avoid:_ break exception, LoopBreak exception.
- **Verifier** — the IR pass (`ir::verify`) that checks span presence, operand ranges, jump bounds and stack-depth consistency across all CFG edges before any code runs; a failure is a compiler bug, not a user error. _Avoid:_ validator, linter.
- **Persisted variable** — a `var`/`varip` declaration; its value survives across bars, keyed by declaration span. Initialized on first execution, never re-initialized on later bars. _Avoid:_ static variable.
- **Plot record** — one recorded call of a plot-family function (`plot`, `plotshape`, `plotchar`, `plotcandle`, `plotbar`, `hline`, `fill`, `bgcolor`, `barcolor`): kind, bar index, handle, title, verbatim positional values, validated named options. `eval_bars_full` returns all records in execution order. Not rendered; hosts consume the records. _Avoid:_ plot call, draw op.
- **Alert condition record** — one recorded `alertcondition(condition, title?, message?)` call: the bar index, the truthy-coerced boolean condition, and the `title`/`message` strings (both default `"Alert"`, both `na` → default). `eval_bars_full` returns all records in execution order as `EvalOutput::alerts`. Recording only — no frequency gating, no firing, no delivery; those belong to a host. _Avoid:_ alert event, alert fired, alert log.
- **Plot handle** — the integer a plot/hline call returns; indexes the run's plot records (`fill()` accepts two of them and nothing else). Handles are per-run, not stable across runs. _Avoid:_ plot id, line id.
- **Library export** — an `export` declaration recorded by evaluating a script: `export`ed functions, types and variable assignments register into `EvalOutput.exports` (kind Function/Type/Variable). The `library(...)` declaration itself is recorded once per run. A loaded library's exports bind through its namespace (`alias.member`); a library's own exports are not re-reported on the importing script's `EvalOutput.exports`. _Avoid:_ module, export entry.
- **Library import** — `import namespace/name/version [as alias]` resolved against local files only (slice 9a): each entry of `EvalOptions::library_paths` is searched as `<path>/<namespace>/<name>/<version>.pine`, first match wins; no registry, no network. Default alias is the library `name`. Duplicate alias bound to a *different* library is an error; re-binding the same library is idempotent. _Avoid:_ install, fetch, require.
- **Library module** — the loaded, cached representation of a `.pine` library (`library::LibraryModule`): namespace/name/version, source path, exported members in declaration order, and the frame-0 snapshot used to run exported functions in isolation (library-global `var` persists via the caller's session). One `Rc` per `(namespace, name, version)` per run. _Avoid:_ package, dependency.
- **Library search path** — an entry of `EvalOptions::library_paths` (CLI-style `--library-path` is not wired; the library call-sites are `eval_bars*_with_options`, `eval_script_with_options`, `eval_bars_ir_with_options`). Empty by default: imports error with "no library search paths configured". Querying and version-mismatch errors list what was searched and which versions exist. _Avoid:_ library path (ambiguous with a single path), package path.
- **Script declaration** — the `indicator(...)`/`study(...)`/`strategy(...)`/`library(...)` header call that names a script and sets its chart behavior. Recorded once per run in `EvalOutput.library` (field kept for back-compat; it carries *any* script declaration as a `LibraryInfo`: `script_type` — `study` records as `indicator` — `name` = title, resolved `overlay`, `options` = kwargs verbatim with positional sugar folded in). Unknown kwargs are accepted and stored, never rejected (PYNE parity); a conflicting second declaration in one run is an error. _Avoid:_ script header, script settings, config call.
- **Collection type** — a type annotation naming a collection kind (`array<int>`, `int[]`, `map<string, float>`, `matrix<float>`). Accepted and ignored at evaluation time (shape enforcement is the compiler slice). _Avoid:_ generic, template.
