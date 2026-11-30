#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Phase 8b: aarch64 cross-compile check for the compiled backend.
# Runs `cargo check` for aarch64-unknown-linux-gnu (with and without the
# `jit` feature) when the target is installed; skips cleanly otherwise.
# Default: compile check only. With `--run-tests`: also build and run the
# key compiled-path suites under qemu-aarch64 (needs qemu-aarch64 and
# aarch64-linux-gnu-gcc; both apt-installable).
set -uo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=aarch64-unknown-linux-gnu
if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    echo "[check-aarch64] SKIP: rustup target '$TARGET' not installed"
    echo "[check-aarch64] to enable: rustup target add $TARGET"
    exit 0
fi
rc=0
echo "[check-aarch64] cargo check --target $TARGET"
cargo check --target "$TARGET" || rc=1
echo "[check-aarch64] cargo check --target $TARGET --features jit"
cargo check --target "$TARGET" --features jit || rc=1
if [ $rc -eq 0 ] && [ "${1:-}" = "--run-tests" ]; then
    if command -v qemu-aarch64 >/dev/null 2>&1 && command -v aarch64-linux-gnu-gcc >/dev/null 2>&1; then
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER="qemu-aarch64 -L /usr/aarch64-linux-gnu"
        echo "[check-aarch64] running key suites under qemu-aarch64"
        cargo test --target "$TARGET" --features jit \
            --test jit_strategy_parity --test jit_ema_parity --test jit_cfg_parity || rc=1
    else
        echo "[check-aarch64] SKIP run: qemu-aarch64 or aarch64-linux-gnu-gcc missing"
    fi
fi

if [ $rc -eq 0 ]; then
    echo "[check-aarch64] OK (compile-checked; with --run-tests also executed under qemu-aarch64)"
else
    echo "[check-aarch64] FAILED" >&2
fi
exit $rc
