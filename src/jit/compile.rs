// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! The tier-1 slice compiler: `ta.ema` / `ta.rsi` (constant length) compiled
//! as a whole bar loop to native code via Cranelift.
//!
//! Design: `.oo/perf/phase6a-compiled-backend.md` (§3 whole-loop unit,
//! §3.2 absolute-index NaN-padded series lanes, §3.6 fallback). Scope is
//! deliberately brutal:
//!
//! - **Ops**: `LoadGlobal` (F64 series seeds + `time`/`bar_index`), `Const`
//!   (F64/I64/Bool lanes), `Const`, `TaEma`, `TaRsi`, `TaSma`,
//!   `TaCrossover`/`TaCrossunder`, `Pop`, `Halt`, the `strategy.*` family
//!   (`entry`/`close`/`exit`/`order`/`cancel`/`cancel_all`/`close_all` with
//!   compile-time-constant arguments), and scalar `legacy.*` indicators
//!   (dispatched through the shared `eval::legacy::call` shim). Everything
//!   else — including other `ta.*` calls, array/string/bool legacy handlers,
//!   and non-constant strategy arguments — is ineligible and falls back to
//!   the VM (or hard-errors under `backend=compiled`).
//! - **State**: per ta site, inline in [`RunState`] — one [`EmaSiteState`]
//!   per `TaEma` (`seed_sum`, `prev`, `seed_count`, `seeded`) and one
//!   [`RsiSiteState`] per `TaRsi` (`prev`, `avg_gain`, `avg_loss`,
//!   `gain_sum`, `loss_sum`, `count`, `has_prev`, `seeded`). The EMA recurrence mirrors
//!   `ta::smoothed_step`/`rma_seed` (`x * alpha + prev * (1 - alpha)`,
//!   `alpha = 2/(len+1)`, seeded from the first `len` non-NaN samples via a
//!   running sum that is bit-identical to the VM's `iter().sum()` fold);
//!   the RSI recurrence mirrors `ta::rsi_step` exactly (Wilder seeding from
//!   the first `len` non-NaN deltas, `avg = (avg*(len-1) + x)/len`, and the
//!   `avg_loss == 0` special case). `na` is the canonical quiet NaN
//!   (`f64::from_bits(0x7ff8_0000_0000_0000)`), matching the
//!   `enable_nan_canonicalization` ISA flag.
//! - **Series lanes**: one absolute-index, `n`-length, NaN-initialised f64
//!   lane per ta site (a lane per site, never a ring buffer).
//! - Tier-1 means: anything else bails the *whole module* to the VM.

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, InstBuilder, MemFlagsData, Signature, Value as ClValue,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Linkage, Module};

use super::legacy::{LegacySite, MAX_LEGACY_ARGS};
use super::native_isa;
use super::strategy::StrategySite;
use crate::eval::EvalOutput;
use crate::ir::{Module as IrModule, Op};

/// Maximum number of fused ta sites per compiled module. Each site costs one
/// inline state slot + one series lane pointer in [`RunState`]; this cap
/// keeps `RunState` a fixed, L1-resident size. More sites ⇒ ineligible.
pub(crate) const MAX_SITES: usize = 8;

/// Canonical quiet NaN — identical bits to `f64::NAN` and to the outputs of
/// an ISA with `enable_nan_canonicalization`.
const CANON_NAN: f64 = f64::from_bits(0x7ff8_0000_0000_0000);

/// One inline EMA site. Layout is shared with the generated code via
/// `offset_of!`; never hand-adjust.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EmaSiteState {
    pub seed_sum: f64,
    pub prev: f64,
    pub seed_count: i64,
    pub seeded: i64,
}

const SITE_SEED_SUM: i32 = 0;
const SITE_PREV: i32 = 8;
const SITE_SEED_COUNT: i32 = 16;
const SITE_SEEDED: i32 = 24;
const SITE_BYTES: i64 = std::mem::size_of::<EmaSiteState>() as i64;

/// RSI site state, mirroring `TaState::Rsi`: Wilder seeding from the first
/// `len` non-NaN *changes* (running gain/loss sums — bit-identical to the
/// VM's `iter().sum()` fold), then `avg = (avg*(len-1) + x)/len` smoothing.
/// Layout is shared with the generated code via the offset constants below.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsiSiteState {
    pub prev: f64,
    pub avg_gain: f64,
    pub avg_loss: f64,
    pub gain_sum: f64,
    pub loss_sum: f64,
    pub count: i64,
    pub has_prev: i64,
    pub seeded: i64,
}

/// SMA site state: NaN-aware window stats. The ring buffer itself lives in
/// `RunState::sma_pool` (one contiguous allocation, `len` f64s per site,
/// offsets baked into the generated code as immediates). Layout is shared
/// with the generated code via the constants below.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SmaSiteState {
    pub sum: f64,
    pub head: i64,
    pub nan_count: i64,
    pub count: i64,
}

const SMA_SUM: i32 = 0;
const SMA_HEAD: i32 = 8;
const SMA_NAN: i32 = 16;
const SMA_COUNT: i32 = 24;
const SMA_SITE_BYTES: i64 = std::mem::size_of::<SmaSiteState>() as i64;

/// Maximum length of a single `ta.sma` window (one ring must fit).
pub(crate) const MAX_SMA_LEN: u64 = 4096;
/// Maximum total SMA ring storage, in f64 slots, across all sites.
pub(crate) const MAX_SMA_POOL_F64: u64 = 16384;

/// Crossover/crossunder site state (`ta.crossover(a, b)`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CrossSiteState {
    pub prev_a: f64,
    pub prev_b: f64,
    pub has_prev: i64,
}

const CROSS_PREV_A: i32 = 0;
const CROSS_PREV_B: i32 = 8;
const CROSS_HAS_PREV: i32 = 16;
const CROSS_SITE_BYTES: i64 = std::mem::size_of::<CrossSiteState>() as i64;

const RSI_PREV: i32 = 0;
const RSI_AVG_GAIN: i32 = 8;
const RSI_AVG_LOSS: i32 = 16;
const RSI_GAIN_SUM: i32 = 24;
const RSI_LOSS_SUM: i32 = 32;
const RSI_COUNT: i32 = 40;
const RSI_HAS_PREV: i32 = 48;
const RSI_SEEDED: i32 = 56;
const RSI_SITE_BYTES: i64 = std::mem::size_of::<RsiSiteState>() as i64;

/// Layout invariants the generated code relies on (P1-4, phase 8c).
/// Every field the JIT accesses must be 8-byte aligned, and every slot-state
/// array must have a size that is a multiple of 8, or the generated code's
/// f64 loads/stores (which `cranelift` marks `MemFlags::trusted()`) are
/// misaligned — UB. These assertions make any future field reorder a
/// compile error, not a silent corruption.
mod layout_checks {
    use super::*;

    const fn assert_aligned8(offset: usize) {
        assert!(
            offset.is_multiple_of(8),
            "JIT-addressed field is not 8-byte aligned"
        );
    }
    const _: () = assert!(std::mem::align_of::<RunState>() == 8);
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, open));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, high));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, low));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, close));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, volume));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, hl2));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, hlc3));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, ohlc4));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, hlcc4));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, time));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, n));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, fuel));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, error));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, lanes));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, rsi_sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, sma_sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, cross_sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, sma_pool));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, values));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, kinds));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, slot_bits));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, slot_kinds));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, env));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, strategy_sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, session));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, params));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, legacy_sites));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, legacy_args));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, legacy_out));
    const _: () = assert_aligned8(std::mem::offset_of!(RunState, legacy_live));

    const _: () = assert!(std::mem::align_of::<EmaSiteState>() == 8);
    const _: () = assert!(std::mem::align_of::<RsiSiteState>() == 8);
    const _: () = assert!(std::mem::align_of::<SmaSiteState>() == 8);
    const _: () = assert!(std::mem::align_of::<CrossSiteState>() == 8);
    const _: () = assert!(std::mem::size_of::<EmaSiteState>().is_multiple_of(8));
    const _: () = assert!(std::mem::size_of::<RsiSiteState>().is_multiple_of(8));
    const _: () = assert!(std::mem::size_of::<SmaSiteState>().is_multiple_of(8));
    const _: () = assert!(std::mem::size_of::<CrossSiteState>().is_multiple_of(8));
    const _: () = assert!(std::mem::size_of::<[*mut f64; MAX_SITES]>().is_multiple_of(8));
}

/// Flat context passed to the generated `bars_run` entry point.
#[repr(C)]
pub struct RunState {
    pub open: *const f64,
    pub high: *const f64,
    pub low: *const f64,
    pub close: *const f64,
    pub volume: *const f64,
    pub hl2: *const f64,
    pub hlc3: *const f64,
    pub ohlc4: *const f64,
    pub hlcc4: *const f64,
    pub time: *const i64,
    pub n: i64,
    pub fuel: i64,
    pub error: i64,
    pub lanes: [*mut f64; MAX_SITES],
    pub sites: [EmaSiteState; MAX_SITES],
    pub rsi_sites: [RsiSiteState; MAX_SITES],
    pub sma_sites: [SmaSiteState; MAX_SITES],
    pub cross_sites: [CrossSiteState; MAX_SITES],
    /// Contiguous ring storage for all SMA windows; base offsets per site
    /// are baked into the generated code as immediates (f64 element units).
    pub sma_pool: *mut f64,
    /// Per-bar sink: raw bits of the Halt lane value (F64 bits, or the
    /// zero-extended I64/I8 value bitcast to f64) — see `kinds`.
    pub values: *mut f64,
    /// Per-bar sink: lane tag for `values` (0 = F64, 1 = I64, 2 = I8), so the
    /// output materializer can reproduce VM `Value` variants exactly.
    pub kinds: *mut u8,
    /// Per-run table of non-seed global slots: raw f64 bits written by
    /// `StoreGlobal`. Seed slots never appear here (shadowing is rejected).
    pub slot_bits: *mut f64,
    /// Bound flags for scripted globals (0 = unbound, 1 = stored). Loads of
    /// unbound slots produce NaN and set the sticky error flag (exit code 3).
    pub slot_kinds: *mut u8,
    /// The live interpreter environment; the shims borrow it for the run.
    pub env: *mut crate::eval::Env,
    /// Strategy call-site plan (owned by the `CompiledModule`); valid for
    /// the whole run.
    pub strategy_sites: *const [StrategySite],
    /// Cached `Rc::as_ptr` of the environment's session; valid for the
    /// whole run (the owning `Rc` lives inside `env`, which outlives the
    /// JIT call). Lets shims skip a per-call `Rc` clone.
    pub session: *const std::cell::RefCell<crate::eval::BarSession>,
    /// Per-run sweep parameters (f64 slots; ints are exact up to 2^53).
    /// Filled by `run_with_params`; NaN elsewhere. Read by `LoadParam`.
    pub params: [f64; crate::ir::MAX_PARAMS as usize],
    /// Generation of the `Env`'s session at the time `run()` was entered
    /// (`Env::session_generation`). The shims re-check it under
    /// `debug_assertions`; a mismatch means the `RunState` is stale.
    pub session_gen: u64,
    /// Legacy call-site plan (owned by the `CompiledModule`); valid for the
    /// whole run. Empty for modules without `legacy.*` calls.
    pub legacy_sites: *const [LegacySite],
    /// Per-call argument scratch written by generated code before the legacy
    /// shim reads it. Kinds are baked into [`LegacySite::kinds`].
    pub legacy_args: [f64; MAX_LEGACY_ARGS],
    /// Float/na result of the last legacy shim call.
    pub legacy_out: f64,
    /// `1` when the module carries a legacy site: `pyne_rt_begin_bar` then
    /// appends the per-bar seed series the handlers read.
    pub legacy_live: i64,
}

const OFF_OPEN: i32 = std::mem::offset_of!(RunState, open) as i32;
const OFF_HIGH: i32 = std::mem::offset_of!(RunState, high) as i32;
const OFF_LOW: i32 = std::mem::offset_of!(RunState, low) as i32;
const OFF_CLOSE: i32 = std::mem::offset_of!(RunState, close) as i32;
const OFF_VOLUME: i32 = std::mem::offset_of!(RunState, volume) as i32;
const OFF_HL2: i32 = std::mem::offset_of!(RunState, hl2) as i32;
const OFF_HLC3: i32 = std::mem::offset_of!(RunState, hlc3) as i32;
const OFF_OHLC4: i32 = std::mem::offset_of!(RunState, ohlc4) as i32;
const OFF_HLCC4: i32 = std::mem::offset_of!(RunState, hlcc4) as i32;
const OFF_TIME: i32 = std::mem::offset_of!(RunState, time) as i32;
const OFF_N: i32 = std::mem::offset_of!(RunState, n) as i32;
const OFF_FUEL: i32 = std::mem::offset_of!(RunState, fuel) as i32;
const OFF_VALUES: i32 = std::mem::offset_of!(RunState, values) as i32;
const OFF_KINDS: i32 = std::mem::offset_of!(RunState, kinds) as i32;
const OFF_SMA_SITES: i32 = std::mem::offset_of!(RunState, sma_sites) as i32;
const OFF_CROSS_SITES: i32 = std::mem::offset_of!(RunState, cross_sites) as i32;
const OFF_SMA_POOL: i32 = std::mem::offset_of!(RunState, sma_pool) as i32;
const OFF_SLOT_BITS: i32 = std::mem::offset_of!(RunState, slot_bits) as i32;
const OFF_SLOT_KINDS: i32 = std::mem::offset_of!(RunState, slot_kinds) as i32;
const OFF_ERROR: i32 = std::mem::offset_of!(RunState, error) as i32;
const OFF_LANES: i32 = std::mem::offset_of!(RunState, lanes) as i32;
const OFF_SITES: i32 = std::mem::offset_of!(RunState, sites) as i32;
const OFF_RSI_SITES: i32 = std::mem::offset_of!(RunState, rsi_sites) as i32;
const OFF_PARAMS: i32 = std::mem::offset_of!(RunState, params) as i32;
const OFF_LEGACY_ARGS: i32 = std::mem::offset_of!(RunState, legacy_args) as i32;
const OFF_LEGACY_OUT: i32 = std::mem::offset_of!(RunState, legacy_out) as i32;
const _: () = assert!(std::mem::offset_of!(RunState, session_gen) % 8 == 0);

/// Errors from the compiled path. Surfaced as [`crate::eval::EvalError`] at
/// the API boundary; `Display` carries a human reason.
#[derive(Debug)]
pub enum CompileError {
    /// The module is outside the tier-1 slice (see the audit table).
    Ineligible(String),
    /// CLIF/Cranelift failed while compiling an eligible module.
    Build(String),
    /// The compiled code signalled an internal failure (fuel exhausted).
    Runtime(String),
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileError::Ineligible(m) => {
                write!(f, "compiled backend: module is not tier-1 eligible: {m}")
            }
            CompileError::Build(m) => write!(f, "compiled backend: code generation failed: {m}"),
            CompileError::Runtime(m) => write!(f, "compiled backend: {m}"),
        }
    }
}
impl std::error::Error for CompileError {}

