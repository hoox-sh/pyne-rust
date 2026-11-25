# Bundle Update Log

## 2026-11-24

- **Initialized**: Created the OpenOrchestrate setup, project scaffold, hooks,
  and knowledge bundle.

## 2026-11-25

- **Slice 3a (unparser, expressions)**: `pyne::unparse` prints the expression subset;
  oracle is `dump(parse(unparse(ast))) == dump(ast)`.
- **Slice 3b (blocks, annotations, full corpus)**: block/INDENT synthesis (4 spaces),
  `if`/`else if`/`else`, `for to|in`, `while`, `switch`, `once`, function/type/enum
  blocks, `export`, annotation emission at every position the AST stores them.
  Parser fix: annotations now attach across the whole tree (nested blocks included),
  matching PYNE's statement collector; previously nested `//@variable` was dropped.
- **Slice 4a (scalar evaluator)**: `pyne::eval` — `Value` (int/float/bool/str/color/na), `Env` scope stack, `eval_expr`/`eval_stmt`/`eval_script`, `EvalError`. Oracle: PYNE `literal_eval`; `scripts/eval_golden.py` generates `tests/golden/eval/scalar.tsv` (169 cases, 163 checked + 6 `unsupported_by_pyne` bitwise). Control flow, calls, member access, series: out (4b/4c).
- **Slice 4b (control flow)**: `if`/`elif`/`else` (statement and expression), `for … to/by` (inclusive, dynamic bounds re-evaluated per iteration, default ±1 step), `while`, `switch` (subject/no-subject/default/multi-value arms/block arms), `once` (per eval call), `break`/`continue` (span errors outside loops), block scoping via `push_scope`/`pop_scope`, 1M-iteration step guard.
- **Slice 4c (functions + tuples)**: `Value::Function`/`Value::Tuple`; call frames parent to global (caller locals invisible); defaults evaluate in callee frame after binding (PYNE-compatible); 256-deep call guard; arity/duplicate/unknown-arg errors with spans; tuple destructuring (arity-exact, `=`/`:=`), nested targets rejected by parser.
- **Slice 4d (builtins)**: `math.*`, `str.*`, `na`/`nz`, `input.*` scalar builtins; namespace resolution as values; 135-case PYNE-derived golden (131 checked; 4 unsupported-by-pyne pinned by unit tests); divergences documented (pow/exp → na on domain error, string→number operands coerced or `EvalError`, half-even rounding via exact-decimal formatting).
