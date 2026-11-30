# pyne-rust

Rust library for the **PYNE Pine Script v6 toolchain**: lex, parse, unparse,
evaluate, and compile to a verified stack IR or the optional Cranelift backend.

The crate is `pyne` (**0.1.0**). It is a library, not a charting platform, not a
market-data client, and not a sandbox for untrusted scripts. The Python
[`pynescript`](https://github.com/hoox-sh/pyne) package and its ANTLR grammar
are the source of truth; when semantics disagree, Python wins and the Rust side
is the bug.

## Status

- **0.1.0**, pre-1.0. The public API is not frozen. It is **not** full Pine v6
  and not drop-in compatible with PYNE for real scripts.
- **Parity:** [`PARITY.md`](PARITY.md) is the authoritative audit. Against PYNE
  0.7.6's **942** registered builtins: **315 implemented**, **4
  registered-but-stubbed** (`request.security`, `strategy.order`,
  `strategy.cancel`, `strategy.cancel_all`), **394 missing**, **34
  host-dependent**, and **195 out of scope**.
- **Tests:** **2,009 passed / 0 failed / 0 ignored** in the default feature set;
  **2,080 passed / 0 failed / 3 ignored** with `--all-features` (the ignored
  tests are opt-in timing gates).
- **Smoke corpus:** not runnable in the current environment (local library
  mirror absent); the last recorded run was **19/20** on 2026-11-30.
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
rustup show          # reads rust-toolchain.toml (1.95.0)
cargo build
```

The MSRV is Rust **1.95.0** (`rust-version` in `Cargo.toml`).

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
  contract, public API, parity, missing features, feature matrix
- [DevOps](https://hoox.sh/pyne-rust/docs/devops) — local development,
  architecture, testing, CI, release, distribution, security, licensing
- [`llms.txt`](https://hoox.sh/pyne-rust/docs/llms.txt) and
  [`llm.txt`](https://hoox.sh/pyne-rust/docs/llm.txt) for machine-readable maps

## Build and test

```sh
./scripts/verify.sh all          # fmt, clippy, OKF, goldens, tests
./scripts/verify-features.sh     # default, jit, parallel, jit+parallel
cargo test --features jit        # compiled-backend parity suites
```

`pyne-bench` is a benchmark harness shipped with the crate, not a user-facing
CLI. See the [benchmarking guide](https://hoox.sh/pyne-rust/docs/enduser/guides/benchmarking).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). A signed contributor agreement is
required before a pull request is merged.

## License

pyne-rust is dual-licensed: **AGPL-3.0-or-later** for open source (see
[`LICENSE`](LICENSE)) and a commercial license for proprietary embedding (see
[`LICENSING.md`](LICENSING.md)). The combined SPDX expression is
`AGPL-3.0-or-later OR LicenseRef-Commercial`. Third-party notices are in
[`NOTICE`](NOTICE).

_Pine Script™ and TradingView® are trademarks of TradingView, Inc. pyne-rust is
an independent, unofficial implementation and is not affiliated with,
authorized by, sponsored by, or endorsed by TradingView, Inc._
