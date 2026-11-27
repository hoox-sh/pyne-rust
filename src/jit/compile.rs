//! The tier-1 slice compiler: `ta.ema(<scalar or series source>, const len)`
//! compiled as a whole bar loop to native code via Cranelift.
//!
//! Design: `.oo/perf/phase6a-compiled-backend.md` (§3 whole-loop unit,
//! §3.2 absolute-index NaN-padded series lanes, §3.6 fallback). Scope is
//! deliberately brutal:
//!
//! - **Ops**: `LoadGlobal` (F64 series seeds + `time`/`bar_index`), `Const`
//!   (F64/I64/Bool lanes), `TaEma` (const `len >= 1`), `Halt`. Everything
//!   else — yes, *everything*, including other `ta.*` fused ops — is
//!   ineligible and falls back to the VM (or hard-errors under
//!   `backend=compiled`).
//! - **State**: per `TaEma` site, inline in [`RunState::sites`] —
//!   `seed_sum`, `prev`, `seed_count`, `seeded`. The recurrence mirrors
//!   `ta::smoothed_step`/`rma_seed` (`x * alpha + prev * (1 - alpha)`,
//!   `alpha = 2/(len+1)`, seeded from the first `len` non-NaN samples via a
//!   running sum that is bit-identical to the VM's `iter().sum()` fold).
//!   `na` is the canonical quiet NaN (`f64::from_bits(0x7ff8_0000_0000_0000)`),
//!   matching the `enable_nan_canonicalization` ISA flag.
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

use super::native_isa;
use crate::eval::EvalOutput;
use crate::ir::{Module as IrModule, Op};

