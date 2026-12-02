# Contributing

Thanks for improving pyne-rust. This is a Rust port of the PYNE Pine Script v6
toolchain: the Python package and its ANTLR grammar are the source of truth, and
the Rust port follows them. Divergence is a bug in Rust unless it is documented
in `GLOSSARY.md` and the slice handoff.

## Prerequisites

- **Rust 1.100.1** via [rustup](https://rustup.rs/). `rust-toolchain.toml` pins
  the exact toolchain, so `rustup` installs it on the first `cargo` command in
  the repository.
- **Python 3** for the golden-data checks under `scripts/`.
- A POSIX shell and `git`.

Check the toolchain:

```sh
rustup show
cargo --version
```

## Setup

```sh
git clone git@github.com:hoox-sh/pyne-rust.git
cd pyne-rust
./scripts/install-hooks.sh
```

The installer sets `core.hooksPath=.githooks`; it never copies hooks into
`.git/hooks` and it leaves a foreign `core.hooksPath` alone. Confirm with:

```sh
git config --get core.hooksPath   # .githooks
```

The `pre-commit` hook runs `scripts/verify.sh pre-commit`; the `pre-push` hook
runs the full suite plus the push-approval gate.

## Checks

Run the full gate before opening a pull request:

```sh
./scripts/verify.sh all
```

It runs, in order: `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings`, OKF validation, the artifact checks (license headers, lexer/AST/eval/
builtin goldens), and `cargo test`.

Useful narrower commands:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
bash scripts/check-license-headers.sh
```

Feature combinations (`jit`, `parallel`) are covered by:

```sh
./scripts/verify-features.sh
```

Skip one step for a single run with `OO_SKIP`, for example:

```sh
OO_SKIP="lint,typecheck" git commit ...
```

Bypassing hooks with `--no-verify` is for emergencies, not for landing work.

## Tests and golden data

- Add or update tests for every behavior change.
- Golden files under `tests/golden/` are generated; do not edit them by hand.
  Regenerate only with the matching script and commit the diff:

  ```sh
  python3 scripts/lexer_golden.py --write
  python3 scripts/ast_dump.py --write
  python3 scripts/eval_golden.py --write
  python3 scripts/builtin_golden.py --write
  ```

- Fixtures under `tests/fixtures/` are inputs, not generated output. Adding a
  fixture usually means adding its golden output too.
- When a semantic change forces an existing test to change, say so explicitly
  in the pull request: name the test and explain why the old assertion was
  wrong, rather than silently weakening it.

## Code and docs

- Keep the code `rustfmt`-clean and free of new clippy warnings; the gate runs
  with `-D warnings`.
- Do not add dependencies without discussing it first.
- Update `okf/` when behavior, commands, or architecture change.
- Coin domain terms in `GLOSSARY.md` in the same change that introduces them.
- Never commit secrets. Use environment variables.
- Keep `Cargo.lock` tracked.
- Do not commit build output (`target/`), editor state, or `.env` files.

## Pull requests

- One concern per pull request.
- Use a conventional commit message (`feat:`, `fix:`, `docs:`, `chore:`,
  `perf:`, `test:`).
- Describe what changed, why, and the proof: the exact command you ran and its
  result.
- Link the issue the change addresses, if there is one.
- Note any deliberate divergence from the PYNE source of truth.

## Contributor agreement

Every contributor must sign the [Contributor License Agreement](CLA.md) before a
pull request can merge. The CLA lets the Maintainer license contributions under
both `AGPL-3.0-or-later` and the project's commercial license; you keep
ownership of your contributions.

To sign:

1. Open or update your pull request.
2. Comment on the pull request with the exact sentence
   `I have read the CLA and I sign it.`, followed by your full legal name and
   your GitHub username.
3. If you contribute on behalf of a company or other legal entity, also state
   the entity's name and your authority to bind it. An authorized signatory
   must sign.

A maintainer records the signature in
[`CLA-SIGNATURES.md`](CLA-SIGNATURES.md). **A pull request cannot merge until
the signature is recorded.** A recorded signature covers later contributions
under the same version of the CLA; if the CLA changes, the Maintainer may
require a new signature.

## License

pyne-rust is dual-licensed: `AGPL-3.0-or-later` for open source, or a commercial
license for proprietary embedding. See [`LICENSE`](LICENSE),
[`LICENSING.md`](LICENSING.md), and [`NOTICE`](NOTICE).
