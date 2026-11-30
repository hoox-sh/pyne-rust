// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! pyne-rust — Rust port of the PYNE Pine Script v6 toolchain.
//!
//! Slice 1: the lexer. See `docs/port/PLAN.md` and `docs/port/slice-1-lexer.md`.
pub mod ast;
pub mod eval;
pub mod ir;
#[cfg(feature = "jit")]
pub mod jit;
pub mod lexer;
/// Local library resolution for `import` (slice 9a): search-path contract,
/// loading, export collection. See the module docs for the contract.
pub mod library;
pub mod parser;
/// Phase 7b probe support: AST-level `input.*` specialization (approach A).
pub mod specialize;
pub mod sweep;
pub mod unparse;
