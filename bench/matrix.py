#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Run the full PYNE engine benchmark matrix and write machine-readable results.

This driver does not implement an engine or a timer. It generates the shared
bars with ``bench/bars.py`` and invokes the existing runners:

* ``bench/bench_py.py``   — Python interpret / compile, one process per script
* ``bench/bench_ts.ts``   — TypeScript interpret / compile, one process per script
* ``pyne-bench`` (Rust)   — VM / IR, one process per corpus and backend
* ``pyne-bench`` (Zig)    — interpreter / IR, one process per corpus and backend
* ``bench/smoke.py``      — parity matrix, reused as-is

Method (matches the report): every run is a full parse + evaluate pass, warmup
2, median of 5, cold is the first run in a fresh process (Python/TS) or the
first run per script inside the corpus process (Rust/Zig). Python compile
memoizes compiled scripts by source hash in-process, so its warm number is
parse + cached evaluate; the cold number carries the Numba compile.

Usage:
    python3 bench/matrix.py
    python3 bench/matrix.py --outdir bench/results/matrix --warmup 2 --repeat 5

Artifacts (gitignored) under ``bench/results/matrix/``:
    summary.json, summary.md, run.log, bars-*.json,
    {2000,10000}/<row>.json, raw/, parity/, work/
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.metadata
import importlib.util
import json
import os
import platform
import re
import shlex
import shutil
import statistics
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
PY_BENCH = BENCH_DIR / "bench_py.py"
TS_BENCH = BENCH_DIR / "bench_ts.ts"
SMOKE = BENCH_DIR / "smoke.py"
BARS_GEN = BENCH_DIR / "bars.py"
RUST_BENCH = REPO_ROOT / "target" / "release" / "pyne-bench"
ZIG_BENCH = WORKSPACE / "pyne-zig" / "zig-out" / "bin" / "pyne-bench"
PYNE_TS = WORKSPACE / "pyne-ts"
PYNE_ZIG = WORKSPACE / "pyne-zig"

LOAD_THRESHOLD = 4.0
BAR_COUNTS = (2000, 10000)
SUBSET_10K = ("01_sma.pine", "03_rsi.pine", "06_scalar_math.pine", "14_strategy.pine")
REPRESENTATIVE_COLD = ("01_sma.pine", "03_rsi.pine", "14_strategy.pine")
RSS_SCRIPTS = ("03_rsi.pine", "14_strategy.pine")
REFERENCE = "py-interpret"

ROWS: tuple[dict[str, str], ...] = (
    {"id": "py-interpret", "kind": "python", "mode": "interpret", "label": "Python interpret"},
    {"id": "py-compile", "kind": "python", "mode": "compile", "label": "Python compile"},
    {"id": "ts-interpret", "kind": "ts", "mode": "interpret", "label": "TS interpret"},
    {"id": "ts-compile", "kind": "ts", "mode": "compile", "label": "TS compile"},
    {"id": "rust-vm", "kind": "rust", "backend": "interpreter", "label": "Rust VM"},
    {"id": "rust-ir", "kind": "rust", "backend": "ir", "label": "Rust IR"},
    {"id": "zig-interpret", "kind": "zig", "backend": "interpreter", "label": "Zig interpreter"},
    {"id": "zig-ir", "kind": "zig", "backend": "ir", "label": "Zig IR"},
)

# Phase 1 parity, used only to flag a regression. The smoke matrix covers seven
# rows; py-compile is a timing row and is not exposed by smoke.py.
EXPECTED_PARITY = {
    "py-interpret": 18,
    "ts-interpret": 18,
    "ts-compile": 17,
    "rust-vm": 17,
    "rust-ir": 17,
    "zig-interpret": 17,
    "zig-ir": 17,
}

ROW_BY_ID = {row["id"]: row for row in ROWS}


# ============================================================ small helpers


def now_utc() -> str:
    return datetime.now(timezone.utc).isoformat()


def tail(text: str | None, limit: int = 400) -> str:
    if not text:
        return ""
    flat = " ".join(text.strip().splitlines())
    return flat[:limit]


def sha256_file(path: Path) -> str | None:
    try:
        digest = hashlib.sha256()
        with open(path, "rb") as fh:
            for chunk in iter(lambda: fh.read(1 << 20), b""):
                digest.update(chunk)
        return digest.hexdigest()
    except OSError:
        return None


def corpus_sha256(corpus: Path) -> str | None:
    try:
        digest = hashlib.sha256()
        for path in sorted(corpus.glob("*.pine")):
            digest.update(path.name.encode())
            digest.update(b"\0")
            digest.update(path.read_bytes())
            digest.update(b"\0")
        return digest.hexdigest()
    except OSError:
        return None


def median(values: list[float]) -> float | None:
    return statistics.median(values) if values else None


def fmt(value: Any, digits: int = 2) -> str:
    if value is None:
        return "—"
    if isinstance(value, bool):
        return "yes" if value else "no"
    if isinstance(value, int):
        return f"{value:,}"
    if isinstance(value, float):
        return f"{value:,.{digits}f}"
    return str(value)


def rel(value: float | None) -> str:
    return "—" if value is None else f"{value:.2f}×"


def tree_size(path: Path) -> dict[str, Any]:
    if not path.exists():
        return {"path": str(path), "exists": False, "bytes": None, "mib": None, "files": None}
    if path.is_file():
        size = path.stat().st_size
        return {
            "path": str(path),
            "exists": True,
            "bytes": size,
            "mib": size / (1024.0 * 1024.0),
            "files": 1,
        }
    total = 0
    files = 0
    for root, _dirs, names in os.walk(path):
        for name in names:
            file_path = Path(root) / name
            try:
                total += file_path.stat().st_size
                files += 1
            except OSError:
                continue
    return {
        "path": str(path),
        "exists": True,
        "bytes": total,
        "mib": total / (1024.0 * 1024.0),
        "files": files,
    }


def run_cmd(
    cmd: list[str],
    *,
    cwd: Path = REPO_ROOT,
    timeout: float = 900.0,
    log: list[str] | None = None,
) -> tuple[subprocess.CompletedProcess[str], float]:
    started = time.perf_counter()
    try:
        proc = subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True, timeout=timeout)
        elapsed = time.perf_counter() - started
    except subprocess.TimeoutExpired:
        elapsed = time.perf_counter() - started
        proc = subprocess.CompletedProcess(cmd, 124, "", f"timeout after {timeout:g}s")
    if log is not None:
        log.append(f"$ {shlex.join(cmd)}  (cwd {cwd}, exit {proc.returncode}, {elapsed:.2f}s)")
        if proc.returncode != 0 and proc.stderr.strip():
            log.append(f"    stderr: {tail(proc.stderr, 300)}")
    return proc, elapsed


