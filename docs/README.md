# pyne-rust documentation

The public docs live in this directory and publish at
<https://hoox.sh/pyne-rust/docs>. They are Mintlify-style MDX (`docs.json` plus
one `.mdx` per page), synced into the landing site by
`hoox-landing-page/scripts/sync-product-docs.mjs`.

`docs/port/` is historical engineering notes from the port. It is deliberately
**not** in `docs.json` navigation and is not part of the public docs tree. Keep
it in place; do not add it to the nav.

## Layout

```text
docs/
  docs.json                     Mintlify config: name, colors, SEO, 3 tabs
  index.mdx                     Hub — what pyne-rust is, numbers, tracks
  enduser/                      End User track
    index.mdx                   Track hub and reading order
    getting-started/            installation · quick-start · concepts
    guides/                     parsing · evaluating · unparsing · compiling ·
                                libraries · benchmarking · troubleshooting
    reference/                  glossary · faq
  reference/                    Reference track
    runtime.mdx                 EvalOptions, Bar, EvalOutput, na, spans
    public-api.mdx              Module and export surface
    parity.mdx                  PYNE SoT, goldens, smoke corpus
    missing-features.mdx        Known divergences and limits
    feature-matrix.mdx          default / jit / parallel / jit,parallel
  devops/                       DevOps track
    index.mdx                   Track hub
    local-development.mdx       Clone → green local gate
    architecture.mdx            Module map and shared kernels
    testing.mdx                 Suite layout and golden artifacts
    ci-cd.mdx                   ci.yml jobs and local equivalents
    release.mdx                 Tag → crates.io → docs.rs → GitHub Release
    distribution.mdx            Channels and what does not ship
    security.mdx                Reporting, gates, JIT trust model
    licensing.mdx               Dual license, headers, NOTICE
  llm.txt                       Plain-text page index
  llms.txt                      llmstxt.org site map
  README.md                     This file
  port/                         Historical engineering notes (not in nav)
```

## URL map

The site base is `/pyne-rust/docs`. Every page is listed in `docs.json`.

| Page | URL |
| --- | --- |
| Hub | https://hoox.sh/pyne-rust/docs |
| End User hub | https://hoox.sh/pyne-rust/docs/enduser |
| Installation | https://hoox.sh/pyne-rust/docs/enduser/getting-started/installation |
| Quick start | https://hoox.sh/pyne-rust/docs/enduser/getting-started/quick-start |
| Core concepts | https://hoox.sh/pyne-rust/docs/enduser/getting-started/concepts |
| Parsing | https://hoox.sh/pyne-rust/docs/enduser/guides/parsing |
| Evaluating | https://hoox.sh/pyne-rust/docs/enduser/guides/evaluating |
| Unparsing | https://hoox.sh/pyne-rust/docs/enduser/guides/unparsing |
| Compiling | https://hoox.sh/pyne-rust/docs/enduser/guides/compiling |
| Libraries | https://hoox.sh/pyne-rust/docs/enduser/guides/libraries |
| Benchmarking | https://hoox.sh/pyne-rust/docs/enduser/guides/benchmarking |
| Troubleshooting | https://hoox.sh/pyne-rust/docs/enduser/guides/troubleshooting |
| Glossary | https://hoox.sh/pyne-rust/docs/enduser/reference/glossary |
| FAQ | https://hoox.sh/pyne-rust/docs/enduser/reference/faq |
| Runtime contract | https://hoox.sh/pyne-rust/docs/reference/runtime |
| Public API | https://hoox.sh/pyne-rust/docs/reference/public-api |
| Parity | https://hoox.sh/pyne-rust/docs/reference/parity |
| Known divergences and limits | https://hoox.sh/pyne-rust/docs/reference/missing-features |
| Feature matrix | https://hoox.sh/pyne-rust/docs/reference/feature-matrix |
| DevOps hub | https://hoox.sh/pyne-rust/docs/devops |
| Local development | https://hoox.sh/pyne-rust/docs/devops/local-development |
| Architecture | https://hoox.sh/pyne-rust/docs/devops/architecture |
| Testing | https://hoox.sh/pyne-rust/docs/devops/testing |
| CI and workflows | https://hoox.sh/pyne-rust/docs/devops/ci-cd |
| Release | https://hoox.sh/pyne-rust/docs/devops/release |
| Distribution | https://hoox.sh/pyne-rust/docs/devops/distribution |
| Security | https://hoox.sh/pyne-rust/docs/devops/security |
| Licensing | https://hoox.sh/pyne-rust/docs/devops/licensing |

## Authoring checklist

1. Start with the license header block (copyright, AGPL text, commercial note,
   `SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial`).
2. Add frontmatter with `title` (≤ 60 chars) and `description` (one sentence,
   SEO-grade). No quotes inside double-quoted YAML; avoid `*`.
3. Add `# Title` and make `## Abstract` the first section.
4. Use a mermaid diagram when the page explains anything spatial. Quote node
   labels; use `<br/>` for line breaks.
5. Use tables for option, flag, and failure-mode matrices.
6. Use fenced code blocks with a language. Examples must compile or run against
   the current API; test them.
7. Cross-link with absolute site paths (`/pyne-rust/docs/...`), never relative
   `../` across tracks. Link repository files by GitHub URL.
8. Add the page to `docs.json` navigation **and** to `llm.txt` and `llms.txt`.
9. Run the repo-local checker (the same contract as the hoox-docs skill) and
   fix every error:

   ```sh
   node scripts/check-docs.mjs --base /pyne-rust/docs docs
   ```

10. No raw HTML outside the whitelist (`CardGroup`, `Card`, `Note`, `sub`,
    `sup`) and no raw `{`/`}` in prose; inline code is safe.
11. Facts come from the repository, not memory: `Cargo.toml` for version and
    toolchain, `tests/golden/` for counts, `okf/log.md` for the live record,
    `.github/workflows/` for CI jobs, `RELEASING.md` for the release runbook.

## Landing registration

The docs are not live until `hoox-landing-page` syncs and deploys them. The
owner must approve these steps; do not perform them from this repository.

1. Add `pyne-rust` to `PRODUCTS` in
   `hoox-landing-page/scripts/sync-product-docs.mjs`:
   - `id: "pyne-rust"`
   - `destRel: "content/pyne-rust-docs"`
   - `docsSrcRel: "docs"`
   - candidate checkout paths, highest-confidence first
   - marker file: `docs/docs.json`
2. Add the route `app/pyne-rust/docs/[[...slug]]/` and the markdown download
   route `app/pyne-rust/docs/files/`, copying an existing product (for example
   `pyne-ts`) and renaming. Register the product in `lib/docs-product.ts` and
   `lib/site-metadata.ts`; add `next.config` rewrites only if needed.
3. Run `node scripts/sync-product-docs.mjs`, then `bun run build`, and click
   every nav entry. The sync wipes and regenerates `content/pyne-rust-docs/`;
   never edit the generated copy.
4. Commit the synced content through the normal landing workflow. The product
   repo's `docs/` stays the editable source of truth.

## Notes

- The landing sanitizer strips the leading license header, converts HTML
  comments to MDX comments, escapes unsafe raw HTML, and applies the brand marks
  `Pine Script™` / `TradingView®`. Keep the header block first so the strip
  works.
- `docs.json` `redirects` are Mintlify-only; the landing ignores them. A moved
  page needs a stub, not a redirect.
- Sidebar labels come from the page path, not frontmatter. Keep slugs short and
  human-meaningful.
- `llm.txt` and `llms.txt` are copied verbatim to the site.
