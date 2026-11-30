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
mod strategy;

pub(crate) use compile::run_compiled;
pub use compile::{CompileError, CompiledModule};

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