def sample_load(stage: str, samples: list[dict[str, Any]]) -> float:
    load = os.getloadavg() if hasattr(os, "getloadavg") else (0.0, 0.0, 0.0)
    samples.append(
        {
            "stage": stage,
            "load_1m": load[0],
            "load_5m": load[1],
            "load_15m": load[2],
        }
    )
    return load[0]


def timed_command(
    cmd: list[str],
    *,
    stage: str,
    load_samples: list[dict[str, Any]],
    log: list[str],
    timeout: float = 900.0,
) -> tuple[subprocess.CompletedProcess[str], float, dict[str, Any]]:
    load = sample_load(stage, load_samples)
    used = list(cmd)
    nice_used = False
    if load > LOAD_THRESHOLD and shutil.which("nice"):
        used = ["nice", "-n", "19", *used]
        nice_used = True
    proc, elapsed = run_cmd(used, timeout=timeout, log=log)
    return proc, elapsed, {
        "stage": stage,
        "load_1m": load,
        "nice": nice_used,
        "command": shlex.join(used),
    }


# ============================================================ environment


def read_cpu_model() -> str | None:
    try:
        with open("/proc/cpuinfo", encoding="utf-8") as fh:
            for line in fh:
                if line.lower().startswith("model name"):
                    return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or None


