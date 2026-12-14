// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 5b: bytecode IR + stack VM for the *scalar* subset of Pine.
//!
//! Source of truth for semantics is the interpreter (`crate::eval`) — the VM
//! calls the same kernels (`binop`, `compare`, `truthy`) so behavior matches
//! bit-for-bit where the two overlap. Anything the IR cannot express in this
//! slice is a compile-time [`IrError`] naming the node (never a silent guess):
//! calls, control flow, series/ta, arrays/UDTs, member access, subscripts.
//!
//! Pipeline: `parse` → `lower` (AST → [`Module`], span-preserving) →
//! [`verify`] → `Vm::run`. [`eval_script_ir`] mirrors `eval_script`'s
//! signature so tests can diff the two backends directly.

mod lower;
mod vm;

pub use lower::{lower_script, lower_script_bars};
pub use vm::run;

use crate::ast::{BinOp, CmpOp};
use crate::eval::EvalError;
use crate::lexer::Span;

pub const SPAN_NONE: u32 = u32::MAX;
pub const MAX_STACK: usize = 1024;

/// Maximum number of sweep parameters (`RunState::params`) per module.
pub(crate) const MAX_PARAMS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Push `consts[a]`.
    Const(u32),
    /// Push `locals[a]`.
    Load(u16),
    /// Pop into `locals[a]`.
    Store(u16),
    /// Discard top of stack.
    Pop,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Neg,
    Pos,
    Not,
    Invert,
    /// Pop rhs, lhs; push comparison result. `a` is the index into
    /// `CmpOp` order: 0=Eq 1=NotEq 2=Lt 3=LtE 4=Gt 5=GtE.
    Cmp(u8),
    /// Pop two bools; push `l && r`. Only used to fold compare chains.
    AndBool,
    /// Pop two bools; push `l || r`. Only used to fold compare chains.
    OrBool,
    /// Absolute global read (a = slot index).
    LoadGlobal(u16),
    /// Absolute global write (a = slot index).
    StoreGlobal(u16),
    /// Runtime name lookup: push the slot value if the name is module-global,
    /// else raise `undefined name `x``. a = strings index.
    LoadNamed(u32),
    /// Like `LoadNamed`, but the error is `unknown function `x``
    /// (used when a call's callee is an unresolved bare name).
    LoadFnName(u32),
    /// Push the bound-bit for parameter `a` of the current frame.
    TestBound(u16),
    /// Dynamic call: pop args (in written order), pop callee value; dispatch
    /// on it as a function pointer. a = index into `call_sites`, b = arg count.
    CallDyn(u32, u32), // (call-site index, argc)
    /// Push `Bool(is_na(pop))`.
    IsNa,
    /// Pop a value; push `Int` when it is a NaN-free float with zero fraction
    /// (|v| < 2^63), else push the value unchanged.
    MakeNumber,
    /// Pop (subject, pattern); push the PYNE match result (na≡na matches).
    Match,
    /// Duplicate the top of the stack.
    Dup,
    /// Abort execution with the string in `strings[a]` as the error message.
    Trap,
    /// Push `Value::Builtin` for the bare global builtin named by string `a`
    /// ("na" / "nz" / "int" / "float" / "bool" / "string" / "iff"); anything
    /// else traps (lowering never emits it).
    LoadBuiltin(u32),
    /// Push the result of resolving attribute `a` (string index) on the
    /// receiver (popped): namespace member lookup, `array.copy` bound
    /// builtin, `type.new` passthrough. Sets the full `Value` a member
    /// expression evaluates to.
    GetAttr(u32),
    /// Pop (idx, arr, value); store `value` at `idx` in `arr`; push `value`.
    /// Indexing semantics mirror the interpreter (`index_value` + wrap,
    /// pad-with-na on growth, 100k cap, negative-beyond-start no-op).
    ArraySet,
    /// Pop a value; push a snapshot of it for `for … in`: an array is cloned,
    /// a map is cloned with its insertion-ordered entries, and `Na` passes
    /// through. `a` is the loop target shape: 0 = single name, 1 = `[k, v]`.
    /// A single-name target over a map traps (maps require the pair form);
    /// any other type traps.
    ForInSnapshot(u8),
    /// Pop an array/map snapshot; push its length (`Na` for `na`). Used by the
    /// `for … in` loop header in place of [`Op::ArrayLen`].
    ForInLen,
    /// Pop (index, snapshot); push one loop binding selected by `a`:
    /// 0 = single-name value (array element; a map traps), 1 = pair first
    /// (array index / map key), 2 = pair second (array element / map value).
    /// `na` or an out-of-range index yields `na`.
    ForInBind(u8),
    /// Push `Value::Function` for function `a` (a fresh Rc clone of the stored proto).
    FunctionValue(u32),
    /// Push `Value::Type` for declared type `a` (index into `Module.types`).
    TypeValue(u32),
    /// Pop N field values (declaration order), build the `UdtInstance` for
    /// type `a` (index into `Module.types`), push it.
    MakeObject(u32),
    /// Pop N member values (declaration order), build the enum value for
    /// enum `a` (index into `Module.enums`), push it. Enum values share the
    /// UDT instance representation (name + ordered fields) so `Enum.Member`
    /// resolves through the ordinary attribute path.
    MakeEnum(u32),
    /// Pop (value, receiver); set field `a` (string index) on the receiver.
    /// Non-UDT receiver / missing field are runtime errors. Pushes the value
    /// back (statement value).
    SetField(u32),
    /// `a`/`b` encode (span index, slot: bit31 = frame-local, low 31 bits = index).
    /// var/varip: write the slot's scalar snapshot to the run's persist
    /// map under `spans[a].start` and remember slot → key for store-through.
    /// A slot holding a tracked history view (int/float/bool/na var) keeps
    /// the view; only untracked slots are rewritten to the snapshot.
    PersistDefine,
    /// Push Bool(true) if the persist map has an entry for `spans[a].start`.
    PersistCheck(u32),
    /// Push the persisted value for `spans[a].start` (assume it exists).
    PersistTake(u32),
    /// Begin a short-circuit `and`/`or` fold: clear the VM's series/na flags.
    BoolChainStart,
    /// `and` operand: pop `v`; set the chain's `saw_series` flag when `v` is a
    /// series; jump to `a` (decisive-fold block) when `v` is decisively falsy.
    /// A series whose current value is NaN is never decisive.
    BoolAndJump,
    /// `or` operand: pop `v`; set the chain's `saw_series` flag when `v` is a
    /// series; jump to `a` (decisive-fold block) when `v` is truthy.
    BoolOrJump,
    /// End of a short-circuit fold. `a` bit0 = 1 for `or` (0 for `and`);
    /// `a` bits 1..=2: 0 = no operand was decisive, 1 = decisive-true, 2 = decisive-false.
    /// Pushes the folded value: a series when any operand was one, else a Bool.
    BoolFold(u8),
    /// Ternary conditional jump that keeps the operand's series-ness on the
    /// stack as a mark slot (`Bool(true)` when the test was a series): pop the
    /// test `v`, push the mark, jump to `a` when `v` is falsy. Balanced against
    /// [`Op::SeriesWrap`], which is emitted at the join point.
    MarkedJumpIfFalse,
    /// Pop the branch value, then pop the mark pushed by [`Op::MarkedJumpIfFalse`].
    /// If the mark says the test was a series and the branch value is not a
    /// series, wrap it in a fresh series at this site (Pine: a conditional
    /// with a series test is a series). Pushes the (possibly wrapped) value.
    SeriesWrap,
    /// Track a simple-name binding as an int/float/bool scalar series with
    /// bar history (Pine: all values are series). `a` indexes the span of the
    /// binding statement (span start keys the per-variable history buffer);
    /// `b` encodes the target slot like `PersistDefine` (bit31 = frame-local,
    /// else global slot index). `c` bit 0 = `no_start` (augmented assignment:
    /// write through only, never start tracking); `c` bit 1 = the binding is
    /// a `var`/`varip` declaration (history is keyed by the declaration span,
    /// `na` may start tracking, and the persisted map is consulted even
    /// before `PersistDefine` runs). Pops the value; pushes the value bound
    /// onward: a series view over the variable's history buffer when the
    /// value is scalar-storable or the variable is already tracked, else the
    /// value unchanged. A binding becomes tracked when an `Int`/`Float`/`Bool`
    /// (or, for `var`/`varip`, also `na`) is stored; tracked variables write
    /// through on every store.
    TrackBind,
    /// Record an `export` declaration (`a` = kind: 0=function, 1=type, 2=variable;
    /// `b` indexes the name in strings). De-duplicates like the interpreter.
    RecordExport(u8, u32),
    /// Resolve and load the library described by `imports[a]` (see
    /// [`Module::imports`]) and push the resulting `Value::Library`. The
    /// alias binding itself is emitted by the lowering (global/local slot
    /// store) right after this instruction.
    Import(u32),
    /// Build a tuple/array value from N values on the stack (oldest first).
    MakeArray(u16),
    /// Push array length; trap if not an array. a = message string index.
    ArrayLen(u32),
    /// Pop (index) and array; push element at index (na when out of range).
    ArrayIdx,
    /// Pop array; verify a = expected element count for destructuring, else trap a = message suffix.
    DestructureCheck(u16),
    /// Jump to `a` (target index).
    Jump,
    /// Pop; jump to `a` if falsy.
    JumpIfFalse,
    /// Pop; jump to `a` if truthy.
    JumpIfTrue,
    /// Fused `ta.sma` step: operand `a` = integer length (>= 1). Pops the
    /// source series/scalar, pushes the SMA value for this bar. Identical
    /// semantics to the generic `CallDyn` path (same `TaState::Sma`, same
    /// memo slot, same NaN warm-up); lowered only from an exact pattern:
    /// `ta.sma(src, <const int len>)` with positional args.
    TaSma,
    /// Fused `ta.ema` (length in `a`, same rules as `TaSma`).
    TaEma,
    /// Fused `ta.rsi` (length in `a`, same rules as `TaSma`).
    TaRsi,
    /// Fused `ta.crossover(a, b)`: pops two args (b on top), pushes Bool.
    TaCrossover,
    /// Fused `ta.crossunder(a, b)`: pops two args (b on top), pushes Bool.
    TaCrossunder,
    /// `ta.sma` with the window length taken from the **stack** (f64 on
    /// top; truncated toward zero, clamped to `1..=4096`). Pops `len`, then
    /// the source; pushes the SMA value. Emitted only by sweep-parameter
    /// modules ([`crate::specialize::specialize_inputs_dynamic`]); a static
    /// `TaSma` remains the fused default.
    TaSmaDyn,
    /// Push the sweep parameter in slot `a` (f64 from `RunState::params`).
    /// Only present in sweep-parameter modules; the VM refuses to run them.
    LoadParam(u32),
    /// End of program. VM returns the top of stack, or na if empty.
    Halt,
}

