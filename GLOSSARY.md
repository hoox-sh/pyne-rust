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
- **Call frame** — the scope created per call: a frame whose parent is the *global* scope, not the caller's frame, so callees see globals + params + locals but never the caller's locals. Depth-guarded at 256 (`MAX_CALL_DEPTH`). _Avoid:_ activation record, stack frame (rust jargon).
- **Tuple value** — an ordered heterogeneous value (`Value::Tuple`), produced by `[a, b, …]` literals; consumed by destructuring `[a, b] = expr` (arity-exact) or passed WHOLE into calls. _Avoid:_ list, array (those are series-like 4d values).
- **Namespace** — a builtin namespace value (`math`, `str`, `input`); resolving `ns.member` yields a `Builtin` or constant. User bindings shadow namespaces. _Avoid:_ module, object (both imply more than a lookup table).
- **Builtin** — a pure scalar function value (`Value::Builtin`) such as `math.abs`. Namespaces and builtins are values, so they can be stored, passed around and called later; they are resolved by name, not by identity. _Avoid:_ native function, intrinsic, extern.
- **Type value** — a UDT as a first-class value (`Value::Type`): the thing `Point` evaluates to. Callable as a constructor (`Point(...)` / `Point.new(...)`). _Avoid:_ class, prototype.
- **Object** — a live UDT instance (`Value::Object`). Reference semantics: binding and passing copy the reference, not the fields. _Avoid:_ struct (no layout semantics), entity.
- **Bound method** — a `Value::BoundMethod` pairing a `method` definition with its receiver; calling prepends the receiver as the first parameter (`self`). Methods win over same-named fields on attribute access (PYNE order). _Avoid:_ closure, monkey-patch.
- **Array value** — `Value::Array`: Pine's one collection (`[1, 2]` literals, `array.from`, `array.new`). Reference semantics (`Rc<RefCell<_>>`): aliasing a binding aliases the array; `array.copy`/`arr.copy()` is the shallow escape hatch. _Avoid:_ tuple (retired — the tuple value was unified into this), list (means Python lists).
- **Subscript** — `arr[i]` / `arr[i] = v`: negative indices wrap, out-of-bounds reads yield `na`, out-of-bounds writes grow the array with `na` padding. Distinct from UDT member access and from history `[]` (series, slice 4g). _Avoid:_ index operator, history operator.
- **Bar** — one OHLCV bar (`Bar`): `open`, `high`, `low`, `close`, `volume` (f64) and `time` (i64 epoch). `eval_bars(script, bars)` runs the script once per bar. _Avoid:_ candle, period.
- **Series** — a column of values across bars, current bar plus history (`Series { current, history }`). Scalar contexts coerce to the current value; `close[1]` reads one bar back. _Avoid:_ series buffer, ring buffer (storage detail).
- **History** — the `series[n]` read: `0` = current bar, `1` = previous bar, `n > available` or negative → `na`. Only series values carry history; user scalars are not tracked (yet). _Avoid:_ lookback, backpressure.
- **Persisted variable** — a `var`/`varip` declaration; its value survives across bars, keyed by declaration span. Initialized on first execution, never re-initialized on later bars. _Avoid:_ static variable.
- **Collection type** — a type annotation naming a collection kind (`array<int>`, `int[]`, `map<string, float>`, `matrix<float>`). Accepted and ignored at evaluation time (shape enforcement is the compiler slice). _Avoid:_ generic, template.
