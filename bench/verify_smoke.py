#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Verify a saved smoke matrix against its raw per-engine values.

`smoke.py` writes `summary.json` plus `values-<engine>.json`. This script
re-derives the parity counts from the raw values (Python interpret is the
reference) and asserts that the summary agrees. It does not re-run an engine.

Usage:
    python3 bench/verify_smoke.py --dir bench/results/smoke
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path
from typing import Any


def compare(reference: list[Any], candidate: list[Any]) -> bool:
    if len(reference) != len(candidate):
        return False
    for a, b in zip(reference, candidate):
        if a is None or b is None:
            if not (a is None and b is None):
                return False
            continue
        if isinstance(a, bool) or isinstance(b, bool):
            if a != b:
                return False
            continue
        try:
            fa, fb = float(a), float(b)
        except (TypeError, ValueError):
            if a != b:
                return False
            continue
        if math.isnan(fa) or math.isnan(fb):
            if not (math.isnan(fa) and math.isnan(fb)):
                return False
            continue
        if not math.isclose(fa, fb, rel_tol=1e-9, abs_tol=1e-9):
            return False
    return True


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dir", default="bench/results/smoke", help="smoke artifact directory")
    args = parser.parse_args(argv)

    root = Path(args.dir).resolve()
    summary = json.loads((root / "summary.json").read_text(encoding="utf-8"))
    reference_name = summary["reference"]
    reference = json.loads((root / f"values-{reference_name}.json").read_text(encoding="utf-8"))
    failed = False

    for engine, recorded in summary["engines"].items():
        values = json.loads((root / f"values-{engine}.json").read_text(encoding="utf-8"))
        parity = 0
        mismatched = 0
        errors = 0
        for script, ref_values in reference.items():
            if script not in values:
                errors += 1
                continue
            candidate = values[script]
            if candidate is None:
                errors += 1
                continue
            if compare(ref_values, candidate):
                parity += 1
            else:
                mismatched += 1
        ok = (
            parity == recorded["parity"]
            and mismatched == recorded["mismatched"]
            and errors == recorded["errors"]
        )
        print(
            f"{engine:16} parity={parity}/{recorded['scripts']} "
            f"mismatched={mismatched} errors={errors} "
            f"summary={'ok' if ok else 'DRIFT'}"
        )
        if not ok:
            failed = True

    if failed:
        print("SMOKE_SUMMARY_DRIFT", file=sys.stderr)
        return 1
    print("SMOKE_PARITY_OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
