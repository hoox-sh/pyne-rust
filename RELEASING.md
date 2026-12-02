# Releasing pyne-rust

This is the release runbook for the `pyne` crate. It covers versioning, the
local gates, the tag-driven GitHub workflow, crates.io trusted publishing,
docs.rs, GitHub Releases, and rollback.

## Distribution scope

`pyne` is a library crate that ships two binaries from source: `pyne`
(`src/bin/pyne.rs`), the user-facing CLI (`pyne check` / `pyne eval`, VM-only),
and `pyne-bench` (`src/bin/pyne-bench.rs`), the internal benchmark harness.

| Channel | What ships |
| --- | --- |
| crates.io | `pyne` source crate, including the `pyne` and `pyne-bench` binaries as source (`cargo install pyne` builds the CLI). No prebuilt binaries. |
| docs.rs | API documentation built from the published crate. |
| GitHub Releases | Auto-generated release notes, the `.crate` archive, and `SHA256SUMS`. GitHub also serves the source tarballs. |

There is no Homebrew tap, shell installer, or prebuilt binary matrix. If
prebuilt binaries are wanted later, that is a separate card and a separate
release job.

`tests/fixtures/` and `tests/golden/` are included in the crate so `cargo test`
works from the published source; they are test data and are not linked into the
library.

## One-time setup

### 1. Claim the crate name

The first publish must use a crates.io API token. Trusted publishing requires
the crate to already exist and the publisher to be a crate owner.

1. Create a crates.io API token scoped to publish `pyne` (use the narrowest
   scope that works; for the first publish, `publish-new` for this crate).
2. Add it as an environment secret named `CARGO_REGISTRY_TOKEN` on the
   `crates-io` GitHub environment (Settings → Environments → `crates-io`).
   Do not commit it, and do not put it in a workflow file.
3. Run the first release (see below). The workflow falls back to
   `CARGO_REGISTRY_TOKEN` when trusted publishing is not configured yet.
4. After the first publish, revoke the bootstrap token and configure trusted
   publishing.

### 2. Configure crates.io trusted publishing

On crates.io, open the crate's **Settings → Trusted Publishing**, add a GitHub
publisher, and match the workflow exactly:

| Field | Value |
| --- | --- |
| Repository owner | `hoox-sh` |
| Repository name | `pyne-rust` |
| Workflow filename | `release.yml` |
| Environment | `crates-io` |

The environment field is optional on crates.io, but this workflow sets
`environment: crates-io`, so use the same name here. Once trusted publishing
works, remove the `CARGO_REGISTRY_TOKEN` secret (or keep it only as a documented
break-glass fallback; both methods may coexist during migration).

### 3. Protect the GitHub environment

Create the `crates-io` environment in the repository settings with:

- required reviewers (at least the release owner);
- deployment branches and tags limited to `v*` tags (or protected tags);
- no self-review bypass for the release owner if the repository supports it.

The workflow cannot publish until the environment approves the job. This is the
human gate for an irreversible action.

### 4. docs.rs

No repository setup is required. docs.rs builds every published version
automatically. `Cargo.toml` carries:

```toml
[package.metadata.docs.rs]
all-features = true
rustdoc-args = ["--cfg", "docsrs"]
```

The CI `docs-build` job runs the same feature set with
`RUSTDOCFLAGS="-D warnings"`, so a broken doc build fails before the tag.

## Pre-release checklist

Run from a clean checkout of `main`:

