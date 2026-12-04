# PYNE engine benchmark harness

Reproducible corpus + runners for comparing the four PYNE engines on the same
Pine v6 scripts and the same deterministic OHLCV bars.

- **Python `pynescript` 0.7.6** is the semantic source of truth.
- **TypeScript `@hoox-sh/pyne-ts` 0.12.1** is measured from the sibling checkout.
- **Rust `pyne`** uses the existing `pyne-bench` binary (VM and IR backends).
- **Zig `pyne`** uses `pyne-zig/bench/bench.zig` (`zig build bench`).

## Layout

| Path | Role |
|---|---|
| `corpus/01_sma.pine` … `18_switch.pine` | 18 self-contained Pine v6 scripts; each plots a titled `out` and ends with a bare `out`. 17 declare `indicator(...)`; `14_strategy.pine` declares `strategy(...)` because Pine requires it for `strategy.*` calls. `06_scalar_math.pine` uses the v6 names `math.sqrt` / `math.sin` / `math.cos`. |
| `bars.py` | Deterministic OHLCV JSON generator (2,000 / 10,000 on demand; never committed) |
| `bench_py.py` | Python runner (`interpret` / `compile` / `auto`), cold + median-of-repeats |
| `bench_ts.ts` | TypeScript runner (`interpret` / `compile` / `auto`) |
| `smoke.py` | 7-row parity matrix vs Python interpret; writes `results/smoke/` |
| `results/` | Gitignored artifacts (values, summary, logs) |

## Bars

```sh
python3 bench/bars.py 2000  --out /tmp/bars-2000.json
python3 bench/bars.py 10000 --out /tmp/bars-10000.json
```

The formulas live in `bars.py` and in `PYNE-ENGINES.md`. Every engine must be
fed the same file; do not regenerate per engine.

## One script

```sh
python3 bench/bench_py.py --script bench/corpus/01_sma.pine \
  --bars /tmp/bars-2000.json --mode interpret --warmup 2 --repeat 5

bun run bench/bench_ts.ts --script bench/corpus/01_sma.pine \
  --bars /tmp/bars-2000.json --mode compile --warmup 2 --repeat 5

./target/release/pyne-bench emit --script bench/corpus/01_sma.pine \
  --bars /tmp/bars-2000.json --backend ir

../pyne-zig/zig-out/bin/pyne-bench --script bench/corpus/01_sma.pine \
  --bars /tmp/bars-2000.json --backend interpreter --values
```

`--values` prints `{"values":[...]}` (one value per bar, `null` = Pine `na`),
the wire format the parity matrix consumes.

## Whole corpus

```sh
cargo build --release --bin pyne-bench
(cd ../pyne-zig && zig build bench -Doptimize=ReleaseFast)

./target/release/pyne-bench --corpus bench/corpus --bars /tmp/bars-2000.json \
  --backend interpreter --warmup 2 --repeat 5 --json /tmp/rust-vm.json

../pyne-zig/zig-out/bin/pyne-bench --corpus bench/corpus \
  --bars /tmp/bars-2000.json --backend ir --warmup 2 --repeat 5 \
  --json /tmp/zig-ir.json
```

## Parity matrix

```sh
python3 bench/smoke.py --bars /tmp/bars-2000.json
# artifacts: bench/results/smoke/{summary.json,summary.md,values-*.json,run.log}
```

The reference is Python `interpret`. Comparison is per bar with
`rel_tol=1e-9, abs_tol=1e-9`; `na` matches only `na`. The matrix reports
parity counts and the first divergent bar for every engine/mode. Known engine
defects are reported, not hidden; `--strict` exits non-zero on any divergence.

## Method notes

- Cold is the first run in a fresh process; warm is the median of `--repeat`
  runs after `--warmup` untimed runs. Every run is a full parse + evaluate
  pass.
- Python/TypeScript use one process per script. Rust and Zig run the whole
  corpus in one process per backend, like the original report.
- Peak RSS is `VmHWM` (`/proc/self/status`) or Python `ru_maxrss`.
- Load average is recorded by `smoke.py`. Timing under load > 4 is provisional;
  parity is unaffected.
