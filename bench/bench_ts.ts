#!/usr/bin/env bun
// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
/**
 * Benchmark one Pine script on the TypeScript `@hoox-sh/pyne-ts` engine.
 *
 * Imports the sibling checkout at `../../pyne-ts/src/index.ts`, so the
 * measured source is exactly the repo under test. The engine is imported
 * once; each run is a full parse + evaluate pass. Cold is the first run in
 * this fresh process; warm is the median of `--repeat` runs after `--warmup`
 * untimed runs.
 *
 * Usage:
 *   bun run bench/bench_ts.ts --script bench/corpus/01_sma.pine \
 *     --bars /tmp/bars-2000.json --mode interpret --warmup 2 --repeat 5
 *   bun run bench/bench_ts.ts ... --values     # {"values":[...]} only
 *
 * `--values` emits one JSON value per bar (`null` = Pine `na`).
 */

import { readFileSync, writeFileSync } from "node:fs";
import { basename, resolve } from "node:path";
import { Runtime, compileToResult } from "../../pyne-ts/src/index.ts";

type Mode = "interpret" | "compile" | "auto";

interface Args {
  script: string;
  bars: string;
  mode: Mode;
  warmup: number;
  repeat: number;
  json: string | null;
  values: boolean;
}

interface RunResult {
  series?: Record<string, Array<number | null>>;
  plots?: Array<number | null>;
  error?: string | null;
  auto_backend?: string;
  compile_fallback_reason?: string;
}

function parseArgs(argv: string[]): Args {
  const args: Args = {
    script: "",
    bars: "",
    mode: "interpret",
    warmup: 2,
    repeat: 5,
    json: null,
    values: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]!;
    const next = (): string => {
      const v = argv[++i];
      if (v == null) throw new Error(`missing value for ${a}`);
      return v;
    };
    switch (a) {
      case "--script":
        args.script = next();
        break;
      case "--bars":
        args.bars = next();
        break;
      case "--mode": {
        const m = next();
        if (m !== "interpret" && m !== "compile" && m !== "auto") {
          throw new Error(`bad --mode ${m}`);
        }
        args.mode = m;
        break;
      }
      case "--warmup":
        args.warmup = Number(next());
        break;
      case "--repeat":
        args.repeat = Number(next());
        break;
      case "--json":
        args.json = next();
        break;
      case "--values":
        args.values = true;
        break;
      case "-h":
      case "--help":
        console.log(
          "usage: bench_ts.ts --script <file> --bars <file> [--mode interpret|compile|auto] [--warmup N] [--repeat N] [--json path|-] [--values]",
        );
        process.exit(0);
      default:
        throw new Error(`unknown argument ${a}`);
    }
  }
  if (!args.script) throw new Error("--script is required");
  if (!args.bars) throw new Error("--bars is required");
  if (!Number.isInteger(args.repeat) || args.repeat <= 0)
    throw new Error("--repeat must be positive");
  if (!Number.isInteger(args.warmup) || args.warmup < 0)
    throw new Error("--warmup must be non-negative");
  return args;
}

function peakRssMb(): number | null {
  try {
    const status = readFileSync("/proc/self/status", "utf8");
    const match = /^VmHWM:\s+([0-9.]+)\s+kB/m.exec(status);
    return match ? Number(match[1]) / 1024 : null;
  } catch {
    return null;
  }
}

function runOnce(
  source: string,
  bars: unknown[],
  mode: Mode,
): { ms: number; result: RunResult } {
  const t0 = performance.now();
  let result: RunResult;
  if (mode === "compile") {
    result = compileToResult(source, bars as never) as unknown as RunResult;
  } else {
    result = new Runtime().run(source, bars as never, {
      mode,
    }) as unknown as RunResult;
  }
  return { ms: performance.now() - t0, result };
}

function outColumn(result: RunResult): Array<number | null> {
  return result.series?.out ?? result.plots ?? [];
}

function median(xs: number[]): number {
  const sorted = [...xs].sort((a, b) => a - b);
  const n = sorted.length;
  if (n === 0) return 0;
  return n % 2 === 1
    ? sorted[(n - 1) / 2]!
    : (sorted[n / 2 - 1]! + sorted[n / 2]!) / 2;
}

function emit(report: unknown, jsonOut: string | null): void {
  const text = JSON.stringify(report);
  if (jsonOut === "-") {
    console.log(text);
    return;
  }
  if (jsonOut) {
    writeFileSync(jsonOut, `${text}\n`);
    return;
  }
  console.log(text);
}

function main(): number {
  const args = parseArgs(process.argv.slice(2));
  const source = readFileSync(args.script, "utf8");
  const bars = JSON.parse(readFileSync(args.bars, "utf8")) as unknown[];
  if (!Array.isArray(bars) || bars.length === 0) {
    throw new Error(`${args.bars}: expected a non-empty JSON array of bars`);
  }
  const scriptName = basename(resolve(args.script));

  if (args.values) {
    try {
      const { result } = runOnce(source, bars, args.mode);
      if (result.error) {
        console.error(`bench_ts: ${scriptName}: ${result.error}`);
        return 1;
      }
      console.log(JSON.stringify({ values: outColumn(result) }));
      return 0;
    } catch (err) {
      console.error(
        `bench_ts: ${scriptName}: ${err instanceof Error ? err.message : String(err)}`,
      );
      return 1;
    }
  }

  const report: Record<string, unknown> = {
    engine: "typescript",
    version: "0.12.1",
    mode: args.mode,
    script: args.script,
    bars: { source: "file", path: args.bars, count: bars.length },
    tolerance: 0.0,
    baseline: { configured: false },
  };
  const row: Record<string, unknown> = {
    script: scriptName,
    status: "ok",
    error: null,
    parity: { status: "skipped", reason: "no baseline" },
    timing: null,
  };

  let cold: { ms: number; result: RunResult };
  try {
    cold = runOnce(source, bars, args.mode);
  } catch (err) {
    row.status = "error";
    row.error = err instanceof Error ? err.message : String(err);
    report.scripts = [row];
    report.summary = {
      total: 1,
      ok: 0,
      failed: 1,
      parity_failed: 0,
      total_ms: null,
      peak_rss_mb: peakRssMb(),
    };
    report.timings_emitted = false;
    report.warnings = ["engine error: no timing emitted"];
    emit(report, args.json);
    return 1;
  }
  if (cold.result.error) {
    row.status = "error";
    row.error = cold.result.error;
    report.scripts = [row];
    report.summary = {
      total: 1,
      ok: 0,
      failed: 1,
      parity_failed: 0,
      total_ms: null,
      peak_rss_mb: peakRssMb(),
    };
    report.timings_emitted = false;
    report.warnings = ["engine error: no timing emitted"];
    emit(report, args.json);
    return 1;
  }

  for (let i = 0; i < args.warmup; i++) runOnce(source, bars, args.mode);
  const timings: number[] = [];
  for (let i = 0; i < args.repeat; i++)
    timings.push(runOnce(source, bars, args.mode).ms);
  const med = median(timings);

  row.timing = {
    cold_ms: cold.ms,
    median_ms: med,
    us_per_bar: (med * 1000) / bars.length,
    repeat: args.repeat,
    warmup: args.warmup,
  };
  report.scripts = [row];
  report.summary = {
    total: 1,
    ok: 1,
    failed: 0,
    parity_failed: 0,
    total_ms: med,
    peak_rss_mb: peakRssMb(),
  };
  report.timings_emitted = true;
  report.warnings = [];
  emit(report, args.json);
  return 0;
}

process.exit(main());
