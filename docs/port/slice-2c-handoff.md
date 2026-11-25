# Slice 2c handoff — function declarations + annotations, PYNE dump parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2d prep)
objective: user-defined functions (`name(params) => body`) with defaults, return types (qualified), tuple returns, nested calls, and `//@function` / `//@param` / `//@returns` annotations — byte-identical `dump()` parity on 16 fixtures.
artifacts:
  - tests/fixtures/parser/functions.pine, functions_block.pine, functions_defaults.pine, function_annotations.pine, functions_nested.pine (all 5 verified to parse under PYNE before copying)
  - tests/golden/ast/*.txt — now 16 goldens (`OK_ast_dumps fixtures=16`)
  - src/ast/mod.rs — `Param`, `FunctionDef`, `Qualify`, `TypeQual` (`Const|Input|Simple|Series`), `Stmt::FunctionDef`, `Expr::Qualify`; every node carries `span`; `Script` has none (unchanged 2a policy)
  - src/ast/dump.rs — `FunctionDef(name, args, body, returns, method, export, annotations)` and `Param(name, default, type)` mirror PYNE field-for-field; `method=0`, `export=0` always (methods/exports are 2d/2e)
  - src/parser/{mod.rs,expr.rs} — statement-level function declarations only; return type is `qualifier? dotted-name`; param types same; `T<…>` and `T[]` type syntax is a deliberate `Unsupported` error
  - tests/ast_units.rs — 64 tests (was 52); tests/ast_parity.rs expects 16 fixtures

## AST shape (verified against PYNE)

```
FunctionDef(name='f', args=[Param(name='x', default=None, type=None), ...],
            body=[...], returns=<expr|None>, method=0, export=0,
            annotations=[...])
```

`args` are `Param(name, default, type)`; `default` is any expression; `type` is `None`, a `Name`/`Attribute` (dotted type), or `Qualify(qualifier, value)` (e.g. `series int`).

## Accepted grammar slice

- `f(x) => <expression>` and `f(x) =>` + NEWLINE INDENT block DEDENT, and inline `f(x) => <statement>`.
- Params: `name`, `name = expr`, `type name`, `type name = expr`; defaults may be arbitrary expressions incl. parenthesized binops; trailing comma allowed; duplicate checks not enforced (PYNE doesn't either).
- Return type: `qualifier? dottedName` before the function name (`int f(x)`, `series int f(x)`, `math.avg f(x)`) — matches PYNE's `type_specification` for those shapes. `array<float>` and `int[]` (template/array suffix) return `ParseErrorKind::Unsupported` with a span — decision kept deliberately, see 2d.
- Tuple returns: `pair(a, b) => [a, b]` — `Tuple` expression body (probe-verified).
- `method`/`type`/`enum`/`export`/`import`/`var`/`const`/`simple`/`series` remain `ParseErrorKind::Unsupported` (TYPED-decl arms stay before expression fallback). Note the ordering subtlety: `series int f(x) => x` IS a function with a qualified return type, so the function detector runs *before* the typed-declaration arms but after the hard-unsupported keywords (METHOD/TYPE/ENUM/EXPORT/IMPORT), with the detector itself requiring the full `name… (…) =>` shape. Consequence: `const int f(x) => x` parses as a function (matches PYNE); `const x = 1` stays Unsupported.
- `T<…>` / `T[]` return a clean `ParseErrorKind::Unsupported` with a span — never silently misparsed.
- Malformed `f(x) =>` (missing body), unclosed param list, `f(,)`, etc. → `Err` with a span, no panics.

## Annotation attachment (post-pass, PYNE `_add_annotations` parity)

- Leading group before the first statement: S-kinds (`@version`, `@description`, …) → `Script.annotations` (source order); F-kinds (`@function`, `@returns`, `@param`) → pending → first `FunctionDef`; V-kinds → first `Assign`; T-kinds dropped.
- Mid-file groups attach to the next statement by kind (F→`FunctionDef`, V→`Assign`, S dropped, T dropped), same as PYNE's pairing.
- Trailing S-kinds after the last statement → `Script.annotations` (PYNE's odd-group rule).
- Verified: `//@function` + `//@param` + `//@returns` all land on `FunctionDef.annotations` in source order (probe-confirmed + unit test + `function_annotations.pine` golden).

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings   # clean
    cargo test                                                       # 108 passed
    python3 scripts/ast_dump.py --check                              # OK_ast_dumps fixtures=16
    ./scripts/verify.sh all                                          # all passed (5 passed, 1 skipped)

## Slice 2d boundary

- `method name(...)` declarations (and their annotations/span rules) + `method` return-type semantics.
- `type` declarations (`type_specification` already partially supported for fn signatures), `enum` declarations, `export`.
- Full `type_specification`: `T[]` (array suffix → `Subscript(value=…, slice=None, ctx=None)`), `array<T>`/templates (`Specialize`), qualifiers on nested types. Requires `Subscript.slice`/`ctx` to become optional or a dedicated node — decide before 2d.
- Typed variable declarations: `var`/`varip`/`const`/`simple`/`series` + `Assign.mode`/`.type` population; `export` + `mode=VarIp`/mode flags on Assign.
- `import` statements (`Import` node with namespace/version/alias).
- Library/namespace support if the verdict corpus needs it.
- NO evaluator, unparser, or codegen work yet.

## Fidelity notes

- `name` resolution: soft keywords (`method`, `series`, …) remain valid plain names in expression position, exactly as the grammar's `name` rule.
- `f(int)` parses `int` as the parameter *name* (verified byte-identical to PYNE).
- Qualified return types use `Qualify(qualifier, value)`; dotted types are `Attribute` chains; both verified against PYNE for `int`, `series int`, `math.avg`, `const int`.
