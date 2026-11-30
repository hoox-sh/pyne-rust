// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 2b-2a: layout contract for `Value`. The stack is `Vec<Value>`; every
//! byte shaved off `Value` is a byte off every stack slot and every clone.
//! Baseline (before the `BoundBuiltin` repack): 32 bytes. Target now: <= 24.
//! (16 is not reachable without replacing `&'static str` payloads, which
//! would be a wide API change — see .oo/perf/phase2b2a-profile-value.md.)

use pyne::eval::Value;

#[test]
fn value_stays_24_bytes_or_less() {
    let sz = std::mem::size_of::<Value>();
    eprintln!("size_of::<Value>() = {sz}");
    assert!(sz <= 24, "Value grew to {sz} bytes (budget: 24)");
}
