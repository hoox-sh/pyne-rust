#!/usr/bin/env bash
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
# Phase 8c, P1-3: sanitizer coverage for the compiled backend.
#
# ASan/TSan over the whole jit suite needs -Zsanitizer, i.e. the **nightly**
# toolchain. We do not install one, and Miri cannot execute JIT code (FFI).
# So: if a nightly toolchain with rust-src is already installed, run the
# jit suite under AddressSanitizer; otherwise SKIP cleanly (exit 0) and say
# so. Leak detection is left off (--no-leak-check) because cranelift leaks
# JIT code intentionally by design (see cranelift-jit memory/system.rs).
set -uo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_INCREMENTAL=0

if ! command -v rustup >/dev/null 2>&1; then
    echo "[sanitizers] SKIP: rustup not found"
    exit 0
fi
if ! rustup toolchain list | grep -q nightly; then
    echo "[sanitizers] SKIP: no nightly toolchain installed (ASan needs -Zsanitizer)."
    echo "[sanitizers] Miri cannot run JIT FFI; ASan on the suite is the available option."
    echo "[sanitizers] To enable: rustup toolchain install nightly && rustup component add rust-src --toolchain nightly"
    exit 0
fi
if ! rustup component list --toolchain nightly 2>/dev/null | grep -q 'rust-src.*installed'; then
    echo "[sanitizers] SKIP: nightly present but rust-src component missing."
    echo "[sanitizers] To enable: rustup component add rust-src --toolchain nightly"
    exit 0
fi
echo "[sanitizers] running jit suites under AddressSanitizer (nightly, build-std)"
# ASan needs an instrumented standard library; host std is not built with it,
# so build core/std with -Zbuild-std (rust-src component required).
export RUSTFLAGS="-Zsanitizer=address"
export ASAN_OPTIONS=detect_leaks=0
cargo +nightly test --features jit -Zbuild-std --target x86_64-unknown-linux-gnu \
    --test jit_strategy_parity --test jit_ema_parity --test jit_rsi_parity --test jit_sma_cross_parity --test jit_cfg_parity --test jit_fuzz