impl Op {
    pub(crate) fn binop_tag(&self) -> Option<BinOp> {
        match self {
            Op::Add => Some(BinOp::Add),
            Op::Sub => Some(BinOp::Sub),
            Op::Mul => Some(BinOp::Mult),
            Op::Div => Some(BinOp::Div),
            Op::Mod => Some(BinOp::Mod),
            Op::BitAnd => Some(BinOp::BitAnd),
            Op::BitOr => Some(BinOp::BitOr),
            Op::BitXor => Some(BinOp::BitXor),
            Op::Shl => Some(BinOp::LShift),
            Op::Shr => Some(BinOp::RShift),
            _ => None,
        }
    }
    pub(crate) fn cmp_tag(&self) -> Option<CmpOp> {
        match self {
            Op::Cmp(0) => Some(CmpOp::Eq),
            Op::Cmp(1) => Some(CmpOp::NotEq),
            Op::Cmp(2) => Some(CmpOp::Lt),
            Op::Cmp(3) => Some(CmpOp::LtE),
            Op::Cmp(4) => Some(CmpOp::Gt),
            Op::Cmp(5) => Some(CmpOp::GtE),
            _ => None,
        }
    }
    fn stack_delta(&self) -> i32 {
        match self {
            Op::Const(_) | Op::Load(_) => 1,
            Op::Store(_) | Op::Pop | Op::JumpIfFalse | Op::JumpIfTrue => -1,
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Mod
            | Op::BitAnd
            | Op::BitOr
            | Op::BitXor
            | Op::Shl
            | Op::Shr
            | Op::Cmp(_)
            | Op::AndBool
            | Op::OrBool => -1,
            Op::Neg | Op::Pos | Op::Not | Op::Invert => 0,
            Op::IsNa => 0,
            Op::MakeNumber => 0,
            Op::Match => -1,
            Op::Trap => 0, // never falls through; stack unchanged for the verifier
            Op::Dup => 1,
            Op::TestBound(_) => 1,
            Op::LoadGlobal(_) | Op::LoadFnName(_) | Op::LoadNamed(_) => 1,
            Op::StoreGlobal(_) => -1,
            Op::FunctionValue(_) | Op::LoadBuiltin(_) | Op::TypeValue(_) => 1,
            Op::MakeObject(_) => 1, // provisional; verifier adjusts by field count
            Op::MakeEnum(_) => 1,   // provisional; verifier adjusts by member count
            Op::SetField(_) => -1,
            Op::PersistDefine => 0,
            Op::PersistCheck(_) | Op::PersistTake(_) => 1,
            Op::BoolChainStart | Op::RecordExport(_, _) => 0,
            Op::Import(_) => 1,
            Op::BoolFold(_) => 1,
            Op::BoolAndJump | Op::BoolOrJump => -1,
            Op::MarkedJumpIfFalse => 0,
            Op::SeriesWrap => -1,
            Op::TrackBind => 0,
            Op::GetAttr(_) => 0,
            Op::ArraySet => -2,
            Op::ForInSnapshot(_) => 0,
            Op::ForInLen => 0,
            Op::ForInBind(_) => -1,
            Op::MakeArray(n) => 1 - (*n as i32),
            Op::ArrayLen(_) => 0,
            Op::ArrayIdx => -1,
            Op::DestructureCheck(_) => 0,
            Op::CallDyn(_, argc) => -(*argc as i32), // pops argc args + callee, pushes result
            Op::TaSma | Op::TaEma | Op::TaRsi => 0,
            Op::TaSmaDyn => -1,
            Op::LoadParam(_) => 1,
            Op::TaCrossover | Op::TaCrossunder => -1,
            Op::Jump | Op::Halt => 0,
        }
    }
}

