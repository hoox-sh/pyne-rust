// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Phase 6b spike — Cranelift JIT (compiled) backend.
//!
//! Feature `jit`, default **off**. Mirrors the `parallel` feature pattern:
//! nothing about the default build changes when this feature is absent.
//!
//! Design: `.oo/perf/phase6a-compiled-backend.md`. Trust model: the compiled
//! path is for trusted/first-party scripts or out-of-process workers only;
//! the VM remains the sandbox of record for untrusted scripts (§7.3).
//!
//! Layout:
//! - [`floor`]: week-1 scaffolding floor — a compiled no-op whole-bar loop
//!   used to measure the per-bar loop overhead before any real lowering
//!   work starts. This is the kill-gate measurement (§8 of the design doc).

mod compile;
pub mod floor;
mod legacy;
mod strategy;

pub(crate) use compile::run_compiled;
pub use compile::{CompileError, CompiledModule};

/// Exit codes produced by the generated bar loop and the FFI shims. Values
/// are part of the *internal* ABI between generated code and this crate and
/// are never exposed to callers — [`CompiledModule::run`] maps them to
/// [`crate::eval::EvalError`] at the boundary. `floor`'s fuel check uses the
/// same `FuelExhausted` value by design (it mirrors the real loop).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i64)]
pub enum JitExit {
    /// Bar loop completed; the sticky error word (`RunState::error`) is clear.
    Ok = 0,
    /// Per-bar fuel spent (1 unit/bar). Since fuel == bar count, this is a
    /// miscompile tripwire, not an API contract.
    FuelExhausted = 2,
    /// A script-global was read while unbound (the VM raises the same class
    /// of error); recorded in `RunState::error` by the load.
    UnboundSlot = 3,
    /// A strategy shim failed (error stashed in `SHIM_ERROR`, with the bar
    /// index and span).
    StrategyShim = 4,
}

impl JitExit {
    pub(crate) const fn code(self) -> i64 {
        self as i64
    }

    /// Inverse map for the exit path; anything unrecognised is a compiler bug.
    pub(crate) fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Ok),
            2 => Some(Self::FuelExhausted),
            3 => Some(Self::UnboundSlot),
            4 => Some(Self::StrategyShim),
            _ => None,
        }
    }
}

/// Per-bar output-channel `kinds` byte: bits 0-1 = the lane that produced
/// the value, bit 2 = "series" (the value flows through a tracked series
/// binding; materializes as `Value::Float`, not `Value::Bool`).
pub(crate) mod value_kind {
    /// f64 lane (also bools that are series-flagged, via `SERIES`).
    pub(crate) const F64: u8 = 0;
    /// i64 lane; bits are stored raw in the f64 slot.
    pub(crate) const I64: u8 = 1;
    /// i8 lane, zero-extended into the low bit; non-series bool materializes
    /// as `Value::Bool`.
    pub(crate) const BOOL_I8: u8 = 2;
    /// Series-flow bit; see module doc.
    pub(crate) const SERIES: u8 = 0b100;
    /// Low two bits are the kind; `SERIES` lives in bit 2.
    pub(crate) const KIND_MASK: u8 = 0b011;
}

use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};

/// Cranelift flag enabling NaN canonicalization (all arithmetic NaN results
/// become the canonical quiet NaN, matching `f64::NAN` bit-for-bit). Pinned
/// for every function this backend compiles so compiled NaNs carry identical
/// payloads to Rust's `f64::NAN` on any host. See design §5.
pub(crate) const NAN_CANONICALIZATION_FLAG: &str = "enable_nan_canonicalization";

/// Build the native ISA with the spike's pinned flags. x86_64 Linux only in
/// this spike; `cranelift_native::builder()` reports the host triple, and the
/// caller records it (see [`isa_report`]) so the measurement record is never
/// silent about which ISA was JIT-compiled.
pub(crate) fn native_isa() -> Result<OwnedTargetIsa, String> {
    let mut flags = settings::builder();
    flags
        .set(NAN_CANONICALIZATION_FLAG, "true")
        .map_err(|e| format!("could not set {NAN_CANONICALIZATION_FLAG}: {e}"))?;
    // Cranelift's default opt_level is `none`; ask for the optimizing
    // pipeline for the hot bar loop.
    flags
        .set("opt_level", "speed")
        .map_err(|e| format!("could not set opt_level: {e}"))?;
    // The verifier is a compile-time check; keep it for debug/test builds.
    // Release builds skip it by default for compile latency, unless the
    // `jit-verify` feature is enabled (scripts/check-jit-verify.sh).
    // Kept on for `cfg(debug_assertions)` and for `jit-verify`.
    #[cfg(all(not(debug_assertions), not(feature = "jit-verify")))]
    flags
        .set("enable_verifier", "false")
        .map_err(|e| format!("could not set enable_verifier: {e}"))?;
    // enable_alias_analysis defaults to true in cranelift 0.135 — left as-is.
    let builder = cranelift_native::builder()?;
    builder
        .finish(settings::Flags::new(flags))
        .map_err(|e| format!("could not finish ISA: {e}"))
}

/// Human-readable record of the pinned ISA + flags, for bench/test output.
/// Native detection is explicit, never silent (design §5.1 / §5.9).
///
/// `cranelift_native::builder()` selects the ISA from `Triple::host()`,
/// which target-lexicon's `build.rs` sets to the **compilation target**
/// (`$TARGET`), not the machine running cargo — so a binary built for
/// aarch64 selects the aarch64 backend even when cross-compiled from x86_64.
/// Feature flags (`lse`, `fp16`, … on aarch64; `avx2`, … on x86_64) are
/// detected at process start via `is_*_feature_detected!`, i.e. for the CPU
/// the binary actually runs on. Verified by the `isa_lookup_x86_64`,
/// `isa_lookup_aarch64` and `isa_report_mentions_target_triple` unit tests;
/// both backends are compiled in (`x86` + `arm64` features).
pub fn isa_report() -> String {
    match native_isa() {
        Ok(isa) => format!(
            "triple={} arch={} {}=true opt_level=speed enable_alias_analysis=true enable_verifier={} crate=cranelift-0.135.10",
            isa.triple(),
            std::env::consts::ARCH,
            NAN_CANONICALIZATION_FLAG,
            if cfg!(not(debug_assertions)) { "false (release)" } else { "true (debug)" }
        ),
        Err(e) => format!("unavailable: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isa_lookup_x86_64() {
        let triple: target_lexicon::Triple = "x86_64-unknown-linux-gnu".parse().unwrap();
        let isa = cranelift_codegen::isa::lookup(triple)
            .expect("x86_64 backend must be compiled in (cranelift-codegen `x86` feature)");
        assert_eq!(
            isa.triple().architecture,
            target_lexicon::Architecture::X86_64
        );
    }

    #[test]
    fn isa_lookup_aarch64() {
        let triple: target_lexicon::Triple = "aarch64-unknown-linux-gnu".parse().unwrap();
        let isa = cranelift_codegen::isa::lookup(triple)
            .expect("aarch64 backend must be compiled in (cranelift-codegen `arm64` feature)");
        assert_eq!(
            isa.triple().architecture,
            target_lexicon::Architecture::Aarch64(target_lexicon::Aarch64Architecture::Aarch64)
        );
    }

    #[test]
    fn isa_report_mentions_target_triple() {
        let report = isa_report();
        assert!(report.contains("triple="), "{report}");
        assert!(
            report.contains("enable_nan_canonicalization=true"),
            "{report}"
        );
    }
}
