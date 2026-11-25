# Slice 2f handoff — method declarations + export wiring, PYNE dump parity

from: oo-rust
to: oo-checker (review), oo-spec-2 (slice 2g prep)
objective: `method` declarations and `export` on declarations, with byte-exact PYNE dump parity.
artifacts:
  - tests/fixtures/parser/methods.pine, method_return_types.pine, export_decls.pine, export_assign.pine — PYNE-verified before landing; 27 fixtures now
  - tests/golden/ast/*.txt — 27 goldens (`OK_ast_dumps fixtures=27`)
  - src/parser/mod.rs — `parse_method_def` (shares `parse_fn_common` with functions), `parse_export_statement`; METHOD/EXPORT are hard keywords (before the function-declaration lookahead); `parse_function_def` now returns `FunctionDef` and is shared by both paths
  - docs/port/slice-2e-handoff.md — stale counts annotated (23 at 2e close)

## Probed PYNE behavior

| Construct | Result |
| --- | --- |
| `method m(self) => body` | `FunctionDef(name='m', args=[Param('self', …), …], method=1, export=0)` |
| `method float area(self) => …` | `returns=Name('float')`; `method series int val(self) => …` → `returns=Qualify(Series, Name('int'))` |
| `export method m(self) => …` | `method=1, export=1` |
| `export f(x) => …` / `export int f(x) => …` | `method=0, export=1` |
| `export type T …` / `export enum E …` | `TypeDef.export=1` / `EnumDef.export=1` |
| `export x = 42` | `Assign.export=1` (plain name only) |
| `export var x = 1` / `export varip x = 1` | `Assign(mode=Var|VarIp, export=1)` |
| `export const message = "hi"` | `Assign(type=Name('const'), export=1)` |
| `export int f(x) => …` | typed export function (`returns=Name('int')`, `export=1`) |
| `export x := 1` / `export [a,b] = f()` / `export plot(c)` / bare `export` | SyntaxError in PYNE — we reject identically ("expected a declaration after 'export'") |

`Assign.export` is `None` for non-export assigns; `Some(1)` for `export <decl>`. `FunctionDef`/`TypeDef`/`EnumDef` use `0`/`1` (dump prints `export=0|1`), unchanged from 2c/2e.

## Implementation notes

- `method` is a hard keyword (statement start), parsed as `FunctionDef` with `method = 1` — same node, no new variant; the receiver (`self`) is an ordinary first parameter. `method float name(...)` and `method series int name(...)` route through the existing `parse_fn_signature` (qualifier + dotted return type, then name) with `METHOD` consumed first.
- `export` is consumed, then dispatch on the following token: `method` / `type` / `enum` / function-declaration lookahead / plain name initializer (`export x = 1`) / typed or bare `var`-family declarations. Anything else is a `Syntax` error with a span (this is what keeps `export [a,b] = f()`, `export x := 1`, `export plot(1)` rejected, matching PYNE).
- Annotations pair as before: the export keyword is part of the statement (span starts at `export`), so preceding comments attach normally.
- `looks_like_type_or_enum_decl` unchanged; dispatch order: METHOD/EXPORT/TYPE/ENUM (hard) → function-decl lookahead → typed declarations → expression. 2d's order is otherwise unchanged.
- Call-site: methods are invoked as `p.double()` (Attribute call) or plain `double(p)` — both parse through the existing call path; no new node.

## Verify

    cargo fmt --check && cargo clippy --all-targets -- -D warnings   # clean
    cargo test                                                       # 151 passed at 2g close (see slice-2g-handoff.md)
    python3 scripts/ast_dump.py --check                              # OK_ast_dumps fixtures=27
    ./scripts/verify.sh all                                          # all passed (5 passed, 1 skipped)

## Slice 2g boundary

- `import` statements: `import foo/bar/1 as baz` → `Import{namespace, name, version, alias}` node (not yet in the AST; `Unsupported` today, with a span).
- Library namespaces and re-exports (`export` of imported names, cross-file resolution).
- Everything else (evaluator, unparser, CLI) unchanged.

## Fixture coverage

`methods.pine` (type + method + call), `method_return_types.pine` (return types `float` and `series int`-qualified), `export_decls.pine` (`export` on function/type/enum), `export_assign.pine` (`export` on plain/`const`/`var` initializers). All dump-verified byte-for-byte.