```sh
git switch main
git pull --ff-only
git status --short                 # must print nothing

./scripts/verify.sh all
cargo test --all-features --locked
bash scripts/check-license-headers.sh
cargo package --list               # no internal dirs; test fixtures present
cargo publish --dry-run --locked   # no upload; fails on packaging problems
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

`cargo deny check` is the supply-chain gate. CI runs it with
`EmbarkStudios/cargo-deny-action@v2`; run it locally too if the tool is
installed:

```sh
cargo deny check
```

The CI matrix (`ci.yml`) must be green on the commit being tagged: format,
test matrix (default, `jit`, `parallel`, `jit,parallel`), alloc-count,
jit-verify, sanitizers, aarch64, license headers, docs build, package, MSRV,
docs site (once `docs/docs.json` exists), cargo-deny, and audit.

## Version and changelog

1. Choose the next SemVer version. Before 1.0, breaking changes bump the minor
   version. The crate is currently `0.1.0`.
2. Edit `version` in `Cargo.toml`.
3. Move the `[Unreleased]` entries in `CHANGELOG.md` under a dated heading:

   ```markdown
   ## [0.1.1] - 2026-12-01
   ```

   Keep an empty `[Unreleased]` section at the top.
4. Refresh the lockfile entry for the workspace package:

   ```sh
   cargo update -p pyne
   git diff -- Cargo.toml Cargo.lock CHANGELOG.md
   ```

5. Commit the release preparation on a branch, open a PR, and merge it only
   after CI is green. Do not tag a commit that has not passed CI.

## Tag and publish

Tag the merged commit and push the tag. The tag push is what triggers
`.github/workflows/release.yml`; the tag must be a `v*` tag.

```sh
git switch main
git pull --ff-only
git tag -s v0.1.1 -m "pyne 0.1.1"   # -a if signed tags are not configured
git push origin v0.1.1
```

The workflow does, in order:

1. `cargo test --all-features --locked`
2. `cargo publish --dry-run --locked`
3. Exchange the GitHub OIDC token for a short-lived crates.io token
   (`rust-lang/crates-io-auth-action@v1`), falling back to
   `CARGO_REGISTRY_TOKEN` if trusted publishing is not configured.
4. `cargo publish --locked`
5. `cargo package --locked`
6. Write `target/package/SHA256SUMS`
7. `gh release create "$GITHUB_REF_NAME" --generate-notes`, attaching the
   `.crate` and `SHA256SUMS`.

Manual rehearsal: **Actions → release → Run workflow**, keep `dry_run: true`
(the default). A manual dispatch with `dry_run: false` only publishes when the
selected ref is a `v*` tag; it never publishes from a branch.

Watch the run:

```sh
gh run list --workflow release.yml
gh run watch
```

Approve the `crates-io` environment when GitHub asks.

## After the release

- Confirm the crates.io page: <https://crates.io/crates/pyne>.
- Smoke the published CLI: `cargo install pyne --locked` then `pyne --version`.
- Confirm the docs.rs build: <https://docs.rs/pyne>.
- Confirm the GitHub Release has the `.crate` and `SHA256SUMS`.
- Check `SHA256SUMS` against a downloaded asset:

  ```sh
  sha256sum -c SHA256SUMS
  ```

- Consumers depend on the library with:

  ```toml
  [dependencies]
  pyne = "0.1"
  ```

  Optional features are `parallel` and `jit` (default off). The same crate
  carries two binaries: `pyne` (the CLI; `cargo install pyne --locked`) and
  `pyne-bench` (benchmark harness; `cargo build --release --bin pyne-bench`).

The `homepage` field points at `https://hoox.sh/pyne-rust`, which is reserved
for the landing page. Update it once that page is live.

## Rollback

crates.io versions are permanent. A yank stops new dependents from selecting
the version while existing lockfiles keep working. It does not delete code.

```sh
# Stop new dependents from selecting the bad version.
cargo yank --version 0.1.1

# Undo the yank if the release was not actually bad.
cargo yank --version 0.1.1 --undo
```

Then fix forward with a new patch version. Never reuse a published version.

To remove a GitHub Release and its tag (an external, destructive action; the
release owner runs it):

```sh
gh release delete v0.1.1 --yes
git push origin :refs/tags/v0.1.1
git tag -d v0.1.1
```

Yanked crates keep their docs.rs pages. Rebuild the docs for a fixed version by
publishing the patch; docs.rs has no delete button for a published version.

## Required secrets and permissions

| Name | Scope | Purpose |
| --- | --- | --- |
| `GITHUB_TOKEN` | Automatic | `contents: write` for the GitHub Release; `id-token: write` for the OIDC exchange. |
| `CARGO_REGISTRY_TOKEN` | `crates-io` environment secret | Optional fallback for the first publish and for break-glass recovery. Remove it after trusted publishing is proven. |

No personal credentials belong in the repository or in workflow files. No
internal host names, VPS paths, or private registry URLs are part of the
release process.

## CI gates and workflow files

| File | Role |
| --- | --- |
| `.github/workflows/ci.yml` | Format, test matrix, alloc-count, jit-verify, sanitizers, aarch64, license headers, docs build, package, MSRV, docs site, cargo-deny, audit. |
| `.github/workflows/release.yml` | Tag-driven publish and GitHub Release, with dry-run support. |
| `.github/dependabot.yml` | Weekly Cargo and GitHub Actions update PRs. |
| `deny.toml` | Advisory, license, ban, and source policy for `cargo-deny`. |

## Decisions and open questions

- **License field.** The published crate keeps
  `AGPL-3.0-or-later OR LicenseRef-Commercial`, matching `LICENSING.md` and
  `NOTICE`. `cargo publish --dry-run` verifies packaging locally but does not
  run crates.io's server-side license validation. The expression was checked
  against crates.io's own parser (`spdx` 0.13.6 with `allow_unknown: false`)
  and `LicenseRef-Commercial` parses successfully, so no change is expected.
  If crates.io policy changes, switch the published `license` field to
  `AGPL-3.0-or-later` and keep the commercial option in `LICENSING.md` and
  `NOTICE`; record the decision on the release card.
- **First publish.** crates.io trusted publishing requires an existing crate,
  so the first `0.1.0` publish uses the `CARGO_REGISTRY_TOKEN` fallback. After
  that, configure trusted publishing and remove the token.
- **Homepage.** `https://hoox.sh/pyne-rust` is not live yet. The metadata is in
  place; update the URL when the landing page ships.
- **Package README.** `readme = "README.md"` publishes the repository README,
  which still contains the OpenOrchestrate team section. The hygiene and
  documentation cards own that file; replace it with a public-facing README
  before the first publish if the team section should not be on crates.io.
- **Binaries.** No prebuilt binaries are published. If that changes, add a
  separate binary-release job rather than growing this workflow.
