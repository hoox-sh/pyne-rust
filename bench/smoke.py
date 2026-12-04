#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Run the PYNE engine parity matrix: every engine vs Python interpret.

The reference is the installed Python `pynescript` interpreter (the semantic
source of truth). Each candidate is compared bar-for-bar on the `out` plot
with `rel_tol=1e-9, abs_tol=1e-9`; `na` matches only `na`.

This script only measures. It does not fix engines. Known divergences are
reported with the script, first divergent bar, and both values.

Usage:
    python3 bench/smoke.py --bars /tmp/bars-2000.json
    python3 bench/smoke.py --bars /tmp/bars-2000.json --engines rust-vm,zig-ir
    python3 bench/smoke.py --bars /tmp/bars-2000.json --strict

Artifacts land in `bench/results/smoke/` (gitignored):
    summary.json, summary.md, values-<engine>.json, run.log
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

BENCH_DIR = Path(__file__).resolve().parent
REPO_ROOT = BENCH_DIR.parent
WORKSPACE = REPO_ROOT.parent
CORPUS_DIR = BENCH_DIR / "corpus"
ZIG_BENCH = WORKSPACE / "pyne-zig" / "zig-out" / "bin" / "pyne-bench"
RUST_BENCH = REPO_ROOT / "target" / "release" / "pyne-bench"

ENGINES: dict[str, dict[str, Any]] = {
    "py-interpret": {"kind": "python", "mode": "interpret", "label": "Python interpret (reference)"},
    "ts-interpret": {"kind": "ts", "mode": "interpret", "label": "TS interpret"},
    "ts-compile": {"kind": "ts", "mode": "compile", "label": "TS compile"},
    "rust-vm": {"kind": "rust", "backend": "interpreter", "label": "Rust VM"},
    "rust-ir": {"kind": "rust", "backend": "ir", "label": "Rust IR"},
    "zig-interpret": {"kind": "zig", "backend": "interpreter", "label": "Zig interpreter"},
    "zig-ir": {"kind": "zig", "backend": "ir", "label": "Zig IR"},
}
REFERENCE = "py-interpret"


def command_for(engine: str, script: Path, bars: Path) -> list[str]:
    spec = ENGINES[engine]
    kind = spec["kind"]
    if kind == "python":
        return [
            sys.executable,
            str(BENCH_DIR / "bench_py.py"),
            "--script",
            str(script),
            "--bars",
            str(bars),
            "--mode",
            spec["mode"],
            "--values",
        ]
    if kind == "ts":
        return [
            "bun",
            "run",
            str(BENCH_DIR / "bench_ts.ts"),
            "--script",
            str(script),
            "--bars",
            str(bars),
            "--mode",
            spec["mode"],
            "--values",
        ]
    if kind == "rust":
        return [
            str(RUST_BENCH),
            "emit",
            "--script",
            str(script),
            "--bars",
            str(bars),
            "--backend",
            spec["backend"],
        ]
    if kind == "zig":
        return [
            str(ZIG_BENCH),
            "--script",
            str(script),
            "--bars",
            str(bars),
            "--backend",
            spec["backend"],
            "--values",
        ]
    raise AssertionError(f"unknown engine kind {kind}")