impl From<CompileError> for crate::eval::EvalError {
    fn from(e: CompileError) -> Self {
        crate::eval::EvalError {
            message: e.to_string(),
            span: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Audit: every `Op` variant maps to Lower or Bail(reason). No wildcard arm.
// ---------------------------------------------------------------------------

/// Verdict of the tier-1 audit for one instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Audit {
    /// This op is lowered by the slice (payload still subject to lane checks).
    Lower,
    /// This op forces a whole-module VM fallback (or a hard error).
    Bail(&'static str),
}

/// Exhaustive audit of all 65 `Op` variants. Lowered set (this slice):
/// `Const`, `Load`, `Store`, `LoadGlobal`, `StoreGlobal`, `LoadBuiltin`,
/// `GetAttr` (strategy-only), `CallDyn` (strategy family with constant
/// callee+args, plus scalar `legacy.*` with runtime args; see ~2255, ~2415-2490),
/// `JumpIfFalse`, `TaEma`, `TaRsi`, `TaSma`, `TaCrossover`, `TaCrossunder`,
/// `Pop`, `Halt`. Everything else bails with a specific reason. Enforced by
/// the compiler: no wildcard arm — a new `Op` variant fails to build here
/// until audited.
pub(crate) fn audit(op: &Op) -> Audit {
    match op {
        // --- Lowered by the tier-1 slice ---
        Op::Const(_) => Audit::Lower,
        Op::Load(_) => Audit::Lower, // frame locals, typed per-slot
        Op::Store(_) => Audit::Lower,
        Op::LoadGlobal(_) => Audit::Lower, // seed + in-module non-seed slots; checked in the lane pass
        Op::StoreGlobal(_) => Audit::Lower,
        Op::LoadBuiltin(_) => Audit::Lower, // `strategy` only; enforced in the lane pass
        Op::GetAttr(_) => Audit::Lower,     // `strategy.{entry,close,long,short}` only
        Op::CallDyn(_, _) => Audit::Lower, // strategy family (const callee+args) + scalar legacy.* (runtime args)
        Op::LoadParam(_) => Audit::Lower,  // sweep parameter block (slot bound in the verifier)
        Op::TaSmaDyn => Audit::Lower,      // ta.sma with the length popped from the stack
        Op::TrackBind => Audit::Lower,     // no-op (tracked-history bookkeeping lives in the VM)
        Op::Cmp(_) => Audit::Lower,
        Op::Jump => Audit::Lower,
        Op::JumpIfFalse => Audit::Lower,
        Op::TaEma => Audit::Lower,
        Op::TaRsi => Audit::Lower,
        Op::TaSma => Audit::Lower,
        Op::TaCrossover => Audit::Lower,
        Op::TaCrossunder => Audit::Lower,
        Op::Pop => Audit::Lower,
        Op::Halt => Audit::Lower,

        // --- Everything else: explicit bail reasons, no silent skips ---
        Op::Add => Audit::Bail("arithmetic not in tier 1 yet"),
        Op::Sub => Audit::Bail("arithmetic not in tier 1 yet"),
        Op::Mul => Audit::Bail("arithmetic not in tier 1 yet"),
        Op::Div => Audit::Bail("arithmetic not in tier 1 yet"),
        Op::Mod => Audit::Bail("arithmetic not in tier 1 yet"),
        Op::BitAnd => Audit::Bail("bitwise ops not in tier 1"),
        Op::BitOr => Audit::Bail("bitwise ops not in tier 1"),
        Op::BitXor => Audit::Bail("bitwise ops not in tier 1"),
        Op::Shl => Audit::Bail("shifts not in tier 1"),
        Op::Shr => Audit::Bail("shifts not in tier 1"),
        Op::Neg => Audit::Bail("unary ops not in tier 1"),
        Op::Pos => Audit::Bail("unary ops not in tier 1"),
        Op::Not => Audit::Bail("logic ops not in tier 1"),
        Op::Invert => Audit::Bail("bitwise ops not in tier 1"),
        Op::AndBool => Audit::Bail("logic ops not in tier 1"),
        Op::OrBool => Audit::Bail("logic ops not in tier 1"),
        Op::LoadNamed(_) => Audit::Bail("name resolution is dynamic; not in tier 1"),
        Op::LoadFnName(_) => Audit::Bail("function name resolution not in tier 1"),
        Op::TestBound(_) => Audit::Bail("bound-parameter probes are not lowered"),
        Op::IsNa => Audit::Bail("is_na is not lowered in this slice"),
        Op::MakeNumber => Audit::Bail("number coercion not in tier 1"),
        Op::Match => Audit::Bail("match/switch not in tier 1"),
        Op::Dup => Audit::Bail("stack duplication not lowered"),
        Op::Trap => Audit::Bail("trap is a hard VM error path, not lowered"),
        Op::ArraySet => Audit::Bail("arrays are not in tier 1"),
        Op::ForInSnapshot(_) => Audit::Bail("for..in is not in tier 1"),
        Op::ForInLen => Audit::Bail("for..in is not in tier 1"),
        Op::ForInBind(_) => Audit::Bail("for..in is not in tier 1"),
        Op::FunctionValue(_) => Audit::Bail("function values are not in tier 1"),
        Op::TypeValue(_) => Audit::Bail("type values are not in tier 1"),
        Op::MakeObject(_) => Audit::Bail("UDT construction is not in tier 1"),
        Op::MakeEnum(_) => Audit::Bail("enum construction is not in tier 1"),
        Op::SetField(_) => Audit::Bail("field stores are not in tier 1"),
        Op::PersistDefine => Audit::Bail("var/varip persistence is not in tier 1"),
        Op::PersistCheck(_) => Audit::Bail("var/varip persistence is not in tier 1"),
        Op::PersistTake(_) => Audit::Bail("var/varip persistence is not in tier 1"),
        Op::BoolChainStart => Audit::Bail("bool-chain folding is not lowered"),
        Op::BoolAndJump => Audit::Bail("short-circuit logic is not lowered"),
        Op::BoolOrJump => Audit::Bail("short-circuit logic is not lowered"),
        Op::BoolFold(_) => Audit::Bail("short-circuit logic is not lowered"),
        Op::MarkedJumpIfFalse => Audit::Bail("series-conditional marks are not lowered"),
        Op::SeriesWrap => Audit::Bail("series wrapping is a VM-only concept"),
        Op::RecordExport(_, _) => Audit::Bail("exports are not in tier 1"),
        Op::Import(_) => Audit::Bail("imports are not in tier 1"),
        Op::MakeArray(_) => Audit::Bail("arrays are not in tier 1"),
        Op::ArrayLen(_) => Audit::Bail("arrays are not in tier 1"),
        Op::ArrayIdx => Audit::Bail("arrays are not in tier 1"),
        Op::DestructureCheck(_) => Audit::Bail("destructuring is not in tier 1"),
        Op::JumpIfTrue => Audit::Bail("control flow is not lowered in this slice"),
    }
}

// ---------------------------------------------------------------------------
// Eligibility (typed-lane pass, tier-1 slice)
// ---------------------------------------------------------------------------

/// Lane of a compiled value. `na` is the canonical quiet NaN on the F64 lane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lane {
    F64,
    I64,
    I8,
    /// Compile-time-only value: a string/builtin marker in the const pool.
    /// Never reaches generated code; consumed by CallDyn/GetAttr lowering.
    Marker,
}

/// Which `LoadGlobal` slots the slice can load, and as what lane.
#[derive(Clone, Copy)]
enum Seed {
    /// f64 column pointer in `RunState` (offset into it) + lane F64.
    F64Column(i32),
    /// `time` — i64 column in `RunState`.
    TimeColumn,
    /// `bar_index` — the loop counter itself, no memory load.
    BarIndex,
}

fn seed_for(module: &IrModule, slot: u16) -> Option<Seed> {
    let (name, _) = module.globals.iter().find(|(_, s)| *s == slot)?;
    Some(match name.as_str() {
        "open" => Seed::F64Column(OFF_OPEN),
        "high" => Seed::F64Column(OFF_HIGH),
        "low" => Seed::F64Column(OFF_LOW),
        "close" => Seed::F64Column(OFF_CLOSE),
        "volume" => Seed::F64Column(OFF_VOLUME),
        "hl2" => Seed::F64Column(OFF_HL2),
        "hlc3" => Seed::F64Column(OFF_HLC3),
        "ohlc4" => Seed::F64Column(OFF_OHLC4),
        "hlcc4" => Seed::F64Column(OFF_HLCC4),
        "time" => Seed::TimeColumn,
        "bar_index" => Seed::BarIndex,
        _ => return None,
    })
}

/// Kind of fused ta site, in emission order.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SiteKind {
    Ema,
    Rsi,
    Sma { pool_offset_f64: u64, len: u64 },
    Cross,
}

/// One compiled block: a half-open instruction range plus the operand-stack
/// shape on entry (lane + series bit per slot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockInfo {
    pub start: usize,
    pub end: usize,
    pub entry: Vec<(Lane, bool)>,
    /// Per-local-slot state at block entry; `None` = never stored on any
    /// path (reads see the NaN default). Mirrors the VM's per-bar NaN reset.
    pub locals: Vec<Option<(Lane, bool)>>,
}

/// A stack slot: (lane, series). Series marks values that must materialize
/// as `Float` (not `Int`/`Bool`) at `Halt`, matching the VM's series-slot
/// behavior for bool/int series.
type Slot = (Lane, bool);

/// Compute the block layout and verify the stack discipline everywhere:
/// identical (depth, lane, series) at every merge, branches only on I8/I64,
/// no backward jumps, no stack deeper than 64 slots, Halt in the last
/// reachable block. Returns the blocks; instruction `pc` belongs to block
/// `blocks.binary_search_by_key(&pc, |b| b.start)`.
/// Pending join states keyed by target pc: (operand stack slots, local slots).
type PendingJoins = std::collections::HashMap<usize, (Vec<Slot>, Vec<Option<(Lane, bool)>>)>;

/// Join two per-local-slot states at a control-flow merge. An unset slot
/// inherits the other side's value; both-set must agree on (lane, series).
fn merge_locals(
    mut a: Vec<Option<(Lane, bool)>>,
    b: &[Option<(Lane, bool)>],
    at_pc: usize,
) -> Result<Vec<Option<(Lane, bool)>>, String> {
    for (i, bslot) in b.iter().enumerate() {
        if i >= a.len() {
            a.push(*bslot);
            continue;
        }
        match (&mut a[i], bslot) {
            (None, s) => a[i] = *s,
            (Some(_), None) => {}
            (Some(x), Some(y)) => {
                if x.0 != y.0 {
                    return Err(format!(
                        "local slot {i} has conflicting lanes at join pc {at_pc}: {:?} vs {:?}",
                        x, y
                    ));
                }
                x.1 |= y.1;
            }
        }
    }
    Ok(a)
}