/// A parameter of an IR function. `has_default` means the callee may skip it
/// at binding time (default expression lives in the callee's prologue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuncParam {
    pub name: String,
    pub has_default: bool,
}

/// One argument at a call site: positional (written order) or named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgBinding {
    Positional,
    /// Index into `Module::strings`.
    Named(u32),
}

/// A compiled (non-script) function.
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub code: Vec<Instr>,
    pub n_slots: u16,
    pub n_params: u16,
    pub params: Vec<FuncParam>,
    pub span: Span,
    /// Back-reference to the AST node this was compiled from; used as the
    /// identity for dynamic dispatch (`Value::Function` carries the same Rc).
    pub proto: std::rc::Rc<crate::ast::FunctionDef>,
    /// True for the synthetic constructors of UDTs; changes argument-error
    /// wording ("field argument(s)", "for type `T`") and skips the
    /// missing-required check (absent fields stay `na`).
    pub is_ctor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instr {
    pub op: Op,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub span: u32,
}

/// A declared UDT: fields in declaration order, the synthetic constructor's
/// function index, and the type's name (for error messages).
#[derive(Clone, Debug)]
pub struct TypeInfo {
    pub name: String,
    pub fields: Vec<String>,
    pub ctor: u32,
    /// Keeps the source TypeDef alive for `Value::Type` identity.
    pub td: std::rc::Rc<crate::ast::TypeDef>,
}

