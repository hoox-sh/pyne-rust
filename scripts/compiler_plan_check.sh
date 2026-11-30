#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Slice 5a gate: the compiler plan must exist and carry all 12 required sections.
set -uo pipefail

PLAN="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/docs/port/slice-5a-compiler-plan.md"

if [ ! -f "$PLAN" ]; then
  echo "missing: $PLAN" >&2
  exit 1
fi

missing=0
for heading in \
  "## 1. Goal and source-of-truth boundary" \
  "## 2. The interpreter baseline" \
  "## 3. Options considered" \
  "## 4. IR design" \
  "## 5. Compilation pipeline" \
  "## 6. Numeric vs object mode" \
  "## 7. Series & state" \
  "## 8. Builtins and functions" \
  "## 9. Caching" \
  "## 10. Parity strategy" \
  "## 11. Slices" \
  "## 12. Non-goals and risks" \
  ; do
  if ! grep -qF "$heading" "$PLAN"; then
    echo "missing section: $heading" >&2
    missing=$((missing + 1))
  fi
done

if [ "$missing" -ne 0 ]; then
  echo "FAIL: $missing required section(s) missing from $PLAN" >&2
  exit 1
fi
echo "OK_compiler_plan sections=12 file=$(wc -l < "$PLAN") lines"