pub(crate) fn analyze_blocks(
    module: &IrModule,
) -> Result<(Vec<BlockInfo>, Vec<SiteKind>, u64), String> {
    const MAX_STACK: usize = 64;
    let n = module.code.len();
    if n == 0 {
        return Err("empty module body".into());
    }
    // TrackBind binds a name to a series-tracked slot; record the global
    // slots so loads of those globals come back marked as series.
    let tracked: std::collections::HashSet<u16> = module
        .code
        .iter()
        .filter_map(|ins| match ins.op {
            Op::TrackBind => {
                let b = ins.b;
                if b & 0x8000_0000 == 0 {
                    Some(b as u16)
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();

    // Leaders: block starts. Leaders come from jump targets, from the
    // instruction after a terminator, and from 0.
    let mut leader = vec![false; n];
    leader[0] = true;
    for (i, ins) in module.code.iter().enumerate() {
        match ins.op {
            Op::Jump | Op::JumpIfFalse => {
                let t = ins.a as usize;
                if t <= i {
                    return Err(format!(
                        "op #{i}: backward jump (to pc {t}) — loops are not supported"
                    ));
                }
                if t >= n {
                    return Err(format!("op #{i}: jump target {t} out of range ({n})"));
                }
                leader[t] = true;
            }
            Op::Halt => {}
            _ => {}
        }
        if matches!(ins.op, Op::Jump | Op::JumpIfFalse | Op::Halt) && i + 1 < n {
            leader[i + 1] = true;
        }
    }
    let starts: Vec<usize> = (0..n).filter(|&i| leader[i]).collect();
    let n_locals = module.n_slots as usize;
    let fresh_locals = vec![None; n_locals];
    let mut blocks: Vec<BlockInfo> = Vec::with_capacity(starts.len());
    for w in starts.windows(2) {
        blocks.push(BlockInfo {
            start: w[0],
            end: w[1],
            entry: Vec::new(),
            locals: fresh_locals.clone(),
        });
    }
    blocks.push(BlockInfo {
        start: *starts.last().unwrap(),
        end: n,
        entry: Vec::new(),
        locals: fresh_locals.clone(),
    });
    let mut pending: PendingJoins = std::collections::HashMap::new();
    pending.insert(0, (Vec::new(), vec![None; n_locals]));
    let mut site_plan: Vec<SiteKind> = Vec::new();
    let mut sma_pool_f64: u64 = 0u64;
    if !matches!(module.code.last().map(|i| &i.op), Some(Op::Halt)) {
        return Err("module does not end in Halt".to_string());
    }

    let merge_into = |pending: &mut PendingJoins,
                      target: usize,
                      stack: Vec<Slot>,
                      locals: Vec<Option<(Lane, bool)>>,
                      max_stack: usize|
     -> Result<(), String> {
        if stack.len() > max_stack {
            return Err(format!("stack exceeds {MAX_STACK} slots"));
        }
        match pending.get_mut(&target) {
            None => {
                pending.insert(target, (stack, locals));
            }
            Some((prev_stack, prev_locals)) => {
                if prev_stack.len() != stack.len()
                    || prev_stack
                        .iter()
                        .zip(stack.iter())
                        .any(|((l1, _), (l2, _))| l1 != l2)
                {
                    return Err(format!(
                        "stack mismatch at join pc {target}: {:?} vs {:?}",
                        prev_stack, stack
                    ));
                }
                for (slot, other) in prev_stack.iter_mut().zip(stack.iter()) {
                    slot.1 |= other.1;
                }
                let taken = std::mem::take(prev_locals);
                *prev_locals = merge_locals(taken, &locals, target)?;
            }
        }
        Ok(())
    };

    for bi_info in blocks.iter_mut() {
        let (start, end) = (bi_info.start, bi_info.end);
        let (mut stack, mut locals) = match pending.remove(&start) {
            Some(pair) => pair,
            None => {
                return Err(format!(
                    "block at pc {start} has no predecessor (unreachable after a terminator)"
                ))
            }
        };
        bi_info.entry = stack.clone();
        bi_info.locals = locals.clone();
        let mut i = start;
        let mut terminated = false;
        while i < end {
            let ins = &module.code[i];
            let pc = i;
            transfer(
                pc,
                ins,
                module,
                &mut stack,
                &mut locals,
                &mut site_plan,
                &mut sma_pool_f64,
                &tracked,
            )?;
            match ins.op {
                Op::Jump => {
                    merge_into(
                        &mut pending,
                        ins.a as usize,
                        stack.clone(),
                        locals.clone(),
                        MAX_STACK,
                    )?;
                    terminated = true;
                    break;
                }
                Op::JumpIfFalse => {
                    let fall = i + 1;
                    merge_into(
                        &mut pending,
                        ins.a as usize,
                        stack.clone(),
                        locals.clone(),
                        MAX_STACK,
                    )?;
                    let rest = std::mem::take(&mut stack);
                    let locals2 = std::mem::take(&mut locals);
                    merge_into(&mut pending, fall, rest, locals2, MAX_STACK)?;
                    terminated = true;
                    break;
                }
                Op::Halt => {
                    terminated = true;
                    break;
                }
                _ => {
                    if stack.len() > MAX_STACK {
                        return Err(format!("stack exceeds {MAX_STACK} slots at pc {pc}"));
                    }
                }
            }
            i += 1;
        }
        if !terminated {
            let next = end;
            merge_into(&mut pending, next, stack, locals, MAX_STACK)?;
        }
    }
    Ok((blocks, site_plan, sma_pool_f64))
}

/// Per-instruction stack transfer. Shared with the eligibility pass below;
/// keeps the two in lockstep.
#[allow(clippy::too_many_arguments)]
fn transfer(
    pc: usize,
    ins: &crate::ir::Instr,
    module: &IrModule,
    stack: &mut Vec<Slot>,
    locals: &mut [Option<(Lane, bool)>],
    site_plan: &mut Vec<SiteKind>,
    sma_pool_f64: &mut u64,
    tracked: &std::collections::HashSet<u16>,
) -> Result<(), String> {
    let pop = |stack: &mut Vec<Slot>, what: &str| -> Result<Slot, String> {
        stack
            .pop()
            .ok_or_else(|| format!("op #{pc}: stack underflow at {what}"))
    };
    let pop_f64_like = |stack: &mut Vec<Slot>, what: &str| -> Result<Slot, String> {
        let s = pop(stack, what)?;
        match s.0 {
            Lane::F64 | Lane::I64 => Ok(s),
            Lane::I8 => Err(format!("op #{pc}: {what} source is a bool lane")),
            Lane::Marker => Err(format!("op #{pc}: {what} source is a compile-time const")),
        }
    };
    let _ = tracked;
    match &ins.op {
        Op::Const(k) => {
            let c = module
                .consts
                .get(*k as usize)
                .ok_or_else(|| format!("op #{pc}: const index {k} out of range"))?;
            let lane = match c {
                crate::eval::Value::Float(_) | crate::eval::Value::Na => Lane::F64,
                crate::eval::Value::Int(_) => Lane::I64,
                crate::eval::Value::Bool(_) => Lane::I8,
                crate::eval::Value::Namespace(ns) if *ns == "strategy" => Lane::Marker,
                crate::eval::Value::Str(_) => Lane::Marker,
                other => {
                    return Err(format!(
                        "op #{pc}: const of kind {} is not lowerable",
                        value_kind(other)
                    ))
                }
            };
            stack.push((lane, false));
        }
        Op::LoadGlobal(slot) => {
            let slot16 = *slot;
            match seed_for(module, slot16) {
                Some(Seed::F64Column(_)) => stack.push((Lane::F64, true)),
                Some(Seed::TimeColumn) | Some(Seed::BarIndex) => stack.push((Lane::I64, true)),
                None => {
                    if module.globals.iter().all(|(_, s)| *s != slot16) {
                        return Err(format!("op #{pc}: global slot {slot} does not exist"));
                    }
                    let series = tracked.contains(&slot16);
                    stack.push((Lane::F64, series));
                }
            }
        }
        Op::Load(slot) => {
            let idx = *slot as usize;
            let (lane, series) = match locals.get(idx).cloned().flatten() {
                Some(ls) => ls,
                None => (Lane::F64, false), // VM: unset frame slot reads as na
            };
            stack.push((lane, series));
        }
        Op::Store(slot) => {
            let idx = *slot as usize;
            let v = pop(stack, "Store")?;
            if idx >= locals.len() {
                return Err(format!("op #{pc}: local slot {idx} out of range"));
            }
            locals[idx] = Some((v.0, v.1));
        }
        Op::StoreGlobal(slot) => {
            let s16 = *slot;
            if seed_for(module, s16).is_some() {
                return Err(format!(
                    "op #{pc}: storing to seed slot {slot} is not supported (shadowing seeds is out of scope)"
                ));
            }
            let top = pop(stack, "StoreGlobal")?;
            if top.0 != Lane::F64 {
                return Err(format!(
                    "op #{pc}: StoreGlobal of a non-float lane is not supported (Int/Bool globals fall back to the VM)"
                ));
            }
        }
        Op::Pop => {
            pop(stack, "Pop")?;
        }
        Op::TrackBind => {
            // Tracks series-ness for the variable being bound; the stack
            // effect is identity.
            if let Some(top) = stack.last_mut() {
                top.1 = true;
            }
        }
        Op::Cmp(_) => {
            let b = pop(stack, "Cmp rhs")?;
            let a = pop(stack, "Cmp lhs")?;
            if !matches!(
                (a.0, b.0),
                (Lane::F64, Lane::F64)
                    | (Lane::I64, Lane::I64)
                    | (Lane::I8, Lane::I8)
                    | (Lane::I64, Lane::F64)
                    | (Lane::F64, Lane::I64)
                    | (Lane::I8, Lane::I64)
                    | (Lane::I64, Lane::I8)
                    | (Lane::I8, Lane::F64)
                    | (Lane::F64, Lane::I8)
            ) {
                return Err(format!(
                    "op #{pc}: Cmp of incomparable lanes {:?} vs {:?}",
                    a.0, b.0
                ));
            }
            stack.push((Lane::I8, a.1 || b.1));
        }
        Op::LoadBuiltin(idx) => {
            let name = module
                .strings
                .get(*idx as usize)
                .map(|s| s.as_str())
                .unwrap_or("");
            if name != "strategy" && !super::legacy::is_supported_tag(name) {
                return Err(format!(
                    "op #{pc}: builtin `{name}` not supported by tier 1 \
                     (only `strategy` and scalar `legacy.*`)"
                ));
            }
            stack.push((Lane::Marker, false));
        }
        Op::GetAttr(idx) => {
            let attr = module
                .strings
                .get(*idx as usize)
                .map(|s| s.as_str())
                .unwrap_or("");
            match pop(stack, "GetAttr receiver")?.0 {
                Lane::Marker => {}
                other => {
                    return Err(format!(
                        "op #{pc}: GetAttr on a non-constant receiver (lane {other:?})"
                    ))
                }
            }
            match attr {
                "entry" | "close" | "exit" | "order" | "cancel" | "cancel_all" | "close_all"
                | "long" | "short" => {}
                _ => {
                    return Err(format!(
                        "op #{pc}: `strategy.{attr}` not supported by tier 1"
                    ))
                }
            }
            stack.push((Lane::Marker, false));
        }
        Op::CallDyn(site_idx, argc) => {
            // Callee was pushed first (deepest), args in written order on top.
            let argc = *argc as usize;
            // A legacy call is a series when any argument is (the VM's
            // `any_series` rule); strategy commands push `na` either way.
            let mut any_series = false;
            for _ in 0..argc {
                any_series |= pop(stack, "CallDyn argument")?.1;
            }
            let callee = pop(stack, "CallDyn callee")?;
            match callee.0 {
                Lane::Marker => {}
                other => {
                    return Err(format!(
                        "op #{pc}: CallDyn callee is not a builtin (lane {other:?})"
                    ))
                }
            }
            match module.call_sites.get(*site_idx as usize) {
                Some(site) if site.len() == argc => {}
                _ => {
                    return Err(format!(
                        "op #{pc}: call site {site_idx} binding does not match argc {argc}"
                    ))
                }
            }
            stack.push((Lane::F64, any_series));
        }
        Op::JumpIfFalse => {
            let cond = pop(stack, "JumpIfFalse condition")?;
            match cond.0 {
                Lane::I8 | Lane::I64 => {}
                other => {
                    return Err(format!(
                        "op #{pc}: branch on a {other:?} value is not supported (bool/int only)"
                    ))
                }
            }
        }
        Op::Jump => {}
        Op::TaEma | Op::TaRsi => {
            let is_ema = matches!(ins.op, Op::TaEma);
            let name = if is_ema { "TaEma" } else { "TaRsi" };
            let len = ins.a;
            if len == 0 {
                return Err(format!("op #{pc}: {name} with len 0"));
            }
            let src = pop_f64_like(stack, name)?;
            site_plan.push(if is_ema { SiteKind::Ema } else { SiteKind::Rsi });
            if site_plan.len() > MAX_SITES {
                return Err(format!(
                    "more than {MAX_SITES} fused ta.* sites — outside the slice"
                ));
            }
            stack.push((Lane::F64, src.1));
        }
        Op::TaSma => {
            let len = ins.a as u64;
            if len == 0 {
                return Err(format!("op #{pc}: TaSma with len 0"));
            }
            if len > MAX_SMA_LEN {
                return Err(format!(
                    "op #{pc}: TaSma len {len} exceeds the ring-buffer cap {MAX_SMA_LEN}"
                ));
            }
            let src = pop_f64_like(stack, "TaSma")?;
            let _ = src;
            let pool_offset_f64 = *sma_pool_f64;
            *sma_pool_f64 += len;
            if *sma_pool_f64 > MAX_SMA_POOL_F64 {
                return Err(format!(
                    "op #{pc}: total ta.sma window storage exceeds {MAX_SMA_POOL_F64} f64 slots"
                ));
            }
            site_plan.push(SiteKind::Sma {
                pool_offset_f64,
                len,
            });
            if site_plan.len() > MAX_SITES {
                return Err(format!(
                    "more than {MAX_SITES} fused ta.* sites — outside the slice"
                ));
            }
            stack.push((Lane::F64, src.1));
        }
        Op::LoadParam(_) => {
            stack.push((Lane::F64, false));
        }
        Op::TaSmaDyn => {
            let len = pop_f64_like(stack, "TaSmaDyn len")?;
            if !matches!(len.0, Lane::F64) {
                return Err(format!(
                    "op #{pc}: TaSmaDyn length operand must be an f64 lane, got {:?}",
                    len.0
                ));
            }
            let src = pop_f64_like(stack, "TaSmaDyn source")?;
            *sma_pool_f64 += MAX_SMA_LEN;
            if *sma_pool_f64 > MAX_SMA_POOL_F64 {
                return Err(format!(
                    "op #{pc}: total ta.sma window storage exceeds {MAX_SMA_POOL_F64} f64 slots"
                ));
            }
            let pool_offset_f64 = *sma_pool_f64 - MAX_SMA_LEN;
            site_plan.push(SiteKind::Sma {
                pool_offset_f64,
                len: MAX_SMA_LEN,
            });
            if site_plan.len() > MAX_SITES {
                return Err(format!(
                    "more than {MAX_SITES} fused ta.* sites — outside the slice"
                ));
            }
            stack.push((Lane::F64, src.1));
        }
        Op::TaCrossover | Op::TaCrossunder => {
            let name = if matches!(ins.op, Op::TaCrossover) {
                "TaCrossover"
            } else {
                "TaCrossunder"
            };
            let b = pop_f64_like(stack, name)?;
            let a = pop_f64_like(stack, name)?;
            site_plan.push(SiteKind::Cross);
            if site_plan.len() > MAX_SITES {
                return Err(format!(
                    "more than {MAX_SITES} fused ta.* sites — outside the slice"
                ));
            }
            stack.push((Lane::I8, a.1 || b.1));
        }
        Op::Halt => {
            if stack.is_empty() {
                return Err(format!("op #{pc}: Halt on an empty stack"));
            }
        }
        _ => {
            if let Audit::Bail(reason) = audit(&ins.op) {
                return Err(format!("op #{pc} {:?}: {reason}", ins.op));
            }
            return Err(format!("op #{pc} {:?}: audited but no lane rule", ins.op));
        }
    }
    Ok(())
}

/// Result of the eligibility pass: the site plan, total SMA pool size, and
/// the block-structured CFG with verified stack discipline.
#[derive(Debug)]
pub(crate) struct Eligibility {
    pub sites: Vec<SiteKind>,
    pub sma_pool_f64: u64,
    pub blocks: Vec<BlockInfo>,
}

/// Decide whether `module` compiles to the tier-1 slice. Pure; no codegen.
pub(crate) fn eligibility(module: &IrModule) -> Result<Eligibility, String> {
    if !module.functions.is_empty() {
        return Err("module defines functions (tier 1 compiles the script body only)".into());
    }
    if !module.imports.is_empty() {
        return Err("module uses `import` (imports are not in tier 1)".into());
    }
    if !module.types.is_empty() || !module.methods.is_empty() {
        return Err("module declares UDTs/methods (not in tier 1)".into());
    }
    let (blocks, sites, sma_pool_f64) = analyze_blocks(module)?;
    Ok(Eligibility {
        sites,
        sma_pool_f64,
        blocks,
    })
}

fn value_kind(v: &crate::eval::Value) -> &'static str {
    match v {
        crate::eval::Value::Int(_) => "int",
        crate::eval::Value::Float(_) => "float",
        crate::eval::Value::Bool(_) => "bool",
        crate::eval::Value::Str(_) => "string",
        crate::eval::Value::Na => "na",
        _ => "non-scalar",
    }
}

// ---------------------------------------------------------------------------
// Code generation
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SsaVal {
    lane: Lane,
    val: ClValue,
    /// Whether this value is a series (any bar-varying source makes it one).
    /// The VM stores series bools as 0.0/1.0 floats in its site slots, so a
    /// trailing `ta.crossover(...)` materializes as `Value::Float` for series
    /// operands but `Value::Bool` for all-scalar operands; the Halt path
    /// needs this bit to reproduce that exactly.
    series: bool,
    /// Compile-time constant payload when known (`Const`, `LoadBuiltin`,
    /// `GetAttr` chains). Required for `CallDyn` lowering; never a runtime value.
    constant: Option<crate::eval::Value>,
}

/// A compiled, ready-to-run tier-1 module. Owns the JIT code memory.
pub struct CompiledModule {
    _module: JITModule,
    func: unsafe extern "C" fn(*mut RunState) -> i32,
    sites: usize,
    sma_pool_f64: u64,
    n_globals: usize,
    strategy_sites: Vec<StrategySite>,
    legacy_sites: Vec<LegacySite>,
    /// True when the module reads any `strategy.<series>` attribute (e.g.
    /// `strategy.equity`); the compiled run then keeps the per-bar strategy
    /// series buffers populated. When false the buffers are dead stores and
    /// the per-bar pushes are skipped (identical output either way).
    strategy_series_live: bool,
    /// Number of leading `RunState::params` slots the module reads
    /// (`Op::LoadParam`). `0` means `run()` works as usual; non-zero
    /// modules require [`CompiledModule::run_with_params`].
    param_count: u32,
}

/// Bar columns in the exact layout the compiled code reads. Derived columns
/// use the identical formulas as the VM path (`eval_bars_module_vm`), so both
/// backends consume bit-identical inputs.
struct BarColumns {
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
    hl2: Vec<f64>,
    hlc3: Vec<f64>,
    ohlc4: Vec<f64>,
    hlcc4: Vec<f64>,
    time: Vec<i64>,
}

impl BarColumns {
    fn from_bars(bars: &[crate::eval::Bar]) -> Self {
        BarColumns {
            open: bars.iter().map(|b| b.open).collect(),
            high: bars.iter().map(|b| b.high).collect(),
            low: bars.iter().map(|b| b.low).collect(),
            close: bars.iter().map(|b| b.close).collect(),
            volume: bars.iter().map(|b| b.volume).collect(),
            hl2: bars.iter().map(|b| (b.high + b.low) / 2.0).collect(),
            hlc3: bars
                .iter()
                .map(|b| (b.high + b.low + b.close) / 3.0)
                .collect(),
            ohlc4: bars
                .iter()
                .map(|b| (b.open + b.high + b.low + b.close) / 4.0)
                .collect(),
            hlcc4: bars
                .iter()
                .map(|b| (b.high + b.low + b.close + b.close) / 4.0)
                .collect(),
            time: bars.iter().map(|b| b.time).collect(),
        }
    }
}

fn empty_output() -> EvalOutput {
    EvalOutput {
        values: Vec::new(),
        plots: Vec::new(),
        library: None,
        exports: Vec::new(),
        alerts: Vec::new(),
        alert_events: Vec::new(),
        logs: Vec::new(),
        lines: Vec::new(),
        labels: Vec::new(),
        tables: Vec::new(),
        boxes: Vec::new(),
        polylines: Vec::new(),
        linefills: Vec::new(),
        strategy: None,
    }
}

fn materialize_values(values: Vec<f64>, kinds: Vec<u8>) -> Vec<crate::eval::Value> {
    values
        .into_iter()
        .zip(kinds)
        .map(|(v, k)| {
            use crate::jit::value_kind::{BOOL_I8, I64, KIND_MASK, SERIES};
            match k & KIND_MASK {
                // I64 lane: bits were stored raw in the f64.
                I64 => crate::eval::Value::Int(v.to_bits() as i64),
                // I8 lane, scalar (non-series): zero-extended bit in the low bit.
                _ if k & KIND_MASK == BOOL_I8 && (k & SERIES) == 0 => {
                    crate::eval::Value::Bool(v.to_bits() != 0)
                }
                // everything else (incl. series bools, stored as real 0.0/1.0 f64)
                _ => {
                    if v.is_nan() {
                        crate::eval::Value::Na
                    } else {
                        crate::eval::Value::Float(v)
                    }
                }
            }
        })
        .collect()
}

impl CompiledModule {
    /// Compile `module`. Runs the eligibility pass first; ineligibility is a
    /// hard [`CompileError::Ineligible`], never a partial compile.
    pub fn compile(module: &IrModule) -> Result<Self, CompileError> {
        // Sweep-parameter slots referenced by this module (`Op::LoadParam`).
        let param_count = module.code.iter().fold(0u32, |acc, ins| match ins.op {
            Op::LoadParam(slot) => acc.max(slot + 1),
            _ => acc,
        });
        // Does the module read any `strategy.<series>` attribute? Those reads
        // lower to GetAttr with one of the series names; anything else
        // GetAttr-shaped is ineligible anyway. Scanning the raw code is
        // sufficient and conservative.
        const SERIES_ATTRS: &[&str] = &[
            "position_size",
            "position_avg_price",
            "equity",
            "netprofit",
            "openprofit",
            "closedtrades",
            "opentrades",
            "wintrades",
            "losstrades",
        ];
        let strategy_series_live = module.code.iter().any(|ins| {
            matches!(ins.op, Op::GetAttr(idx)
                if module.strings.get(idx as usize).is_some_and(|s| SERIES_ATTRS.contains(&s.as_str())))
        });
        let elig = eligibility(module).map_err(CompileError::Ineligible)?;
        let plan = elig.sites;
        let sma_pool_f64 = elig.sma_pool_f64;
        let blocks = elig.blocks;
        let sites = plan.len();

        let isa = native_isa().map_err(CompileError::Build)?;
        let frontend_config = isa.frontend_config();
        let ptr_ty = isa.pointer_type();
        let mut jit_builder = JITBuilder::with_isa(isa, default_libcall_names());
        jit_builder.symbol(
            "pyne_rt_begin_bar",
            crate::jit::strategy::pyne_rt_begin_bar as *const u8,
        );
        jit_builder.symbol(
            "pyne_rt_end_bar",
            crate::jit::strategy::pyne_rt_end_bar as *const u8,
        );
        jit_builder.symbol(
            "pyne_rt_strategy",
            crate::jit::strategy::pyne_rt_strategy as *const u8,
        );
        jit_builder.symbol(
            "pyne_rt_legacy",
            crate::jit::legacy::pyne_rt_legacy as *const u8,
        );
        let mut jit_module = JITModule::new(jit_builder);

        // Declarations for the four runtime shims this module may call
        // (begin_bar, end_bar, strategy, legacy).
        // Declared unconditionally so `declare_func_in_func` works even for
        // modules that never call them.
        let mut sig_begin = Signature::new(CallConv::SystemV);
        sig_begin.params.push(AbiParam::new(ptr_ty));
        sig_begin.params.push(AbiParam::new(types::I64));
        sig_begin.returns.push(AbiParam::new(types::I32));
        let fid_begin = jit_module
            .declare_function("pyne_rt_begin_bar", Linkage::Import, &sig_begin)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        let fid_end = jit_module
            .declare_function("pyne_rt_end_bar", Linkage::Import, &sig_begin)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        let mut sig_strategy = Signature::new(CallConv::SystemV);
        sig_strategy.params.push(AbiParam::new(ptr_ty));
        sig_strategy.params.push(AbiParam::new(types::I64));
        sig_strategy.params.push(AbiParam::new(types::I64));
        sig_strategy.returns.push(AbiParam::new(types::I32));
        let fid_strategy = jit_module
            .declare_function("pyne_rt_strategy", Linkage::Import, &sig_strategy)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        let mut sig_legacy = Signature::new(CallConv::SystemV);
        sig_legacy.params.push(AbiParam::new(ptr_ty));
        sig_legacy.params.push(AbiParam::new(types::I64));
        sig_legacy.params.push(AbiParam::new(types::I64));
        sig_legacy.returns.push(AbiParam::new(types::I32));
        let fid_legacy = jit_module
            .declare_function("pyne_rt_legacy", Linkage::Import, &sig_legacy)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        let fids = FuncIds {
            begin_bar: fid_begin,
            end_bar: fid_end,
            strategy: fid_strategy,
            legacy: fid_legacy,
        };

        let mut sig = Signature::new(CallConv::SystemV);
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I32));

        let mut ctx = jit_module.make_context();
        ctx.func.signature = sig;

        let mut strategy_sites: Vec<StrategySite> = Vec::new();
        let mut legacy_sites: Vec<LegacySite> = Vec::new();
        {
            let mut fb_ctx = FunctionBuilderContext::new();
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            emit_body(
                &mut fb,
                module,
                ptr_ty,
                &plan,
                &blocks,
                &mut jit_module,
                &fids,
                &mut strategy_sites,
                &mut legacy_sites,
            )?;
            fb.finalize(frontend_config);
        }

        let id = jit_module
            .declare_function("pyne_bars_run", Linkage::Export, &ctx.func.signature)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        jit_module
            .define_function(id, &mut ctx)
            .map_err(|e| CompileError::Build(e.to_string()))?;
        jit_module.clear_context(&mut ctx);
        jit_module
            .finalize_definitions()
            .map_err(|e| CompileError::Build(e.to_string()))?;
        let ptr = jit_module.get_finalized_function(id);
        // SAFETY: `ptr` addresses executable memory owned by `jit_module`,
        // which is moved into `CompiledModule` and outlives every call. The
        // signature matches `RunState`'s documented layout.
        let func = unsafe {
            std::mem::transmute::<*const u8, unsafe extern "C" fn(*mut RunState) -> i32>(ptr)
        };
        Ok(CompiledModule {
            _module: jit_module,
            func,
            sites,
            sma_pool_f64,
            n_globals: module.n_globals as usize,
            strategy_sites,
            legacy_sites,
            strategy_series_live,
            param_count,
        })
    }

    /// Number of `ta.ema` sites lowered (diagnostics/tests).
    pub fn site_count(&self) -> usize {
        self.sites
    }

    /// Number of sweep-parameter slots this module consumes
    /// (`Op::LoadParam` slots below this index). `0` for ordinary modules.
    pub fn param_count(&self) -> u32 {
        self.param_count
    }

    /// Run the bar loop over `bars`. Allocates the per-run scratch (series
    /// lanes, output sink) up front; nothing is allocated per bar.
    ///
    /// Fails if this module was lowered from a sweep-parameter script
    /// ([`Self::param_count`] > 0); use [`Self::run_with_params`].
    pub fn run(
        &self,
        bars: &[crate::eval::Bar],
        timeframe: &str,
        options: &crate::eval::EvalOptions,
    ) -> Result<EvalOutput, crate::eval::EvalError> {
        self.run_impl(bars, timeframe, options, None)
    }

    /// Like [`Self::run`], but binds the sweep parameter block for modules
    /// built from a [`crate::specialize::specialize_inputs_dynamic`] script.
    ///
    /// Contract: `params.len()` must equal [`Self::param_count`] (the number
    /// of leading [`crate::ir::Op::LoadParam`] slots in the module). A mismatch
    /// is an error *before* any bar is executed, as is calling [`Self::run`]
    /// on such a module. Each call gets a fresh `RunState`, so concurrent
    /// calls from multiple threads are independent — but `CompiledModule`
    /// itself is not `Sync`; call it from one thread per module instance or
    /// via the per-worker compilation in `sweep_ir_compiled_params_parallel`.
    /// Unspecified trailing slots (if any) are NaN; lengths from the stack are
    /// truncated toward zero and clamped to `[1, 4096]` at the `TaSmaDyn`
    /// site, so no input can corrupt memory.
    pub fn run_with_params(
        &self,
        bars: &[crate::eval::Bar],
        timeframe: &str,
        options: &crate::eval::EvalOptions,
        params: &[f64],
    ) -> Result<EvalOutput, crate::eval::EvalError> {
        if params.len() != self.param_count as usize {
            return Err(crate::eval::EvalError {
                message: format!(
                    "compiled sweep module expects {} sweep parameter(s), got {}",
                    self.param_count,
                    params.len()
                ),
                span: None,
            });
        }
        self.run_impl(bars, timeframe, options, Some(params))
    }

    fn run_impl(
        &self,
        bars: &[crate::eval::Bar],
        timeframe: &str,
        options: &crate::eval::EvalOptions,
        params: Option<&[f64]>,
    ) -> Result<EvalOutput, crate::eval::EvalError> {
        if self.param_count > 0 && params.is_none() {
            return Err(crate::eval::EvalError {
                message: format!(
                    "compiled module carries {} sweep parameter(s); use run_with_params",
                    self.param_count
                ),
                span: None,
            });
        }
        if bars.is_empty() {
            // VM path: zero bars -> no declaration, empty output; match it.
            return Ok(empty_output());
        }
        let timeframe = crate::eval::normalize_timeframe(timeframe);
        let n = bars.len();

        // Build the interpreter environment exactly as the VM path does
        // (same session, seed, bar meta) so the strategy shims observe the
        // same state the VM would.
        let session = std::rc::Rc::new(std::cell::RefCell::new(
            crate::eval::BarSession::with_seed(options.random_seed),
        ));
        let import_state = std::rc::Rc::new(std::cell::RefCell::new(
            crate::library::ImportState::new(options.library_paths.clone()),
        ));
        let mut env = crate::eval::Env::new();
        env.set_random_seed(options.random_seed);
        env.set_input_overrides(std::rc::Rc::new(options.input_overrides.clone()));
        env.set_session(std::rc::Rc::clone(&session));
        env.set_import_state(import_state);
        env.set_bar_meta(crate::eval::BarMeta::new(0, bars.len(), &timeframe, None));
        // Legacy handlers read the bar context as `Series` (e.g. `close[1]` in
        // true range). Define the same seed series the VM defines; the
        // per-bar `pyne_rt_begin_bar` hook appends to them when a legacy site
        // is present.
        if !self.legacy_sites.is_empty() {
            type SeedBuf = std::rc::Rc<std::cell::RefCell<Vec<crate::eval::Slot>>>;
            let seeds: [(&str, SeedBuf); 11] = [
                (
                    "open",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "high",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "low",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "close",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "volume",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "hl2",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "hlc3",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "ohlc4",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "hlcc4",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "time",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
                (
                    "bar_index",
                    std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(n))),
                ),
            ];
            for (name, buf) in seeds {
                env.define(
                    name,
                    crate::eval::Value::Series(crate::eval::Series::from_buf(buf)),
                );
            }
        }
        {
            let mut sess = session.borrow_mut();
            sess.strategy.presize(bars.len());
            // Dead-series elimination for the per-bar strategy buffers.
            sess.strategy.series_live = self.strategy_series_live;
        }

        // Hoist the strategy declaration out of the bar loop: identical to
        // the VM's per-bar declaration work (which is idempotent there),
        // applied once up front. The VM with zero bars never applies it —
        // we only reach here with bars.len() >= 1, matching that behavior.
        if let Some(decl) = self
            .strategy_sites
            .iter()
            .find(|s| matches!(s, StrategySite::Decl { .. }))
        {
            if let Err(e) = super::strategy::apply_decl(&mut env, decl, bars.len()) {
                return Err(crate::eval::EvalError {
                    message: format!("bar 0: {}", e.message),
                    span: e.span,
                });
            }
        }

        let cols = BarColumns::from_bars(bars);
        let mut lanes: Vec<Vec<f64>> = (0..self.sites).map(|_| vec![CANON_NAN; n]).collect();
        let mut lane_ptrs = [std::ptr::null_mut::<f64>(); MAX_SITES];
        for (i, lane) in lanes.iter_mut().enumerate() {
            lane_ptrs[i] = lane.as_mut_ptr();
        }
        // SMA ring storage: NaN-initialized so a partially filled window
        // behaves exactly like the VM's `VecDeque` padding with na.
        let mut sma_pool = vec![CANON_NAN; self.sma_pool_f64.max(1) as usize];
        let mut values = vec![0.0f64; n];
        let mut kinds = vec![0u8; n];
        let mut slot_bits = vec![0.0f64; self.n_globals];
        let mut slot_kinds = vec![0u8; self.n_globals];
        let session_ptr = env
            .session_ptr()
            .expect("compiled run requires the environment to carry a session");
        let mut param_block = [f64::NAN; crate::ir::MAX_PARAMS as usize];
        if let Some(p) = params {
            param_block[..p.len()].copy_from_slice(p);
        }
        let session_gen = env.session_generation();
        let mut state = RunState {
            env: &mut env as *mut crate::eval::Env,
            strategy_sites: self.strategy_sites.as_slice() as *const [StrategySite],
            session: session_ptr,
            params: param_block,
            session_gen,
            open: cols.open.as_ptr(),
            high: cols.high.as_ptr(),
            low: cols.low.as_ptr(),
            close: cols.close.as_ptr(),
            volume: cols.volume.as_ptr(),
            hl2: cols.hl2.as_ptr(),
            hlc3: cols.hlc3.as_ptr(),
            ohlc4: cols.ohlc4.as_ptr(),
            hlcc4: cols.hlcc4.as_ptr(),
            time: cols.time.as_ptr(),
            n: n as i64,
            fuel: n as i64,
            values: values.as_mut_ptr(),
            error: 0,
            lanes: lane_ptrs,
            sma_pool: sma_pool.as_mut_ptr(),
            kinds: kinds.as_mut_ptr(),
            slot_bits: slot_bits.as_mut_ptr(),
            slot_kinds: slot_kinds.as_mut_ptr(),
            sites: [EmaSiteState {
                seed_sum: 0.0,
                prev: CANON_NAN,
                seed_count: 0,
                seeded: 0,
            }; MAX_SITES],
            rsi_sites: [RsiSiteState {
                prev: CANON_NAN,
                avg_gain: CANON_NAN,
                avg_loss: CANON_NAN,
                gain_sum: 0.0,
                loss_sum: 0.0,
                count: 0,
                has_prev: 0,
                seeded: 0,
            }; MAX_SITES],
            sma_sites: [SmaSiteState {
                sum: 0.0,
                head: 0,
                nan_count: 0,
                count: 0,
            }; MAX_SITES],
            cross_sites: [CrossSiteState {
                prev_a: CANON_NAN,
                prev_b: CANON_NAN,
                has_prev: 0,
            }; MAX_SITES],
            legacy_sites: self.legacy_sites.as_slice() as *const [LegacySite],
            legacy_args: [0.0; MAX_LEGACY_ARGS],
            legacy_out: CANON_NAN,
            legacy_live: if self.legacy_sites.is_empty() { 0 } else { 1 },
        };
        // SAFETY: `self.func` was built for exactly this signature; `state`
        // is a valid, aligned `RunState` whose pointers reference slices that
        // outlive the call; the generated code touches at most `n` elements
        // per column and at most `self.sites` lanes; `env` outlives the call.
        let code = unsafe { (self.func)(&mut state) };
        let values = materialize_values(values, kinds);
        match crate::jit::JitExit::from_code(code as i64) {
            Some(crate::jit::JitExit::Ok) => Ok(crate::eval::finish_session(session, values)),
            Some(crate::jit::JitExit::StrategyShim) => Err({
                super::strategy::take_shim_error().unwrap_or(crate::eval::EvalError {
                    message: "bar ?".to_string(),
                    span: None,
                })
            }),
            Some(crate::jit::JitExit::FuelExhausted) => Err(crate::eval::EvalError {
                message: "compiled backend: fuel exhausted (this indicates a miscompile; the VM is unaffected)"
                    .to_string(),
                span: None,
            }),
            Some(crate::jit::JitExit::UnboundSlot) => Err(crate::eval::EvalError {
                message: "compiled backend: read of unbound script-global slot (the VM raises the same class of error)"
                    .to_string(),
                span: None,
            }),
            None => Err(crate::eval::EvalError {
                message: format!("compiled backend: unexpected exit code {code}"),
                span: None,
            }),
        }
    }
}

