# Slice 11c handoff — `table.*` drawing objects (new/cell/clear/delete + records)

from: oo-rust
to: oo-checker (review)
card: pyne-rust-slice-11c-table-drawin-a2789386 (pyne-rust slice 11c: table.* drawing objects)
status: Ready for Review (not Done)

## What shipped

The `table.*` drawing-object model from the SoT
(`pynescript/src/pynescript/ast/evaluator/builtins/drawing.py`, `Table` /
`TableCell` dataclasses and `_handle_table_*` handlers), ported as a recorder —
no rendering, no chart backend. One record per `table.new`, mutated in place
by `set_*`/`cell`/`clear`/`delete`, exposed as `EvalOutput.tables`.
Interpreter and IR share the implementation (`src/eval/tables.rs`); IR
`CallDyn` routes `table.*` tags and `GetAttr` shares `namespace_member`, so
both engines behave identically.

### Surface

- `table.new(position, columns, rows, bgcolor?, frame_color?, frame_width?,
  border_color?, border_width?, force_overlay?)` → per-run integer **table
  handle** (the record's index). `columns`/`rows` must be integers ≥ 1;
  `position` must be one of the nine `position.*` constants
  (`top_left|top_center|top_right|middle_left|middle_center|middle_right|
  bottom_left|bottom_center|bottom_right`, new `position.*` namespace seeded in
  both engines). Defaults (PYNE `Table` dataclass): `position=top_left`,
  `frame_color=#000000`, `frame_width=1`, `border_color=#000000`,
  `border_width=1`, `bgcolor=rgba(255,255,255,255)`, `force_overlay=false`.
- `table.cell(table_id, column, row, text?, width?, height?, text_color?,
  text_halign?, text_valign?, text_size?, bgcolor?, tooltip?,
  text_font_family?, text_formatting?)` — creates or updates the cell at
  `(column, row)`; only provided arguments touch the cell; repeated calls
  update in place. `column`/`row` are validated: integer, `0 <= column <
  columns`, `0 <= row < rows`, else an error with a span.
- `table.cell_set_text|text_color|bgcolor|border_color|border_width|width|
  height|text_halign|text_valign|text_size|text_font_family|text_formatting|
  tooltip(table_id, column, row, value)` — per-cell setters (PYNE
  `_table_cell_at` semantics: the cell is created when missing).
- `table.cell_get_text(table_id, column, row)` — `""` for a missing cell
  (PYNE behavior); errors on unknown/deleted handles.
- `table.clear(table_id)` — removes all cells;
  `table.clear(table_id, start_column, start_row, end_column, end_row)` —
  removes cells in the inclusive range (non-negative integer coords,
  `start <= end` required; partial ranges error).
- `table.delete(table_id)` → `na`; flags the record `deleted` (kept).
- Table-level setters (return `na`): `set_position` (validated against the
  nine `position.*` values), `set_bgcolor`, `set_border_color`,
  `set_border_width` (non-negative int), `set_frame_color`, `set_frame_width`.
- Constants (both engines): `position.*` (see above, values are the member
  name, mirroring `xloc`/`yloc`); `text.align_*`, `size.*`, color constants
  reused as-is.
- Errors (always with a span): unknown/deleted/out-of-range/na/non-int
  handle in every `table.*` entry point (PYNE silently no-ops); out-of-range
  or negative `column`/`row`; `columns`/`rows` < 1; non-bool `force_overlay`;
  unknown named argument; arity violations; constant violations naming the
  supported set.
- Not implemented (unknown-member error listing the supported set):
  `table.merge_cells`, `table.all`, any copy operation.

### Record model (`EvalOutput.tables`)

```rust
pub struct TableRecord {
    pub handle: usize,        // == index into EvalOutput.tables
    pub bar: usize,           // bar the table.new ran on
    pub updated_bar: usize,   // bar of the last set_*/cell/clear/delete
    pub position: String,     // one of the nine position.* values
    pub columns: usize,
    pub rows: usize,
    pub bgcolor: Value,       // verbatim
    pub frame_color: Value,
    pub frame_width: i64,
    pub border_color: Value,
    pub border_width: i64,
    pub force_overlay: bool,
    pub cells: Vec<CellRecord>,  // insertion order; clear() removes entries
    pub deleted: bool,        // record kept after delete
}

pub struct CellRecord {
    pub column: usize,
    pub row: usize,
    pub text: String,                 // str-coerced (na → "")
    pub text_color: Value,            // verbatim
    pub bgcolor: Value,               // verbatim
    pub border_color: Value,          // verbatim
    pub border_width: i64,            // default 1
    pub width: Option<Value>,         // None until set; Int after set
    pub height: Option<Value>,
    pub text_halign: String,          // default "align_left"
    pub text_valign: String,          // default "align_top"
    pub text_size: Value,             // "auto" (Str) or points (Int)
    pub text_font_family: String,     // default "default"
    pub text_formatting: String,      // default ""
    pub tooltip: String,              // default ""
}
```

Populated in both engines via `BarSession.tables`; both `EvalOutput`
construction sites pass it through. Cell defaults follow PYNE's `TableCell`
dataclass (bare `left`/`top` mapped onto the engine's `text.align_*` values,
same mapping labels apply to PYNE's `"center"` → `align_center`).
Rendering/`max_tables_count` GC are host concerns and were not ported (PYNE
caps and evicts oldest; this engine keeps every record — documented
divergence, same policy as lines/labels).

### Files

- `src/eval/tables.rs` (new) — module docs list every divergence.
- `src/eval/mod.rs` — `mod tables`, `pub use tables::{CellRecord, TableRecord}`,
  `BarSession.tables`, `EvalOutput.tables` (+docs), `table`/`position`
  globals, `table.*` dispatch, `pub(crate) tables_call`/`is_table_tag`.
- `src/eval/builtins.rs` — `namespace_member` arms for `position` and `table`
  (functions → Builtin tags; unknown members error with the supported list).
- `src/ir/lower.rs` — `GLOBAL_SEEDS` += `table`, `position` (appended;
  existing slot indices unchanged).
- `src/ir/vm.rs` — `Op::CallDyn` routes `table.*` tags to `tables::call`.
- `src/ir/mod.rs` — `EvalOutput` construction passes `tables`.
- `tests/eval_tables.rs` (new, 45 tests) — records, per-bar bars, defaults,
  positional (`table_cell_set_width(t, 0, 0, 80)` shape) and named
  (`table_id=…`, 013 shape) argument binding, cell create/update/clear
  semantics incl. partial/inverted range errors, delete semantics,
  `var`-persisted tables, handles as values, constants (interp+IR),
  error parity both engines, 013-shaped integration snippet.
- `GLOSSARY.md` — new Drawing vocabulary: **Table record**, **Table handle**.
- `okf/log.md` — slice entry.

### Divergences from PYNE (all documented in `src/eval/tables.rs`)

1. **Column-then-row everywhere.** `table.cell`, `table.clear`, and every
   `cell_set_*`/`cell_get_text` use `(table_id, column, row, …)`. PYNE's
   first six cell handlers read `(row, column)` while its later ones read
   `(col, row)`, and PYNE's `table.clear` reads `(row, col)` — PYNE is
   internally inconsistent; the card's signature and the Pine v6 reference
   win. Named arguments bind by name either way (013 is unaffected).
2. Unknown/deleted/out-of-range handles error with a span everywhere (PYNE
   silently no-ops `set_*`/`clear`/`delete`, returns `None` from getters).
3. `column`/`row` out of `[0, columns/rows)` errors with a span (PYNE stores
   blindly). `columns`/`rows` must be integers ≥ 1 at `table.new`.
4. `table.clear` requires no range args (clear all) or all four
   (`start_column, start_row, end_column, end_row`); a partial range errors
   (PYNE clears everything when < 5 positional args). Inverted ranges error.
5. `set_*`/`cell_set_*` return `na` (Pine void); PYNE returns the `Table` /
   `TableCell` object.
6. Cell `text_halign`/`text_valign` validate against the full `text.align_*`
   set; defaults `align_left`/`align_top` (PYNE's bare `left`/`top` mapped
   onto the engine values, same mapping as labels). PYNE stores verbatim.
7. `size_dim`/cell `width`/`height`: non-negative integers, integral floats
   and bools normalize; PYNE stores raw values. Cell `border_width` and
   table `border_width`/`frame_width` are non-negative integers (PYNE `int()`
   casts but allows negatives).
8. Series arguments snapped at call time (PYNE `_snapshot_scalar`).
9. Colors stored verbatim including `na`.
10. No `max_tables_count` GC; `table.merge_cells`, `table.all`, copy are not
    implemented — they hit the unknown-member error listing the supported
    set. `table.delete` keeps the record with `deleted=true`.
11. `text_size` accepts a verbatim string or integral points (normalized to
    `Int`), mirroring label `size`; `na`/non-string/non-integral errors.

## 013 status

Baseline (re-measured before the change): 14/20, `013_lib_debugconsole.pine`
failing at `undefined name 'table' (at 19:23)`. After this slice: **still
14/20** — 013 advances to `member access on int is out of scope (at 40:19)`,
which is `text_size=size.normal` where the exported `init` parameter
(`int size=20`) shadows the `size` namespace. That is a name-resolution
matter far outside this slice's scope (fixing it means special-casing
namespace-vs-local shadowing), and 013 uses a library declaration whose full
compile+run path is covered elsewhere. The `table` gap itself is closed:
both engines parse, bind, and execute every `table.*` call in the script
(verified by `tests/eval_tables.rs` including the 013-shaped snippet). No
other script moved; parity gate pass. Remaining failures: 001/009
(library search paths), 013 (`size` shadowing), 028/106 (`subscripting
int`), 100 (lexer `{`) — all out of scope.

### Gate

`cargo fmt --check` clean; `cargo clippy --all-targets -- -D warnings`
clean; `cargo test` — **1574 passed** (45 new); `./scripts/verify.sh all` —
all passed (5 passed, 1 skipped). Smoke: `14/20` (unchanged), parity gate
pass. No commit, no push.

## Delegation note (for oo-checker)

Delegated by oo-rust to oo-checker per the Ready-for-Review flow. What the
reviewer should check: record model in `src/eval/tables.rs` vs this doc
(especially the column-then-row order divergence from PYNE and the
bounds-check errors), the `EvalOutput.tables` addition (both construction
sites), the IR `CallDyn` arm + `GLOBAL_SEEDS` additions, the 45-test suite
(`tests/eval_tables.rs`) including `ir_parity_*` and the 013-shaped
integration test, the GLOSSARY additions (**Table record**, **Table handle**),
and the smoke delta (14/20 unchanged; 013 advanced but is not fixed and is
not claimed to be).

Two expectation bugs I caught and fixed in my own tests during the slice
(not engine changes): the `force_overlay` type error is reported by
`parse_args` as `must be bool` (not by the downstream helper), and
`values` comparisons across engines need a non-`na` final value because
`Value::Na != Value::Na`.