/// A declared enum: its name and member names in declaration order. The VM
/// builds a `Value::Object` from the member values; no constructor exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumInfo {
    pub name: String,
    pub members: Vec<String>,
}

/// Compiled script: constants, span table, code, tables of functions/globals.
/// Instruction indices (jump targets, const/slot/span indices) are all u32;
/// nothing points outside these vectors.
///
/// Frames: the script body is frame 0. Globals live in slots `0..n_globals`;
/// each call allocates a fresh region of `Function::n_slots` Na-initialized
/// slots and truncates it on return, so recursion is fine. Globals resolve
/// via `LoadGlobal`/`StoreGlobal` (absolute); locals via `Load`/`Store`
/// (frame-relative).
#[derive(Clone, Debug, Default)]
pub struct Module {
    pub consts: Vec<crate::eval::Value>,
    /// String table for `LoadNamed`/`LoadFnName` and `Trap` payloads.
    pub strings: Vec<String>,
    pub spans: Vec<Span>,
    /// Per-span state slot for ta sites (`site_ta[i]` = slot for a call at
    /// span `i`; dense, unique per distinct `span.start`).
    pub site_ta: Vec<u32>,
    /// Per-span state slot for series sites (unique per distinct
    /// `(start, end)`). Both tables are indexed by span index; `None`/sentinel
    /// values never occur (every span gets a slot).
    pub site_series: Vec<u32>,
    /// The script body (frame 0).
    pub code: Vec<Instr>,
    /// Called functions. Call target is dynamic (value-based dispatch), so no
    /// instruction carries a function index.
    pub functions: Vec<Function>,
    /// Declared UDTs (registration order).
    pub types: Vec<TypeInfo>,
    /// Declared enums (registration order).
    pub enums: Vec<EnumInfo>,
    /// Top-level method definitions (registered at script scope only).
    pub methods: Vec<std::rc::Rc<crate::ast::FunctionDef>>,
    /// One entry per `CallDyn` instruction: the argument descriptors in
    /// written order.
    pub call_sites: Vec<Vec<ArgBinding>>,
    /// Top-level names bound to absolute slots (`0..n_globals`).
    pub globals: Vec<(String, u16)>,
    /// Number of leading slots reserved for globals.
    pub n_globals: u16,
    /// Local-slot count of the script frame.
    pub n_slots: u16,
    /// `import` declarations lowered from the script, addressed by
    /// [`Op::Import`]. The VM resolves and loads these on execution.
    pub imports: Vec<ImportSpec>,
}

/// One `import namespace/name/version [as alias]` declaration, in source
/// order of the `Op::Import` instructions. `alias` is informational for the
/// VM (binding happens via ordinary store ops); error messages use it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSpec {
    pub namespace: String,
    pub name: String,
    pub version: i64,
    pub alias: String,
}

impl Module {
    /// Index of the compiled function whose proto Rc matches `f` (for dynamic
    /// dispatch through `Value::Function`).
    pub(crate) fn fn_index(&self, f: &std::rc::Rc<crate::ast::FunctionDef>) -> Option<usize> {
        self.functions
            .iter()
            .position(|g| std::rc::Rc::ptr_eq(&g.proto, f) || *g.proto == **f)
    }

    /// Global-slot lookup used by `LoadNamed`/`LoadFnName`.
    pub(crate) fn fn_lookup(&self, name: &str) -> Option<u16> {
        self.globals
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, slot)| *slot)
    }
}

/// A lowering or verification failure. Always carries the source span when known.
#[derive(Debug)]
pub struct IrError {
    pub message: String,
    pub span: Option<Span>,
}

impl IrError {
    pub(crate) fn new(span: Option<Span>, message: impl Into<String>) -> Self {
        IrError {
            message: message.into(),
            span,
        }
    }
}