fn lift_f64(fb: &mut FunctionBuilder, v: SsaVal) -> ClValue {
    match v.lane {
        Lane::F64 => v.val,
        Lane::I64 => fb.ins().fcvt_from_sint(types::F64, v.val),
        Lane::I8 => {
            let wide = fb.ins().uextend(types::I64, v.val);
            fb.ins().fcvt_from_sint(types::F64, wide)
        }
        Lane::Marker => unreachable!("marker lane reached arithmetic; eligibility prevents this"),
    }
}

/// Normalize two operands for comparison into a common domain.
/// Returns the pair and whether the comparison happens in f64.
fn cmp_operands(
    fb: &mut FunctionBuilder,
    a: &SsaVal,
    b: &SsaVal,
) -> Result<(ClValue, ClValue, bool), CompileError> {
    use Lane::{Marker, F64, I64, I8};
    let zext = |fb: &mut FunctionBuilder, v: ClValue| fb.ins().uextend(types::I64, v);
    let to_f64 = |fb: &mut FunctionBuilder, v: ClValue| fb.ins().fcvt_from_sint(types::F64, v);
    Ok(match (a.lane, b.lane) {
        (F64, F64) => (a.val, b.val, true),
        (Marker, _) | (_, Marker) => {
            return Err(CompileError::Ineligible(
                "comparison on a compile-time const marker".to_string(),
            ))
        }
        (I64, I64) => (a.val, b.val, false),
        (I8, I8) => {
            let (av, bv) = (zext(fb, a.val), zext(fb, b.val));
            (av, bv, false)
        }
        (I64, I8) => (a.val, zext(fb, b.val), false),
        (I8, I64) => (zext(fb, a.val), b.val, false),
        (I64, F64) => (to_f64(fb, a.val), b.val, true),
        (F64, I64) => (a.val, to_f64(fb, b.val), true),
        (I8, F64) => {
            let av = zext(fb, a.val);
            (to_f64(fb, av), b.val, true)
        }
        (F64, I8) => {
            let bv = zext(fb, b.val);
            (a.val, to_f64(fb, bv), true)
        }
    })
}

