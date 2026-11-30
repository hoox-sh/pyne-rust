// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Deterministic per-run PRNG for `math.random` (slice 19a).
//!
//! PYNE's `math.random` delegates to Python's `random` module, which is
//! unseeded — every run produces a different sequence. This engine chooses
//! **determinism** instead: one seed per run, fixed by default
//! ([`DEFAULT_RANDOM_SEED`]) and overridable via
//! `eval::EvalOptions::random_seed`. The same script + bars therefore yield
//! the same `math.random` sequence in the interpreter and the IR, and on
//! every repeat run.
//!
//! The generator is SplitMix64 (Steele & Lea, "Fast Splittable Pseudorandom
//! Number Generators", 2014): a 64-bit state advanced by the golden-ratio
//! increment, mixed with the Stafford variant-13 finalizer. Not
//! cryptographic — ample for jitter/noise use in scripts. `next_open01`
//! maps 53 random bits onto `[0, 1)` (`>> 11` scaled by 2^-53), the same
//! construction as Python's `random.random()`.

/// Fixed default seed: `"SEEDSEEDSEEDSEED"` spelled fancifully. Pinned so a
/// plain `eval_*` call is reproducible; override with
/// `EvalOptions::random_seed` for a different (still deterministic) stream.
pub const DEFAULT_RANDOM_SEED: u64 = 0x5EED_5EED_5EED_5EED;

/// SplitMix64 state. Cheap to copy; lives in the run's `BarSession`.
#[derive(Debug, Clone)]
pub(crate) struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub(crate) fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform double in `[0, 1)`: 53 random bits scaled by 2^-53.
    pub(crate) fn next_open01(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9007199254740992.0) // 2^-53
    }
}

impl Default for SplitMix64 {
    fn default() -> Self {
        Self::new(DEFAULT_RANDOM_SEED)
    }
}