/// Maximum number of `ta.ema` sites per compiled module. Each site costs
/// one inline state slot + one series lane pointer in [`RunState`]; this cap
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
    pub values: *mut f64,
    pub error: i64,
    pub lanes: [*mut f64; MAX_SITES],
    pub sites: [EmaSiteState; MAX_SITES],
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
const OFF_ERROR: i32 = std::mem::offset_of!(RunState, error) as i32;
const OFF_LANES: i32 = std::mem::offset_of!(RunState, lanes) as i32;
const OFF_SITES: i32 = std::mem::offset_of!(RunState, sites) as i32;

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
/// `Const`, `LoadGlobal` (seed slots only), `TaEma`, `Halt`. Everything
/// else bails with a specific reason. Enforced by the compiler: no wildcard
/// arm — a new `Op` variant fails to build here until it is audited.
pub(crate) fn audit(op: &Op) -> Audit {
    match op {
        // --- Lowered by the tier-1 slice ---
        Op::Const(_) => Audit::Lower,
        Op::LoadGlobal(_) => Audit::Lower, // seed-slot check happens in the lane pass
        Op::TaEma => Audit::Lower,
        Op::Halt => Audit::Lower,

        // --- Everything else: explicit bail reasons, no silent skips ---
        Op::Load(_) => Audit::Bail("locals are not lowered (tier 1 slice)"),
        Op::Store(_) => Audit::Bail("locals are not lowered (tier 1 slice)"),
        Op::Pop => Audit::Bail("stack scratch ops are not lowered"),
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
        Op::Cmp(_) => Audit::Bail("comparisons are not lowered in this slice"),
        Op::AndBool => Audit::Bail("logic ops not in tier 1"),
        Op::OrBool => Audit::Bail("logic ops not in tier 1"),
        Op::StoreGlobal(_) => Audit::Bail("global stores are not lowered (slice is read-only)"),
        Op::LoadNamed(_) => Audit::Bail("name resolution is dynamic; not in tier 1"),
        Op::LoadFnName(_) => Audit::Bail("function name resolution not in tier 1"),
        Op::TestBound(_) => Audit::Bail("bound-parameter probes are not lowered"),
        Op::CallDyn(_, _) => Audit::Bail("dynamic calls are not in tier 1"),
        Op::IsNa => Audit::Bail("is_na is not lowered in this slice"),
        Op::MakeNumber => Audit::Bail("number coercion not in tier 1"),
        Op::Match => Audit::Bail("match/switch not in tier 1"),
        Op::Dup => Audit::Bail("stack duplication not lowered"),
        Op::Trap => Audit::Bail("trap is a hard VM error path, not lowered"),
        Op::LoadBuiltin(_) => Audit::Bail("builtin namespaces are not lowered"),
        Op::GetAttr(_) => Audit::Bail("member access is not in tier 1"),
        Op::ArraySet => Audit::Bail("arrays are not in tier 1"),
        Op::ForInSnapshot => Audit::Bail("for..in is not in tier 1"),
        Op::FunctionValue(_) => Audit::Bail("function values are not in tier 1"),
        Op::TypeValue(_) => Audit::Bail("type values are not in tier 1"),
        Op::MakeObject(_) => Audit::Bail("UDT construction is not in tier 1"),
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
        Op::TrackBind => Audit::Bail("tracked bindings are VM-only"),
        Op::RecordExport(_, _) => Audit::Bail("exports are not in tier 1"),
        Op::Import(_) => Audit::Bail("imports are not in tier 1"),
        Op::MakeArray(_) => Audit::Bail("arrays are not in tier 1"),
        Op::ArrayLen(_) => Audit::Bail("arrays are not in tier 1"),
        Op::ArrayIdx => Audit::Bail("arrays are not in tier 1"),
        Op::DestructureCheck(_) => Audit::Bail("destructuring is not in tier 1"),
        Op::Jump => Audit::Bail("control flow is not lowered in this slice"),
        Op::JumpIfFalse => Audit::Bail("control flow is not lowered in this slice"),
        Op::JumpIfTrue => Audit::Bail("control flow is not lowered in this slice"),
        Op::TaSma => Audit::Bail("ta.sma not in this slice (ema only)"),
        Op::TaRsi => Audit::Bail("ta.rsi not in this slice (ema only)"),
        Op::TaCrossover => Audit::Bail("ta.crossover not in this slice (ema only)"),
        Op::TaCrossunder => Audit::Bail("ta.crossunder not in this slice (ema only)"),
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

/// Result of the eligibility pass.
#[derive(Debug)]
pub(crate) struct Eligibility {
    /// Number of `ta.ema` sites found (== number of series lanes/sites needed).
    pub sites: usize,
}

/// Decide whether `module` compiles to the tier-1 slice. `Ok(n)` = `n` EMA
/// sites; `Err(reason)` = whole module goes to the VM. Pure; no codegen.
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
    if module.code.is_empty() {
        return Err("empty module body".into());
    }
    let mut sites = 0usize;
    let mut stack: Vec<Lane> = Vec::with_capacity(16);
    for (pc, ins) in module.code.iter().enumerate() {
        if let Audit::Bail(reason) = audit(&ins.op) {
            return Err(format!("op #{pc} {:?}: {reason}", ins.op));
        }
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
                    other => {
                        return Err(format!(
                            "op #{pc}: const of kind {} is not lowerable",
                            value_kind(other)
                        ))
                    }
                };
                stack.push(lane);
            }
            Op::LoadGlobal(slot) => match seed_for(module, *slot) {
                Some(Seed::F64Column(_)) => stack.push(Lane::F64),
                Some(Seed::TimeColumn | Seed::BarIndex) => stack.push(Lane::I64),
                None => {
                    let name = module
                        .globals
                        .iter()
                        .find(|(_, s)| *s == *slot)
                        .map(|(n, _)| n.as_str())
                        .unwrap_or("<unknown>");
                    return Err(format!("op #{pc}: global `{name}` is not a seed column"));
                }
            },
            Op::TaEma => {
                let len = ins.a;
                if len == 0 {
                    return Err(format!("op #{pc}: TaEma with len 0"));
                }
                match stack.pop() {
                    Some(Lane::F64) | Some(Lane::I64) => {}
                    Some(Lane::I8) => return Err(format!("op #{pc}: TaEma source is a bool lane")),
                    None => return Err(format!("op #{pc}: stack underflow at TaEma")),
                }
                sites += 1;
                if sites > MAX_SITES {
                    return Err(format!(
                        "more than {MAX_SITES} ta.ema sites — outside the slice"
                    ));
                }
                stack.push(Lane::F64);
            }
            // Verifier guarantees a non-empty stack at halt; extra values are
            // fine (VM returns the top). Slice rule: Halt must be the last
            // instruction (the lowered body has no other exit).
            Op::Halt => {
                if pc != module.code.len() - 1 {
                    return Err(format!("op #{pc}: Halt is not the final instruction"));
                }
            }
            _ => unreachable!("audit() accepted an op without a lane rule"),
        }
    }
    Ok(Eligibility { sites })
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

#[derive(Clone, Copy)]
struct SsaVal {
    lane: Lane,
    val: ClValue,
}

/// A compiled, ready-to-run tier-1 module. Owns the JIT code memory.
pub struct CompiledModule {
    _module: JITModule,
    func: unsafe extern "C" fn(*mut RunState) -> i32,
    sites: usize,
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
        lines: Vec::new(),
        labels: Vec::new(),
        tables: Vec::new(),
        strategy: None,
    }
}

fn materialize_values(values: Vec<f64>) -> Vec<crate::eval::Value> {
    values
        .into_iter()
        .map(|v| {
            if v.is_nan() {
                crate::eval::Value::Na
            } else {
                crate::eval::Value::Float(v)
            }
        })
        .collect()
}

