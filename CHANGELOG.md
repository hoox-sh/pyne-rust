# Changelog

All notable changes to pyne-rust are documented here.

## [Unreleased]

### Added

- Public documentation tree in `docs/` (End User, Reference, DevOps), with
  `docs.json`, `llm.txt`, `llms.txt`, and a repo-local docs checker.
- Public product README and this changelog.

## [0.1.0] — release date not set

### Added

- **Honest parity baseline** — `PARITY.md` and the public
  `docs/reference/missing-features.mdx` page record the gap: of PYNE 0.7.6's
  942 registered builtins, 416 are implemented, 0 are registered-but-stubbed,
  379 are missing, 25 are host-dependent, and 122 are out of scope. The 0.1.0
  release is gated on the implementation plan, not on this baseline.
- **Bare aliases and legacy batch 1** — 67 bare aliases map to existing
  namespaced builtins. Six legacy bare indicators (`ao`, `apo`, `aroon`,
  `bb_pct`, `cmo`, `dev`) are interpreter-only: the IR has no `legacy.*`
  lowering, so IR calls return a clear error.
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
- **Strategy** — market `strategy.entry`, `strategy.close`, and
  `strategy.close_all`; `strategy.exit` stop/limit and tick-based loss/profit
  brackets with OCA-cancel; next-bar open fills; per-bar equity curve; trade
  records and aggregates. Commission, slippage, margin, and trailing stops are
  not modelled.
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
- **Tests and goldens** — 2,154 tests in the default feature set and 2,225 with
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