/// Emit the comparison. `which`: 0=Eq 1=NotEq 2=Lt 3=LtE 4=Gt 5=GtE.
/// Float compares use *ordered* predicates so any NaN operand makes every
/// comparison false, matching the VM (`cmp_ord` returns `None` on NaN).
fn emit_cmp(
    fb: &mut FunctionBuilder,
    x: ClValue,
    y: ClValue,
    is_float: bool,
    which: &u8,
) -> ClValue {
    match which {
        0 => {
            if is_float {
                fb.ins().fcmp(FloatCC::Equal, x, y)
            } else {
                fb.ins().icmp(IntCC::Equal, x, y)
            }
        }
        1 => {
            if is_float {
                fb.ins().fcmp(FloatCC::OrderedNotEqual, x, y)
            } else {
                fb.ins().icmp(IntCC::NotEqual, x, y)
            }
        }
        2 => {
            if is_float {
                fb.ins().fcmp(FloatCC::LessThan, x, y)
            } else {
                fb.ins().icmp(IntCC::SignedLessThan, x, y)
            }
        }
        3 => {
            if is_float {
                fb.ins().fcmp(FloatCC::LessThanOrEqual, x, y)
            } else {
                fb.ins().icmp(IntCC::SignedLessThanOrEqual, x, y)
            }
        }
        4 => {
            if is_float {
                fb.ins().fcmp(FloatCC::GreaterThan, x, y)
            } else {
                fb.ins().icmp(IntCC::SignedGreaterThan, x, y)
            }
        }
        _ => {
            if is_float {
                fb.ins().fcmp(FloatCC::GreaterThanOrEqual, x, y)
            } else {
                fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, x, y)
            }
        }
    }
}

pub(crate) struct FuncIds {
    pub begin_bar: cranelift_module::FuncId,
    pub end_bar: cranelift_module::FuncId,
    pub strategy: cranelift_module::FuncId,
    pub legacy: cranelift_module::FuncId,
}