impl CompiledModule {
    /// Compile `module`. Runs the eligibility pass first; ineligibility is a
    /// hard [`CompileError::Ineligible`], never a partial compile.
    pub fn compile(module: &IrModule) -> Result<Self, CompileError> {
        let elig = eligibility(module).map_err(CompileError::Ineligible)?;
        let sites = elig.sites;

        let isa = native_isa().map_err(CompileError::Build)?;
        let frontend_config = isa.frontend_config();
        let ptr_ty = isa.pointer_type();
        let jit_builder = JITBuilder::with_isa(isa, default_libcall_names());
        let mut jit_module = JITModule::new(jit_builder);

        let mut sig = Signature::new(CallConv::SystemV);
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I32));

        let mut ctx = jit_module.make_context();
        ctx.func.signature = sig;

        {
            let mut fb_ctx = FunctionBuilderContext::new();
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            emit_body(&mut fb, module, ptr_ty, sites)?;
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
        })
    }

    /// Number of `ta.ema` sites lowered (diagnostics/tests).
    pub fn site_count(&self) -> usize {
        self.sites
    }

    /// Run the bar loop over `bars`. Allocates the per-run scratch (series
    /// lanes, output sink) up front; nothing is allocated per bar.
    pub fn run(&self, bars: &[crate::eval::Bar]) -> Result<EvalOutput, crate::eval::EvalError> {
        if bars.is_empty() {
            return Ok(empty_output());
        }
        let n = bars.len();
        let cols = BarColumns::from_bars(bars);
        let mut lanes: Vec<Vec<f64>> = (0..self.sites).map(|_| vec![CANON_NAN; n]).collect();
        let mut lane_ptrs = [std::ptr::null_mut::<f64>(); MAX_SITES];
        for (i, lane) in lanes.iter_mut().enumerate() {
            lane_ptrs[i] = lane.as_mut_ptr();
        }
        let mut values = vec![0.0f64; n];
        let mut state = RunState {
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
            sites: [EmaSiteState {
                seed_sum: 0.0,
                prev: CANON_NAN,
                seed_count: 0,
                seeded: 0,
            }; MAX_SITES],
        };
        // SAFETY: `self.func` was built for exactly this signature; `state`
        // is a valid, aligned `RunState` whose pointers reference slices that
        // outlive the call; the generated code touches at most `n` elements
        // per column and at most `self.sites` lanes.
        let code = unsafe { (self.func)(&mut state) };
        match code {
            0 => {
                let mut out = empty_output();
                out.values = materialize_values(values);
                Ok(out)
            }
            2 => Err(crate::eval::EvalError {
                message: "compiled backend: fuel exhausted (this indicates a miscompile; the VM is unaffected)"
                    .to_string(),
                span: None,
            }),
            other => Err(crate::eval::EvalError {
                message: format!("compiled backend: unexpected exit code {other}"),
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
    }
}

fn emit_body(
    fb: &mut FunctionBuilder,
    module: &IrModule,
    ptr_ty: cranelift_codegen::ir::Type,
    sites: usize,
) -> Result<(), CompileError> {
    let flags = MemFlagsData::trusted();

    let entry = fb.create_block();
    let loop_head = fb.create_block();
    let body = fb.create_block();
    let work = fb.create_block();
    let bar_end = fb.create_block();
    let fuel_fail = fb.create_block();
    let exit_ok = fb.create_block();

    fb.append_block_params_for_function_params(entry);
    fb.switch_to_block(entry);
    let ctx = fb.block_params(entry)[0];

    let var_i = fb.declare_var(types::I64);
    let var_fuel = fb.declare_var(types::I64);
    let var_out: Vec<Variable> = (0..sites).map(|_| fb.declare_var(types::F64)).collect();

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
    fb.ins().brif(fuel_ok, work, &[], fuel_fail, &[]);

    fb.switch_to_block(work);
    let i0 = fb.use_var(var_i);
    let mut stack: Vec<SsaVal> = Vec::with_capacity(8);
    let mut site_idx = 0usize;
    let mut halted = false;

    for (pc, ins) in module.code.iter().enumerate() {
        debug_assert!(!halted, "eligibility guarantees Halt is last");
        match &ins.op {
            Op::Const(k) => {
                let k = *k as usize;
                match module.consts.get(k) {
                    Some(crate::eval::Value::Float(f)) => {
                        let v = fb.ins().f64const(*f);
                        stack.push(SsaVal {
                            lane: Lane::F64,
                            val: v,
                        });
                    }
                    Some(crate::eval::Value::Na) => {
                        let v = fb.ins().f64const(CANON_NAN);
                        stack.push(SsaVal {
                            lane: Lane::F64,
                            val: v,
                        });
                    }
                    Some(crate::eval::Value::Int(i)) => {
                        let v = fb.ins().iconst(types::I64, *i);
                        stack.push(SsaVal {
                            lane: Lane::I64,
                            val: v,
                        });
                    }
                    Some(crate::eval::Value::Bool(b)) => {
                        let v = fb.ins().iconst(types::I8, *b as i64);
                        stack.push(SsaVal {
                            lane: Lane::I8,
                            val: v,
                        });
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
                match seed_for(module, slot16).ok_or_else(|| {
                    CompileError::Ineligible(format!("op #{pc}: global slot {slot} not a seed"))
                })? {
                    Seed::F64Column(off) => {
                        let col = fb.ins().load(ptr_ty, flags, ctx, off);
                        let b = fb.ins().imul_imm_s(i0, 8);
                        let addr = fb.ins().iadd(col, b);
                        let v = fb.ins().load(types::F64, flags, addr, 0);
                        stack.push(SsaVal {
                            lane: Lane::F64,
                            val: v,
                        });
                    }
                    Seed::TimeColumn => {
                        let col = fb.ins().load(ptr_ty, flags, ctx, OFF_TIME);
                        let b = fb.ins().imul_imm_s(i0, 8);
                        let addr = fb.ins().iadd(col, b);
                        let v = fb.ins().load(types::I64, flags, addr, 0);
                        stack.push(SsaVal {
                            lane: Lane::I64,
                            val: v,
                        });
                    }
                    Seed::BarIndex => {
                        stack.push(SsaVal {
                            lane: Lane::I64,
                            val: i0,
                        });
                    }
                }
            }
            Op::TaEma => {
                let len = ins.a as i64;
                let src = stack.pop().ok_or_else(|| {
                    CompileError::Ineligible(format!("op #{pc}: TaEma stack underflow"))
                })?;
                let x = lift_f64(fb, src);
                let site = site_idx;
                site_idx += 1;
                let site_ptr = fb
                    .ins()
                    .iadd_imm_s(ctx, (OFF_SITES as i64) + (site as i64) * SITE_BYTES);
                let out = emit_ema_step(fb, flags, site_ptr, x, len, var_out[site]);
                let lane_ptr = fb
                    .ins()
                    .load(ptr_ty, flags, ctx, OFF_LANES + site as i32 * 8);
                let b = fb.ins().imul_imm_s(i0, 8);
                let laddr = fb.ins().iadd(lane_ptr, b);
                fb.ins().store(flags, out, laddr, 0);
                stack.push(SsaVal {
                    lane: Lane::F64,
                    val: out,
                });
            }
            Op::Halt => {
                // End of *this bar's* execution: sink the top-of-stack into
                // `values[i]`, then fall through to `bar_end` to advance the loop.
                let top = stack.pop().ok_or_else(|| {
                    CompileError::Ineligible(format!("op #{pc}: Halt on empty stack"))
                })?;
                let v = lift_f64(fb, top);
                let values_ptr = fb.ins().load(ptr_ty, flags, ctx, OFF_VALUES);
                let b = fb.ins().imul_imm_s(i0, 8);
                let addr = fb.ins().iadd(values_ptr, b);
                fb.ins().store(flags, v, addr, 0);
                fb.ins().jump(bar_end, &[]);
                halted = true;
            }
            other => {
                return Err(CompileError::Ineligible(format!(
                    "op #{pc}: {other:?} reached codegen (audit bug)"
                )))
            }
        }
    }
    if !halted {
        return Err(CompileError::Ineligible(
            "module does not end in Halt".to_string(),
        ));
    }

    // `bar_end`: end of one bar's body — advance the counter and loop.
    fb.switch_to_block(bar_end);
    let i_done = fb.use_var(var_i);
    let i_next = fb.ins().iadd_imm_s(i_done, 1i64);
    fb.def_var(var_i, i_next);
    fb.ins().jump(loop_head, &[]);

    fb.switch_to_block(fuel_fail);
    let err = fb.ins().iconst(types::I64, 2);
    fb.ins().store(flags, err, ctx, OFF_ERROR);
    let two = fb.ins().iconst(types::I32, 2);
    fb.ins().return_(&[two]);

    fb.switch_to_block(exit_ok);
    let ok = fb.ins().iconst(types::I32, 0);
    fb.ins().return_(&[ok]);

    fb.seal_all_blocks();
    Ok(())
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
) -> Result<EvalOutput, crate::eval::EvalError> {
    let compiled = CompiledModule::compile(module)?;
    compiled.run(bars)
}
