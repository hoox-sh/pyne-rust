# Changelog

All notable changes to pyne-rust are documented here.

## [Unreleased]

## [0.1.1] — 2026-12-15

### Added

- `pyne` CLI (`src/bin/pyne.rs`): `pyne check` (parse + static import
  validation; no execution) and `pyne eval` (run a script over CSV/JSON bars,
  or deterministic synthetic bars). VM-only, exit codes 0/1/2, stdout is data
  and stderr is diagnostics, `--format text|json`, stdin via `-`, default seed
  `0x5EED5EED5EED5EED`. See `docs/enduser/cli.mdx`.
- Public documentation tree in `docs/` (End User, Reference, DevOps), with
  `docs.json`, `llm.txt`, `llms.txt`, and a repo-local docs checker.
- Public product README and this changelog.
- PYNE 0.7.7 sync: `time()` / `time_close()` with `bars_back` (chart-bar
  shift) and `timeframe_bars_back` (bucket shift) arguments, in both engines
  (`session`/`timezone` accepted and ignored).
- Host columns `aggressor_side` (`1T`-gated, values `1`/`2`) and
  `bid`/`ask` (any timeframe, carry-forward, `na` reset on non-numeric),
  with the `aggressor.buy`/`aggressor.sell` constants; CSV/JSON bar
  ingestion and the `pyne` CLI accept all three columns.

### Changed

- MSRV and pinned toolchain bumped from Rust 1.95.0 to 1.100.1
  (`rust-version`, `rust-toolchain.toml`, CI/release pins).

### Fixed

- Parser: `a < b and a > (c)` is no longer mistaken for a call-site template
  (`a<b>(c)`); the `<...>` scan now accepts only tokens that can occur in a
  type-argument list. Qualified template arguments (`array<series float>`,
  `map<string, const int>`) now parse.
- Parser: unknown string escapes are preserved verbatim (backslash included),
  matching PYNE/Python `literal_eval`; scripts containing `"\T"` or `"\d"`
  no longer fail to parse.
- CLI `eval --format json`: `plots[].value` is now the value at that record's
  bar. Series arguments were previously rendered at the run's final bar, so
  every record repeated the last value; the documented per-bar contract now
  holds.
- Hardening: `Matrix` construction is capped at 1,000,000 cells across all
  construction paths (`Matrix::try_new`), so oversized inputs error instead
  of aborting on length overflow.
- `request.footprint`: `num_ticks` is capped at 1000, and a non-string
  slot-2 argument is now a spanned error instead of being silently rebound.
- `ticker.pointfigure`: `boxsize`/`reversal` are honored in both branches,
  with spanned numeric coercion.

## [0.1.0] — release date not set

0.1.0 was an internal milestone tag (`v0.1.0`), never published to
crates.io; 0.1.1 is the first published version and includes everything
in this section.

### Added

- **Completion** — all **942/942** PYNE 0.7.6 registered builtin names are
  implemented, with 0 missing, 0 stubs, 0 out-of-scope, and 0 host-dependent.
  This includes for-in over maps, advanced strategy semantics, IR legacy and
  language coverage, JIT tier-1 expansion, and the host `RequestProvider`
  surface.
- **Lexer** — hand-written port of PYNE's Pine Script v6 lexer and
  `PinescriptLexerBase` indentation protocol. Default, hidden, and comment
  channels; synthetic `INDENT`/`DEDENT`; Unicode identifiers and columns;
  LF/CRLF normalization; spans; collected diagnostics. Gated by 14 golden
  fixtures and 1,011 golden token rows.
- **Parser and AST** — recursive-descent parser with precedence climbing for
  expressions. Expression statements, assignments, tuple assignment, calls with
  positional and named arguments, call-site templates, `if`/`else if`/`else`,
  `for … to|in …`, `while`, `switch`, `once`, `break`, `continue`, function and
  method declarations, type and enum declarations, type specifications, typed
  declarations, annotations, imports, and `export`. AST dumps compared
  byte-for-byte against PYNE on 30 fixtures.
- **Unparser** — full structural AST-to-source printer with precedence-correct
  parentheses, annotations, and the dump-level round-trip contract.
- **Evaluator** — scalar values, scopes, control flow, functions, arrays,
  UDTs, methods on built-in receivers, series history, `var`/`varip`
  persistence, `ta.*` state, `timeframe.*`, `barstate.*`, `syminfo.*`, plot
  records, alerts, line/label/table records, and the strategy ledger.
- **IR and VM** — AST lowering to a span-preserving stack module, a verifier
  for spans, operands, jumps, and stack depth, and a VM that shares the
  interpreter's arithmetic, comparison, builtin, `ta.*`, and strategy kernels.
  Interpreter/IR parity is gated by a 195-case battery and a seeded
  differential fuzzer.
- **Compiled backend** — optional Cranelift backend behind the `jit` feature
  (default off). Tier-1 whole-module eligibility, typed F64/I64/I8 lanes,
  canonical-NaN semantics, `Backend::Vm` / `Auto` / `Compiled`, per-bar fuel,
  W^X code pages, no unwinding across the FFI boundary, `jit-verify`,
  ASan coverage of the host code, and aarch64 execution under qemu. Trusted
  first-party scripts only; the VM remains the parity oracle.
- **Strategy** — the **94/94** `strategy.*` surface: market entries/exits, OCA
  brackets, next-bar fills, per-bar equity, trade records, commission
  (percent / cash-per-order / cash-per-contract), slippage, leverage/margin,
  and trailing stops (`tests/eval_strategy_40b`).
- **Drawings** — `line.*`, `label.*`, and `table.*` records with handles,
  mutation in place, deletion flags, and validated options. Rendering is a host
  concern.
- **Libraries** — local `import namespace/name/version [as alias]` resolution
  against `EvalOptions::library_paths`, first exact version wins, one cached
  module per identity per run, duplicate-alias and cycle detection, and
  library-function calls sharing the caller's bar session.
- **Sweeps** — `SweepSpec` / `sweep_ir` for cartesian input-override grids,
  `sweep_ir_parallel` behind the `parallel` feature, and compiled sweeps
  (`sweep_ir_compiled*`, including compile-once runtime SMA lanes) behind
  `jit`.
- **Benchmark harness** — `pyne-bench` with corpus, JSON/CSV or synthetic bars,
  interpreter/IR backends, an opaque baseline command, a parity gate that
  withholds timings on mismatch, and JSON reports.
- **Tests and goldens** — 3,154 tests in the default feature set and 3,234 with
  `--all-features` (3 ignored timing gates); lexer, AST, scalar, and builtin
  goldens (244 builtin cases); allocation and
  performance suites; CI for the four feature combinations, allocation count,
  release verifier, sanitizers, aarch64, license headers, docs build, package,
  MSRV, docs site, cargo-deny, and the advisory audit.
- **Licensing** — dual license `AGPL-3.0-or-later OR LicenseRef-Commercial`,
  per-file copyright and SPDX headers, `NOTICE`, and `LICENSING.md`.

### Security

- The compiled backend is default-off and documented as trusted-only. `Auto`
  falls back whole-module to the VM; `Compiled` is a hard error on an
  ineligible module. No 50M ops/s claim and no safety claim for arbitrary
  input.