#[allow(clippy::too_many_arguments)]
fn emit_body(
    fb: &mut FunctionBuilder,
    module: &IrModule,
    ptr_ty: cranelift_codegen::ir::Type,
    plan: &[SiteKind],
    blocks: &[BlockInfo],
    jit_module: &mut cranelift_jit::JITModule,
    fids: &FuncIds,
    strategy_sites: &mut Vec<StrategySite>,
    legacy_sites: &mut Vec<LegacySite>,
) -> Result<(), CompileError> {
    let flags = MemFlagsData::trusted();

    let entry = fb.create_block();
    let loop_head = fb.create_block();
    let body = fb.create_block();
    let bar_begin = fb.create_block();
    let bar_end = fb.create_block();
    let bar_tail = fb.create_block();
    let fuel_fail = fb.create_block();
    let strategy_fail = fb.create_block();
    let exit_ok = fb.create_block();

    // One CLIF block per analysis block; pc → block index map for jump targets.
    let block_ids: Vec<cranelift_codegen::ir::Block> =
        blocks.iter().map(|_| fb.create_block()).collect();
    let mut block_of: std::collections::HashMap<usize, usize> =
        std::collections::HashMap::with_capacity(blocks.len());
    for (i, b) in blocks.iter().enumerate() {
        block_of.insert(b.start, i);
    }

    fb.append_block_params_for_function_params(entry);
    fb.switch_to_block(entry);
    let ctx = fb.block_params(entry)[0];

    let var_i = fb.declare_var(types::I64);
    let var_fuel = fb.declare_var(types::I64);
    let var_out: Vec<Variable> = plan
        .iter()
        .map(|k| match k {
            SiteKind::Cross => fb.declare_var(types::I8),
            _ => fb.declare_var(types::F64),
        })
        .collect();

    let n = fb.ins().load(types::I64, flags, ctx, OFF_N);
    let fuel0 = fb.ins().load(types::I64, flags, ctx, OFF_FUEL);
    let zero = fb.ins().iconst(types::I64, 0);
    fb.def_var(var_i, zero);
    fb.def_var(var_fuel, fuel0);
    fb.ins().jump(loop_head, &[]);

    fb.switch_to_block(loop_head);
    let i_head = fb.use_var(var_i);
    let done = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, i_head, n);
    fb.ins().brif(done, exit_ok, &[], body, &[]);

    fb.switch_to_block(body);
    let fuel = fb.use_var(var_fuel);
    let fuel2 = fb.ins().iadd_imm_s(fuel, -1i64);
    fb.def_var(var_fuel, fuel2);
    fb.ins().store(flags, fuel2, ctx, OFF_FUEL);
    let fuel_ok = fb
        .ins()
        .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, fuel2, 0i64);
    fb.ins().brif(fuel_ok, bar_begin, &[], fuel_fail, &[]);

    // bar_begin: fill resting orders at this bar's open, push equity, then
    // set the bar position on the environment (mirrors the VM's prelude).
    fb.switch_to_block(bar_begin);
    let i_begin = fb.use_var(var_i);
    let fref_begin = jit_module.declare_func_in_func(fids.begin_bar, fb.func);
    let begin_ret = fb.ins().call(fref_begin, &[ctx, i_begin]);
    let begin_code = fb.inst_results(begin_ret)[0];
    let begin_ok = fb.ins().icmp_imm_s(IntCC::Equal, begin_code, 0i64);
    fb.ins()
        .brif(begin_ok, block_ids[0], &[], strategy_fail, &[]);

    // Slot variables for cross-block SSA. Indexed by operand-stack depth.
    let mut slots = SlotAlloc::default();
    // Frame-local variables (SSA across blocks); re-initialized to NaN every bar.
    let mut local_vars = SlotAlloc::default();

    // Slots written by TrackBind are series-tracked; loads of those globals
    // come back flagged as series.
    let tracked: std::collections::HashSet<u16> = module
        .code
        .iter()
        .filter_map(|ins| match ins.op {
            Op::TrackBind => {
                let b = ins.b;
                if b & 0x8000_0000 == 0 {
                    Some(b as u16)
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();

    let mut site_idx = 0usize;

    for (bi, binfo) in blocks.iter().enumerate() {
        fb.switch_to_block(block_ids[bi]);
        if bi == 0 {
            // Re-initialize locals to NaN at the top of every bar (the VM
            // re-creates the script frame per bar).
            for l in 0..module.n_slots as usize {
                for lane in [Lane::F64, Lane::I64, Lane::I8] {
                    let var = local_vars.ensure(fb, l, lane);
                    let v = match lane {
                        Lane::F64 => fb.ins().f64const(CANON_NAN),
                        Lane::I64 => fb.ins().iconst(types::I64, 0),
                        Lane::I8 => fb.ins().iconst(types::I8, 0),
                        Lane::Marker => fb.ins().iconst(types::I8, 0),
                    };
                    fb.def_var(var, v);
                }
            }
        }
        let mut locals = binfo.locals.clone();
        let mut stack: Vec<SsaVal> = Vec::with_capacity(binfo.entry.len() + 4);
        // Restore the slot state this block starts with.
        for (slot_idx, &(lane, series)) in binfo.entry.iter().enumerate() {
            let var = slots.ensure(fb, slot_idx, lane);
            let v = fb.use_var(var);
            stack.push(SsaVal {
                lane,
                val: v,
                series,
                constant: None,
            });
        }
        let mut terminated = false;

        for pc in binfo.start..binfo.end {
            let ins = &module.code[pc];
            match &ins.op {
                Op::Const(k) => {
                    let k = *k as usize;
                    match module.consts.get(k) {
                        Some(crate::eval::Value::Float(f)) => {
                            let v = fb.ins().f64const(*f);
                            push_slot(
                                fb,
                                &mut slots,
                                &mut stack,
                                Lane::F64,
                                false,
                                v,
                                Some(crate::eval::Value::Float(*f)),
                            );
                        }
                        Some(crate::eval::Value::Na) => {
                            let v = fb.ins().f64const(CANON_NAN);
                            push_slot(
                                fb,
                                &mut slots,
                                &mut stack,
                                Lane::F64,
                                false,
                                v,
                                Some(crate::eval::Value::Na),
                            );
                        }
                        Some(crate::eval::Value::Int(i)) => {
                            let v = fb.ins().iconst(types::I64, *i);
                            push_slot(
                                fb,
                                &mut slots,
                                &mut stack,
                                Lane::I64,
                                false,
                                v,
                                Some(crate::eval::Value::Int(*i)),
                            );
                        }
                        Some(crate::eval::Value::Bool(b)) => {
                            let v = fb.ins().iconst(types::I8, *b as i64);
                            push_slot(
                                fb,
                                &mut slots,
                                &mut stack,
                                Lane::I8,
                                false,
                                v,
                                Some(crate::eval::Value::Bool(*b)),
                            );
                        }
                        Some(
                            cst @ (crate::eval::Value::Str(_) | crate::eval::Value::Namespace(_)),
                        ) => {
                            let normalized = match cst {
                                crate::eval::Value::Namespace(ns) => {
                                    crate::eval::Value::Str(std::rc::Rc::from(*ns))
                                }
                                other => other.clone(),
                            };
                            let v = fb.ins().iconst(types::I8, 0);
                            push_slot(
                                fb,
                                &mut slots,
                                &mut stack,
                                Lane::Marker,
                                false,
                                v,
                                Some(normalized),
                            );
                        }
                        other => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: unexpected const {other:?}"
                            )))
                        }
                    }
                }
                Op::LoadGlobal(slot) => {
                    let slot16 = *slot;
                    match seed_for(module, slot16) {
                        Some(Seed::F64Column(off)) => {
                            let i0 = fb.use_var(var_i);
                            let col = fb.ins().load(ptr_ty, flags, ctx, off);
                            let b = fb.ins().imul_imm_s(i0, 8);
                            let addr = fb.ins().iadd(col, b);
                            let v = fb.ins().load(types::F64, flags, addr, 0);
                            push_slot(fb, &mut slots, &mut stack, Lane::F64, true, v, None);
                        }
                        Some(Seed::TimeColumn) => {
                            let i0 = fb.use_var(var_i);
                            let col = fb.ins().load(ptr_ty, flags, ctx, OFF_TIME);
                            let b = fb.ins().imul_imm_s(i0, 8);
                            let addr = fb.ins().iadd(col, b);
                            let v = fb.ins().load(types::I64, flags, addr, 0);
                            push_slot(fb, &mut slots, &mut stack, Lane::I64, true, v, None);
                        }
                        Some(Seed::BarIndex) => {
                            let i0 = fb.use_var(var_i);
                            push_slot(fb, &mut slots, &mut stack, Lane::I64, true, i0, None);
                        }
                        None => {
                            // Script global: per-run slot table; unbound read
                            // is a NaN + sticky error flag (VM raises instead).
                            let kinds_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_SLOT_KINDS);
                            let k = fb
                                .ins()
                                .load(types::I8, flags, kinds_ptr, i32::from(slot16));
                            let unbound = fb.ins().icmp_imm_s(IntCC::Equal, k, 0i64);
                            let slots_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_SLOT_BITS);
                            let raw =
                                fb.ins()
                                    .load(types::F64, flags, slots_ptr, i32::from(slot16) * 8);
                            let nan_v = fb.ins().f64const(CANON_NAN);
                            let v = fb.ins().select(unbound, nan_v, raw);
                            // Sticky error: error := unbound ? 3 : error
                            let prev_err = fb.ins().load(types::I64, flags, ctx, OFF_ERROR);
                            let unbound_code = fb
                                .ins()
                                .iconst(types::I64, crate::jit::JitExit::UnboundSlot.code());
                            let new_err = fb.ins().select(unbound, unbound_code, prev_err);
                            fb.ins().store(flags, new_err, ctx, OFF_ERROR);
                            let series = tracked.contains(&slot16);
                            push_slot(fb, &mut slots, &mut stack, Lane::F64, series, v, None);
                        }
                    }
                }
                Op::StoreGlobal(slot) => {
                    let slot16 = *slot;
                    if seed_for(module, slot16).is_some() {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: storing to seed slot {slot} is not supported (shadowing seeds is out of scope)"
                        )));
                    }
                    let top = pop_slot(&mut stack);
                    if top.lane != Lane::F64 {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: StoreGlobal of a non-float lane is not supported"
                        )));
                    }
                    let slots_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_SLOT_BITS);
                    fb.ins()
                        .store(flags, top.val, slots_ptr, i32::from(slot16) * 8);
                    let kinds_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_SLOT_KINDS);
                    let one = fb.ins().iconst(types::I8, 1);
                    fb.ins().store(flags, one, kinds_ptr, i32::from(slot16));
                }
                Op::Load(slot) => {
                    let idx = *slot as usize;
                    if idx >= locals.len() {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: local slot {idx} out of range"
                        )));
                    }
                    let (lane, series) = locals[idx].unwrap_or((Lane::F64, false));
                    let var = local_vars.ensure(fb, idx, lane);
                    let v = fb.use_var(var);
                    push_slot(fb, &mut slots, &mut stack, lane, series, v, None);
                }
                Op::Store(slot) => {
                    let idx = *slot as usize;
                    if idx >= locals.len() {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: local slot {idx} out of range"
                        )));
                    }
                    let top = pop_slot(&mut stack);
                    let var = local_vars.ensure(fb, idx, top.lane);
                    fb.def_var(var, top.val);
                    locals[idx] = Some((top.lane, top.series));
                }
                Op::Pop => {
                    let _ = pop_slot(&mut stack);
                }
                Op::TrackBind => {
                    // No runtime effect; binding is recorded in `tracked`.
                    if let Some(top) = stack.last_mut() {
                        top.series = true;
                    }
                }
                Op::Cmp(which) => {
                    let b = pop_slot(&mut stack);
                    let a = pop_slot(&mut stack);
                    let series = a.series || b.series;
                    let (x, y, is_float) = cmp_operands(fb, &a, &b)?;
                    let out = emit_cmp(fb, x, y, is_float, which);
                    push_slot(fb, &mut slots, &mut stack, Lane::I8, series, out, None);
                }
                Op::TaEma | Op::TaRsi => {
                    let name = if matches!(ins.op, Op::TaEma) {
                        "TaEma"
                    } else {
                        "TaRsi"
                    };
                    let len = ins.a as i64;
                    let src = pop_slot(&mut stack);
                    let src_series = src.series;
                    let x = lift_f64(fb, src);
                    let site = site_idx;
                    site_idx += 1;
                    let out = match &ins.op {
                        Op::TaEma => {
                            let site_ptr = fb
                                .ins()
                                .iadd_imm_s(ctx, (OFF_SITES as i64) + site as i64 * SITE_BYTES);
                            emit_ema_step(fb, flags, site_ptr, x, len, var_out[site])
                        }
                        Op::TaRsi => {
                            let site_ptr = fb.ins().iadd_imm_s(
                                ctx,
                                (OFF_RSI_SITES as i64) + site as i64 * RSI_SITE_BYTES,
                            );
                            emit_rsi_step(fb, flags, site_ptr, x, len, var_out[site])
                        }
                        _ => unreachable!(),
                    };
                    let lane_ptr = fb
                        .ins()
                        .load(ptr_ty, flags, ctx, OFF_LANES + site as i32 * 8);
                    let i0 = fb.use_var(var_i);
                    let b = fb.ins().imul_imm_s(i0, 8);
                    let laddr = fb.ins().iadd(lane_ptr, b);
                    fb.ins().store(flags, out, laddr, 0);
                    let _ = name;
                    push_slot(fb, &mut slots, &mut stack, Lane::F64, src_series, out, None);
                }
                Op::TaSma => {
                    let src = pop_slot(&mut stack);
                    let src_series = src.series;
                    let x = lift_f64(fb, src);
                    let site = site_idx;
                    site_idx += 1;
                    let (pool_off, len_u64) = match &plan[site] {
                        SiteKind::Sma {
                            pool_offset_f64,
                            len,
                        } => (*pool_offset_f64 as i64 * 8, *len as i64),
                        _ => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: site plan kind mismatch (TaSma expected)"
                            )))
                        }
                    };
                    let site_ptr = fb
                        .ins()
                        .iadd_imm_s(ctx, (OFF_SMA_SITES as i64) + site as i64 * SMA_SITE_BYTES);
                    let pool_base = fb.ins().load(ptr_ty, flags, ctx, OFF_SMA_POOL);
                    let site_pool = fb.ins().iadd_imm_s(pool_base, pool_off);
                    let len_i = fb.ins().iconst(types::I64, len_u64);
                    let len_f = fb.ins().f64const(len_u64 as f64);
                    let out = emit_sma_step(
                        fb,
                        flags,
                        site_ptr,
                        site_pool,
                        x,
                        len_i,
                        len_f,
                        var_out[site],
                    );
                    let lane_ptr = fb
                        .ins()
                        .load(ptr_ty, flags, ctx, OFF_LANES + site as i32 * 8);
                    let i0 = fb.use_var(var_i);
                    let b = fb.ins().imul_imm_s(i0, 8);
                    let laddr = fb.ins().iadd(lane_ptr, b);
                    fb.ins().store(flags, out, laddr, 0);
                    push_slot(fb, &mut slots, &mut stack, Lane::F64, src_series, out, None);
                }
                Op::LoadParam(slot) => {
                    let v = fb
                        .ins()
                        .load(types::F64, flags, ctx, OFF_PARAMS + (*slot as i32) * 8);
                    push_slot(fb, &mut slots, &mut stack, Lane::F64, false, v, None);
                }
                Op::TaSmaDyn => {
                    let len_v = pop_slot(&mut stack);
                    let src = pop_slot(&mut stack);
                    let src_series = src.series;
                    let x = lift_f64(fb, src);
                    let lenf = lift_f64(fb, len_v);
                    // Truncating cast, NaN -> 0, negatives -> 0; then clamp
                    // into the pool's window range. Garbage in -> clamped,
                    // never UB.
                    let len0 = fb.ins().fcvt_to_uint_sat(types::I64, lenf);
                    let one = fb.ins().iconst(types::I64, 1);
                    let maxv = fb.ins().iconst(types::I64, MAX_SMA_LEN as i64);
                    let too_small = fb.ins().icmp(IntCC::UnsignedLessThan, len0, one);
                    let capped = fb.ins().select(too_small, one, len0);
                    let too_big = fb.ins().icmp(IntCC::UnsignedGreaterThan, capped, maxv);
                    let len_i = fb.ins().select(too_big, maxv, capped);
                    let len_f = fb.ins().fcvt_from_sint(types::F64, len_i);
                    let site = site_idx;
                    site_idx += 1;
                    let site_ptr = fb
                        .ins()
                        .iadd_imm_s(ctx, (OFF_SMA_SITES as i64) + site as i64 * SMA_SITE_BYTES);
                    let pool_base = fb.ins().load(ptr_ty, flags, ctx, OFF_SMA_POOL);
                    let pool_off = match &plan[site] {
                        SiteKind::Sma {
                            pool_offset_f64, ..
                        } => *pool_offset_f64 as i64 * 8,
                        _ => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: site plan kind mismatch (TaSmaDyn expected)"
                            )))
                        }
                    };
                    let site_pool = fb.ins().iadd_imm_s(pool_base, pool_off);
                    let out = emit_sma_step(
                        fb,
                        flags,
                        site_ptr,
                        site_pool,
                        x,
                        len_i,
                        len_f,
                        var_out[site],
                    );
                    let lane_ptr = fb
                        .ins()
                        .load(ptr_ty, flags, ctx, OFF_LANES + site as i32 * 8);
                    let i0 = fb.use_var(var_i);
                    let b = fb.ins().imul_imm_s(i0, 8);
                    let laddr = fb.ins().iadd(lane_ptr, b);
                    fb.ins().store(flags, out, laddr, 0);
                    push_slot(fb, &mut slots, &mut stack, Lane::F64, src_series, out, None);
                }
                Op::TaCrossover | Op::TaCrossunder => {
                    let over = matches!(ins.op, Op::TaCrossover);
                    let b = pop_slot(&mut stack);
                    let a = pop_slot(&mut stack);
                    let a_series = a.series;
                    let b_series = b.series;
                    let a = lift_f64(fb, a);
                    let b = lift_f64(fb, b);
                    let site = site_idx;
                    site_idx += 1;
                    let site_ptr = fb.ins().iadd_imm_s(
                        ctx,
                        (OFF_CROSS_SITES as i64) + site as i64 * CROSS_SITE_BYTES,
                    );
                    let out = emit_cross_step(fb, flags, site_ptr, a, b, over, var_out[site]);
                    let out_wide = fb.ins().uextend(types::I64, out);
                    let out_f = fb.ins().fcvt_from_uint(types::F64, out_wide);
                    let lane_ptr = fb
                        .ins()
                        .load(ptr_ty, flags, ctx, OFF_LANES + site as i32 * 8);
                    let i0 = fb.use_var(var_i);
                    let boff = fb.ins().imul_imm_s(i0, 8);
                    let laddr = fb.ins().iadd(lane_ptr, boff);
                    fb.ins().store(flags, out_f, laddr, 0);
                    push_slot(
                        fb,
                        &mut slots,
                        &mut stack,
                        Lane::I8,
                        a_series || b_series,
                        out,
                        None,
                    );
                }
                Op::LoadBuiltin(idx) => {
                    let name = module
                        .strings
                        .get(*idx as usize)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    if name != "strategy" && !super::legacy::is_supported_tag(name) {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: builtin `{name}` not supported by tier 1 \
                             (only `strategy` and scalar `legacy.*`)"
                        )));
                    }
                    let v = fb.ins().iconst(types::I8, 0);
                    push_slot(
                        fb,
                        &mut slots,
                        &mut stack,
                        Lane::Marker,
                        false,
                        v,
                        Some(crate::eval::Value::Str(std::rc::Rc::from(name))),
                    );
                }
                Op::GetAttr(idx) => {
                    let attr = module
                        .strings
                        .get(*idx as usize)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    let recv = pop_slot(&mut stack);
                    let path = match &recv.constant {
                        Some(crate::eval::Value::Str(p)) if p.as_ref() == "strategy" => {
                            match attr {
                                "entry" | "close" | "exit" | "order" | "cancel" | "cancel_all"
                                | "close_all" => format!("strategy.{attr}"),
                                "long" | "short" => attr.to_string(),
                                _ => {
                                    return Err(CompileError::Ineligible(format!(
                                        "op #{pc}: `strategy.{attr}` not supported by tier 1"
                                    )))
                                }
                            }
                        }
                        _ => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: GetAttr on a non-strategy receiver"
                            )))
                        }
                    };
                    let v = fb.ins().iconst(types::I8, 0);
                    push_slot(
                        fb,
                        &mut slots,
                        &mut stack,
                        Lane::Marker,
                        false,
                        v,
                        Some(crate::eval::Value::Str(std::rc::Rc::from(path))),
                    );
                }
                Op::CallDyn(site_idx, argc) => {
                    let argc = *argc as usize;
                    // Args pushed in written order on top; callee deepest.
                    let mut arg_slots = Vec::with_capacity(argc);
                    for _ in 0..argc {
                        arg_slots.push(pop_slot(&mut stack));
                    }
                    arg_slots.reverse();
                    let callee = pop_slot(&mut stack);
                    let callee_path = match &callee.constant {
                        Some(crate::eval::Value::Str(p)) => p.to_string(),
                        _ => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: CallDyn callee is not a constant"
                            )))
                        }
                    };
                    let bindings = module.call_sites.get(*site_idx as usize).ok_or_else(|| {
                        CompileError::Ineligible(format!(
                            "op #{pc}: call site table missing {site_idx}"
                        ))
                    })?;
                    if bindings.len() != argc {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: call site {site_idx} has {} bindings for {argc} args",
                            bindings.len()
                        )));
                    }
                    let span = module.spans[ins.span as usize];

                    if callee_path == "strategy" || callee_path.starts_with("strategy.") {
                        // Strategy family: arguments are compile-time constants
                        // (the shim boxes them once in the plan).
                        let mut args = Vec::with_capacity(argc);
                        for a in &arg_slots {
                            let c = a.constant.clone().ok_or_else(|| {
                                CompileError::Ineligible(format!(
                                    "op #{pc}: non-const argument to a strategy call"
                                ))
                            })?;
                            args.push(c);
                        }
                        let tag = match callee_path.as_str() {
                            "strategy" => None,
                            "strategy.entry" => Some("strategy.entry"),
                            "strategy.close" => Some("strategy.close"),
                            "strategy.exit" => Some("strategy.exit"),
                            "strategy.order" => Some("strategy.order"),
                            "strategy.cancel" => Some("strategy.cancel"),
                            "strategy.cancel_all" => Some("strategy.cancel_all"),
                            "strategy.close_all" => Some("strategy.close_all"),
                            other => {
                                return Err(CompileError::Ineligible(format!(
                                    "op #{pc}: `{other}` not supported by tier 1 (strategy family only)"
                                )))
                            }
                        };
                        let mut positional: Vec<crate::eval::Value> = Vec::with_capacity(argc);
                        let mut named: Vec<(String, crate::eval::Value)> = Vec::new();
                        for (i, binding) in bindings.iter().enumerate() {
                            match binding {
                                crate::ir::ArgBinding::Positional => {
                                    positional.push(args[i].clone())
                                }
                                crate::ir::ArgBinding::Named(n) => named
                                    .push((module.strings[*n as usize].clone(), args[i].clone())),
                            }
                        }
                        let site_kind = match tag {
                            None => StrategySite::Decl {
                                args: positional,
                                named,
                                span,
                            },
                            Some(tag) => StrategySite::Call {
                                tag,
                                args: positional,
                                named,
                                span,
                            },
                        };
                        let is_decl = matches!(site_kind, StrategySite::Decl { .. });
                        strategy_sites.push(site_kind);
                        let site_no = (strategy_sites.len() - 1) as i64;
                        if !is_decl {
                            // Emit the call to the Rust shim; the shim applies
                            // the same semantics the VM applies inline.
                            let site_v = fb.ins().iconst(types::I64, site_no);
                            let i0 = fb.use_var(var_i);
                            let fref = jit_module.declare_func_in_func(fids.strategy, fb.func);
                            let ret = fb.ins().call(fref, &[ctx, site_v, i0]);
                            let code = fb.inst_results(ret)[0];
                            let bad = fb.ins().icmp_imm_s(IntCC::NotEqual, code, 0i64);
                            let cont = fb.create_block();
                            fb.ins().brif(bad, strategy_fail, &[], cont, &[]);
                            fb.switch_to_block(cont);
                        }
                        // The VM pushes Value::Na for these calls; keep the
                        // stack shape.
                        let v = fb.ins().f64const(CANON_NAN);
                        push_slot(
                            fb,
                            &mut slots,
                            &mut stack,
                            Lane::F64,
                            false,
                            v,
                            Some(crate::eval::Value::Na),
                        );
                    } else if callee_path.starts_with("legacy.") {
                        // Scalar legacy indicator: write the runtime arguments
                        // into the per-run scratch and dispatch through the
                        // shared `legacy::call` shim.
                        let name = super::legacy::scalar_name(&callee_path).ok_or_else(|| {
                            CompileError::Ineligible(format!(
                                "op #{pc}: `{callee_path}` is not a scalar legacy indicator \
                                 supported by tier 1"
                            ))
                        })?;
                        if bindings
                            .iter()
                            .any(|b| matches!(b, crate::ir::ArgBinding::Named(_)))
                        {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: legacy call `{callee_path}` does not accept named arguments"
                            )));
                        }
                        if argc > MAX_LEGACY_ARGS {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: legacy call `{callee_path}` has {argc} arguments \
                                 (max {MAX_LEGACY_ARGS})"
                            )));
                        }
                        let mut kinds = Vec::with_capacity(argc);
                        for a in &arg_slots {
                            let kind = match a.lane {
                                Lane::F64 => crate::jit::value_kind::F64,
                                Lane::I64 => crate::jit::value_kind::I64,
                                Lane::I8 => crate::jit::value_kind::BOOL_I8,
                                Lane::Marker => {
                                    return Err(CompileError::Ineligible(format!(
                                        "op #{pc}: non-numeric argument to legacy `{callee_path}`"
                                    )))
                                }
                            };
                            kinds.push(kind);
                        }
                        for (i, a) in arg_slots.iter().enumerate() {
                            let bits = match a.lane {
                                Lane::F64 => a.val,
                                Lane::I64 => {
                                    fb.ins().bitcast(types::F64, MemFlagsData::new(), a.val)
                                }
                                Lane::I8 => {
                                    let wide = fb.ins().uextend(types::I64, a.val);
                                    fb.ins().bitcast(types::F64, MemFlagsData::new(), wide)
                                }
                                Lane::Marker => unreachable!("checked above"),
                            };
                            fb.ins()
                                .store(flags, bits, ctx, OFF_LEGACY_ARGS + (i as i32) * 8);
                        }
                        let site_no = legacy_sites.len() as i64;
                        legacy_sites.push(LegacySite { name, span, kinds });
                        let site_v = fb.ins().iconst(types::I64, site_no);
                        let i0 = fb.use_var(var_i);
                        let fref = jit_module.declare_func_in_func(fids.legacy, fb.func);
                        let ret = fb.ins().call(fref, &[ctx, site_v, i0]);
                        let code = fb.inst_results(ret)[0];
                        let bad = fb.ins().icmp_imm_s(IntCC::NotEqual, code, 0i64);
                        let cont = fb.create_block();
                        fb.ins().brif(bad, strategy_fail, &[], cont, &[]);
                        fb.switch_to_block(cont);
                        let out = fb.ins().load(types::F64, flags, ctx, OFF_LEGACY_OUT);
                        let any_series = arg_slots.iter().any(|a| a.series);
                        push_slot(fb, &mut slots, &mut stack, Lane::F64, any_series, out, None);
                    } else {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: `{callee_path}` not supported by tier 1 \
                             (strategy family or scalar legacy.* only)"
                        )));
                    }
                }
                Op::JumpIfFalse => {
                    let target = ins.a as usize;
                    let cond = pop_slot(&mut stack);
                    let falsy = match cond.lane {
                        Lane::I8 | Lane::I64 => fb.ins().icmp_imm_s(IntCC::Equal, cond.val, 0i64),
                        other => {
                            return Err(CompileError::Ineligible(format!(
                                "op #{pc}: branch on a {other:?} value"
                            )))
                        }
                    };
                    let Some(&target_bi) = block_of.get(&target) else {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: jump target {target} is not a block start"
                        )));
                    };
                    let next_bi = bi + 1;
                    if next_bi >= block_ids.len() {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: conditional branch at end of module"
                        )));
                    }
                    fb.ins()
                        .brif(falsy, block_ids[target_bi], &[], block_ids[next_bi], &[]);
                    terminated = true;
                }
                Op::Jump => {
                    let target = ins.a as usize;
                    let Some(&target_bi) = block_of.get(&target) else {
                        return Err(CompileError::Ineligible(format!(
                            "op #{pc}: jump target {target} is not a block start"
                        )));
                    };
                    fb.ins().jump(block_ids[target_bi], &[]);
                    terminated = true;
                }
                Op::Halt => {
                    let top = pop_slot(&mut stack);
                    let i0 = fb.use_var(var_i);
                    let values_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_VALUES);
                    let b = fb.ins().imul_imm_s(i0, 8);
                    let addr = fb.ins().iadd(values_ptr, b);
                    let kind_tag = match top.lane {
                        Lane::F64 => crate::jit::value_kind::F64 as i64,
                        Lane::I64 => crate::jit::value_kind::I64 as i64,
                        Lane::I8 => crate::jit::value_kind::BOOL_I8 as i64,
                        Lane::Marker => {
                            return Err(CompileError::Ineligible(
                                "op #Halt: a compile-time marker reached the output sink"
                                    .to_string(),
                            ));
                        }
                    } | if top.series {
                        crate::jit::value_kind::SERIES as i64
                    } else {
                        0
                    };
                    let bits = match (top.lane, top.series) {
                        (Lane::F64, _) => top.val,
                        (Lane::I64, _) => {
                            fb.ins().bitcast(types::F64, MemFlagsData::new(), top.val)
                        }
                        (Lane::I8, true) => fb.ins().fcvt_from_uint(types::F64, top.val),
                        (Lane::I8, false) => {
                            let wide = fb.ins().uextend(types::I64, top.val);
                            fb.ins().bitcast(types::F64, MemFlagsData::new(), wide)
                        }
                        (Lane::Marker, _) => {
                            return Err(CompileError::Ineligible(
                                "op #Halt: a compile-time marker reached the output sink"
                                    .to_string(),
                            ));
                        }
                    };
                    fb.ins().store(flags, bits, addr, 0);
                    let kinds_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_KINDS);
                    let kaddr = fb.ins().iadd(kinds_ptr, i0);
                    let kind_v = fb.ins().iconst(types::I8, kind_tag);
                    fb.ins().store(flags, kind_v, kaddr, 0);
                    fb.ins().jump(bar_tail, &[]);
                    terminated = true;
                }
                other => {
                    return Err(CompileError::Ineligible(format!(
                        "op #{pc}: {other:?} reached codegen (audit bug or missing lowering)"
                    )))
                }
            }
        }
        if !terminated {
            if bi + 1 < block_ids.len() {
                fb.ins().jump(block_ids[bi + 1], &[]);
            } else {
                // Guaranteed unreachable: eligibility requires the module to end in Halt.
                return Err(CompileError::Ineligible(
                    "block falls off the end of the module".to_string(),
                ));
            }
        }
    }

    // `bar_tail`: after the body ran (values sunk), mark equity and finish the bar.
    fb.switch_to_block(bar_tail);
    let i_tail = fb.use_var(var_i);
    let fref_end = jit_module.declare_func_in_func(fids.end_bar, fb.func);
    let end_ret = fb.ins().call(fref_end, &[ctx, i_tail]);
    let end_code = fb.inst_results(end_ret)[0];
    let end_ok = fb.ins().icmp_imm_s(IntCC::Equal, end_code, 0i64);
    fb.ins().brif(end_ok, bar_end, &[], strategy_fail, &[]);

    // `bar_end`: advance the counter and loop.
    fb.switch_to_block(bar_end);
    let i_done = fb.use_var(var_i);
    let i_next = fb.ins().iadd_imm_s(i_done, 1i64);
    fb.def_var(var_i, i_next);
    fb.ins().jump(loop_head, &[]);

    fb.switch_to_block(fuel_fail);
    let err2 = fb
        .ins()
        .iconst(types::I64, crate::jit::JitExit::FuelExhausted.code());
    fb.ins().store(flags, err2, ctx, OFF_ERROR);
    fb.ins().jump(exit_ok, &[]);

    fb.switch_to_block(strategy_fail);
    let err4 = fb
        .ins()
        .iconst(types::I64, crate::jit::JitExit::StrategyShim.code());
    fb.ins().store(flags, err4, ctx, OFF_ERROR);
    fb.ins().jump(exit_ok, &[]);

    // exit_ok: if a sticky error flag was set (e.g. unbound global slot),
    // surface it as the exit code; otherwise 0.
    fb.switch_to_block(exit_ok);
    let err = fb.ins().load(types::I64, flags, ctx, OFF_ERROR);
    let err32 = fb.ins().ireduce(types::I32, err);
    fb.ins().return_(&[err32]);

    fb.seal_all_blocks();
    Ok(())
}

