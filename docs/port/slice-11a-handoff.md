# Slice 11a handoff — `line.*` drawing objects (new/delete/set_*/get_* + records)

from: oo-rust
to: oo-checker (review)
card: pyne-rust slice 11a: line.* drawing objects (new/delete/set_*/get_* + records)
status: Ready for Review (not Done)

## What shipped

The `line.*` drawing-object model from the SoT
(`pynescript/src/pynescript/ast/evaluator/builtins/drawing.py`, `line`
handlers), ported as a recorder — like the plot family, **no rendering, no
chart backend**. One record per `line.new`, mutated in place by
`set_*`/`delete`, exposed as `EvalOutput.lines`. Interpreter and IR share
the implementation (`src/eval/lines.rs`); IR `CallDyn` routes `line.*` tags
and `GetAttr` shares `namespace_member`, so both engines behave identically.

### Surface

- `line.new(x1, y1, x2, y2, xloc?, extend?, color?, style?, width?)` →
  returns a per-run integer **line handle** (the record's index). Named args
  bind by name (`line.new(x1=time, y1=10.0, ...)`, the 028 shape). Defaults:
  `xloc=bar_index`, `extend=none`, `color=#000000`, `style=solid`, `width=1`.
  Endpoints must be int/float/bool/`na` (series snap to their current value —
  PYNE `_snapshot_scalar`). `xloc`/`extend`/`style` are validated against
  the supported sets; `width` must be integral (integral floats accepted);
  `color` is stored verbatim (`na` allowed).
- `line.delete(id)` → `na`; flags the record `deleted` (kept in the vec).
- Set: `set_x1/y1/x2/y2`, `set_xy1/xy2`, `set_xloc`, `set_extend`,
  `set_color`, `set_width`, `set_style`. All return `na` (Pine void) and bump
  `updated_bar`.
- Get: `get_x1/y1/x2/y2` return the stored scalars; `get_price(id, x)`
  linearly interpolates between `(x1,y1)` and `(x2,y2)` (`x1 == x2` → `y1`;
  any na input → na; extrapolates beyond the segment, like PYNE).
- Constants (both engines): `xloc.bar_index|bar_time`, `extend.none|left|right|both`
  (values are the member suffix, per PYNE `base.py`), `line.style_solid|dashed|dotted|arrow_left|arrow_right`
  (values `solid|dashed|dotted|arrow_left|arrow_right`; PYNE has no explicit
  `line.style_*` table — values follow Pine v6, documented divergence).
- Errors, always with a span: unknown/deleted/out-of-range/na/non-int handle
  in any `line.*` call; unknown named argument; wrong types; bad constant;
  arity violations. Unknown members (`line.copy`, `line.all`,
  `line.set_first_point`, `line.set_second_point` — needs `chart.point.*`)
  error with the supported list.

### Record model (`EvalOutput.lines`)

```rust
pub struct LineRecord {
    pub handle: usize,      // == index into EvalOutput.lines
    pub bar: usize,         // bar the line.new ran on
    pub updated_bar: usize, // bar of the last set_*/delete; == bar until touched
    pub x1: Value, pub y1: Value, pub x2: Value, pub y2: Value,
    pub xloc: String,       // "bar_index" | "bar_time"
    pub extend: String,     // "none" | "left" | "right" | "both"
    pub color: Value,       // verbatim
    pub style: String,      // "solid"|"dashed"|"dotted"|"arrow_left"|"arrow_right"
    pub width: i64,
    pub deleted: bool,      // record kept after delete
}
```

Populated in both engines via `BarSession.lines`; both `EvalOutput`
construction sites pass it through. Rendering/`max_lines_count` GC are host
concerns and were not ported (PYNE caps deletions-oldest-first at 50; this
engine keeps every record — documented divergence).

### Files

- `src/eval/lines.rs` (new) — module docs list every divergence.
- `src/eval/plots.rs` — `parse_args` required-arg rule fixed (a required
  parameter supplied **by name** now counts as supplied; previously only
  positionals counted, so `plot(series=close)` and all-named `line.new(...)`
  called with named args errored spuriously); `parse_args`/`OptKind`/
  `ParamSpec`/`p`/`handle_int` now `pub(crate)`.
- `src/eval/mod.rs` — `mod lines`, `pub use lines::LineRecord`,
  `BarSession.lines`, `EvalOutput.lines`, `xloc`/`extend`/`line` globals,
  `line.*` dispatch, `pub(crate) lines_call`/`is_line_tag` for the IR.
- `src/eval/builtins.rs` — `namespace_member` arms for `xloc`/`extend`/`line`.
- `src/ir/lower.rs` — `GLOBAL_SEEDS` gains the three namespaces.
- `src/ir/vm.rs` — `Op::CallDyn` routes `line.*` tags to `lines::call`.
- `src/ir/mod.rs` — `EvalOutput` construction passes `lines`.
- `tests/eval_lines.rs` (new, 31 tests) — records, per-bar recording, series
  snapshots, cross-bar handle persistence via `var`, handles as values
  (arrays, function args), delete semantics, unknown/deleted/na handles in
  every entry point, constants (interp+IR), error spans, interpreter/IR
  record parity incl. error-message parity, 028-shaped named-args script.
- `GLOSSARY.md` — new Drawing vocabulary: **Line record**, **Line handle**.
- `okf/log.md` — slice entry.

### Divergences from PYNE (all documented in `src/eval/lines.rs`)

1. `line.new` takes the Pine v6 / card positional order (`xloc, extend,
   color, style, width`); PYNE's Python handler reads the positional tail as
   `color, width, style, extend`. Named args unaffected.
2. Unknown/deleted handles error with a span everywhere (PYNE silently
   no-ops `set_*`/`delete`, returns `None` from `get_*`).
3. `set_*` returns `na` (Pine void); PYNE returns the `Line` object.
4. Series endpoints are snapped at call time (PYNE compile-path
   `_snapshot_scalar` behavior), never stored live.
5. Constants are validated (xloc/extend/style/width); PYNE stores verbatim.
6. No `max_lines_count` GC; no `line.copy`/`line.all`/`set_first_point`/
   `set_second_point` (no `chart.point.*`); `line.delete` keeps the record
   with `deleted: true`.
7. `width` must be integral; `na` width is an error (PYNE stores `na`).
8. `color` is stored verbatim including `na`.

### 028 status

Baseline (re-measured on unmodified HEAD): **13/20** in the local smoke corpus.
After this slice: **13/20** — `028_str_grid_bot_simulator.pine` advanced from
`bar 0: undefined name 'line' (at 107:24)` to `bar 0: subscripting int is out
of scope (slice 4g) (at 107:61)`, i.e. the `line` gap is closed and the
remaining blocker is `time[1]` (history subscript on the seeded scalar-Int
`time` global — the 7j-family covers tracked bindings created by assignment,
not engine-seeded globals). That is a separate card, not this one. No other
script moved; timings parity-gated identically.

### Gate

`cargo fmt --check` clean; `cargo clippy --all-targets -- -D warnings`
clean; `cargo test` — **1497 passed**; `./scripts/verify.sh all` — see card
proof. No commit, no push.

## Delegation note (for oo-checker)

Delegated by oo-rust to oo-checker per the Ready-for-Review flow. What the
reviewer should check: record shape in `src/eval/lines.rs` vs this doc,
the `EvalOutput.lines` addition, IR parity tests (`ir_parity_*` in
`tests/eval_lines.rs`), the `parse_args` named-required fix (a behavior
change shared with `plot`/`hline`/etc.), and the smoke delta
(13/20 → 13/20; `028` advanced from `undefined name 'line'` to the
`subscripting int` boundary at the `time[1]` in its 107:61 GridLines call).

Proofs on the card (oo proof ledger): `44e5e382` `./scripts/verify.sh all`
(expect "all passed", executed ok), `03a0a579` `cargo test --test eval_lines`
(expect "31 passed", executed ok), and `d053debc` `cargo test` whose
*assertion string* was mis-specified by me ("1497 passed" matches no single
line of cargo's per-binary output; exit code 0, suite fully green). The
first and third cover the gates; the middle is kept for transparency.

Note: `cargo test` total = **1497 passed** (1466 prior + 31 new
`tests/eval_lines.rs`). `./scripts/verify.sh all` green (fmt, clippy
-D warnings, okf, golden artifacts, tests). Untracked changes are the whole
slice; no commit, no push, per card.
