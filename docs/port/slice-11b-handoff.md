# Slice 11b handoff — `label.*` drawing objects (new/delete/set_*/get_* + records)

from: oo-rust
to: oo-checker (review)
card: pyne-rust slice 11b: label.* drawing objects (new/delete/set_*/get_* + records)
status: Ready for Review (not Done)

## What shipped

The `label.*` drawing-object model from the SoT
(`pynescript/src/pynescript/ast/evaluator/builtins/drawing.py`, `label`
handlers), ported as a recorder — like the plot/line families, **no rendering,
no chart backend**. One record per `label.new`, mutated in place by
`set_*`/`delete`, exposed as `EvalOutput.labels`. Interpreter and IR share
the implementation (`src/eval/labels.rs`); IR `CallDyn` routes `label.*` tags
and `GetAttr` shares `namespace_member`, so both engines behave identically.

### Surface

- `label.new(x, y, text, xloc?, yloc?, color?, style?, textcolor?, size?, textalign?, tooltip?, …)` →
  returns a per-run integer **label handle** (the record's index). Named args
  bind by name (`label.new(x=bar_index, y=low, text='Buy', ...)`). Defaults:
  `xloc=bar_index`, `yloc=price`, `color=#000000`, `style=label_center`,
  `textcolor=#000000`, `size="auto"`, `textalign`/`textvalign=align_center`,
  `text=""`, `tooltip=""`, `text_font_family="default"`, `text_formatting=""`,
  `border_color=rgba(0,0,0,0)`, `border_width=0`, `border_style=solid`,
  `force_overlay=false`. `x`/`y` must be int/float/bool/`na` (series snap to
  their current value — PYNE `_snapshot_scalar`). `size` is an int point count
  or a verbatim string (`size.auto` = `"auto"`); integral floats normalize to
  int. `text`/`tooltip` are `str`-coerced (`na` → `""`).
  Named-only extras accepted: `text_size` (wins over `size`, PYNE precedence),
  `text_halign` (loses to `textalign`, PYNE precedence), `text_valign`,
  `text_font_family`, `text_formatting`, `border_color`, `border_width`,
  `border_style`, `force_overlay`.
- `label.delete(id)` → `na`; flags the record `deleted` (kept in the vec).
- Set (all return `na`): `set_xy`, `set_x`, `set_y`, `set_text`,
  `set_textcolor`, `set_color`, `set_style`, `set_xloc`, `set_yloc`,
  `set_size`, `set_text_size` (both write the one `size` field),
  `set_textalign` ≡ `set_text_halign` (same field), `set_text_valign`,
  `set_text_font_family`, `set_text_formatting`, `set_tooltip`,
  `set_border_color`, `set_border_width`, `set_border_style`.
- Get: `get_x`, `get_y` (stored scalar verbatim), `get_text` (String).
- Constants (both engines): `yloc.price|abovebar|belowbar`,
  `label.style_label_up|label_down|label_left|label_right|label_center|none|
  xcross|cross|circle|square|diamond|flag|arrowup|arrowdown` (values are the
  suffix after `style_`; PYNE has the constants only implicitly — documented
  divergence, mirroring `line.style_*`). `size.*`, `text.align_*`, `xloc.*`
  reused as-is.
- Errors (always with a span): unknown/deleted/out-of-range/na/non-int
  handle in every `label.*` entry point; unknown named argument; wrong
  types; constant violations naming the supported set; arity violations.
  Unknown members (`label.copy`, `label.all`, `label.set_point` — needs
  `chart.point.*`) error with the supported list.

### Record model (`EvalOutput.labels`)

```rust
pub struct LabelRecord {
    pub handle: usize,      // == index into EvalOutput.labels
    pub bar: usize,         // bar the label.new ran on
    pub updated_bar: usize, // bar of the last set_*/delete; == bar until touched
    pub x: Value, pub y: Value,
    pub text: String,
    pub xloc: String,       // "bar_index" | "bar_time"
    pub yloc: String,       // "price" | "abovebar" | "belowbar"
    pub color: Value,       // verbatim
    pub style: String,      // label.style_* value
    pub textcolor: Value,   // verbatim
    pub size: Value,        // "auto" (Str) or points (Int)
    pub textalign: String,  // text.align_* (horizontal)
    pub textvalign: String, // text.align_top|align_center|align_bottom
    pub text_font_family: String,
    pub text_formatting: String,
    pub border_color: Value, // verbatim
    pub border_width: i64,
    pub border_style: String, // solid|dashed|dotted
    pub tooltip: String,
    pub force_overlay: bool,
    pub deleted: bool,      // record kept after delete
}
```

Populated in both engines via `BarSession.labels`; both `EvalOutput`
construction sites pass it through. Rendering/`max_labels_count` GC are host
concerns and were not ported (PYNE caps deletions-oldest-first at 50; this
engine keeps every record — documented divergence).

### Files

- `src/eval/labels.rs` (new) — module docs list every divergence.
- `src/eval/mod.rs` — `mod labels`, `pub use labels::LabelRecord`,
  `BarSession.labels`, `EvalOutput.labels` (+docs), `label`/`yloc` globals,
  `label.*` dispatch, `pub(crate) labels_call`/`is_label_tag` for the IR.
- `src/eval/builtins.rs` — `namespace_member` arms for `yloc` and `label`
  (functions → Builtin tags, `label.style_*` constants).
- `src/ir/lower.rs` — `GLOBAL_SEEDS` += `label`, `yloc` (appended; existing
  slot indices unchanged).
- `src/ir/vm.rs` — `Op::CallDyn` routes `label.*` tags to `labels::call`.
- `src/ir/mod.rs` — `EvalOutput` construction passes `labels`.
- `tests/eval_labels.rs` (new, 32 tests) — records, per-bar recording, series
  snapshots, cross-bar handle persistence via `var`, handles as values
  (arrays, function args), delete semantics, unknown/deleted/na handles in
  every entry point, constants (interp+IR), arity/named-arg/type errors,
  `set_size`/`text_size` precedence, `textalign`/`text_halign` aliasing,
  interpreter/IR record parity incl. error-message parity, 026-shaped script.
- `GLOSSARY.md` — new Drawing vocabulary: **Label record**, **Label handle**.
- `okf/log.md` — slice entry.

### Divergences from PYNE (all documented in `src/eval/labels.rs`)

1. `label.new` takes the Pine v6 positional order (`x, y, text, xloc, yloc,
   color, style, textcolor, size, textalign, tooltip`); PYNE's Python handler
   reads the positional tail as `xloc, yloc, color, textcolor,
   text_font_family, text_halign, text_valign, text_size, text_formatting,
   tooltip, style`. Named args unaffected.
2. Unknown/deleted handles error with a span everywhere (PYNE silently
   no-ops `set_*`/`delete`, returns `None`/`0` from `get_*`).
3. `set_*` returns `na` (Pine void); PYNE returns the `Label` object.
4. Series args snapped at call time (PYNE compile-path `_snapshot_scalar`).
5. Constants validated (`xloc`/`yloc`/`style`/`textalign`/`textvalign`/
   `border_style`); PYNE stores verbatim. `label.style_*` values are Pine v6
   names; PYNE has no explicit table.
6. Default `textalign`/`textvalign` is `align_center` (PYNE's `"center"`
   mapped onto the engine's `text.align_*` values).
7. `size` accepts int points or any string verbatim; integral floats → int;
   `na`/non-integral/non-string values error (PYNE stores anything).
8. `text`/`tooltip` are `str`-coerced (`na` → `""`, numbers stringified) —
   PYNE's `str(v or "")`.
9. No `max_labels_count` GC; no `label.copy`/`label.all`/`set_point` (needs
   `chart.point.*`); `label.delete` keeps the record with `deleted: true`.
10. Colors stored verbatim including `na`.

## 026 status

Baseline (re-measured with the previous build, 11a): last known 13/20,
`026_str_macd_plus_bb_plus_rsi.pine` failing at `undefined name 'label'`.
After this slice: **14/20** — **026 passes** (`ok`, median 57.97 ms over 500
synthetic bars; `label.new` with `style=label.style_label_up/down`,
`textcolor`, `size=size.small`). No other script moved; parity gate pass.
Remaining 6 failures: 001/009 (library search paths), 013 (`table`), 028 and
106 (`subscripting int`), 100 (lexer `{`). None are label-related; per the
card, out of scope.

### Gate

`cargo fmt --check` clean; `cargo clippy --all-targets -- -D warnings`
clean; `cargo test` — **1529 passed**; `./scripts/verify.sh all` — all
passed (5 passed, 1 skipped). Smoke: `14/20` (was 13/20), parity gate pass.
No commit, no push. Proofs on the card (oo ledger): `b38610e9`
`./scripts/verify.sh all` (expect "all passed"); `4952e289` `cargo test
--offline` (expect exit 0); `b2bac303` the smoke command with `--expect-exit 1
--expect "14/20 ok"` — `pyne-bench` exits 1 because the corpus contains 6
known-failing scripts (001/009 imports, 013 `table`, 028/106 subscript-int,
100 lex error); an earlier attach of the same command without `--expect-exit 1`
is kept on the ledger as a `fail` record (`95e0743c`, exit 1) — the exit code
is the corpus state, not a regression.

## Delegation note (for oo-checker)

Delegated by oo-rust to oo-checker per the Ready-for-Review flow. What the
reviewer should check: record shape in `src/eval/labels.rs` vs this doc, the
`EvalOutput.labels` addition, IR parity tests (`ir_parity_*` in
`tests/eval_labels.rs`), the named-only extras handling in `label.new`
(`text_size` > `size`, `textalign` > `text_halign` precedence), and the
smoke delta (13/20 → 14/20; 026 flips to pass).

Two test-expectation bugs I caught and fixed while writing the suite (not
engine changes): `text` is optional (defaults `""` per PYNE), and the
`border_width`/`force_overlay` type errors are reported by `parse_args`
as `must be int` / `must be bool`, not by the downstream helpers.
