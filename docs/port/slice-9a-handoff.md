# Slice 9a handoff — import resolution (local library path + export namespace)

from: oo-rust
to: oo-checker (review)
card: pyne-rust slice 9a: import resolution (local library path + export namespace)
status: Ready for Review (not Done)

## What shipped

`import namespace/name/version [as alias]` now resolves against **local
`.pine` files only** — no network, no registry, no package manager. Both
engines (tree-walking interpreter and IR VM) share one loader
(`src/library.rs`), so behavior — including error text and spans — is
identical by construction.

### Search-path contract

- Options: `pyne::eval::EvalOptions { library_paths: Vec<PathBuf> }`
  (`EvalOptions::default()` = empty = **every import errors** with
  "no library search paths configured" — the previous slice-5 message and
  the default behavior of the old `eval_bars*` entry points are unchanged).
- `import ns/name/ver` probes `<path>/ns/name/<ver>.pine` for each
  `path` in `library_paths`, in order; the first existing file wins.
- If no candidate exists but `<path>/ns/name/<N>.pine` exists for some `N`,
  the error is a **version mismatch** listing the available versions.
  Otherwise the error is **missing** and lists every probed path.
- `ns`/`name` may not contain `.`/`..` segments, slashes, backslashes or
  control characters (path-traversal guard). Versions are integers
  (fractional versions truncate toward zero, PYNE `int()` semantics).
- Symlinks are followed as-is (host FS default). There is no caching
  across runs; the cache is per run (one `ImportState` per
  `eval_bars*`/`eval_script*` call).
- The library is evaluated **once per run** (definitions only: `library(...)`
  declaration, `import`s, `FunctionDef`/`TypeDef`/`EnumDef`, and `Assign`
  statements — a trailing "usage" tail like the corpus libraries carry is
  skipped, mirroring PYNE's `_load_library_source`). Its `export`ed
  functions/types/variables are collected in declaration order into
  `library::LibraryModule`; `import ... as alias` binds `alias` to that
  module; `alias.member` resolves against the export table. The library's
  own `library(...)`/`plot` side effects land in a throwaway session and do
  not pollute the importing run.
- Exported functions are called with a fresh interpreter environment built
  on the library's frame-0 snapshot (library-private helpers/globals
  resolve; frame-0 is written back after each call so library-global
  `var` persists across bars). The caller's bar session / bar metadata /
  import state are attached, so `ta.*` inside a library sees the caller's
  per-bar state. Library bodies always run through the interpreter, even
  on the IR path.
- Duplicate alias bound to a *different* library is an error with a span
  ("duplicate import alias `x` (already bound to library `…`)"); re-binding
  the *same* library (e.g. the same statement re-executed next bar, or
  imported twice) is idempotent.
- Import cycles (`a` → `b` → `a`) are detected via the per-run loading
  stack and reported as `import cycle detected: a/… -> b/… -> a/…` with the
  import statement's span.
- Malformed libraries (parse error, or no `library(...)` declaration) fail
  with "malformed library 'ns/name/ver' at <path>: …"; errors raised while
  evaluating or calling library code are prefixed "in library '…'" and keep
  (library-relative) spans.

### API (all additive; existing signatures unchanged)

- `eval::{eval_bars_with_options, eval_bars_with_timeframe_and_options,
  eval_bars_full_with_options, eval_bars_full_with_timeframe_and_options,
  eval_script_with_options}` and IR mirrors
  `ir::{eval_bars_ir_with_options, eval_bars_ir_with_timeframe_and_options,
  eval_script_ir_with_options}`; `eval_*` / `eval_bars_*` / `eval_script*`
  now delegate with `EvalOptions::default()` (behavior unchanged).
- `Module` gained `imports: Vec<ir::ImportSpec>`; new `Op::Import(u32)`
  (pushes `Value::Library`); the IR verifier bounds-checks it; the IR
  lowering declares/stores the alias like any binding. IR `GetAttr` and
  `CallDyn` gained `Value::Library` / `Value::LibraryFn` arms calling the
  same helpers as the interpreter.
- `Value` gained `Library(Rc<LibraryModule>)` and `LibraryFn(Rc<LibraryFn>)`
  (Display `<library ns/name/ver>` / `<function name>`).
- `library` module is public (it hosts the contract + errors):
  `library::{LibraryModule, LibraryFn, ImportState}`.

### Not in scope (documented limits)

- No network/registry resolution; no package manager; versions are integers.
- No library *method* dispatch: an `export method` is callable as a plain
  function (`m.method(obj, ...)`), but `obj.method()` on a library UDT does
  not resolve (library methods are not registered in the caller's
  environment — method dispatch stays script-local in both engines).
