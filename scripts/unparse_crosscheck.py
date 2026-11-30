#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Cross-check: PYNE's own unparse() output re-parses to the same dump.

Not a byte-comparison with the Rust unparser — this only asserts that PYNE's
unparser output is self-consistent with its own parser on our fixtures. Run:
    python3 scripts/unparse_crosscheck.py
Exit 0 on success, 1 on failure.
"""
import sys
from pathlib import Path

from pynescript.ast.helper import dump, parse, unparse

REPO = Path(__file__).resolve().parent.parent
FIXTURES = sorted(REPO.glob("tests/fixtures/parser/*.pine")) + sorted(
    REPO.glob("tests/fixtures/unparse/expr/*.pine")
)

failures = 0
for fixture in FIXTURES:
    src = fixture.read_text(encoding="utf-8")
    try:
        first = parse(src)
        unparsed = unparse(first)
        second = parse(unparsed)
    except Exception as exc:  # noqa: BLE001 - report and continue
        print(f"FAIL {fixture.name}: {exc}")
        failures += 1
        continue
    if dump(first) != dump(second):
        print(f"FAIL {fixture.name}: dump mismatch after unparse round-trip")
        failures += 1

if failures:
    print(f"unparse_crosscheck: {failures} fixture(s) failed", file=sys.stderr)
    sys.exit(1)
print(f"OK_unparse_crosscheck fixtures={len(FIXTURES)}")