def read_mem_total_gib() -> float | None:
    try:
        with open("/proc/meminfo", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith("MemTotal:"):
                    return int(line.split()[1]) / (1024.0 * 1024.0)
    except (OSError, ValueError, IndexError):
        pass
    return None


def git_info(repo: Path) -> dict[str, Any]:
    if not (repo / ".git").exists():
        return {"repo": str(repo), "head": None, "dirty": None, "dirty_files": []}
    head = run_cmd(["git", "-C", str(repo), "rev-parse", "HEAD"], timeout=30)[0]
    status = run_cmd(["git", "-C", str(repo), "status", "--porcelain"], timeout=30)[0]
    dirty_files = [line for line in status.stdout.splitlines() if line.strip()]
    return {
        "repo": str(repo),
        "head": head.stdout.strip() if head.returncode == 0 else None,
        "dirty": bool(dirty_files),
        "dirty_files": dirty_files,
    }


def cmd_version(cmd: list[str]) -> str | None:
    proc = run_cmd(cmd, timeout=60)[0]
    if proc.returncode != 0:
        return None
    return (proc.stdout or proc.stderr).strip().splitlines()[0] if (proc.stdout or proc.stderr).strip() else None


def package_version(name: str, fallbacks: tuple[str, ...] = ()) -> str | None:
    for candidate in (name, *fallbacks):
        try:
            return importlib.metadata.version(candidate)
        except importlib.metadata.PackageNotFoundError:
            continue
    return None


def package_dir(name: str) -> Path | None:
    try:
        spec = importlib.util.find_spec(name)
    except (ImportError, ValueError):
        return None
    if spec is None:
        return None
    if spec.submodule_search_locations:
        return Path(next(iter(spec.submodule_search_locations)))
    return Path(spec.origin).parent if spec.origin else None


def read_ts_version() -> str | None:
    try:
        data = json.loads((PYNE_TS / "package.json").read_text(encoding="utf-8"))
        return data.get("version")
    except (OSError, json.JSONDecodeError):
        return None


def read_cargo_version() -> str | None:
    try:
        text = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
    except OSError:
        return None
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    return match.group(1) if match else None


def collect_environment() -> dict[str, Any]:
    rust_toolchain_path = REPO_ROOT / "rust-toolchain.toml"
    rust_toolchain = None
    if rust_toolchain_path.exists():
        try:
            rust_toolchain = rust_toolchain_path.read_text(encoding="utf-8").strip()
        except OSError:
            rust_toolchain = None
    ts_version = read_ts_version()
    return {
        "hostname": platform.node(),
        "platform": platform.platform(),
        "kernel": platform.release(),
        "machine": platform.machine(),
        "cpu_model": read_cpu_model(),
        "cpu_count": os.cpu_count(),
        "mem_total_gib": read_mem_total_gib(),
        "python": platform.python_version(),
        "python_executable": sys.executable,
        "pynescript": package_version("pynescript", ("hoox-pyne",)),
        "numba": package_version("numba"),
        "numpy": package_version("numpy"),
        "bun": cmd_version(["bun", "--version"]),
        "node": cmd_version(["node", "--version"]),
        "rustc": cmd_version(["rustc", "--version"]),
        "cargo": cmd_version(["cargo", "--version"]),
        "rust_toolchain": rust_toolchain,
        "zig": cmd_version(["zig", "version"]),
        "pyne_rust_version": read_cargo_version(),
        "pyne_ts_version": ts_version,
        "git": {
            "pyne-rust": git_info(REPO_ROOT),
            "pyne-ts": git_info(PYNE_TS),
            "pyne-zig": git_info(PYNE_ZIG),
        },
        "binaries": {
            "rust": {"path": str(RUST_BENCH), "sha256": sha256_file(RUST_BENCH)},
            "zig": {"path": str(ZIG_BENCH), "sha256": sha256_file(ZIG_BENCH)},
        },
        "corpus_sha256": corpus_sha256(CORPUS_DIR),
        "notes": [
            "pynescript distribution name is hoox-pyne; the module reports 0.7.6",
            f"bench_ts.ts hardcodes report version 0.12.1; pyne-ts/package.json is {ts_version}",
            "pyne-rust was dirty at measurement time; the release binary was rebuilt from that tree",
        ],
    }


# ============================================================ bars + corpus


def generate_bars(count: int, outdir: Path, log: list[str]) -> Path:
    path = outdir / f"bars-{count}.json"
    if path.exists():
        path.unlink()
    proc, elapsed = run_cmd(
        [sys.executable, str(BARS_GEN), str(count), "--out", str(path)],
        log=log,
        timeout=300,
    )
    if proc.returncode != 0 or not path.exists():
        raise RuntimeError(f"bars generation failed for {count}: {tail(proc.stderr)}")
    log.append(f"bars {count}: {path} ({path.stat().st_size} bytes, {elapsed:.2f}s)")
    return path


def prepare_subset_corpus(names: tuple[str, ...], workdir: Path) -> Path:
    target = workdir / "corpus-10k"
    if target.exists():
        shutil.rmtree(target)
    target.mkdir(parents=True)
    for name in names:
        source = CORPUS_DIR / name
        if not source.exists():
            raise FileNotFoundError(f"missing corpus script {source}")
        shutil.copy2(source, target / name)
    return target


# ============================================================ row execution


def error_record(message: str) -> dict[str, Any]:
    return {
        "status": "error",
        "error": message,
        "cold_ms": None,
        "median_ms": None,
        "us_per_bar": None,
    }


def script_record(script: dict[str, Any]) -> dict[str, Any]:
    timing = script.get("timing") or {}
    return {
        "status": script.get("status"),
        "error": script.get("error"),
        "cold_ms": timing.get("cold_ms"),
        "median_ms": timing.get("median_ms"),
        "us_per_bar": timing.get("us_per_bar"),
    }


def read_report(path: Path) -> dict[str, Any] | None:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None


def single_command(
    row: dict[str, str],
    script: Path,
    bars: Path,
    report: Path,
    warmup: int,
    repeat: int,
) -> list[str]:
    common = [
        "--script",
        str(script),
        "--bars",
        str(bars),
        "--mode",
        row["mode"],
        "--warmup",
        str(warmup),
        "--repeat",
        str(repeat),
        "--json",
        str(report),
    ]
    if row["kind"] == "python":
        return [sys.executable, str(PY_BENCH), *common]
    if row["kind"] == "ts":
        return ["bun", "run", str(TS_BENCH), *common]
    raise AssertionError(f"not a per-script row: {row['id']}")


def corpus_command(
    row: dict[str, str],
    corpus: Path,
    bars: Path,
    report: Path,
    warmup: int,
    repeat: int,
) -> list[str]:
    binary = RUST_BENCH if row["kind"] == "rust" else ZIG_BENCH
    return [
        str(binary),
        "--corpus",
        str(corpus),
        "--bars",
        str(bars),
        "--backend",
        row["backend"],
        "--warmup",
        str(warmup),
        "--repeat",
        str(repeat),
        "--json",
        str(report),
    ]


def run_per_script_row(
    row: dict[str, str],
    scripts: list[Path],
    bars: Path,
    bar_count: int,
    raw_dir: Path,
    warmup: int,
    repeat: int,
    load_samples: list[dict[str, Any]],
    log: list[str],
) -> dict[str, Any]:
    records: dict[str, Any] = {}
    commands: list[dict[str, Any]] = []
    peak_rss: list[float] = []
    for script in scripts:
        report_path = raw_dir / f"{row['id']}-{script.name}.json"
        if report_path.exists():
            report_path.unlink()
        cmd = single_command(row, script, bars, report_path, warmup, repeat)
        proc, elapsed, meta = timed_command(
            cmd,
            stage=f"row:{row['id']}:{bar_count}:{script.name}",
            load_samples=load_samples,
            log=log,
        )
        meta["script"] = script.name
        meta["elapsed_s"] = round(elapsed, 3)
        meta["exit"] = proc.returncode
        commands.append(meta)

        report = read_report(report_path)
        if report is None:
            records[script.name] = error_record(
                f"no report (exit {proc.returncode}): {tail(proc.stderr or proc.stdout)}"
            )
            continue
        script_rows = report.get("scripts") or []
        if not script_rows:
            records[script.name] = error_record("report has no scripts array")
            continue
        record = script_record(script_rows[0])
        record["exit"] = proc.returncode
        records[script.name] = record
        summary = report.get("summary") or {}
        if isinstance(summary.get("peak_rss_mb"), (int, float)):
            peak_rss.append(float(summary["peak_rss_mb"]))

    return build_row_result(row, bar_count, records, commands, peak_rss)


def run_corpus_row(
    row: dict[str, str],
    corpus: Path,
    bars: Path,
    bar_count: int,
    raw_dir: Path,
    warmup: int,
    repeat: int,
    load_samples: list[dict[str, Any]],
    log: list[str],
) -> dict[str, Any]:
    report_path = raw_dir / f"{row['id']}.json"
    if report_path.exists():
        report_path.unlink()
    cmd = corpus_command(row, corpus, bars, report_path, warmup, repeat)
    proc, elapsed, meta = timed_command(
        cmd,
        stage=f"row:{row['id']}:{bar_count}",
        load_samples=load_samples,
        log=log,
    )
    meta["elapsed_s"] = round(elapsed, 3)
    meta["exit"] = proc.returncode

    report = read_report(report_path)
    if report is None:
        message = f"no report (exit {proc.returncode}): {tail(proc.stderr or proc.stdout)}"
        records = {path.name: error_record(message) for path in sorted(corpus.glob("*.pine"))}
        return build_row_result(row, bar_count, records, [meta], [])

    records = {
        script["script"]: script_record(script)
        for script in (report.get("scripts") or [])
        if script.get("script")
    }
    summary = report.get("summary") or {}
    peak_rss = [float(summary["peak_rss_mb"])] if isinstance(summary.get("peak_rss_mb"), (int, float)) else []
    result = build_row_result(row, bar_count, records, [meta], peak_rss)
    result["report_exit"] = proc.returncode
    result["timings_emitted"] = report.get("timings_emitted")
    return result


def build_row_result(
    row: dict[str, str],
    bar_count: int,
    records: dict[str, Any],
    commands: list[dict[str, Any]],
    peak_rss: list[float],
) -> dict[str, Any]:
    timed = {name: rec for name, rec in records.items() if rec.get("median_ms") is not None}
    total_ms = sum(float(rec["median_ms"]) for rec in timed.values()) if timed else None
    avg_us = (
        total_ms * 1000.0 / (bar_count * len(timed))
        if total_ms is not None and timed and bar_count > 0
        else None
    )
    return {
        "row": row["id"],
        "label": row["label"],
        "bars": bar_count,
        "timed": len(timed),
        "total_scripts": len(records),
        "total_ms": total_ms,
        "avg_us_per_bar": avg_us,
        "peak_rss_mb": max(peak_rss) if peak_rss else None,
        "commands": commands,
        "scripts": records,
    }


def add_relative_metrics(rows: dict[str, dict[str, Any]]) -> dict[str, Any]:
    timed_sets = [set(name for name, rec in data["scripts"].items() if rec.get("median_ms") is not None) for data in rows.values()]
    common = set.intersection(*timed_sets) if timed_sets else set()
    reference = rows.get(REFERENCE)
    ref_common = None
    if reference is not None:
        ref_common = sum(
            float(reference["scripts"][name]["median_ms"])
            for name in common
            if reference["scripts"].get(name, {}).get("median_ms") is not None
        )
    for data in rows.values():
        if common:
            common_total = sum(
                float(data["scripts"][name]["median_ms"])
                for name in common
                if data["scripts"].get(name, {}).get("median_ms") is not None
            )
            data["common_scripts"] = len(common)
            data["common_total_ms"] = common_total
            data["common_avg_us_per_bar"] = (
                common_total * 1000.0 / (data["bars"] * len(common)) if common else None
            )
            data["relative_common"] = common_total / ref_common if ref_common else None
        else:
            data["common_scripts"] = 0
            data["common_total_ms"] = None
            data["common_avg_us_per_bar"] = None
            data["relative_common"] = None
        ref_total = reference["total_ms"] if reference else None
        data["relative_total"] = (
            data["total_ms"] / ref_total if data["total_ms"] is not None and ref_total else None
        )
    return {"common_scripts": sorted(common), "common_count": len(common), "reference": REFERENCE}


def cold_stats(row_result: dict[str, Any]) -> dict[str, Any]:
    samples = {
        name: float(rec["cold_ms"])
        for name, rec in row_result["scripts"].items()
        if rec.get("cold_ms") is not None
    }
    values = list(samples.values())
    return {
        "count": len(values),
        "median_ms": median(values),
        "min_ms": min(values) if values else None,
        "max_ms": max(values) if values else None,
        "samples": samples,
    }


# ============================================================ RSS


def rss_command(
    row: dict[str, str],
    script: Path,
    bars: Path,
    report: Path,
    workdir: Path,
    warmup: int,
    repeat: int,
) -> tuple[list[str], str]:
    if row["kind"] in ("python", "ts"):
        return single_command(row, script, bars, report, warmup, repeat), "ru_maxrss" if row["kind"] == "python" else "VmHWM"
    if row["kind"] == "rust":
        corpus = workdir / "rss-corpus" / row["id"]
        if corpus.exists():
            shutil.rmtree(corpus)
        corpus.mkdir(parents=True)
        shutil.copy2(script, corpus / script.name)
        return corpus_command(row, corpus, bars, report, warmup, repeat), "VmHWM"
    if row["kind"] == "zig":
        cmd = [
            str(ZIG_BENCH),
            "--script",
            str(script),
            "--bars",
            str(bars),
            "--backend",
            row["backend"],
            "--warmup",
            str(warmup),
            "--repeat",
            str(repeat),
            "--json",
            str(report),
        ]
        return cmd, "VmHWM"
    raise AssertionError(f"unknown kind {row['kind']}")


def measure_rss(
    row: dict[str, str],
    script: Path,
    bars: Path,
    raw_dir: Path,
    workdir: Path,
    warmup: int,
    repeat: int,
    load_samples: list[dict[str, Any]],
    log: list[str],
) -> dict[str, Any]:
    report_path = raw_dir / f"rss-{row['id']}-{script.name}.json"
    if report_path.exists():
        report_path.unlink()
    cmd, method = rss_command(row, script, bars, report_path, workdir, warmup, repeat)
    proc, elapsed, meta = timed_command(
        cmd,
        stage=f"rss:{row['id']}:{script.name}",
        load_samples=load_samples,
        log=log,
    )
    report = read_report(report_path)
    peak = None
    status = "error"
    error = None
    if report is None:
        error = f"no report (exit {proc.returncode}): {tail(proc.stderr or proc.stdout)}"
    else:
        summary = report.get("summary") or {}
        peak = summary.get("peak_rss_mb")
        scripts = report.get("scripts") or []
        status = scripts[0].get("status", "error") if scripts else "error"
        error = scripts[0].get("error") if scripts else None
    return {
        "script": script.name,
        "peak_rss_mb": peak,
        "method": method,
        "status": status,
        "error": error,
        "exit": proc.returncode,
        "elapsed_s": round(elapsed, 3),
        "command": meta["command"],
        "load_1m": meta["load_1m"],
        "nice": meta["nice"],
    }


# ============================================================ startup


def measure_startup(
    name: str,
    cmd: list[str],
    repeats: int,
    load_samples: list[dict[str, Any]],
    log: list[str],
) -> dict[str, Any]:
    samples: list[float] = []
    returncode = None
    error = None
    for index in range(repeats):
        load = sample_load(f"startup:{name}:{index}", load_samples)
        used = list(cmd)
        if load > LOAD_THRESHOLD and shutil.which("nice"):
            used = ["nice", "-n", "19", *used]
        started = time.perf_counter()
        try:
            proc = subprocess.run(used, cwd=str(REPO_ROOT), capture_output=True, text=True, timeout=120)
            samples.append((time.perf_counter() - started) * 1000.0)
            returncode = proc.returncode
            if proc.returncode != 0:
                error = tail(proc.stderr or proc.stdout)
                break
        except subprocess.TimeoutExpired:
            error = "timeout after 120s"
            break
    log.append(f"startup {name}: {shlex.join(cmd)} -> {len(samples)} samples")
    return {
        "command": shlex.join(cmd),
        "repeats": repeats,
        "samples_ms": [round(value, 3) for value in samples],
        "median_ms": median(samples),
        "min_ms": min(samples) if samples else None,
        "max_ms": max(samples) if samples else None,
        "returncode": returncode,
        "error": error,
    }


# ============================================================ parity


def run_parity(
    bars: Path,
    outdir: Path,
    load_samples: list[dict[str, Any]],
    log: list[str],
) -> dict[str, Any]:
    parity_dir = outdir / "parity"
    cmd = [sys.executable, str(SMOKE), "--bars", str(bars), "--outdir", str(parity_dir)]
    proc, elapsed, meta = timed_command(
        cmd,
        stage="parity:2000",
        load_samples=load_samples,
        log=log,
    )
    summary_path = parity_dir / "summary.json"
    report = read_report(summary_path)
    if report is None:
        return {
            "status": "error",
            "error": f"no smoke summary (exit {proc.returncode}): {tail(proc.stderr or proc.stdout)}",
            "command": meta["command"],
            "elapsed_s": round(elapsed, 3),
        }

    engines = report.get("engines") or {}
    script_count = report.get("script_count")
    actual: dict[str, int] = {}
    divergences: dict[str, Any] = {}
    errors: dict[str, Any] = {}
    for row_id, data in engines.items():
        actual[row_id] = int(data.get("parity", 0))
        divergences[row_id] = data.get("divergences", [])
    reference_errors = (report.get("errors") or {}).get(REFERENCE) or {}
    actual[REFERENCE] = int(script_count or 0) - len(reference_errors)
    errors[REFERENCE] = reference_errors

    regressions = {
        row_id: {"expected": expected, "actual": actual.get(row_id)}
        for row_id, expected in EXPECTED_PARITY.items()
        if actual.get(row_id, 0) < expected
    }
    improvements = {
        row_id: {"expected": expected, "actual": actual.get(row_id)}
        for row_id, expected in EXPECTED_PARITY.items()
        if actual.get(row_id, 0) > expected
    }
    return {
        "status": "ok" if proc.returncode == 0 else "diverged",
        "command": meta["command"],
        "elapsed_s": round(elapsed, 3),
        "script_count": script_count,
        "bar_count": report.get("bar_count"),
        "tolerance": report.get("tolerance"),
        "expected": EXPECTED_PARITY,
        "actual": actual,
        "regressions": regressions,
        "improvements": improvements,
        "divergences": divergences,
        "errors": errors,
        "py_compile": {
            "covered": False,
            "reason": "smoke.py does not expose py-compile; its per-script timing status is in the matrix rows",
        },
        "summary_path": str(summary_path),
        "summary_md": str(parity_dir / "summary.md"),
    }


# ============================================================ summary


def row_median(row_result: dict[str, Any], script_name: str) -> float | None:
    record = row_result["scripts"].get(script_name) or {}
    value = record.get("median_ms")
    return float(value) if value is not None else None


def md_table(headers: list[str], rows: list[list[Any]], aligns: list[str] | None = None) -> str:
    aligns = aligns or ["---"] * len(headers)
    lines = ["| " + " | ".join(headers) + " |", "|" + "|".join(aligns) + "|"]
    for row in rows:
        lines.append("| " + " | ".join(str(cell) for cell in row) + " |")
    return "\n".join(lines)


def render_summary_md(summary: dict[str, Any]) -> str:
    env = summary["environment"]
    load = summary["load"]
    lines: list[str] = []
    lines.append("# PYNE engine benchmark matrix (Phase 2a)\n")
    lines.append(f"- Generated: {summary['generated_at']}")
    lines.append(f"- Provisional: **{'yes' if summary['provisional'] else 'no'}** (load threshold {LOAD_THRESHOLD})")
    lines.append(
        f"- Host: {env['cpu_model']} · {env['cpu_count']} threads · "
        f"{fmt(env['mem_total_gib'], 1)} GiB RAM · {env['kernel']} · {env['machine']}"
    )
    lines.append(
        f"- Versions: Python {env['python']} / pynescript {env['pynescript']} / Numba {env['numba']} / "
        f"NumPy {env['numpy']} · Bun {env['bun']} / Node {env['node']} · "
        f"rustc {(env['rustc'] or '').removeprefix('rustc ')} · Zig {env['zig']}"
    )
    lines.append(
        f"- Load 1m: before {fmt(load['before'], 2)}, after {fmt(load['after'], 2)}, "
        f"max during timing {fmt(load['timing_max'], 2)}; nice rows: {', '.join(load['nice_rows']) or 'none'}"
    )
    lines.append(
        "- Method: full parse + evaluate per run; warmup 2; median of 5; cold = first run in a fresh process "
        "(Python/TS) or first run per script in the corpus process (Rust/Zig)."
    )
    for note in env.get("notes", []):
        lines.append(f"- Note: {note}")
    lines.append("")

    for bar_count in BAR_COUNTS:
        block = summary["bars"][str(bar_count)]
        lines.append(f"## {bar_count:,} bars × {block['script_count']} scripts\n")
        lines.append(
            f"Common subset: {block['common_count']} scripts timed by every row. "
            "Relative columns use that subset so a failed script cannot flatter a row.\n"
        )
        table_rows = []
        for row in ROWS:
            data = block["rows"][row["id"]]
            table_rows.append(
                [
                    row["label"],
                    f"{data['timed']}/{data['total_scripts']}",
                    fmt(data["total_ms"], 3),
                    fmt(data["common_total_ms"], 3),
                    fmt(data["avg_us_per_bar"], 3),
                    rel(data["relative_common"]),
                ]
            )
        lines.append(
            md_table(
                ["Row", "Timed", "Total ms", "Common ms", "µs/bar", "vs py-interpret"],
                table_rows,
                ["---", "---:", "---:", "---:", "---:", "---:"],
            )
        )
        lines.append("")

        script_names = sorted(block["rows"][REFERENCE]["scripts"])
        table_rows = []
        for script_name in script_names:
            table_rows.append(
                [f"`{script_name}`"]
                + [fmt(row_median(block["rows"][row["id"]], script_name), 3) for row in ROWS]
            )
        lines.append(
            md_table(
                ["Script"] + [row["id"] for row in ROWS],
                table_rows,
                ["---"] + ["---:"] * len(ROWS),
            )
        )
        lines.append("")

        cold_rows = []
        for row in ROWS:
            cold = summary["cold"][str(bar_count)]["rows"][row["id"]]
            cold_rows.append(
                [
                    row["label"],
                    fmt(cold["median_ms"], 3),
                    fmt(cold["min_ms"], 3),
                    fmt(cold["max_ms"], 3),
                ]
            )
        lines.append("**Cold start (first run per script)**\n")
        lines.append(md_table(["Row", "Median ms", "Min ms", "Max ms"], cold_rows, ["---", "---:", "---:", "---:"]))
        lines.append("")

        rep_rows = []
        for row in ROWS:
            rep = summary["cold"][str(bar_count)]["representatives"][row["id"]]
            rep_rows.append([row["label"]] + [fmt(rep.get(name), 3) for name in REPRESENTATIVE_COLD])
        lines.append("**Representative cold rows**\n")
        lines.append(
            md_table(
                ["Row"] + [f"`{name}`" for name in REPRESENTATIVE_COLD],
                rep_rows,
                ["---"] + ["---:"] * len(REPRESENTATIVE_COLD),
            )
        )
        lines.append("")

    lines.append("## Peak RSS — single script, 10,000 bars, fresh process\n")
    if summary["rss"]:
        rss_rows = []
        for row in ROWS:
            data = summary["rss"][row["id"]]
            rss_rows.append(
                [
                    row["label"],
                    fmt(data[RSS_SCRIPTS[0]]["peak_rss_mb"], 2),
                    fmt(data[RSS_SCRIPTS[1]]["peak_rss_mb"], 2),
                    data[RSS_SCRIPTS[0]]["method"],
                ]
            )
        lines.append(
            md_table(
                ["Row", f"`{RSS_SCRIPTS[0]}` MB", f"`{RSS_SCRIPTS[1]}` MB", "Method"],
                rss_rows,
                ["---", "---:", "---:", "---"],
            )
        )
    else:
        lines.append("Skipped.")
    lines.append("")

    lines.append("## Startup\n")
    if summary["startup"]:
        startup_rows = []
        for name, data in summary["startup"].items():
            startup_rows.append(
                [
                    name,
                    f"`{data['command']}`",
                    fmt(data["median_ms"], 2),
                    fmt(data["min_ms"], 2),
                    fmt(data["max_ms"], 2),
                    data["returncode"],
                ]
            )
        lines.append(
            md_table(
                ["Stage", "Command", "Median ms", "Min ms", "Max ms", "Exit"],
                startup_rows,
                ["---", "---", "---:", "---:", "---:", "---:"],
            )
        )
    else:
        lines.append("Skipped.")
    lines.append("")

    lines.append("## Footprint\n")
    if summary["footprint"]:
        footprint_rows = []
        for name, data in summary["footprint"].items():
            if not data.get("exists"):
                footprint_rows.append([name, f"`{data['path']}`", "missing"])
            else:
                files = "—" if data.get("files") is None else f"{data['files']:,}"
                footprint_rows.append(
                    [name, f"`{data['path']}`", f"{data['mib']:.1f} MiB", files]
                )
        lines.append(
            md_table(["Component", "Path", "Size", "Files"], footprint_rows, ["---", "---", "---:", "---:"])
        )
    else:
        lines.append("Skipped.")
    lines.append("")

    lines.append("## Parity — smoke matrix vs Python interpret\n")
    parity = summary["parity"]
    if parity.get("status") == "error":
        lines.append(f"Parity run failed: {parity.get('error')}\n")
    elif parity.get("status") == "skipped":
        lines.append("Skipped.\n")
    else:
        parity_rows = []
        for row_id in [row["id"] for row in ROWS if row["id"] in parity["expected"]]:
            actual = parity["actual"].get(row_id)
            expected = parity["expected"].get(row_id)
            if row_id in parity["regressions"]:
                status = "**REGRESSION**"
            elif row_id in parity.get("improvements", {}):
                status = "improved"
            else:
                status = "match"
            parity_rows.append([row_id, expected, actual, status])
        lines.append(md_table(["Row", "Expected", "Actual", "Status"], parity_rows, ["---", "---:", "---:", "---"]))
        lines.append("")
        lines.append(
            f"`py-compile`: not covered by smoke.py — {parity['py_compile']['reason']}.\n"
        )
        divergences = [
            (row_id, item)
            for row_id, items in parity["divergences"].items()
            for item in items
        ]
        if divergences:
            lines.append("**Known divergences (reported, not hidden)**\n")
            div_rows = []
            for row_id, item in divergences:
                if item.get("status") == "error":
                    div_rows.append([row_id, f"`{item.get('script')}`", "error", "—", item.get("error", "")])
                else:
                    div_rows.append(
                        [
                            row_id,
                            f"`{item.get('script')}`",
                            item.get("reason", ""),
                            item.get("first_divergent_bar", "—"),
                            f"{item.get('reference')} vs {item.get('candidate')}",
                        ]
                    )
            lines.append(md_table(["Row", "Script", "Kind", "First bar", "Detail"], div_rows, ["---", "---", "---", "---:", "---"]))
            lines.append("")
        else:
            lines.append("No divergences.\n")

    failures = summary["failures"]
    lines.append("## Failures and caveats\n")
    if failures:
        for failure in failures:
            lines.append(
                f"- {failure['bars']} bars · `{failure['row']}` · `{failure['script']}`: "
                f"{failure['status']} — {failure.get('error') or 'no timing'}"
            )
    else:
        lines.append("- No timing failures.")
    if summary["provisional"]:
        lines.append(
            f"- **Timing is provisional**: load exceeded {LOAD_THRESHOLD} during at least one timing command."
        )
    else:
        lines.append(
            f"- Load stayed at or below {LOAD_THRESHOLD} for every timing command; no `nice` prefix was needed."
        )
    lines.append(
        "- Python compile memoizes compiled scripts by source hash in-process; its warm number is "
        "parse + cached evaluate, while the cold number includes the Numba compile."
    )
    fast_rows = []
    for row in ROWS:
        data = summary["bars"]["2000"]["rows"][row["id"]]
        if data["total_ms"] is not None and data["timed"]:
            if data["total_ms"] / data["timed"] < 5.0:
                fast_rows.append(row["label"])
    if fast_rows:
        lines.append(
            f"- Fast rows ({', '.join(fast_rows)}) have per-script medians below 5 ms and sit at the "
            "host-jitter scale; treat small gaps between them as indicative, not precise."
        )
    lines.append("")

    lines.append("## Commands\n")
    lines.append("Exact per-script commands are in `summary.json` (`commands`) and `run.log`.\n")
    lines.append("```sh")
    for row in ROWS:
        data = summary["bars"]["2000"]["rows"][row["id"]]
        if data["commands"]:
            lines.append(data["commands"][0]["command"])
    lines.append(parity.get("command", "# parity command unavailable"))
    for name, data in summary["startup"].items():
        lines.append(data["command"])
    lines.append("```")
    lines.append("")
    return "\n".join(lines)


# ============================================================ main


def ensure_inputs() -> None:
    missing: list[str] = []
    if not PY_BENCH.exists():
        missing.append(f"{PY_BENCH}")
    if not TS_BENCH.exists():
        missing.append(f"{TS_BENCH}")
    if not SMOKE.exists():
        missing.append(f"{SMOKE}")
    if not BARS_GEN.exists():
        missing.append(f"{BARS_GEN}")
    if not CORPUS_DIR.is_dir() or not list(CORPUS_DIR.glob("*.pine")):
        missing.append(f"{CORPUS_DIR} (no .pine files)")
    if not RUST_BENCH.exists():
        missing.append(f"{RUST_BENCH} (run: cargo build --release --bin pyne-bench)")
    if not ZIG_BENCH.exists():
        missing.append(f"{ZIG_BENCH} (run: cd ../pyne-zig && zig build bench -Doptimize=ReleaseFast)")
    if missing:
        print("matrix: missing inputs:", file=sys.stderr)
        for item in missing:
            print(f"  - {item}", file=sys.stderr)
        raise SystemExit(2)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--outdir",
        default=str(BENCH_DIR / "results" / "matrix"),
        help="artifact directory (default: bench/results/matrix)",
    )
    parser.add_argument("--warmup", type=int, default=2, help="untimed warmup runs (default 2)")
    parser.add_argument("--repeat", type=int, default=5, help="timed runs, median reported (default 5)")
    parser.add_argument("--startup-repeats", type=int, default=5, help="fresh-process startup samples (default 5)")
    parser.add_argument("--skip-parity", action="store_true", help="skip the smoke parity matrix")
    parser.add_argument("--skip-rss", action="store_true", help="skip the single-script RSS probes")
    parser.add_argument("--skip-startup", action="store_true", help="skip startup measurements")
    parser.add_argument("--skip-footprint", action="store_true", help="skip footprint measurements")
    parser.add_argument("--strict", action="store_true", help="exit 1 on a parity regression")
    args = parser.parse_args(argv)

    if args.repeat <= 0:
        parser.error("--repeat must be positive")
    if args.warmup < 0:
        parser.error("--warmup must be non-negative")
    if args.startup_repeats <= 0:
        parser.error("--startup-repeats must be positive")

    ensure_inputs()
    outdir = Path(args.outdir).resolve()
    outdir.mkdir(parents=True, exist_ok=True)
    raw_root = outdir / "raw"
    workdir = outdir / "work"
    raw_root.mkdir(parents=True, exist_ok=True)
    workdir.mkdir(parents=True, exist_ok=True)

    log: list[str] = []
    load_samples: list[dict[str, Any]] = []
    log.append(f"pyne matrix — {now_utc()}")
    log.append(f"outdir: {outdir}")
    log.append(
        f"method: warmup={args.warmup} repeat={args.repeat} "
        "cold=first run (fresh process for Python/TS, first script run for Rust/Zig)"
    )

    load_before = sample_load("start", load_samples)
    environment = collect_environment()
    log.append(f"environment: {json.dumps(environment, default=str)}")
    log.append(f"load before: {load_before:.2f}")

    scripts_all = sorted(CORPUS_DIR.glob("*.pine"))
    subset_scripts = [CORPUS_DIR / name for name in SUBSET_10K]
    subset_corpus = prepare_subset_corpus(SUBSET_10K, workdir)

    bars_paths: dict[int, Path] = {}
    for count in BAR_COUNTS:
        bars_paths[count] = generate_bars(count, outdir, log)

    matrix: dict[str, Any] = {}
    failures: list[dict[str, Any]] = []

    for bar_count in BAR_COUNTS:
        scripts = scripts_all if bar_count == 2000 else subset_scripts
        corpus = CORPUS_DIR if bar_count == 2000 else subset_corpus
        raw_dir = raw_root / str(bar_count)
        raw_dir.mkdir(parents=True, exist_ok=True)
        rows: dict[str, dict[str, Any]] = {}
        log.append(f"\n== {bar_count} bars · {len(scripts)} scripts · {corpus}")
        for row in ROWS:
            sample_load(f"row-start:{row['id']}:{bar_count}", load_samples)
            if row["kind"] in ("python", "ts"):
                result = run_per_script_row(
                    row,
                    scripts,
                    bars_paths[bar_count],
                    bar_count,
                    raw_dir,
                    args.warmup,
                    args.repeat,
                    load_samples,
                    log,
                )
            else:
                result = run_corpus_row(
                    row,
                    corpus,
                    bars_paths[bar_count],
                    bar_count,
                    raw_dir,
                    args.warmup,
                    args.repeat,
                    load_samples,
                    log,
                )
            rows[row["id"]] = result
            log.append(
                f"{row['id']}: timed {result['timed']}/{result['total_scripts']} "
                f"total {fmt(result['total_ms'], 3)} ms"
            )
            for script_name, record in result["scripts"].items():
                if record.get("median_ms") is None:
                    failures.append(
                        {
                            "bars": bar_count,
                            "row": row["id"],
                            "script": script_name,
                            "status": record.get("status"),
                            "error": record.get("error"),
                        }
                    )
                    log.append(
                        f"  FAIL {script_name}: {record.get('status')} — {tail(record.get('error'))}"
                    )

        common = add_relative_metrics(rows)
        for row in ROWS:
            row_dir = outdir / str(bar_count)
            row_dir.mkdir(parents=True, exist_ok=True)
            payload = {
                "row": row["id"],
                "label": row["label"],
                "bars": bar_count,
                "bars_path": str(bars_paths[bar_count]),
                "warmup": args.warmup,
                "repeat": args.repeat,
                "common_scripts": common["common_scripts"],
                **rows[row["id"]],
            }
            (row_dir / f"{row['id']}.json").write_text(
                json.dumps(payload, indent=2) + "\n", encoding="utf-8"
            )

        matrix[str(bar_count)] = {
            "bar_count": bar_count,
            "script_count": len(scripts),
            "bars_path": str(bars_paths[bar_count]),
            "bars_sha256": sha256_file(bars_paths[bar_count]),
            "corpus": str(corpus),
            "common_count": common["common_count"],
            "common_scripts": common["common_scripts"],
            "rows": rows,
        }

    cold: dict[str, Any] = {}
    for bar_count in BAR_COUNTS:
        cold_rows: dict[str, Any] = {}
        representatives: dict[str, Any] = {}
        for row in ROWS:
            stats = cold_stats(matrix[str(bar_count)]["rows"][row["id"]])
            cold_rows[row["id"]] = stats
            representatives[row["id"]] = {
                name: stats["samples"].get(name) for name in REPRESENTATIVE_COLD
            }
        cold[str(bar_count)] = {"rows": cold_rows, "representatives": representatives}

    rss: dict[str, Any] = {}
    if not args.skip_rss:
        bars_10k = bars_paths[10000]
        rss_raw = raw_root / "rss"
        rss_raw.mkdir(parents=True, exist_ok=True)
        log.append("\n== RSS probes (10,000 bars, fresh process per script)")
        for row in ROWS:
            rss[row["id"]] = {}
            for script_name in RSS_SCRIPTS:
                result = measure_rss(
                    row,
                    CORPUS_DIR / script_name,
                    bars_10k,
                    rss_raw,
                    workdir,
                    args.warmup,
                    args.repeat,
                    load_samples,
                    log,
                )
                rss[row["id"]][script_name] = result
                log.append(
                    f"rss {row['id']} {script_name}: {fmt(result['peak_rss_mb'], 2)} MB "
                    f"({result['method']})"
                )
    else:
        log.append("\n== RSS probes skipped")

    startup: dict[str, Any] = {}
    if not args.skip_startup:
        log.append("\n== Startup (fresh process, median of samples)")
        startup_specs = {
            "python_import": [sys.executable, "-c", "import pynescript"],
            "python_runtime_import": [sys.executable, "-c", "from pynescript.runtime import Runtime"],
            "python_cli": [sys.executable, str(PY_BENCH), "--help"],
            "ts_cli": ["bun", "run", str(TS_BENCH), "--help"],
            "rust_cli": [str(RUST_BENCH), "--version"],
            "zig_bench": [str(ZIG_BENCH), "--help"],
        }
        for name, cmd in startup_specs.items():
            startup[name] = measure_startup(name, cmd, args.startup_repeats, load_samples, log)
            log.append(
                f"startup {name}: median {fmt(startup[name]['median_ms'], 2)} ms "
                f"(min {fmt(startup[name]['min_ms'], 2)}, max {fmt(startup[name]['max_ms'], 2)})"
            )
    else:
        log.append("\n== Startup skipped")

    footprint: dict[str, Any] = {}
    if not args.skip_footprint:
        log.append("\n== Footprint")
        pynescript_dir = package_dir("pynescript")
        numba_dir = package_dir("numba")
        numpy_dir = package_dir("numpy")
        footprint = {
            "python_pynescript": tree_size(pynescript_dir) if pynescript_dir else {"path": "pynescript", "exists": False},
            "python_numba": tree_size(numba_dir) if numba_dir else {"path": "numba", "exists": False},
            "python_numpy": tree_size(numpy_dir) if numpy_dir else {"path": "numpy", "exists": False},
            "ts_dist": tree_size(PYNE_TS / "dist"),
            "ts_antlr4": tree_size(PYNE_TS / "node_modules" / "antlr4"),
            "rust_binary": tree_size(RUST_BENCH),
            "zig_binary": tree_size(ZIG_BENCH),
        }
        python_parts = [
            footprint[key]["bytes"]
            for key in ("python_pynescript", "python_numba", "python_numpy")
            if footprint[key].get("exists") and footprint[key].get("bytes") is not None
        ]
        ts_parts = [
            footprint[key]["bytes"]
            for key in ("ts_dist", "ts_antlr4")
            if footprint[key].get("exists") and footprint[key].get("bytes") is not None
        ]
        footprint["python_stack_total"] = {
            "path": "pynescript + numba + numpy",
            "exists": bool(python_parts),
            "bytes": sum(python_parts) if python_parts else None,
            "mib": sum(python_parts) / (1024.0 * 1024.0) if python_parts else None,
            "files": None,
            "note": "shared runtime dependencies; not all attributable to the engine",
        }
        footprint["ts_total"] = {
            "path": "pyne-ts dist + antlr4",
            "exists": bool(ts_parts),
            "bytes": sum(ts_parts) if ts_parts else None,
            "mib": sum(ts_parts) / (1024.0 * 1024.0) if ts_parts else None,
            "files": None,
        }
        for name, data in footprint.items():
            log.append(f"footprint {name}: {data.get('path')} -> {fmt(data.get('mib'), 1)} MiB")
    else:
        log.append("\n== Footprint skipped")

    parity: dict[str, Any]
    if not args.skip_parity:
        log.append("\n== Parity (smoke matrix, 2,000 bars)")
        parity = run_parity(bars_paths[2000], outdir, load_samples, log)
        if parity.get("status") == "error":
            log.append(f"parity ERROR: {parity.get('error')}")
        else:
            log.append(
                f"parity: {json.dumps(parity['actual'])}; regressions={json.dumps(parity['regressions'])}"
            )
    else:
        parity = {"status": "skipped"}
        log.append("\n== Parity skipped")

    load_after = sample_load("end", load_samples)
    timing_samples = [
        sample
        for sample in load_samples
        if sample["stage"].startswith("row:") or sample["stage"].startswith("rss:") or sample["stage"].startswith("startup:")
    ]
    timing_max = max((sample["load_1m"] for sample in timing_samples), default=0.0)
    nice_rows = sorted(
        {
            sample["stage"].split(":")[1]
            for sample in timing_samples
            if sample["load_1m"] > LOAD_THRESHOLD
        }
    )
    provisional = bool(nice_rows) or timing_max > LOAD_THRESHOLD

    summary: dict[str, Any] = {
        "phase": "2a",
        "generated_at": now_utc(),
        "provisional": provisional,
        "load": {
            "threshold": LOAD_THRESHOLD,
            "before": load_before,
            "after": load_after,
            "timing_max": timing_max,
            "nice_rows": nice_rows,
            "samples": load_samples,
        },
        "environment": environment,
        "method": {
            "warmup": args.warmup,
            "repeat": args.repeat,
            "cold": "first full parse + evaluate run; fresh process for Python/TS, first run per script inside the corpus process for Rust/Zig",
            "python_ts_processes": "one per script",
            "rust_zig_processes": "one per corpus and backend",
            "total_ms": "sum of per-script medians over scripts that produced a timing",
            "common_total_ms": "sum of per-script medians over scripts timed by every row",
            "py_compile_note": "pynescript memoizes compiled scripts by source hash in-process; warm compile is parse + cached evaluate, cold includes the Numba compile",
            "variance_note": "per-script medians below 5 ms are at the host-jitter scale; treat small gaps between fast rows as indicative, not precise",
        },
        "bars": matrix,
        "cold": cold,
        "rss": rss,
        "startup": startup,
        "footprint": footprint,
        "parity": parity,
        "failures": failures,
        "commands": {
            "bars": [
                f"{shlex.quote(sys.executable)} {shlex.quote(str(BARS_GEN))} <count> --out <outdir>/bars-<count>.json"
            ],
            "rows": {
                row["id"]: matrix["2000"]["rows"][row["id"]]["commands"] for row in ROWS
            },
            "startup": {name: data["command"] for name, data in startup.items()},
        },
    }

    summary_json = outdir / "summary.json"
    summary_json.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    summary_md = outdir / "summary.md"
    summary_md.write_text(render_summary_md(summary), encoding="utf-8")
    log.append(f"\nwrote {summary_json}")
    log.append(f"wrote {summary_md}")
    log.append(f"load after: {load_after:.2f}; timing max: {timing_max:.2f}; provisional: {provisional}")
    (outdir / "run.log").write_text("\n".join(log) + "\n", encoding="utf-8")

    print("\n".join(log[-12:]))
    print(f"\nsummary: {summary_md}")

    if args.strict and parity.get("regressions"):
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