impl std::fmt::Display for IrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.span {
            Some(s) => write!(f, "{} (line {}, col {})", self.message, s.line, s.column),
            None => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for IrError {}

impl From<IrError> for EvalError {
    fn from(e: IrError) -> Self {
        EvalError {
            message: e.message,
            span: e.span,
        }
    }
}

/// Verify a compiled module. Errors on: missing spans, out-of-range const/slot/
/// string indices, jumps out of range, stack underflow/overflow, and
/// inconsistent stack depth at control-flow joins.
pub fn verify(m: &Module) -> Result<(), IrError> {
    if m.site_ta.len() != m.spans.len() || m.site_series.len() != m.spans.len() {
        return Err(IrError::new(
            None,
            format!(
                "site tables length mismatch (spans {}, site_ta {}, site_series {})",
                m.spans.len(),
                m.site_ta.len(),
                m.site_series.len()
            ),
        ));
    }
    verify_fragment(m, &m.code, m.n_slots, u16::MAX, "script")?;
    for f in m.functions.iter() {
        verify_fragment(
            m,
            &f.code,
            f.n_slots,
            f.n_params,
            &format!("function `{}`", f.name),
        )?;
    }
    Ok(())
}

fn verify_fragment(
    m: &Module,
    code: &[Instr],
    n_slots: u16,
    n_params: u16,
    what: &str,
) -> Result<(), IrError> {
    let n = code.len();
    // Pass 1: local checks (operand ranges, spans present).
    for (i, ins) in code.iter().enumerate() {
        if ins.span == SPAN_NONE || ins.span as usize >= m.spans.len() {
            return Err(IrError::new(
                None,
                format!("{what} instruction {i} has no source span"),
            ));
        }
        let span = m.spans[ins.span as usize];
        match ins.op {
            Op::Const(k) if k as usize >= m.consts.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("const index {k} out of range"),
                ));
            }
            Op::Load(s) | Op::Store(s) if s as usize >= n_slots as usize => {
                return Err(IrError::new(
                    Some(span),
                    format!("slot {s} out of range (have {})", n_slots),
                ));
            }
            Op::LoadNamed(s) if s as usize >= m.strings.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("string index {s} out of range"),
                ));
            }
            Op::Jump
            | Op::JumpIfFalse
            | Op::JumpIfTrue
            | Op::BoolAndJump
            | Op::BoolOrJump
            | Op::MarkedJumpIfFalse => {
                let t = ins.a as usize;
                if t > n {
                    return Err(IrError::new(
                        Some(span),
                        format!("jump target {t} out of range (code len {n})"),
                    ));
                }
            }
            Op::PersistDefine | Op::TrackBind if ins.a as usize >= m.spans.len() => {
                return Err(IrError::new(Some(span), "span index out of range"));
            }
            Op::TaSma | Op::TaEma | Op::TaRsi if ins.a == 0 => {
                return Err(IrError::new(
                    Some(span),
                    "ta length operand must be >= 1".to_string(),
                ));
            }
            Op::LoadParam(slot) if (slot as usize) >= MAX_PARAMS as usize => {
                return Err(IrError::new(
                    Some(span),
                    format!("sweep parameter slot {slot} exceeds the limit of {MAX_PARAMS}"),
                ));
            }
            Op::PersistCheck(a) | Op::PersistTake(a) if a as usize >= m.spans.len() => {
                return Err(IrError::new(Some(span), "persist span index out of range"));
            }
            Op::PersistCheck(_) | Op::PersistTake(_) => {}
            Op::RecordExport(_, b) if b as usize >= m.strings.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("export name string index {b} out of range"),
                ));
            }
            Op::Import(i) if i as usize >= m.imports.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("import index {i} out of range (have {})", m.imports.len()),
                ));
            }
            Op::Trap
            | Op::LoadFnName(_)
            | Op::LoadNamed(_)
            | Op::GetAttr(_)
            | Op::LoadBuiltin(_)
            | Op::SetField(_)
                if ins.a as usize >= m.strings.len() =>
            {
                return Err(IrError::new(
                    Some(span),
                    format!("string index {} out of range", ins.a),
                ));
            }
            Op::LoadGlobal(s) | Op::StoreGlobal(s) if s as usize >= m.n_globals as usize => {
                return Err(IrError::new(
                    Some(span),
                    format!("global slot {s} out of range (have {})", m.n_globals),
                ));
            }
            Op::TypeValue(t) | Op::MakeObject(t) if t as usize >= m.types.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("type index {t} out of range (have {})", m.types.len()),
                ));
            }
            Op::MakeEnum(t) if t as usize >= m.enums.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!("enum index {t} out of range (have {})", m.enums.len()),
                ));
            }
            Op::FunctionValue(i) if i as usize >= m.functions.len() => {
                return Err(IrError::new(
                    Some(span),
                    format!(
                        "function index {i} out of range (have {})",
                        m.functions.len()
                    ),
                ));
            }
            Op::CallDyn(_, _) => {
                if ins.a as usize >= m.call_sites.len() {
                    return Err(IrError::new(
                        Some(span),
                        format!("call site {} out of range", ins.a),
                    ));
                }
                let argc = ins.b as usize;
                let site = &m.call_sites[ins.a as usize];
                if site.len() != argc {
                    return Err(IrError::new(
                        Some(span),
                        format!(
                            "call site {} has {} arg descriptors, op says {}",
                            ins.a,
                            site.len(),
                            argc
                        ),
                    ));
                }
                for arg in site {
                    if let ArgBinding::Named(i) = arg {
                        if *i as usize >= m.strings.len() {
                            return Err(IrError::new(
                                Some(span),
                                format!("named-arg string index {i} out of range"),
                            ));
                        }
                    }
                }
            }
            Op::TestBound(p) if n_params != u16::MAX && (p as usize) >= n_params as usize => {
                return Err(IrError::new(
                    Some(span),
                    format!(
                        "testbound parameter {p} out of range (function has {n_params} params)"
                    ),
                ));
            }
            _ => {}
        }
    }
    // Pass 2: dataflow for stack depth (handles jumps to shared targets).
    let mut depth: Vec<Option<i64>> = vec![None; n];
    let mut work: Vec<usize> = vec![0];
    // Instruction 0 entry depth 0; every other block is reached only via jumps/fallthrough.
    depth[0] = Some(0);
    while let Some(pc) = work.pop() {
        let d = match depth[pc] {
            Some(d) => d,
            None => continue,
        };
        let ins = &code[pc];
        let span = m.spans[ins.span as usize];
        let delta: i64 = match ins.op {
            Op::MakeObject(t) => {
                let fields = m
                    .types
                    .get(t as usize)
                    .map(|ty| ty.fields.len())
                    .ok_or_else(|| {
                        IrError::new(
                            Some(span),
                            format!("type index {t} out of range (have {})", m.types.len()),
                        )
                    })?;
                1 - fields as i64
            }
            Op::MakeEnum(t) => {
                let members = m
                    .enums
                    .get(t as usize)
                    .map(|e| e.members.len())
                    .ok_or_else(|| {
                        IrError::new(
                            Some(span),
                            format!("enum index {t} out of range (have {})", m.enums.len()),
                        )
                    })?;
                1 - members as i64
            }
            _ => ins.op.stack_delta() as i64,
        };
        let d2 = d + delta;
        if d2 < 0 {
            return Err(IrError::new(
                Some(span),
                format!("stack underflow at instruction {pc}"),
            ));
        }
        if d2 > MAX_STACK as i64 {
            return Err(IrError::new(
                Some(span),
                format!("stack overflow at instruction {pc}"),
            ));
        }
        let mut succ = [usize::MAX; 2];
        let mut nsucc = 0usize;
        match ins.op {
            Op::Jump => {
                succ[0] = ins.a as usize;
                nsucc = 1;
            }
            Op::Trap => {}
            Op::JumpIfFalse
            | Op::JumpIfTrue
            | Op::BoolAndJump
            | Op::BoolOrJump
            | Op::MarkedJumpIfFalse => {
                succ[0] = ins.a as usize;
                if pc + 1 < n {
                    succ[1] = pc + 1;
                    nsucc = 2;
                } else {
                    nsucc = 1;
                }
            }
            Op::Halt => {}
            _ => {
                if pc + 1 < n {
                    succ[0] = pc + 1;
                    nsucc = 1;
                }
            }
        }
        for &t in &succ[..nsucc] {
            if t == n {
                continue; // jump to end-of-code: empty successor, nothing to check
            }
            match depth[t] {
                None => {
                    depth[t] = Some(d2);
                    work.push(t);
                }
                Some(prev) => {
                    if prev != d2 {
                        return Err(IrError::new(
                            Some(span),
                            format!("inconsistent stack depth at instruction {t}: {prev} vs {d2}"),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Evaluate a whole script through the IR. Mirrors `eval::eval_script`.
pub fn eval_script_ir(script: &crate::ast::Script) -> Result<crate::eval::Value, EvalError> {
    eval_script_ir_with_options(script, &crate::eval::EvalOptions::default())
}

/// [`eval_script_ir`] with explicit [`crate::eval::EvalOptions`]
/// (library search paths for `import`).
pub fn eval_script_ir_with_options(
    script: &crate::ast::Script,
    options: &crate::eval::EvalOptions,
) -> Result<crate::eval::Value, EvalError> {
    let module = lower_script(script).map_err(EvalError::from)?;
    verify(&module).map_err(EvalError::from)?;
    crate::ir::vm::run_with_options(&module, options)
}

/// Evaluate a single expression through the IR. The `env` parameter is accepted
/// for symmetry with `eval::eval_expr`; the scalar IR is single-frame and does
/// not read it (fresh globals each call).
pub fn eval_expr_ir(
    expr: &crate::ast::Expr,
    _env: &mut crate::eval::Env,
) -> Result<crate::eval::Value, EvalError> {
    let script = crate::ast::Script {
        body: vec![crate::ast::Stmt::Expr(crate::ast::ExprStmt {
            value: expr.clone(),
            span: expr.span(),
        })],
        annotations: Vec::new(),
    };
    eval_script_ir(&script)
}

/// Run a script once per bar through the IR, mirroring
/// [`crate::eval::eval_bars_full`] with the default daily timeframe.
/// Values are `na`-unboxed per bar; plots/library/exports/lines/labels/tables are
/// collected from the run's shared `BarSession`.
pub fn eval_bars_ir(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
) -> Result<crate::eval::EvalOutput, EvalError> {
    eval_bars_ir_with_timeframe(script, bars, "D")
}

/// [`eval_bars_ir`] with explicit [`crate::eval::EvalOptions`]
/// (library search paths for `import`).
pub fn eval_bars_ir_with_options(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    options: &crate::eval::EvalOptions,
) -> Result<crate::eval::EvalOutput, EvalError> {
    eval_bars_ir_with_timeframe_and_options(script, bars, "D", options)
}

/// [`eval_bars_ir`] with an explicit chart timeframe (`timeframe.period`),
/// e.g. `"D"`, `"4H"`, `"15"`, `"1S"`, `"W"`, `"M"` — empty → `"D"`.
pub fn eval_bars_ir_with_timeframe(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    timeframe: &str,
) -> Result<crate::eval::EvalOutput, EvalError> {
    eval_bars_ir_with_timeframe_and_options(
        script,
        bars,
        timeframe,
        &crate::eval::EvalOptions::default(),
    )
}

/// [`eval_bars_ir`] with an explicit timeframe **and**
/// [`crate::eval::EvalOptions`] (library search paths).
pub fn eval_bars_ir_with_timeframe_and_options(
    script: &crate::ast::Script,
    bars: &[crate::eval::Bar],
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Result<crate::eval::EvalOutput, EvalError> {
    let timeframe = crate::eval::normalize_timeframe(timeframe);
    let module = lower::lower_script_bars(script).map_err(EvalError::from)?;
    verify(&module).map_err(EvalError::from)?;
    eval_bars_module(&module, bars, &timeframe, options)
}

/// Run an already-lowered, already-verified module across `bars`.
///
/// Split out so benchmarks and allocation tests can time the bar loop with
/// lowering and verification outside the measured region. `module` must
/// come from [`lower_script_bars`] and pass [`verify`]; the verifier is
/// what makes the VM's unchecked indexing sound, so an unverified module
/// has unspecified behavior.
#[doc(hidden)]
pub fn eval_bars_module(
    module: &Module,
    bars: &[crate::eval::Bar],
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Result<crate::eval::EvalOutput, EvalError> {
    match options.backend {
        crate::eval::Backend::Vm => eval_bars_module_vm(module, bars, timeframe, options),
        crate::eval::Backend::Compiled => {
            // Compiled is mandatory: eligibility/JIT failures are hard
            // errors, never a silent fallback (phase 6a §3.6).
            #[cfg(feature = "jit")]
            {
                crate::jit::run_compiled(module, bars, timeframe, options)
            }
            #[cfg(not(feature = "jit"))]
            {
                let _ = (module, bars, timeframe, options);
                Err(EvalError {
                    message: "compiled backend requested (backend=compiled) but this build has no `jit` feature (rebuild with --features jit)".to_string(),
                    span: None,
                })
            }
        }
        crate::eval::Backend::Auto => {
            #[cfg(feature = "jit")]
            {
                match crate::jit::run_compiled(module, bars, timeframe, options) {
                    Ok(out) => {
                        crate::eval::note_compiled_run();
                        return Ok(out);
                    }
                    Err(e) => crate::eval::note_vm_fallback(&e.message),
                }
            }
            #[cfg(not(feature = "jit"))]
            {
                crate::eval::note_vm_fallback("this build has no `jit` feature");
            }
            eval_bars_module_vm(module, bars, timeframe, options)
        }
    }
}

/// The VM implementation of the bar loop. Unchanged by the phase 6b
/// backend work — this is the reference the compiled backend must match.
fn eval_bars_module_vm(
    module: &Module,
    bars: &[crate::eval::Bar],
    timeframe: &str,
    options: &crate::eval::EvalOptions,
) -> Result<crate::eval::EvalOutput, EvalError> {
    let timeframe = crate::eval::normalize_timeframe(timeframe);
    let opens: Vec<f64> = bars.iter().map(|b| b.open).collect();
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();

    let session = std::rc::Rc::new(std::cell::RefCell::new(crate::eval::BarSession::with_seed(
        options.random_seed,
    )));
    // Request provider + chart bars for `request.*` (slice 29c).
    {
        let mut sess = session.borrow_mut();
        sess.request_provider = std::sync::Arc::clone(&options.request_provider);
        sess.footprint_provider = std::sync::Arc::clone(&options.footprint_provider);
        sess.chart_bars = Some(std::rc::Rc::new(bars.to_vec()));
    }
    let import_state = std::rc::Rc::new(std::cell::RefCell::new(crate::library::ImportState::new(
        options.library_paths.clone(),
    )));

    // OHLCV + derived (hl2/hlc3/ohlc4/hlcc4) buffers shared with the per-bar
    // `Value::Series` seeds.
    type Buf = std::rc::Rc<std::cell::RefCell<Vec<crate::eval::Slot>>>;
    let derived_cols: Vec<(&str, Vec<f64>)> = vec![
        ("hl2", bars.iter().map(|b| (b.high + b.low) / 2.0).collect()),
        (
            "hlc3",
            bars.iter()
                .map(|b| (b.high + b.low + b.close) / 3.0)
                .collect(),
        ),
        (
            "ohlc4",
            bars.iter()
                .map(|b| (b.open + b.high + b.low + b.close) / 4.0)
                .collect(),
        ),
        (
            "hlcc4",
            bars.iter()
                .map(|b| (b.high + b.low + b.close + b.close) / 4.0)
                .collect(),
        ),
    ];
    let derived: Vec<(&str, Buf, Vec<f64>)> = derived_cols
        .into_iter()
        .map(|(n, col)| {
            (
                n,
                std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
                col,
            )
        })
        .collect();
    let mut ohlcv: Vec<(&str, Buf, &[f64])> = vec![
        (
            "open",
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
            &opens,
        ),
        (
            "high",
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
            &highs,
        ),
        (
            "low",
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
            &lows,
        ),
        (
            "close",
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
            &closes,
        ),
        (
            "volume",
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
            &volumes,
        ),
    ];
    // `time`/`bar_index` are full-history Int series like the OHLCV buffers
    // (slice 14a): slots from `GLOBAL_SEEDS` are re-seeded below with a
    // per-bar Series view so `time[1]`/`bar_index[1]` read prior bars.
    // Headless mode (`GLOBAL_SEEDS` placeholders) keeps scalar Int(0) seeds.
    let time_buf: Buf = std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len())));
    let bar_index_buf: Buf =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len())));
    let intrinsic_bufs: Vec<Buf> = crate::eval::time_intrinsics::NAMES
        .iter()
        .map(|_| std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))))
        .collect();
    // Host columns (pynescript `host_columns.py`): resolved per bar up
    // front (aggressor gating needs the chart timeframe; bid/ask carry).
    let host_slots = crate::eval::host_columns::resolve(bars, &timeframe);
    let host_bufs: Vec<Buf> = (0..3)
        .map(|_| std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))))
        .collect();
    let run_now = crate::eval::time_intrinsics::now_secs();
    let bar_times: Vec<i64> = bars.iter().map(|b| b.time).collect();

    // Slot indices of the bar seeds in this module.
    let seed_slot = |name: &str| -> u16 {
        module
            .globals
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| *s)
            .expect("bar seed present")
    };

    // The 13 seed values (OHLCV + derived + time/bar_index) are identical on
    // every bar — the underlying buffers persist and are filled in place —
    // so build the `Value`s once and reuse them for the env and the VM seeds.
    let seed_values: Vec<crate::eval::Value> = ohlcv
        .iter()
        .map(|(_, buf, _)| {
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(buf)))
        })
        .chain(derived.iter().map(|(_, buf, _)| {
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(buf)))
        }))
        .chain([
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(
                &time_buf,
            ))),
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(
                &bar_index_buf,
            ))),
        ])
        .chain(intrinsic_bufs.iter().map(|buf| {
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(buf)))
        }))
        .chain(host_bufs.iter().map(|buf| {
            crate::eval::Value::Series(crate::eval::Series::from_buf(std::rc::Rc::clone(buf)))
        }))
        .collect();
    let seed_names: Vec<&str> = [
        "open",
        "high",
        "low",
        "close",
        "volume",
        "hl2",
        "hlc3",
        "ohlc4",
        "hlcc4",
        "time",
        "bar_index",
    ]
    .into_iter()
    .chain(crate::eval::time_intrinsics::NAMES.iter().copied())
    .chain(crate::eval::host_columns::HOST_COLUMN_NAMES.iter().copied())
    .collect();
    let seeds: Vec<(u16, crate::eval::Value)> = seed_names
        .iter()
        .zip(seed_values.iter())
        .map(|(name, v)| (seed_slot(name), v.clone()))
        .collect();

    // One environment, created once: the script VM never reads env globals
    // (it has its own slots) — env only carries the session, bar metadata and
    // the `close` handle used by `input.*` defaults. Seed names are defined
    // once; `set_bar_position` updates the bar index/time in place per bar.
    let mut env = crate::eval::Env::new();
    env.set_random_seed(options.random_seed);
    env.set_input_overrides(std::rc::Rc::new(options.input_overrides.clone()));
    env.set_session(std::rc::Rc::clone(&session));
    env.set_import_state(std::rc::Rc::clone(&import_state));
    env.set_bar_meta(crate::eval::BarMeta::new(0, bars.len(), &timeframe, None));
    for (name, v) in seed_names.iter().zip(seed_values.iter()) {
        env.define(name, v.clone());
    }

    // Pre-size the strategy buffers (per-bar series + equity curve).
    {
        let mut sess = session.borrow_mut();
        sess.strategy.presize(bars.len());
    }

    // One VM context for the whole run; per-bar state is reset, not
    // re-allocated.
    let mut vm = crate::ir::vm::Vm::new(module, Some(&seeds));

    let mut values = Vec::with_capacity(bars.len());
    for (i, _bar) in bars.iter().enumerate() {
        // Pad every live series site buffer so skipped sites read as na.
        session.borrow_mut().pad_series_sites(i);

        for (_, buf, column) in ohlcv.iter_mut() {
            buf.borrow_mut().push(crate::eval::Slot::Float(column[i]));
        }
        for (_, buf, column) in derived.iter() {
            buf.borrow_mut().push(crate::eval::Slot::Float(column[i]));
        }
        time_buf
            .borrow_mut()
            .push(crate::eval::Slot::Int(bars[i].time));
        bar_index_buf
            .borrow_mut()
            .push(crate::eval::Slot::Int(i as i64));
        {
            let vals = crate::eval::time_intrinsics::values(i, &bar_times, run_now);
            for (buf, v) in intrinsic_bufs.iter().zip(vals) {
                buf.borrow_mut().push(crate::eval::Slot::Int(v));
            }
        }
        host_bufs[0].borrow_mut().push(host_slots.aggressor_side[i]);
        host_bufs[1].borrow_mut().push(host_slots.bid[i]);
        host_bufs[2].borrow_mut().push(host_slots.ask[i]);

        // Strategy: fill pending market orders at this bar's open, then
        // push the per-bar strategy series before the body runs.
        {
            let mut sess = session.borrow_mut();
            sess.strategy.begin_bar(
                i,
                bars[i].time,
                bars[i].open,
                bars[i].high,
                bars[i].low,
                bars[i].close,
            );
        }
        env.set_bar_position(i, if i > 0 { Some(bars[i - 1].time) } else { None });

        let v = vm.run_bar(i, &mut env).map_err(|e| EvalError {
            message: format!("bar {i}: {}", e.message),
            span: e.span,
        })?;
        {
            let mut sess = session.borrow_mut();
            sess.strategy.end_bar(bars[i].close);
        }
        values.push(crate::eval::unbox_series(v));
    }

    Ok(crate::eval::finish_session(session, values))
}