- `export type` *inside the main script* is still IR-rejected (pre-existing,
  5f ruling); library-exported types work on both engines (construction via
  `Type` call path shared with the interpreter).
- Library-body `spans` index into the library file, so a `ta.*` call site in
  a library and one in the main script at the same byte offsets share ta
  state (cosmetic; both engines agree).
- A library's top-level `var` series snapshots at import time (bar 0);
  top-level series reads later in the run are frozen as of import.
- Enum declarations in a library fail loading ("enum declarations are out
  of scope (slice 4c)", wrapped with the library context).

## Files changed

- new `src/library.rs` — loader/cache/cycle detection, `LibraryModule`,
  `LibraryFn`, `ImportState`, `library_member`, `call_library_fn`,
  `version_from_constant`.
- `src/eval/mod.rs` — `Value::{Library, LibraryFn}` (+ eq/display/truthy/
  type_name/soft_str arms), `EvalOptions`, `*_with_options` entry points
  (old entry points delegate), per-run `ImportState` creation and injection,
  `Env::{import_state*, import_alias_check, frame0_snapshot, frame0_replace,
  bar_meta_opt}`, `eval_call`/`eval_stmt_discard` pub(crate), Import arm,
  `Value::Library` member access + `Value::LibraryFn` call arm.
- `src/ir/mod.rs` — `Op::Import`, `Module.imports`, `ImportSpec`, verifier
  + stack effect, IR option-carrying entry points, per-bar import-state
  injection.
- `src/ir/lower.rs` — lowers `Stmt::Import` to `Op::Import` + bind.
- `src/ir/vm.rs` — `Op::Import`, `GetAttr(Library)`, `CallDyn(LibraryFn)`,
  foreign-`Type` construction via the interpreter (`eval::construct_udt`),
  `run_with_options`.
- `src/eval/builtins.rs` — new Value arms in `str_of_value`.
- `src/lib.rs` — `pub mod library`.
- `tests/import_resolution.rs` (new, 21 tests), `tests/eval_plots.rs`
  (stale `import_errors_with_slice5_message` → `import_without_search_paths_errors`),
  `tests/eval_scalar.rs` (needle updated), `tests/ir_scalar.rs`
  (`Module` literal + `imports` field), `tests/eval_scalar.rs` display arms.
- `GLOSSARY.md` (Library export updated; Library import/module/search path added).

## Verification

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo test`: **1355 passed, 0 failed** (43 test binaries).
- `./scripts/verify.sh all`: all steps green (format, lint, OKF, golden
  artifacts, tests in 30.2s).
- New tests: `tests/import_resolution.rs` — 21 tests covering: basic
  import/call/exported variable; default alias; unexported member hidden /
  helper usable; exported type construction (`m.Point(...)` and `.new`);
  nested imports; `var` across bars; caller-series argument; library-error
  context; missing library (searched paths listed); version mismatch
  (available versions listed); import cycle; duplicate alias (error) vs same
  re-import (idempotent); malformed syntax; missing `library(...)`;
  missing member; import-span position; search-path order; interpreter/IR
  parity incl. exports and error spans; corpus-shaped smoke.

## Corpus report (no files copied)

The local corpus does contain matching libraries — none were vendored
(MPL-2.0 headers; manifest marks corpus `legal_review: pending`):
- `set01/libraries/001_lib_mathcomplexevaluate.pine` →
  `library(title='MathComplexEvaluate')` (imports `RicardoSantos/DebugConsole/2`,
  `MathComplexCore/3`, …).
- `set01/libraries/009_lib_arraystatistics.pine` →
  `library(title="ArrayStatistics")` (imports `RicardoSantos/ArrayExtension/1`
  and `RicardoSantos/ArrayOperationsFloat/1`).
- Supporting libs: `set01/libraries/010_lib_arrayoperationsfloat.pine`,
  `set02/libraries/037_lib_arrayextension.pine`.
- No version metadata exists in corpus filenames; a resolution layout would
  be `<search>/RicardoSantos/ArrayStatistics/<version>.pine` with the version
  chosen by the consumer (e.g. 1). The smoke test instead inlines an
  equivalent-shaped library (exported switch-driven helper + array-style
  export) and asserts both engines import/call it.

## Suggested next slices

- Exported library **methods** callable as `obj.method(...)` (needs method
  registry on the module + caller-side dispatch).
- `eval_bars*` CLI flags (e.g. pyne-bench `--library-path`) — deliberately
  not wired here.
- Registry/URL resolution stays out of scope until legal review clears the
  corpus.
