#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Phase 8a: feature-matrix gate for the JIT work.
# Runs fmt + clippy -D warnings + the test suite for each feature combo:
#   (default) | jit | parallel | jit+parallel
# Fails fast per combo but runs all combos and reports a summary at the end.
# Usage: scripts/verify-features.sh [--keep-going]
set -uo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_INCREMENTAL=0

combos=("default:" "jit:--features jit" "parallel:--features parallel" "jit+parallel:--features jit,parallel")
summary=0
for entry in "${combos[@]}"; do
    name="${entry%%:*}"; flags="${entry#*:}"
    echo "=========================================================="
    echo "[verify-features] combo: $name (${flags:-<default>})"
    echo "=========================================================="
    rc=0
    echo "--- cargo clippy --all-targets ${flags} -- -D warnings"
    cargo clippy --all-targets $flags -- -D warnings || rc=1
    echo "--- cargo test ${flags} -j 2"
    cargo test $flags -j 2 || rc=1
    if [ $rc -eq 0 ]; then
        echo "[verify-features] $name: OK"
    else
        echo "[verify-features] $name: FAILED" >&2
        summary=1
    fi
done
# Phase 8b: aarch64 cross-check when the target is installed (clean skip otherwise)
if [ -x "$(dirname "${BASH_SOURCE[0]}")/check-aarch64.sh" ]; then
    "$(dirname "${BASH_SOURCE[0]}")/check-aarch64.sh" || summary=1
fi
echo "=========================================================="
if [ $summary -eq 0 ]; then
    echo "[verify-features] fmt check"
    cargo fmt --check || summary=1
fi
if [ $summary -eq 0 ]; then
    echo "[verify-features] all combos green"
else
    echo "[verify-features] FAILURES — see above" >&2
fi
exit $summary