def run_values(engine: str, script: Path, bars: Path, timeout: float) -> tuple[list[Any] | None, str | None, float]:
    started = time.perf_counter()
    try:
        proc = subprocess.run(
            command_for(engine, script, bars),
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired:
        return None, f"timeout after {timeout:g}s", (time.perf_counter() - started) * 1000.0
    elapsed_ms = (time.perf_counter() - started) * 1000.0
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip().splitlines()
        return None, f"exit {proc.returncode}: {detail[-1] if detail else '<no output>'}", elapsed_ms
    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return None, f"invalid JSON: {exc}", elapsed_ms
    values = payload.get("values")
    if not isinstance(values, list):
        return None, "output has no values array", elapsed_ms
    return values, None, elapsed_ms


def compare(reference: list[Any], candidate: list[Any]) -> dict[str, Any]:
    if len(reference) != len(candidate):
        return {
            "status": "mismatch",
            "reason": "length",
            "reference_length": len(reference),
            "candidate_length": len(candidate),
            "first_divergent_bar": min(len(reference), len(candidate)),
        }
    for i, (a, b) in enumerate(zip(reference, candidate)):
        if a is None or b is None:
            if a is None and b is None:
                continue
            return {
                "status": "mismatch",
                "reason": "na",
                "first_divergent_bar": i,
                "reference": a,
                "candidate": b,
            }
        if isinstance(a, bool) or isinstance(b, bool):
            if a != b:
                return {
                    "status": "mismatch",
                    "reason": "bool",
                    "first_divergent_bar": i,
                    "reference": a,
                    "candidate": b,
                }
            continue
        try:
            fa, fb = float(a), float(b)
        except (TypeError, ValueError):
            if a != b:
                return {
                    "status": "mismatch",
                    "reason": "type",
                    "first_divergent_bar": i,
                    "reference": a,
                    "candidate": b,
                }
            continue
        if math.isnan(fa) or math.isnan(fb):
            if math.isnan(fa) and math.isnan(fb):
                continue
            return {
                "status": "mismatch",
                "reason": "nan",
                "first_divergent_bar": i,
                "reference": a,
                "candidate": b,
            }
        if not math.isclose(fa, fb, rel_tol=1e-9, abs_tol=1e-9):
            return {
                "status": "mismatch",
                "reason": "value",
                "first_divergent_bar": i,
                "reference": a,
                "candidate": b,
                "abs_diff": abs(fa - fb),
                "rel_diff": abs(fa - fb) / max(abs(fa), abs(fb), 1e-300),
            }
    return {"status": "pass"}


def host_info() -> dict[str, Any]:
    load = os.getloadavg() if hasattr(os, "getloadavg") else (None, None, None)
    return {
        "hostname": platform.node(),
        "platform": platform.platform(),
        "machine": platform.machine(),
        "cpu_count": os.cpu_count(),
        "python": platform.python_version(),
        "load_1m": load[0],
        "load_5m": load[1],
        "load_15m": load[2],
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bars", required=True, help="JSON bars path")
    parser.add_argument("--corpus", default=str(CORPUS_DIR), help="corpus directory")
    parser.add_argument("--outdir", default=str(BENCH_DIR / "results" / "smoke"), help="artifact directory")
    parser.add_argument(
        "--engines",
        default=",".join(ENGINES),
        help=f"comma-separated subset of: {','.join(ENGINES)}",
    )
    parser.add_argument("--timeout", type=float, default=300.0, help="per-call timeout seconds")
    parser.add_argument("--strict", action="store_true", help="exit non-zero on any divergence")
    args = parser.parse_args(argv)

    selected = [e.strip() for e in args.engines.split(",") if e.strip()]
    unknown = [e for e in selected if e not in ENGINES]
    if unknown:
        parser.error(f"unknown engines: {', '.join(unknown)}")
    if REFERENCE not in selected:
        selected.insert(0, REFERENCE)

    bars_path = Path(args.bars).resolve()
    corpus = Path(args.corpus).resolve()
    outdir = Path(args.outdir).resolve()
    outdir.mkdir(parents=True, exist_ok=True)
    scripts = sorted(corpus.glob("*.pine"))
    if not scripts:
        parser.error(f"no .pine files in {corpus}")

    log_lines: list[str] = []

    def log(line: str) -> None:
        print(line)
        log_lines.append(line)

    log(f"pyne smoke matrix — {datetime.now(timezone.utc).isoformat()}")
    log(f"bars: {bars_path}  scripts: {len(scripts)}  engines: {', '.join(selected)}")
    log(f"host: {json.dumps(host_info())}")

    values_by_engine: dict[str, dict[str, list[Any] | None]] = {e: {} for e in selected}
    errors: dict[str, dict[str, str]] = {e: {} for e in selected}
    elapsed: dict[str, dict[str, float]] = {e: {} for e in selected}

    for engine in selected:
        log(f"\n== {engine} ({ENGINES[engine]['label']})")
        for script in scripts:
            values, err, ms = run_values(engine, script, bars_path, args.timeout)
            elapsed[engine][script.name] = ms
            if err:
                errors[engine][script.name] = err
                values_by_engine[engine][script.name] = None
                log(f"  {script.name:<24} ERROR  {err}")
            else:
                values_by_engine[engine][script.name] = values
                log(f"  {script.name:<24} ok     {len(values)} values  {ms:.0f} ms")

    reference_values = values_by_engine[REFERENCE]
    reference_errors = errors[REFERENCE]
    matrix: dict[str, dict[str, Any]] = {}
    engine_summary: dict[str, dict[str, Any]] = {}

    for engine in selected:
        if engine == REFERENCE:
            continue
        per_script: dict[str, Any] = {}
        pass_count = 0
        fail_count = 0
        error_count = 0
        for script in scripts:
            name = script.name
            if reference_errors.get(name):
                per_script[name] = {"status": "skipped", "reason": f"reference error: {reference_errors[name]}"}
                continue
            if errors[engine].get(name):
                per_script[name] = {"status": "error", "error": errors[engine][name]}
                error_count += 1
                continue
            verdict = compare(reference_values[name] or [], values_by_engine[engine][name] or [])
            per_script[name] = verdict
            if verdict["status"] == "pass":
                pass_count += 1
            else:
                fail_count += 1
        matrix[engine] = per_script
        engine_summary[engine] = {
            "label": ENGINES[engine]["label"],
            "scripts": len(scripts),
            "parity": pass_count,
            "mismatched": fail_count,
            "errors": error_count,
            "divergences": [
                {"script": name, **verdict}
                for name, verdict in per_script.items()
                if verdict["status"] in ("mismatch", "error")
            ],
        }

    # Persist raw values per engine (gitignored; large).
    for engine in selected:
        path = outdir / f"values-{engine}.json"
        with open(path, "w", encoding="utf-8") as fh:
            json.dump(values_by_engine[engine], fh, separators=(",", ":"))
            fh.write("\n")

    summary = {
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "bars": str(bars_path),
        "bar_count": len(next(iter(reference_values.values())) or []),
        "corpus": str(corpus),
        "script_count": len(scripts),
        "reference": REFERENCE,
        "tolerance": {"rel_tol": 1e-9, "abs_tol": 1e-9},
        "host": host_info(),
        "engines": engine_summary,
        "errors": errors,
        "elapsed_ms": elapsed,
    }
    with open(outdir / "summary.json", "w", encoding="utf-8") as fh:
        json.dump(summary, fh, indent=2)
        fh.write("\n")

    lines: list[str] = []
    lines.append("# PYNE engine smoke parity\n")
    lines.append(f"- Bars: `{bars_path}` ({summary['bar_count']} bars)")
    lines.append(f"- Scripts: {len(scripts)}")
    lines.append(f"- Reference: `{REFERENCE}`")
    lines.append(f"- Tolerance: rel_tol=1e-9, abs_tol=1e-9; `na` matches only `na`")
    lines.append(f"- Generated: {summary['generated_at']}\n")
    lines.append("| Engine / mode | Parity | Mismatched | Errors |")
    lines.append("|---|---:|---:|---:|")
    for engine in selected:
        if engine == REFERENCE:
            lines.append(f"| {ENGINES[engine]['label']} | reference | 0 | {len(reference_errors)} |")
            continue
        s = engine_summary[engine]
        lines.append(f"| {s['label']} | **{s['parity']}/{s['scripts']}** | {s['mismatched']} | {s['errors']} |")
    lines.append("")
    divergences = [
        (engine, d)
        for engine in selected
        if engine != REFERENCE
        for d in engine_summary[engine]["divergences"]
    ]
    if divergences:
        lines.append("## Divergences\n")
        lines.append("| Engine | Script | Kind | First bar | Reference | Candidate |")
        lines.append("|---|---|---|---:|---|---|")
        for engine, d in divergences:
            if d["status"] == "error":
                lines.append(f"| {ENGINES[engine]['label']} | `{d['script']}` | error | — | — | {d.get('error', '')} |")
            else:
                lines.append(
                    f"| {ENGINES[engine]['label']} | `{d['script']}` | {d.get('reason', '')} | "
                    f"{d.get('first_divergent_bar', '')} | {d.get('reference', '')} | {d.get('candidate', '')} |"
                )
        lines.append("")
    else:
        lines.append("No divergences.\n")
    (outdir / "summary.md").write_text("\n".join(lines), encoding="utf-8")
    log("")
    log("\n".join(lines))

    with open(outdir / "run.log", "w", encoding="utf-8") as fh:
        fh.write("\n".join(log_lines))
        fh.write("\n")

    if args.strict and divergences:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
