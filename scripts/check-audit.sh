#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Phase 8e, P2-5: advisory check of the dependency tree.
# Requires cargo-audit (not installed by default here — we do NOT install it
# without approval). Skips cleanly otherwise.
set -uo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! command -v cargo-audit >/dev/null 2>&1; then
    echo "[audit] SKIP: cargo-audit not installed."
    echo "[audit] To enable: cargo install cargo-audit --locked"
    echo "[audit] Advisory DB is fetched over the network at run time."
    exit 0
fi
cargo audit
