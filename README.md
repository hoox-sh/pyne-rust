<!--
  Copyright (c) 2026 HOOX · jango-blockchained (hoox-sh)
  SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
-->

# pyne-rust

Rust library for the **PYNE Pine Script v6 toolchain**: lex, parse, unparse,
evaluate, and compile to a verified stack IR or the optional Cranelift backend.

**0.1.0** · crate `pyne` · unpublished

<div align="center">

![HOOX — Distributed by design](brand/png/tagline-distributed-by-design-github-1280x640-br-split-dark.png)

[![HOOX](https://img.shields.io/badge/HOOX-mesh-f38020?style=flat-square)](https://github.com/hoox-sh/hoox)
[![PYNE](https://img.shields.io/badge/PYNE-engine-3776ab?style=flat-square)](https://github.com/hoox-sh/pyne)
[![AXIS](https://img.shields.io/badge/AXIS-chart-5a0fc8?style=flat-square)](https://github.com/hoox-sh/axis)
[![CI](https://img.shields.io/github/actions/workflow/status/hoox-sh/pyne-rust/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/hoox-sh/pyne-rust/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.100.1-dea584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Parity](https://img.shields.io/badge/parity-942%2F942-3776ab?style=flat-square)](PARITY.md)
[![Tests](https://img.shields.io/badge/tests-3%2C154-22c55e?style=flat-square)](PARITY.md)
[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later_OR_LicenseRef--Commercial-6b7280?style=flat-square)](LICENSING.md)

[hoox.sh](https://hoox.sh) · [hoox.sh/pyne-rust](https://hoox.sh/pyne-rust) · [docs](https://hoox.sh/pyne-rust/docs) · [CHANGELOG](CHANGELOG.md)

</div>

pyne-rust is the **Rust engine** member of the [PYNE](https://github.com/hoox-sh/pyne) toolchain. [HOOX](https://github.com/hoox-sh/hoox) is the execution mesh; [AXIS](https://github.com/hoox-sh/axis) is the charting PWA. All three publish under [hoox.sh](https://hoox.sh).

The crate is `pyne` (**0.1.0**). It is a library, not a charting platform, not a
market-data client, and not a sandbox for untrusted scripts. The Python
[`pynescript`](https://github.com/hoox-sh/pyne) package and its ANTLR grammar
are the source of truth; when semantics disagree, Python wins and the Rust side
is the bug.

---

## Status

- **0.1.0**, pre-1.0. The public API is not frozen.
- **Parity:** [`PARITY.md`](PARITY.md) is the authoritative audit: **942 / 942**
  PYNE 0.7.6 registered builtin names are implemented, with **0** missing,
  **0** stubs, **0** out-of-scope, and **0** host-dependent. Every namespace is
  at **100%**.
- **Tests:** **3,154 passed / 0 failed / 0 ignored** in the default feature set;
  **3,234 passed / 0 failed / 3 ignored** with `--all-features` (the ignored
  tests are opt-in timing gates).
- **Smoke corpus:** last recorded **19/20** on 2026-11-30; the one failure is a
  Markdown document in the corpus, so the durable corpus is **19/19**.
- **Compiled backend:** experimental, `jit` feature, default off, trusted
  scripts only. The VM is the parity oracle.

## Install

Once 0.1.0 is on crates.io:

```sh
cargo add pyne
cargo add pyne --features jit,parallel
```

From source:

```sh
git clone https://github.com/hoox-sh/pyne-rust.git
cd pyne-rust
rustup show          # reads rust-toolchain.toml (1.100.1)
cargo build
```

The MSRV is Rust **1.100.1** (`rust-version` in `Cargo.toml`).

## Five-minute example

```rust
use pyne::eval::{eval_bars, Bar};
use pyne::parser::parse;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let src = r#"//@version=6
indicator("SMA")
plot(ta.sma(close, 3))
"#;

    let script = parse(src)?;

    let bars: Vec<Bar> = (0..5)
        .map(|i| {
            let close = 10.0 + i as f64;
            Bar::new(
                close,
                close + 1.0,
                close - 1.0,
                close,
                100.0,
                1_700_000_000 + i * 86_400,
            )
        })
        .collect();

    let values = eval_bars(&script, &bars)?;
    println!("{} bars, last={:?}", values.len(), values.last());
    Ok(())
}
```

The same script can run through the IR:

```rust
let out = pyne::ir::eval_bars_ir(&script, &bars)?;
println!("plots={} values={}", out.plots.len(), out.values.len());
```

## Feature flags

| Feature | Default | What it enables |
| --- | --- | --- |
| `jit` | off | Cranelift compiled backend (`Backend::Compiled` / `Auto`) |
| `parallel` | off | `rayon`-backed parallel parameter sweeps |
| `jit-verify` | off | `jit` plus the Cranelift verifier in release builds |

`jit` is for trusted, first-party scripts or out-of-process workers. It is not
a sandbox. Untrusted Pine stays on the VM.

## Documentation

- [Docs hub](https://hoox.sh/pyne-rust/docs)
- [End User](https://hoox.sh/pyne-rust/docs/enduser) — install, quick start,
  concepts, guides
- [Reference](https://hoox.sh/pyne-rust/docs/reference/runtime) — runtime
  contract, public API, parity, known divergences and limits, feature matrix
- [DevOps](https://hoox.sh/pyne-rust/docs/devops) — local development,
  architecture, testing, CI, release, distribution, security, licensing
- [`llms.txt`](https://hoox.sh/pyne-rust/docs/llms.txt) and
  [`llm.txt`](https://hoox.sh/pyne-rust/docs/llm.txt) for machine-readable maps

## Command-line interface

The crate also carries a `pyne` CLI for running scripts without a Rust host.
It ships as source only — `cargo install pyne --locked` works once the 0.1.0
release is tagged and on crates.io; nothing is published yet. Until then,
build it from source (`cargo build --release --bin pyne`):

```sh
cargo install pyne --locked        # VM-only build; works after the 0.1.0 tag is published
pyne check script.pine             # parse + static import check; silent on success
pyne eval script.pine --bars bars.csv
pyne eval script.pine --bars bars.csv --format json
```

`pyne check`/`pyne eval` take a script path (or `-` for stdin), bars as CSV or
JSON (or `--bars-synth N` for a deterministic synthetic series), and exit `0`
(ok), `1` (script failure), or `2` (usage/IO error). stdout carries data,
stderr carries diagnostics. The CLI is VM-only by design — the `jit` feature is
never enabled for it. See the
[CLI guide](https://hoox.sh/pyne-rust/docs/enduser/cli) for the full contract.

`pyne-bench` is a separate, internal benchmark harness shipped with the crate.
See the [benchmarking guide](https://hoox.sh/pyne-rust/docs/enduser/guides/benchmarking).

## Build and test

```sh
./scripts/verify.sh all          # fmt, clippy, OKF, goldens, tests
./scripts/verify-features.sh     # default, jit, parallel, jit+parallel
cargo test --features jit        # compiled-backend parity suites
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). A signed contributor agreement is
required before a pull request is merged.

---

## Ecosystem

```
                    https://hoox.sh
           ┌──────────────┼──────────────┐
           ▼              ▼              ▼
         HOOX            PYNE           AXIS
    (edge execution)  (Pine engine)  (charting UI)
```

| Product | Role | Docs |
| --- | --- | --- |
| **HOOX** | Signal in → risk → CEX / DEX hop → notify | [docs.hoox.sh](https://docs.hoox.sh) |
| **PYNE** | Pine Script™ grammar, AST, dual-engine runtime, LSP, Pro API | [hoox.sh/pyne/docs](https://hoox.sh/pyne/docs) |
| **AXIS** | Installable charting PWA (Solid + Vite; offline via Pyodide) | [hoox.sh/axis/docs](https://hoox.sh/axis/docs) |
| **pyne-rust** | Rust engine: lexer, parser/AST, VM, optional Cranelift backend (this repo) | [hoox.sh/pyne-rust/docs](https://hoox.sh/pyne-rust/docs) |

Satellites: [PyneTS](https://github.com/hoox-sh/pyne-ts), [pyne-worker](https://github.com/hoox-sh/pyne-worker), [pyne-agent-worker](https://github.com/hoox-sh/pyne-agent-worker), [pyne-lsp / pyne-vscode](https://github.com/hoox-sh/pyne), [axis-plugin-boilerplate](https://github.com/hoox-sh/axis-plugin-boilerplate).

---

## License

**SPDX:** `AGPL-3.0-or-later OR LicenseRef-Commercial` · Copyright (C) 2026 jango_blockchained · [LICENSE](./LICENSE) · [LICENSING.md](./LICENSING.md) · [NOTICE](./NOTICE).

Educational and research use. Trading involves substantial risk of loss. This is not financial advice.

_Pine Script™_ and _TradingView®_ are trademarks of [TradingView, Inc.](https://www.tradingview.com/); _Cloudflare®_ is a trademark of Cloudflare, Inc. pyne-rust is an independent, unofficial implementation. It is not affiliated with, authorized by, sponsored by, or endorsed by TradingView, Inc. or Cloudflare, Inc.
