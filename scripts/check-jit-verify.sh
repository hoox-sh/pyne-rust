#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Phase 8c, P1-1: run the jit suite with the cranelift verifier forced ON in
# the release profile (default release builds compile it out for compile
# latency). Catches backend/miscompile bugs that only manifest under the
# optimizing pipeline. Slower; intended for CI, not for the pre-commit path.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_INCREMENTAL=0
echo "[jit-verify] cargo test --release --features jit-verify -j 2"
cargo test --release --features jit-verify -j 2
echo "[jit-verify] OK"
