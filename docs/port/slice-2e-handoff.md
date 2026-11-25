# Slice 2e handoff — type/enum declarations + field annotations, PYNE dump parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2f prep)
(counts above reflect 2e close; 2f added methods/export and 4 fixtures — see slice-2f-handoff.md for current gate numbers)
objective: `type`/`enum` declarations with type fields, annotation attachment for TypeDef, and `//@version`-style comment parity.
artifacts:
  - tests/fixtures/parser/types.pine, type_annotations.pine, enums.pine (PYNE-verified before landing; 23 fixtures at 2e close; 27 after slice 2f)
  - tests/golden/ast/*.txt — 23 goldens at 2e close (`OK_ast_dumps fixtures=23`); parity 23/23 (27 by 2f)
  - src/ast/mod.rs — `TypeDef`, `EnumDef`; `Assign.value` is now `Option<Expr>` (PYNE: fields/members without value dump `value=None`)
  - src/ast/dump.rs — `TypeDef(name, body, export, annotations)`, `EnumDef(name, body, export, annotations)` — exact field order/names as PYNE
  - src/parser/mod.rs — `TYPE`/`ENUM` statement arms; `parse_type_def`, `parse_enum_def`, `parse_field` (varip-only field qualifier), `parse_enum_member`, `parse_indented_block`, T-kind annotation attachment to TypeDef
  - tests/ast_units.rs — 11 new tests (fixtures-dump byte equality, annotation pairing rules, malformed inputs)
  - docs/port/slice-2d-handoff.md — fixed the self-correcting `a < b > (c)` sentence

## PYNE-verified behavior (probe, then implement)

- `type`: `TypeDef(name=..., body=[Assign(...)], export=0, annotations=[...])`. Fields are `Assign` nodes with `type=<type_spec>`, `mode=VarIp` when declared `varip`, `value=None` (no default) or an expression (`float x = 1.5`).
- Fields reuse the 2d `parse_type_spec` (qualifiers, dotted names, templates, `[]`) — `simple float x`, `series int[] ys`, `varip int count` all work. `var` at field position is a SyntaxError in both (PYNE only allows `varip`).
- `enum`: `EnumDef(name=..., body=[Assign(...)], export=0, annotations=[])`. Members are `Assign(target=Name(Store), value=None | <expression>, type=None)`; values may be arbitrary expressions (`-1`, `"text"`).
- Annotations (`_add_annotations` pairing semantics, confirmed with PYNE):
  - The comment group immediately before a statement pairs with that statement; each annotation's fate is decided by the statement's kind only — non-matching kinds are dropped, NOT carried forward.
  - S-kinds before the first statement (or after the last) → `Script.annotations`. F-kinds → `FunctionDef`; V-kinds → `Assign`; T-kinds (`//@type`, `//@field`) → `TypeDef` only. Nothing attaches to `EnumDef`, fields, or enum members.
  - `//@field` must match `field <word> <text>` (PYNE's regex); a one-word `//@field note` is not an annotation at all.
- `type`/`enum` are soft keywords at statement start: bare `type` / `enum`, `type + 1`, and `x = type` parse as ordinary names (verified against PYNE). A declaration only when `type`/`enum` is followed by a name and a newline (`type T\n`); otherwise the statement falls back to expression parsing. `type T` / `enum E` without a following INDENT block are SyntaxErrors in both (statements+ required for the block).
- A `T`-kind annotation before an `Assign`, function, or enum is dropped, not deferred (matches PYNE's pairing); only `TypeDef` receives it.

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings   # clean
    cargo test                                                       # see 2f handoff (127 at 2e close)
    python3 scripts/ast_dump.py --check                              # OK_ast_dumps fixtures=23
    ./scripts/verify.sh all                                          # all passed (5 passed, 1 skipped)

## Scope note

Function-vs-declaration dispatch order is unchanged from 2d (METHOD/TYPE/ENUM hit their hard-Unsupported arms only if they reach them — `type`/`enum` are now claimed earlier by their declaration parsers, which is the intended behavior). Nothing about 2d's typed-declaration path changed.

## Slice 2f boundary

- `method` declarations (including `method` bodies reusing function parsing, method annotations).
- `export` modifier on declarations (`export type`, `export fn`, `export enum`) → `Assign.export`/`FunctionDef.export`/`TypeDef.export` = 1 as PYNE encodes it; library export semantics.
- `import` statements (`Import(namespace, name, version, alias)` node).
- Library/namespace handling end-to-end.
- Still out: evaluator/unparser; `eval` of exported symbols.