/// Per-(slot, lane) variable allocation for the block-SSA scheme. A slot's
/// lane can change across its lifetime (e.g. an `Int` const consumed by
/// `TaEma`, which then pushes an F64 into the same depth slot), so each
/// (index, lane) pair gets its own variable.
#[derive(Default)]
struct SlotAlloc {
    vars: Vec<[Option<Variable>; 4]>,
}

impl SlotAlloc {
    fn lane_idx(lane: Lane) -> usize {
        match lane {
            Lane::F64 => 0,
            Lane::I64 => 1,
            Lane::I8 => 2,
            Lane::Marker => 3,
        }
    }

    fn ensure(&mut self, fb: &mut FunctionBuilder, idx: usize, lane: Lane) -> Variable {
        if idx >= self.vars.len() {
            self.vars.resize(idx + 1, [None, None, None, None]);
        }
        let li = Self::lane_idx(lane);
        match self.vars[idx][li] {
            Some(v) => v,
            None => {
                let ty = match lane {
                    Lane::F64 => types::F64,
                    Lane::I64 => types::I64,
                    Lane::I8 => types::I8,
                    Lane::Marker => types::I8,
                };
                let v = fb.declare_var(ty);
                self.vars[idx][li] = Some(v);
                v
            }
        }
    }
}

fn push_slot(
    fb: &mut FunctionBuilder,
    slots: &mut SlotAlloc,
    stack: &mut Vec<SsaVal>,
    lane: Lane,
    series: bool,
    val: ClValue,
    constant: Option<crate::eval::Value>,
) {
    let idx = stack.len();
    let var = slots.ensure(fb, idx, lane);
    fb.def_var(var, val);
    stack.push(SsaVal {
        lane,
        val,
        series,
        constant,
    });
}

fn pop_slot(stack: &mut Vec<SsaVal>) -> SsaVal {
    stack.pop().expect("eligibility verifies stack discipline")
}

/// Emit the EMA recurrence for one site. `x` is the (already f64) source.
/// Mirrors `ta_smoothed_step`/`rma_seed` bit-for-bit:
///   NaN in            -> CANON_NAN out, state untouched
///   unseeded          -> accumulate running sum; at len non-NaN samples,
///                        seed `prev = sum / len`, return it
///   seeded            -> `x*alpha + prev*(1-alpha)`, alpha = 2/(len+1)
fn emit_ema_step(
    fb: &mut FunctionBuilder,
    flags: MemFlagsData,
    site_ptr: ClValue,
    x: ClValue,
    len: i64,
    var_out: Variable,
) -> ClValue {
    let nan_blk = fb.create_block();
    let seeded_chk = fb.create_block();
    let seed_blk = fb.create_block();
    let done_seed = fb.create_block();
    let recur = fb.create_block();
    let merge = fb.create_block();

    let x_nan = fb.ins().fcmp(FloatCC::Unordered, x, x);
    fb.ins().brif(x_nan, nan_blk, &[], seeded_chk, &[]);

    fb.switch_to_block(nan_blk);
    let nan_v = fb.ins().f64const(CANON_NAN);
    fb.def_var(var_out, nan_v);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(seeded_chk);
    let seeded = fb.ins().load(types::I64, flags, site_ptr, SITE_SEEDED);
    let is_seeded = fb.ins().icmp_imm_s(IntCC::NotEqual, seeded, 0i64);
    fb.ins().brif(is_seeded, recur, &[], seed_blk, &[]);

    fb.switch_to_block(seed_blk);
    let sum = fb.ins().load(types::F64, flags, site_ptr, SITE_SEED_SUM);
    let sum2 = fb.ins().fadd(sum, x);
    fb.ins().store(flags, sum2, site_ptr, SITE_SEED_SUM);
    let cnt = fb.ins().load(types::I64, flags, site_ptr, SITE_SEED_COUNT);
    let cnt2 = fb.ins().iadd_imm_s(cnt, 1i64);
    fb.ins().store(flags, cnt2, site_ptr, SITE_SEED_COUNT);
    let full = fb
        .ins()
        .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, cnt2, len);
    fb.ins().brif(full, done_seed, &[], nan_blk, &[]);

    fb.switch_to_block(done_seed);
    let len_f = fb.ins().f64const(len as f64);
    let mean = fb.ins().fdiv(sum2, len_f);
    fb.ins().store(flags, mean, site_ptr, SITE_PREV);
    let one = fb.ins().iconst(types::I64, 1);
    fb.ins().store(flags, one, site_ptr, SITE_SEEDED);
    fb.def_var(var_out, mean);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(recur);
    let prev = fb.ins().load(types::F64, flags, site_ptr, SITE_PREV);
    let alpha = fb.ins().f64const(2.0 / (len as f64 + 1.0));
    let one_minus = fb.ins().f64const(1.0 - 2.0 / (len as f64 + 1.0));
    let t1 = fb.ins().fmul(x, alpha);
    let t2 = fb.ins().fmul(prev, one_minus);
    let nxt = fb.ins().fadd(t1, t2);
    fb.ins().store(flags, nxt, site_ptr, SITE_PREV);
    fb.def_var(var_out, nxt);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(merge);
    fb.use_var(var_out)
}

