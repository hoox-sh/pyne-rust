# Slice 2d handoff — type specifications + typed declarations, PYNE dump parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2e prep)
objective: Full `type_specification` + `var`/`varip`/`const`/`simple`/`series`/`input` typed declarations with `Assign.type/mode/export` populated, PYNE dump byte-parity.
artifacts:
  - tests/fixtures/parser/strategy_09_var_count.pine — copied byte-identical from pynescript/tests/fixtures/parity/pine/
  - tests/fixtures/parser/typed_decls.pine, type_specs.pine, nested_types.pine — new; all parse under PYNE
  - tests/golden/ast/*.txt — 20 goldens (`OK_ast_dumps fixtures=20`); parity 20/20
  - src/parser/types.rs — NEW module: qualifiers, dotted names, templates, array suffix, `>>` splitting
  - src/ast/mod.rs — `Specialize` node; `Subscript.slice`/`ctx` are now `Option<…>` (`None` for type suffix)
  - src/parser/{mod.rs,expr.rs} — typed-declaration path, call-site templates, dispatch reordered (hard keywords → function detection → typed declaration → simple statements)

## Grammar implemented (PYNE-verified)

`type_specification := qualifier? dotted_name (template)? (`[]`)?`

- Qualifiers: `const|input|simple|series` → `Qualify(qualifier, value)`; single bare qualifier-word (`const x = 1`, `series s = 1`, …) parses as a plain `Name` type, matching PYNE.
- Dotted names: `Name` / `Attribute` chains (`int`, `math.avg`).
- Templates `T<...>`: single arg → the arg's expr; multiple → `Tuple(ctx=Load)`; empty `T<>` → `args=None`. `>>` (RSHIFT) is split across nested templates with a credit counter, equivalent to the grammar's `rshift_closed_type_args`.
- Array suffix `T[]` → `Subscript(value, slice=None, ctx=None)` — PYNE dumps exactly so.
- Call-site templates `f<T>(…)` wrap the callee in `Specialize` (PYNE `primary_expression template_spec_suffix? LPAR`), incl. nested `array.new<array<int>>()`. PYNE parses `a<b>(c)` as a template call — the `<…>(` shape wins over a comparison chain there; we match this exactly by scanning to the lawful `>`/`>>` close followed by `(`, and otherwise fall back to comparison parsing.
- Full `type_specification` accepted in: assignment type annotations, function return types, parameter types. Both verified against PYNE (`series int f(x)`, `const int f(x)`, `array<int>` returns/params, `math.avg` types).

## Typed declarations

`[var|varip] [qualifier] type name = rhs` — parse-order: optional mode, optional qualifier (backtracks to unqualified when the name follows immediately), `type`, name, `=`, RHS (which may itself be a structure expression: `var x = if …`).

- `Assign.type` = the type spec expr; `Assign.mode` = `Var`/`VarIp` (only `var`/`varip`), else `None`; `Assign.export` stays `None` (2e).
- `const int f(x) => x` is a *function* with a qualified return type, NOT a typed declaration — PYNE agrees. `const x = 1` is a declaration with `type=Name('const')` — PYNE agrees. `int x = 1` → `Assign` with `type=Name('int')`.
- `var` alone parses as an expression statement (PYNE parity); `var int` alone is an error.
- Out-of-scope unchanged: `type`/`enum`/`method`/`import`/`export` declaration keywords still produce `Unsupported` with a span; `var`/`varip`/typed names no longer produce it.

## `Assign` fields after this slice

`type: Option<Expr>` (Name | Attribute | Qualify | Specialize | Subscript), `mode: Option<DeclMode>` (`Var`|`VarIp`), `export: Option<i64>` (always `None`), `annotations` unchanged.

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings   # clean
    cargo test                                                       # 117 passed
    python3 scripts/ast_dump.py --check                              # OK_ast_dumps fixtures=20
    ./scripts/verify.sh all                                          # all passed (5 passed, 1 skipped)

## Slice 2e boundary

- `type` and `enum` declarations (fields, enum members, `type=…` annotations on fields).
- `method` declarations (instance methods; `Export` keyword and `Assign.export`/`FunctionDef.export` population).
- `import` statements + library namespaces (`Import` node: namespace, name, version, alias).
- Assignment `type=`/`mode=` annotation pairing for `@variable` on typed declarations (currently attaches fine to Assign regardless).
- Anything evaluator-related remains out.
