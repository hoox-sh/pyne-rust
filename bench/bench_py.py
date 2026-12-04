#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Benchmark one Pine script on the installed Python `pynescript` engine.

Python is the semantic source of truth for the PYNE engine benchmark. This
wrapper imports the engine once and loops `Runtime.run(...)` internally, so
process startup is excluded from the warm timing. Cold is the first run in
this fresh process; warm is the median of `--repeat` runs after `--warmup`
untimed runs. Every run is a full parse + evaluate pass.

Usage:
    python3 bench/bench_py.py --script bench/corpus/01_sma.pine \\
        --bars /tmp/bars-2000.json --mode interpret --warmup 2 --repeat 5
    python3 bench/bench_py.py ... --values     # {"values":[...]} only

`--values` emits one JSON value per bar (`null` = Pine `na`), the wire format
the parity matrix consumes.
"""

from __future__ import annotations

import argparse
import json
import os
import resource
import statistics
import sys
import time
from typing import Any

from pynescript.runtime import Runtime


def load_bars(path: str) -> list[dict[str, Any]]:
    with open(path, encoding="utf-8") as fh:
        bars = json.load(fh)
    if not isinstance(bars, list) or not bars:
        raise SystemExit(f"{path}: expected a non-empty JSON array of bars")
    return bars


def peak_rss_mb() -> float | None:
    try:
        usage = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    except (AttributeError, OSError):
        return None
    # Linux reports KiB, macOS reports bytes.
    if sys.platform == "darwin":
        return usage / (1024.0 * 1024.0)
    return usage / 1024.0


def json_num(value: Any) -> float | int | None:
    """Coerce engine scalars (numpy floats included) to JSON-safe numbers."""
    if value is None:
        return None
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return value
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def out_column(result: dict[str, Any]) -> list[Any]:
    series = result.get("series") or {}
    values = series.get("out")
    if values is None:
        # Fallback: the last statement value per bar (corpus scripts end with
        # a bare `out`, so this is the same series when plot capture is off).
        values = result.get("plots") or []
    return [json_num(v) for v in values]


def run_once(source: str, bars: list[dict[str, Any]], mode: str) -> tuple[float, dict[str, Any]]:
    started = time.perf_counter()
    result = Runtime().run(source, bars, mode=mode)
    elapsed_ms = (time.perf_counter() - started) * 1000.0
    return elapsed_ms, result


def error_of(result: dict[str, Any]) -> str | None:
    err = result.get("error")
    if err:
        return str(err)
    if result.get("timed_out"):
        return "timed out"
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--script", required=True, help="Pine script path")
    parser.add_argument("--bars", required=True, help="JSON bars path")
    parser.add_argument("--mode", choices=("interpret", "compile", "auto"), default="interpret")
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--repeat", type=int, default=5)
    parser.add_argument("--json", dest="json_out", help="report path ('-' = stdout)")
    parser.add_argument("--values", action="store_true", help="print {'values':[...]} and exit")
    args = parser.parse_args(argv)

    if args.repeat <= 0:
        parser.error("--repeat must be positive")
    if args.warmup < 0:
        parser.error("--warmup must be non-negative")

    with open(args.script, encoding="utf-8") as fh:
        source = fh.read()
    bars = load_bars(args.bars)
    script_name = os.path.basename(args.script)

    if args.values:
        try:
            _, result = run_once(source, bars, args.mode)
        except Exception as exc:  # noqa: BLE001 - surface the engine error verbatim
            print(f"bench_py: {script_name}: {exc}", file=sys.stderr)
            return 1
        err = error_of(result)
        if err:
            print(f"bench_py: {script_name}: {err}", file=sys.stderr)
            return 1
        json.dump({"values": out_column(result)}, sys.stdout, separators=(",", ":"))
        sys.stdout.write("\n")
        return 0

    report: dict[str, Any] = {
        "engine": "python",
        "version": getattr(__import__("pynescript"), "__version__", None),
        "mode": args.mode,
        "script": args.script,
        "bars": {"source": "file", "path": args.bars, "count": len(bars)},
        "tolerance": 0.0,
        "baseline": {"configured": False},
    }
    script_row: dict[str, Any] = {
        "script": script_name,
        "status": "ok",
        "error": None,
        "parity": {"status": "skipped", "reason": "no baseline"},
        "timing": None,
    }

    try:
        cold_ms, result = run_once(source, bars, args.mode)
    except Exception as exc:  # noqa: BLE001
        script_row["status"] = "error"
        script_row["error"] = str(exc)
        report["scripts"] = [script_row]
        report["summary"] = {
            "total": 1,
            "ok": 0,
            "failed": 1,
            "parity_failed": 0,
            "total_ms": None,
            "peak_rss_mb": peak_rss_mb(),
        }
        report["timings_emitted"] = False
        report["warnings"] = ["engine error: no timing emitted"]
        _emit_report(report, args.json_out)
        return 1

    err = error_of(result)
    if err:
        script_row["status"] = "error"
        script_row["error"] = err
        report["scripts"] = [script_row]
        report["summary"] = {
            "total": 1,
            "ok": 0,
            "failed": 1,
            "parity_failed": 0,
            "total_ms": None,
            "peak_rss_mb": peak_rss_mb(),
        }
        report["timings_emitted"] = False
        report["warnings"] = ["engine error: no timing emitted"]
        _emit_report(report, args.json_out)
        return 1

    for _ in range(args.warmup):
        run_once(source, bars, args.mode)
    timings: list[float] = []
    for _ in range(args.repeat):
        elapsed, _ = run_once(source, bars, args.mode)
        timings.append(elapsed)
    median_ms = statistics.median(timings)

    script_row["timing"] = {
        "cold_ms": cold_ms,
        "median_ms": median_ms,
        "us_per_bar": (median_ms * 1000.0) / len(bars),
        "repeat": args.repeat,
        "warmup": args.warmup,
    }
    report["scripts"] = [script_row]
    report["summary"] = {
        "total": 1,
        "ok": 1,
        "failed": 0,
        "parity_failed": 0,
        "total_ms": median_ms,
        "peak_rss_mb": peak_rss_mb(),
    }
    report["timings_emitted"] = True
    report["warnings"] = []
    _emit_report(report, args.json_out)
    return 0


def _emit_report(report: dict[str, Any], json_out: str | None) -> None:
    text = json.dumps(report, separators=(",", ":"))
    if json_out == "-":
        print(text)
        return
    if json_out:
        with open(json_out, "w", encoding="utf-8") as fh:
            fh.write(text)
            fh.write("\n")
        return
    print(text)


if __name__ == "__main__":
    raise SystemExit(main())