/// Entry point used by `eval_bars_module` for `Backend::Compiled`/`Auto`.
///
/// * ineligible module → `Err(CompileError::Ineligible(..))` ("hard error"
///   for `Compiled`; a counted fallback reason for `Auto`),
/// * JIT failure → `Err(CompileError::Build(..))` (same treatment),
/// * otherwise the run's output.
pub(crate) fn run_compiled(
    module: &IrModule,
    bars: &[crate::eval::Bar],
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Result<EvalOutput, crate::eval::EvalError> {
    let compiled = CompiledModule::compile(module)?;
    compiled.run(bars, timeframe, options)
}

/// Emit the Wilder RSI recurrence for one site. Mirrors `ta::rsi_step`
/// bit-for-bit:
///   bar with no previous close  -> CANON_NAN out, `prev` := src
///   d = src - prev (prev := src first); d NaN -> CANON_NAN out, state untouched
///   unseeded                  -> accumulate running gain/loss sums; at `len`
///                                non-NaN deltas: seed avg = sum/len, emit RSI
///   seeded                    -> avg' = (avg*(len-1) + x)/len, emit RSI
///   rsi_value(ag, al): al == 0 -> (ag == 0 ? 50.0 : 100.0); else 100 - 100/(1 + ag/al)
///
/// `len` is the fused op's baked-in constant length (1..=u32::MAX).
#[allow(clippy::too_many_arguments)]
fn emit_rsi_step(
    fb: &mut FunctionBuilder,
    flags: cranelift_codegen::ir::MemFlagsData,
    site_ptr: ClValue,
    x: ClValue,
    len: i64,
    var_out: Variable,
) -> ClValue {
    let first_blk = fb.create_block();
    let have_prev = fb.create_block();
    let nan_blk = fb.create_block();
    let rest_blk = fb.create_block();
    let seed_blk = fb.create_block();
    let seed_pending = fb.create_block();
    let seed_done = fb.create_block();
    let wilder_blk = fb.create_block();
    let merge = fb.create_block();

    let has_prev = fb.ins().load(types::I64, flags, site_ptr, RSI_HAS_PREV);
    let has = fb.ins().icmp_imm_s(IntCC::NotEqual, has_prev, 0i64);
    fb.ins().brif(has, have_prev, &[], first_blk, &[]);

    // First bar seen: park the value, emit NaN (VM returns Value::Na).
    fb.switch_to_block(first_blk);
    fb.ins().store(flags, x, site_ptr, RSI_PREV);
    let one = fb.ins().iconst(types::I64, 1);
    fb.ins().store(flags, one, site_ptr, RSI_HAS_PREV);
    let nan_first = fb.ins().f64const(CANON_NAN);
    fb.def_var(var_out, nan_first);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(have_prev);
    let prev = fb.ins().load(types::F64, flags, site_ptr, RSI_PREV);
    fb.ins().store(flags, x, site_ptr, RSI_PREV); // prev := src (even if src is NaN)
    let d = fb.ins().fsub(x, prev);
    let d_nan = fb.ins().fcmp(FloatCC::Unordered, d, d);
    fb.ins().brif(d_nan, nan_blk, &[], rest_blk, &[]);

    fb.switch_to_block(nan_blk);
    let nan_v = fb.ins().f64const(CANON_NAN);
    fb.def_var(var_out, nan_v);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(rest_blk);
    let zero = fb.ins().f64const(0.0);
    let gain = fb.ins().fmax(d, zero);
    let neg_d = fb.ins().fneg(d);
    let loss = fb.ins().fmax(neg_d, zero);
    let seeded = fb.ins().load(types::I64, flags, site_ptr, RSI_SEEDED);
    let is_seeded = fb.ins().icmp_imm_s(IntCC::NotEqual, seeded, 0i64);
    fb.ins().brif(is_seeded, wilder_blk, &[], seed_blk, &[]);

    fb.switch_to_block(seed_blk);
    let gs = fb.ins().load(types::F64, flags, site_ptr, RSI_GAIN_SUM);
    let gs2 = fb.ins().fadd(gs, gain);
    fb.ins().store(flags, gs2, site_ptr, RSI_GAIN_SUM);
    let ls = fb.ins().load(types::F64, flags, site_ptr, RSI_LOSS_SUM);
    let ls2 = fb.ins().fadd(ls, loss);
    fb.ins().store(flags, ls2, site_ptr, RSI_LOSS_SUM);
    let cnt = fb.ins().load(types::I64, flags, site_ptr, RSI_COUNT);
    let cnt2 = fb.ins().iadd_imm_s(cnt, 1i64);
    fb.ins().store(flags, cnt2, site_ptr, RSI_COUNT);
    let full = fb
        .ins()
        .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, cnt2, len);
    fb.ins().brif(full, seed_done, &[], seed_pending, &[]);

    fb.switch_to_block(seed_pending);
    let nan_p = fb.ins().f64const(CANON_NAN);
    fb.def_var(var_out, nan_p);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(seed_done);
    let len_f = fb.ins().f64const(len as f64);
    let ag = fb.ins().fdiv(gs2, len_f);
    let al = fb.ins().fdiv(ls2, len_f);
    fb.ins().store(flags, ag, site_ptr, RSI_AVG_GAIN);
    fb.ins().store(flags, al, site_ptr, RSI_AVG_LOSS);
    let one_i = fb.ins().iconst(types::I64, 1);
    fb.ins().store(flags, one_i, site_ptr, RSI_SEEDED);
    let out_seed = emit_rsi_value(fb, ag, al);
    fb.def_var(var_out, out_seed);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(wilder_blk);
    let lenm1_f = fb.ins().f64const((len - 1) as f64);
    let len_f2 = fb.ins().f64const(len as f64);
    let ag0 = fb.ins().load(types::F64, flags, site_ptr, RSI_AVG_GAIN);
    let al0 = fb.ins().load(types::F64, flags, site_ptr, RSI_AVG_LOSS);
    // (avg * (len - 1) + x) / len  — same op order as the VM
    let ag1 = fb.ins().fmul(ag0, lenm1_f);
    let ag2 = fb.ins().fadd(ag1, gain);
    let ag_n = fb.ins().fdiv(ag2, len_f2);
    let al1 = fb.ins().fmul(al0, lenm1_f);
    let al2 = fb.ins().fadd(al1, loss);
    let al_n = fb.ins().fdiv(al2, len_f2);
    fb.ins().store(flags, ag_n, site_ptr, RSI_AVG_GAIN);
    fb.ins().store(flags, al_n, site_ptr, RSI_AVG_LOSS);
    let out_w = emit_rsi_value(fb, ag_n, al_n);
    fb.def_var(var_out, out_w);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(merge);
    fb.use_var(var_out)
}

/// `rsi_value(avg_gain, avg_loss)`:
/// `avg_loss == 0.0 -> (avg_gain == 0.0) ? 50.0 : 100.0`, else
/// `100.0 - 100.0 / (1.0 + avg_gain / avg_loss)`.
/// Branch-free via `select`; `fcmp Equal` on f64 is exactly `==`
/// (NaN never equals, matching the VM's `==` on f64).
fn emit_rsi_value(fb: &mut FunctionBuilder, avg_gain: ClValue, avg_loss: ClValue) -> ClValue {
    let zero = fb.ins().f64const(0.0);
    let one = fb.ins().f64const(1.0);
    let hundred = fb.ins().f64const(100.0);
    let fifty = fb.ins().f64const(50.0);

    let al_zero = fb.ins().fcmp(FloatCC::Equal, avg_loss, zero);
    let ag_zero = fb.ins().fcmp(FloatCC::Equal, avg_gain, zero);

    let rs = fb.ins().fdiv(avg_gain, avg_loss);
    let den = fb.ins().fadd(rs, one);
    let quot = fb.ins().fdiv(hundred, den);
    let normal = fb.ins().fsub(hundred, quot);

    let special = fb.ins().select(ag_zero, fifty, hundred);
    fb.ins().select(al_zero, special, normal)
}

/// Emit the SMA window update for one site. Mirrors `ta::sma_step` exactly:
///   push src into the ring; count NaN pushes/evictions; output is NaN while
///   the window holds fewer than `len` samples or any NaN; otherwise
///   `sum / len`. `head`/`count` are kept in state; `len` and the pool
///   offset are compile-time constants.
#[allow(clippy::too_many_arguments)]
fn emit_sma_step(
    fb: &mut FunctionBuilder,
    flags: cranelift_codegen::ir::MemFlagsData,
    site_ptr: ClValue,
    pool_base: ClValue,
    x: ClValue,
    len: ClValue,
    len_f: ClValue,
    var_out: Variable,
) -> ClValue {
    let cnt = fb.ins().load(types::I64, flags, site_ptr, SMA_COUNT);
    let head = fb.ins().load(types::I64, flags, site_ptr, SMA_HEAD);
    let nan_cnt = fb.ins().load(types::I64, flags, site_ptr, SMA_NAN);
    let sum = fb.ins().load(types::F64, flags, site_ptr, SMA_SUM);

    // Address of the ring slot this bar overwrites (garbage when not full
    // yet — the pool is NaN-initialized, which is exactly what an evicted
    // NaN hole looks like, so the eviction math below stays uniform).
    let head_bytes = fb.ins().imul_imm_s(head, 8);
    let addr = fb.ins().iadd(pool_base, head_bytes);
    let old = fb.ins().load(types::F64, flags, addr, 0);
    fb.ins().store(flags, x, addr, 0);

    let x_nan = fb.ins().fcmp(FloatCC::Unordered, x, x);
    let old_nan = fb.ins().fcmp(FloatCC::Unordered, old, old);
    let one = fb.ins().iconst(types::I64, 1);
    let full = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, cnt, len);

    // nan' = nan + (x is nan) - (full && old is nan)
    let nan_cnt1 = fb.ins().iadd(nan_cnt, one);
    let nan_after_push = fb.ins().select(x_nan, nan_cnt1, nan_cnt);
    let ev_nan = fb.ins().band(full, old_nan);
    let nan_dec = fb.ins().isub(nan_after_push, one);
    let nan2 = fb.ins().select(ev_nan, nan_dec, nan_after_push);

    // sum' = sum + (x if finite) - (old if full and old finite)
    let sum_plus = fb.ins().fadd(sum, x);
    let sum_after_push = fb.ins().select(x_nan, sum, sum_plus);
    let not_old_nan = fb.ins().bxor_imm_s(old_nan, 1i64);
    let ev_val = fb.ins().band(full, not_old_nan);
    let sum_minus = fb.ins().fsub(sum_after_push, old);
    let sum2 = fb.ins().select(ev_val, sum_minus, sum_after_push);

    // Advance ring position.
    let head_next = fb.ins().iadd_imm_s(head, 1i64);
    let wraps = fb.ins().icmp(IntCC::Equal, head_next, len);
    let zero64 = fb.ins().iconst(types::I64, 0);
    let head2 = fb.ins().select(wraps, zero64, head_next);
    let cnt2 = fb.ins().iadd_imm_s(cnt, 1i64);

    fb.ins().store(flags, sum2, site_ptr, SMA_SUM);
    fb.ins().store(flags, nan2, site_ptr, SMA_NAN);
    fb.ins().store(flags, head2, site_ptr, SMA_HEAD);
    fb.ins().store(flags, cnt2, site_ptr, SMA_COUNT);

    // out = (cnt2 >= len && nan2 == 0) ? sum / len : NaN
    let full_now = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, cnt2, len);
    let has_nan = fb.ins().icmp_imm_s(IntCC::SignedGreaterThan, nan2, 0i64);
    let clear = fb.ins().bxor_imm_s(has_nan, 1i64);
    let ok = fb.ins().band(full_now, clear);
    let quot = fb.ins().fdiv(sum2, len_f);
    let nan_out = fb.ins().f64const(CANON_NAN);
    let out = fb.ins().select(ok, quot, nan_out);
    fb.def_var(var_out, out);
    out
}

/// Emit the crossover/crossunder step for one site. Mirrors `ta::cross_step`:
/// result is `false` on the first bar, on any NaN operand, or when the
/// previous sample is missing; otherwise `a` crosses `b` per the `Over`/`Under`
/// kind. Output is an I8 lane (0/1) carrying the VM's `Value::Bool`.
fn emit_cross_step(
    fb: &mut FunctionBuilder,
    flags: cranelift_codegen::ir::MemFlagsData,
    site_ptr: ClValue,
    a: ClValue,
    b: ClValue,
    over: bool,
    var_out: Variable,
) -> ClValue {
    let first_blk = fb.create_block();
    let have_prev = fb.create_block();
    let merge = fb.create_block();

    let has = fb.ins().load(types::I64, flags, site_ptr, CROSS_HAS_PREV);
    let has_it = fb.ins().icmp_imm_s(IntCC::NotEqual, has, 0i64);
    fb.ins().brif(has_it, have_prev, &[], first_blk, &[]);

    fb.switch_to_block(first_blk);
    fb.ins().store(flags, a, site_ptr, CROSS_PREV_A);
    fb.ins().store(flags, b, site_ptr, CROSS_PREV_B);
    let one = fb.ins().iconst(types::I64, 1);
    fb.ins().store(flags, one, site_ptr, CROSS_HAS_PREV);
    let zero8 = fb.ins().iconst(types::I8, 0);
    fb.def_var(var_out, zero8);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(have_prev);
    let pa = fb.ins().load(types::F64, flags, site_ptr, CROSS_PREV_A);
    let pb = fb.ins().load(types::F64, flags, site_ptr, CROSS_PREV_B);
    fb.ins().store(flags, a, site_ptr, CROSS_PREV_A);
    fb.ins().store(flags, b, site_ptr, CROSS_PREV_B);

    let a_nan = fb.ins().fcmp(FloatCC::Unordered, a, a);
    let b_nan = fb.ins().fcmp(FloatCC::Unordered, b, b);
    let pa_nan = fb.ins().fcmp(FloatCC::Unordered, pa, pa);
    let pb_nan = fb.ins().fcmp(FloatCC::Unordered, pb, pb);
    let ab_nan = fb.ins().bor(a_nan, b_nan);
    let p_nan = fb.ins().bor(pa_nan, pb_nan);
    let any_nan = fb.ins().bor(ab_nan, p_nan);
    let clean = fb.ins().bxor_imm_s(any_nan, 1i64);

    let rel = if over {
        let le = fb.ins().fcmp(FloatCC::LessThanOrEqual, pa, pb);
        let gt = fb.ins().fcmp(FloatCC::GreaterThan, a, b);
        fb.ins().band(le, gt)
    } else {
        let ge = fb.ins().fcmp(FloatCC::GreaterThanOrEqual, pa, pb);
        let lt = fb.ins().fcmp(FloatCC::LessThan, a, b);
        fb.ins().band(ge, lt)
    };
    let joint = fb.ins().band(clean, rel);
    let one8 = fb.ins().iconst(types::I8, 1);
    let zero8b = fb.ins().iconst(types::I8, 0);
    let out = fb.ins().select(joint, one8, zero8b);
    fb.def_var(var_out, out);
    fb.ins().jump(merge, &[]);

    fb.switch_to_block(merge);
    fb.use_var(var_out)
}
