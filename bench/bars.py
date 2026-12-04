#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Deterministic OHLCV generator for the PYNE engine benchmark.

Every engine is fed the exact same bars. The formulas are fixed here and in
PYNE-ENGINES.md; do not change them without re-running every engine.

    base   = 100 + 10*sin(i/37) + 0.002*i
    close  = base + 0.5*cos(i/11)
    open   = base - 0.3*sin(i/17)
    high   = max(open, close) + 0.7 + 0.2*sin(i/5)
    low    = min(open, close) - 0.7 - 0.2*cos(i/7)
    volume = 1000 + (i % 500)
    time   = 1_700_000_000 + i*86_400

Usage:
    python3 bench/bars.py 2000 > /tmp/bars-2000.json
    python3 bench/bars.py 10000 --out /tmp/bars-10000.json
"""

from __future__ import annotations

import argparse
import json
import math
import sys


def generate(count: int) -> list[dict[str, float | int]]:
    bars: list[dict[str, float | int]] = []
    for i in range(count):
        base = 100.0 + 10.0 * math.sin(i / 37.0) + 0.002 * i
        close = base + 0.5 * math.cos(i / 11.0)
        open_ = base - 0.3 * math.sin(i / 17.0)
        high = max(open_, close) + 0.7 + 0.2 * math.sin(i / 5.0)
        low = min(open_, close) - 0.7 - 0.2 * math.cos(i / 7.0)
        bars.append(
            {
                "open": open_,
                "high": high,
                "low": low,
                "close": close,
                "volume": 1000 + (i % 500),
                "time": 1_700_000_000 + i * 86_400,
            }
        )
    return bars


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("count", nargs="?", type=int, default=2000, help="bar count (default 2000)")
    parser.add_argument("-o", "--out", help="output path (default stdout)")
    parser.add_argument("--indent", type=int, default=None, help="pretty-print indent")
    args = parser.parse_args(argv)

    if args.count <= 0:
        parser.error("count must be positive")

    bars = generate(args.count)
    text = json.dumps(bars, indent=args.indent, separators=None if args.indent else (",", ":"))
    if args.out:
        with open(args.out, "w", encoding="utf-8") as fh:
            fh.write(text)
            fh.write("\n")
    else:
        sys.stdout.write(text)
        sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
