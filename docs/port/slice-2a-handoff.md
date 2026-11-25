# Slice 2a handoff — parser + AST core with PYNE `dump` parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2b prep)
objective: Hand-written recursive-descent parser + Pratt-style expression parser producing an AST that is byte-identical (via `dump()`) to PYNE's for the 8 first-party fixtures.
artifacts:
  - src/lexer/* (unchanged from 1b)
  - src/ast/mod.rs, src/ast/dump.rs — AST mirrors `pynescript.ast` ASDL: Script, Expr(Stmt), Assign, ReAssign, AugAssign, Call, Arg, Name, Attribute, Subscript, Constant, Tuple, BinOp/BoolOp/UnaryOp/Compare/Conditional, If; plus `dump()` (byte-for-byte port of `pynescript.ast.helper.dump`, annotate_fields=True, indent=None)
  - src/parser/{mod.rs,expr.rs} — `pyne::parser::parse(&str) -> Result<Script, ParseError>`; default-channel tokens only, INDENT/DEDENT structural; `ParseErrorKind::{Syntax, Unsupported}`
  - tests/fixtures/parser/*.pine — byte copies of the 8 `tests/fixtures/first_party` scripts
  - tests/golden/ast/*.txt — PYNE dumps (`scripts/ast_dump.py --write`)
  - tests/ast_parity.rs (8/8 fixtures byte-identical), tests/ast_units.rs (30 unit tests)
  - scripts/ast_dump.py — goldens for AST; `--check` wired into scripts/verify.sh via `Artifact`

## What PYNE's dump actually does (reverse-engineered, do not re-derive)

- `annotate_fields=True, include_attributes=False, indent=None` → every `_fields` entry prints as `name=value` on a single line; fields are never skipped (the skip rule in `helper.dump` never fires for slotted dataclasses because `getattr(cls, name, …)` returns the descriptor, not `None`).
- Scalars use Python `repr`: `True`/`False`/`None`; ints plain; floats via CPython shortest-roundtrip (`2.0`, `1e+16`, `1e-05`, fixed notation in [1e-4, 1e16)); strings single-quoted, flipped to double quotes iff the string contains `'` and no `"`; control chars as `\n`, `\t`, `\xHH`; non-ASCII printable kept raw.
- `Subscript` field order is `value, slice, ctx`; `arg` prints `Arg(value=…, name=…)` with `name=None` positional args.
- Empty list is `[]`.
- `If` blocks are Expressions; as statements they are wrapped: `Expr(value=If(...))`. `elif` nests an `Expr(value=If(...))` inside `orelse`.
- `x = 1` → `Assign`; `x := 1` and `x.y = 1` and `x[0] = 1` → `ReAssign`; `[a, b] = f()` → `Assign` with `Tuple(ctx=Store)` of plain names (nested/attribute tuple elements are rejected by PYNE).
- Annotations: comments whose text matches the `PinescriptCommentParser` patterns get kinds; those ending in `S` that appear before the first statement attach to `Script.annotations` in order. `//@version=6` → `//@version=6`. Function/function/type/variable annotations are parsed but NOT yet attached (no FunctionDef/TypeDef/assign-mode nodes in this slice).

## Numeric literal caveats (PYNE quirks, replicated)

- `1_000`, `0x10`, `0b101`, `0o17`, `1j` all **lex fine but are SyntaxErrors at parse time** (`invalid numeric literal`) in PYNE — `_parse_number_literal` rejects them.
- `text.isdigit()` decides int vs float; `10` → int, `2.` / `.5` / `1e10` → float.
- Scientific floats like `1e10` dump as `1e+10`? No — repr(1e10) is `'1e+10'`; handled by `py_repr_float`.

## dump() byte-parity risks that were handled

- Float repr: own implementation (`py_repr_float`) matches CPython on the tested matrix (2.0, 0.5, 100.0, 1e15, 1e16, 1e±308, 0.30000000000000004, 12345.678901 …). No `{:.1}` hacks.
- `-2.5` parses as `UnaryOp(USub, 2.5)` — matches PYNE.
- Annotated leading comments attach only when before the first statement; the empty-script case yields `annotations=[]`.

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings
    cargo test                                     # 74 tests at 2a sign-off (30 ast_units + 38 lexer + 4 adversarial + parity x2); grows in 2b
    python3 scripts/ast_dump.py --check            # OK_ast_dumps fixtures=8
    ./scripts/verify.sh all                        # all passed (5 passed, 1 skipped)

## Slice 2b boundary (needs sign-off)

- Control flow: `for ... to/in ... (by ...)`, `while`, `switch`, `once`, `break`, `continue` — ASDL nodes ForTo/ForIn/While/Switch/Once/Break/Continue exist in PYNE; none are implemented; all return `ParseErrorKind::Unsupported` today.
- `switch` expression arms, `once`, `switch` expression subjects.
- Declarations: `var/varip/const/simple/series` typed declarations, `export`, `type`/`enum`/`method` declarations, function declarations (`f(x) => body`) and their annotations (`//@param`, `//@function`).
- `Assign.annotations` (variable annotations) — collected as comments but never attached yet.
- Flatter details: `AugAssign` for subscripts works (attribute/subscript targets), but `AugAssign` typing of decl-mode imports is unimplemented; `import` statements untouched; `export` untouched.
- Numbers: `1e999` → `inf` handling follows Rust f64 parse (PYNE would produce inf too; untested edge).
- `"...\N{NAME}\u{...}"` escapes in strings: unsupported (Rust has no \N) — PYNE supports them via literal_eval; strings using them currently fail with a clear ParseError. Rare; raise in 2b if a fixture needs it.
- Subscript with multiple indices `a[i, j]` → Tuple slice (works); slices `a[1:]` do not exist in Pine (error).

## Known divergences (documented, none in fixtures)

- Span information is not retained in the AST (ANTLR tracks it; we drop it). Errors carry spans; nodes do not. Slice 3 (unparser) may want spans — flag in 2b.
- `Named tuple destructuring` of attributes/subscripts inside `[...]` targets is rejected (matches PYNE's name-only `tuple_declaration`).
- Multi-line expression continuation works only as the grammar allows (inside parens/brackets); same as PYNE.
