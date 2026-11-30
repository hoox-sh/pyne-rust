#!/usr/bin/env bash
# Phase 8b: aarch64 cross-compile check for the compiled backend.
# Runs `cargo check` for aarch64-unknown-linux-gnu (with and without the
# `jit` feature) when the target is installed; skips cleanly otherwise.
# This is a COMPILE check only: it proves type/codegen coverage, not that a
# JIT-compiled script runs correctly on aarch64. That needs an aarch64
# runner (qemu or hardware) — not available on the build host.
set -uo pipefail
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
if [ $rc -eq 0 ]; then
    echo "[check-aarch64] OK (compile-only; JIT execution on aarch64 is untested)"
else
    echo "[check-aarch64] FAILED" >&2
fi
exit $rc
