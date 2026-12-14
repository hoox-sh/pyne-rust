// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! AST → IR lowering (scalar + control flow, slice 5c).
//!
//! Deliberate exclusions (all reported as span-carrying `IrError`s naming the
//! node, never silently): calls, series/ta, subscripts, attribute access,
//! tuples/destructuring, UDTs, imports, `export`.
//!
//! Slot discipline: slots are allocated per binding (`declare` reuses a slot
//! only for a re-declaration in the same scope). `Scoped` stack of scope maps
//! implements block scoping: blocks run in a fresh scope, names bound inside
//! do not escape it. The VM's flat slot array is written directly; dead slots
//! from ended scopes are simply never read again.
//!
//! Statement discipline: every statement leaves exactly one value on the
//! stack; non-final statements in a block get a `Pop`. Loops store the body's
//! last value in a scratch slot and reload it at the exit label so all exit
//! paths (normal fall-through, `break`) arrive at the join at the same depth.
//! `if`/`switch`/`once` blocks each leave exactly one value on the stack.

use super::{Instr, IrError, Module, Op};
use crate::ast::{BinOp, BoolOp, CmpOp, Constant, ConstantValue, Expr, Script, Stmt, UnaryOp};
use crate::eval::Value;
use crate::lexer::Span;
use std::collections::HashMap;

/// Names seeded into the VM's globals, mirroring `Env::new`. `time`/`bar_index`
/// are `0` in headless single-shot mode, exactly like `eval_script`; the bar
/// driver re-seeds those slots as full-history Int series on every bar.
pub(crate) const GLOBAL_SEEDS: &[(&str, Value)] = &[
    ("na", Value::Na),
    ("math", Value::Namespace("math")),
    ("str", Value::Namespace("str")),
    ("input", Value::Namespace("input")),
    ("array", Value::Namespace("array")),
    ("map", Value::Namespace("map")),
    ("matrix", Value::Namespace("matrix")),
    ("barstate", Value::Namespace("barstate")),
    ("timeframe", Value::Namespace("timeframe")),
    ("ta", Value::Namespace("ta")),
    ("ticker", Value::Namespace("ticker")),
    ("request", Value::Namespace("request")),
    ("alert", Value::Namespace("alert")),
    ("log", Value::Namespace("log")),
    ("footprint", Value::Namespace("footprint")),
    ("volume_row", Value::Namespace("volume_row")),
    ("time", Value::Int(0)),
    ("bar_index", Value::Int(0)),
    ("color", Value::Namespace("color")),
    ("format", Value::Namespace("format")),
    ("currency", Value::Namespace("currency")),
    ("strategy", Value::Namespace("strategy")),
    ("syminfo", Value::Namespace("syminfo")),
    ("plot", Value::Namespace("plot")),
    ("hline", Value::Namespace("hline")),
    ("shape", Value::Namespace("shape")),
    ("location", Value::Namespace("location")),
    ("size", Value::Namespace("size")),
    ("text", Value::Namespace("text")),
    ("display", Value::Namespace("display")),
    ("xloc", Value::Namespace("xloc")),
    ("extend", Value::Namespace("extend")),
    ("line", Value::Namespace("line")),
    ("label", Value::Namespace("label")),
    ("table", Value::Namespace("table")),
    ("box", Value::Namespace("box")),
    ("polyline", Value::Namespace("polyline")),
    ("linefill", Value::Namespace("linefill")),
    ("chart", Value::Namespace("chart")),
    ("aggressor", Value::Namespace("aggressor")),
    ("position", Value::Namespace("position")),
    ("yloc", Value::Namespace("yloc")),
    ("runtime", Value::Namespace("runtime")),
    // Bare v6 time intrinsics (slice 29b): re-seeded per bar by the IR driver
    // from `time_intrinsics::values`; headless mode keeps Int(0) placeholders.
    ("timenow", Value::Int(0)),
    ("time_close", Value::Int(0)),
    ("time_tradingday", Value::Int(0)),
    ("year", Value::Int(0)),
    ("month", Value::Int(0)),
    ("weekofyear", Value::Int(0)),
    ("dayofyear", Value::Int(0)),
    ("dayofmonth", Value::Int(0)),
    ("dayofweek", Value::Int(0)),
    ("hour", Value::Int(0)),
    ("minute", Value::Int(0)),
    ("second", Value::Int(0)),
    ("last_bar_index", Value::Int(0)),
    ("last_bar_time", Value::Int(0)),
    // Host columns (pynescript `host_columns.py`): headless placeholders;
    // the bar drivers seed full-history series instead.
    ("aggressor_side", Value::Na),
    ("bid", Value::Na),
    ("ask", Value::Na),
];

/// Extra seed names for bar mode (slots right after `GLOBAL_SEEDS`).
/// Values are placeholders; the bar driver overwrites these slots with the
/// per-bar OHLCV series before every bar runs. `hl2`/`hlc3`/`ohlc4`/`hlcc4`
/// are derived per bar from the raw OHLCV columns.
pub(crate) const BAR_SEED_NAMES: &[&str] = &[
    "open", "high", "low", "close", "volume", "hl2", "hlc3", "ohlc4", "hlcc4",
];

/// Built-in namespace seed name → its `&'static str`, or `None` for
/// non-namespace seeds. Used by the qualified-path rule in `expr()`.
fn seed_namespace(name: &str) -> Option<&'static str> {
    GLOBAL_SEEDS.iter().find_map(|(n, v)| match v {
        Value::Namespace(ns) if *n == name => Some(*ns),
        _ => None,
    })
}

const MAX_LOOP_ITERS: u64 = 1_000_000;

pub fn lower_script(script: &Script) -> Result<Module, IrError> {
    lower_impl(script, false)
}

/// Lower with the OHLCV+derived bar globals seeded (slots `GLOBAL_SEEDS.len()..`) — used by
/// `eval_bars_ir`. The bar driver overwrites these slots with per-bar series.
///
/// Exposed so benchmarks/tests can lower once and then time the bar loop
/// with [`crate::ir::eval_bars_module`]. Semantics are identical to
/// [`lower_script`] except for the extra seed globals.
pub fn lower_script_bars(script: &Script) -> Result<Module, IrError> {
    lower_impl(script, true)
}

fn lower_impl(script: &Script, bar_seeds: bool) -> Result<Module, IrError> {
    let mut lx = Lowerer {
        frame_is_script: true,
        ..Lowerer::default()
    };
    for (i, (name, _)) in GLOBAL_SEEDS.iter().enumerate() {
        lx.global_map.insert(name.to_string(), i as u16);
        lx.next_global = lx.next_global.max(i as u16 + 1);
    }
    if bar_seeds {
        for (j, name) in BAR_SEED_NAMES.iter().enumerate() {
            let slot = GLOBAL_SEEDS.len() as u16 + j as u16;
            lx.global_map.insert((*name).to_string(), slot);
            lx.next_global = lx.next_global.max(slot + 1);
        }
    }
    lx.push_scope();
    let nstmts = script.body.len();
    for (i, stmt) in script.body.iter().enumerate() {
        lx.stmt(stmt, i == nstmts - 1)?;
    }
    lx.pop_scope();
    let syn_span = Span {
        start: 0,
        end: 0,
        line: 1,
        column: 0,
    };
    if nstmts == 0 {
        let na = lx.intern_const(Value::Na)?;
        lx.emit(Op::Const(na), na, syn_span);
    }
    lx.emit(Op::Halt, 0, syn_span);
    let mut globals: Vec<(String, u16)> = GLOBAL_SEEDS
        .iter()
        .enumerate()
        .map(|(i, (n, _))| (n.to_string(), i as u16))
        .collect();
    let mut extra: Vec<(String, u16)> = lx
        .global_map
        .iter()
        .filter(|(n, _)| !GLOBAL_SEEDS.iter().any(|(s, _)| s == n))
        .map(|(n, &s)| (n.clone(), s))
        .collect();
    extra.sort_by_key(|(_, s)| *s);
    globals.extend(extra);
    // Assign dense per-span state slots for the IR's flat site tables:
    // ta sites are shared per `span.start` (identical to the old HashMap<start>
    // keying, including zero-width spans), series sites per (start, end).
    // Every span gets exactly one entry in each table; the VM indexes them
    // directly with the instruction's span index.
    let n_spans = lx.spans.len();
    let mut site_ta = vec![u32::MAX; n_spans];
    let mut ta_slot_of_start: std::collections::HashMap<usize, u32> =
        std::collections::HashMap::new();
    for (i, sp) in lx.spans.iter().enumerate() {
        let next = ta_slot_of_start.len() as u32;
        site_ta[i] = *ta_slot_of_start.entry(sp.start).or_insert(next);
    }
    let mut site_series = vec![u32::MAX; n_spans];
    let mut series_slot_of_pair: std::collections::HashMap<(usize, usize), u32> =
        std::collections::HashMap::new();
    for (i, sp) in lx.spans.iter().enumerate() {
        let next = series_slot_of_pair.len() as u32;
        site_series[i] = *series_slot_of_pair
            .entry((sp.start, sp.end))
            .or_insert(next);
    }
    Ok(Module {
        consts: lx.consts,
        strings: lx.strings,
        spans: lx.spans,
        site_ta,
        site_series,
        code: lx.code,
        functions: lx.functions,
        types: lx.types,
        enums: lx.enums,
        methods: lx.methods,
        call_sites: lx.call_sites,
        n_globals: globals.len() as u16,
        globals,
        n_slots: lx.n_slots_frame,
        imports: lx.imports,
    })
}

#[derive(Hash, PartialEq, Eq)]
enum ConstKey {
    Na,
    Int(i64),
    Bool(bool),
    Float(u64),
    Str(String),
    Color(String),
    Namespace(&'static str),
}

impl ConstKey {
    fn of(v: &Value) -> Option<Self> {
        Some(match v {
            Value::Na => ConstKey::Na,
            Value::Int(i) => ConstKey::Int(*i),
            Value::Bool(b) => ConstKey::Bool(*b),
            Value::Float(f) => ConstKey::Float(f.to_bits()),
            Value::Str(s) => ConstKey::Str(s.to_string()),
            Value::Color(c) => ConstKey::Color(c.to_string()),
            Value::Namespace(ns) => ConstKey::Namespace(ns),
            _ => return None,
        })
    }
}

/// Where a name lives: a frame-local slot (any frame) or an absolute global slot.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum NameRef {
    Local(u16),
    Global(u16),
}

#[derive(Default)]
struct Lowerer {
    consts: Vec<Value>,
    const_map: HashMap<ConstKey, u32>,
    strings: Vec<String>,
    string_map: HashMap<String, u32>,
    spans: Vec<Span>,
    span_map: HashMap<(usize, usize, u32, u32), u32>,
    /// Code of the function/script body currently being lowered.
    code: Vec<Instr>,
    /// Scopes of the current frame (blocks push/pop); values are frame-locals
    /// or absolute globals.
    scopes: Vec<HashMap<String, NameRef>>,
    /// name → absolute slot for everything bound at top level (seeds + declarations).
    global_map: HashMap<String, u16>,
    /// Slots whose current binding was produced by a `FunctionDef` store.
    /// Used by `lower_call` to give user functions precedence over global
    /// builtins of the same name (PYNE `_SITE_B`); any non-function store to
    /// the slot drops it from the set.
    function_bindings: std::collections::HashSet<NameRef>,
    /// next free global slot (seeds 0..N, then declaration order).
    next_global: u16,
    /// Frame-local slot counter for the function being lowered (params 0..n).
    next_slot: u16,
    /// High-water mark of locals for the function being lowered.
    n_slots_frame: u16,
    break_jumps: Vec<Vec<usize>>,
    continue_jumps: Vec<Vec<usize>>,
    functions: Vec<crate::ir::Function>,
    types: Vec<crate::ir::TypeInfo>,
    enums: Vec<crate::ir::EnumInfo>,
    methods: Vec<std::rc::Rc<crate::ast::FunctionDef>>,
    call_sites: Vec<Vec<crate::ir::ArgBinding>>,
    imports: Vec<crate::ir::ImportSpec>,
    /// True while lowering the top-level script (globals are absolute slots).
    frame_is_script: bool,
    cur_fn_name: String,
    cur_params: Vec<crate::ir::FuncParam>,
}

impl Lowerer {
    // ──────────────────────────── slots & scopes ────────────────────────────

    fn fresh_slot(&mut self) -> Result<u16, IrError> {
        if self.next_slot == u16::MAX {
            return Err(IrError::new(None, "too many locals (max 65535)"));
        }
        let s = self.next_slot;
        self.next_slot += 1;
        if self.next_slot > self.n_slots_frame {
            self.n_slots_frame = self.next_slot;
        }
        Ok(s)
    }

    /// Declare a fresh frame-local, or return the existing binding for `name`
    /// in the innermost scope (Pine re-`=` rebinds in the same scope).
    fn declare_local(&mut self, name: &str) -> Result<NameRef, IrError> {
        if let Some(&r) = self.scopes.last().and_then(|s| s.get(name)) {
            return Ok(r);
        }
        let s = self.fresh_slot()?;
        self.scopes
            .last_mut()
            .expect("scope")
            .insert(name.to_string(), NameRef::Local(s));
        Ok(NameRef::Local(s))
    }

    /// Allocate (or reuse) a global slot for `name`.
    fn declare_global(&mut self, name: &str) -> u16 {
        if let Some(&g) = self.global_map.get(name) {
            return g;
        }
        let g = self.next_global;
        self.next_global += 1;
        self.global_map.insert(name.to_string(), g);
        g
    }

    /// Resolve a name: block locals outward, then globals.
    fn resolve(&self, name: &str) -> Option<NameRef> {
        for scope in self.scopes.iter().rev() {
            if let Some(&r) = scope.get(name) {
                return Some(r);
            }
        }
        self.global_map.get(name).map(|&g| NameRef::Global(g))
    }

    fn is_global_scope(&self) -> bool {
        self.scopes.len() == 1
    }

    /// Bind a name in the current scope: top level → global slot, else a
    /// frame-local.
    fn declare(&mut self, name: &str) -> Result<NameRef, IrError> {
        if self.is_global_scope() {
            Ok(NameRef::Global(self.declare_global(name)))
        } else {
            self.declare_local(name)
        }
    }

    fn emit_load(&mut self, r: NameRef, span: Span) {
        match r {
            NameRef::Local(s) => {
                self.emit(Op::Load(s), s as u32, span);
            }
            NameRef::Global(s) => {
                self.emit(Op::LoadGlobal(s), s as u32, span);
            }
        }
    }

    fn emit_store(&mut self, r: NameRef, span: Span) {
        // Any non-function store clears the function-binding mark.
        self.function_bindings.remove(&r);
        self.emit_store_op(r, span);
    }

    /// Store that records the slot as holding a `FunctionDef` value.
    fn emit_store_function(&mut self, r: NameRef, span: Span) {
        self.emit_store_op(r, span);
        self.function_bindings.insert(r);
    }

    fn emit_store_op(&mut self, r: NameRef, span: Span) {
        match r {
            NameRef::Local(s) => {
                self.emit(Op::Store(s), s as u32, span);
            }
            NameRef::Global(s) => {
                self.emit(Op::StoreGlobal(s), s as u32, span);
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    // ──────────────────────────── emit helpers ────────────────────────────

    fn emit(&mut self, op: Op, a: u32, span: Span) -> usize {
        let s = self.intern_span(span);
        self.code.push(Instr {
            op,
            a,
            b: 0,
            c: 0,
            span: s,
        });
        self.code.len() - 1
    }

    fn emit_const(&mut self, v: Value, span: Span) -> Result<usize, IrError> {
        let k = self.intern_const(v)?;
        Ok(self.emit(Op::Const(k), k, span))
    }

    fn patch(&mut self, at: usize, target: u32) {
        match &mut self.code[at].op {
            Op::Jump
            | Op::JumpIfFalse
            | Op::JumpIfTrue
            | Op::BoolAndJump
            | Op::BoolOrJump
            | Op::MarkedJumpIfFalse => self.code[at].a = target,
            _ => unreachable!("patch on non-jump"),
        }
    }

    fn intern_span(&mut self, span: Span) -> u32 {
        let key = (span.start, span.end, span.line, span.column);
        if let Some(&i) = self.span_map.get(&key) {
            return i;
        }
        let i = self.spans.len() as u32;
        self.spans.push(span);
        self.span_map.insert(key, i);
        i
    }

    fn intern_const(&mut self, v: Value) -> Result<u32, IrError> {
        let key = ConstKey::of(&v).ok_or_else(|| IrError::new(None, "unsupported constant"))?;
        if let Some(&i) = self.const_map.get(&key) {
            return Ok(i);
        }
        let i = self.consts.len() as u32;
        self.consts.push(v);
        self.const_map.insert(key, i);
        Ok(i)
    }

    fn intern_string(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.string_map.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_map.insert(s.to_string(), i);
        i
    }

    fn trap_here(&mut self, message: String, span: Span) {
        let idx = self.intern_string(&message);
        self.emit(Op::Trap, idx, span);
    }

    /// Push the constant `1`.
    fn emit_one(&mut self, span: Span) -> usize {
        let k = self.intern_const(Value::Int(1)).expect("int 1 interns");
        self.emit(Op::Const(k), k, span)
    }

    // ──────────────────────────── blocks ────────────────────────────

    /// Lower a block: pushes exactly one value (its last statement's value, or
    /// `na` for an empty block).
    fn block(&mut self, stmts: &[Stmt], span: Span) -> Result<(), IrError> {
        self.push_scope();
        if stmts.is_empty() {
            self.emit_const(Value::Na, span)?;
        } else {
            for (i, s) in stmts.iter().enumerate() {
                self.stmt(s, i == stmts.len() - 1)?;
            }
        }
        self.pop_scope();
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt, is_last: bool) -> Result<(), IrError> {
        match stmt {
            Stmt::Expr(e) => {
                self.expr(&e.value)?;
                if !is_last {
                    self.emit(Op::Pop, 0, e.span);
                }
                Ok(())
            }
            Stmt::Assign(a) => {
                if a.export.is_some() {
                    match &a.target {
                        Expr::Name(n) => {
                            let name_idx = self.intern_string(&n.id);
                            self.emit(Op::RecordExport(2, name_idx), 2, a.span);
                            // fix b: emit() only sets `a`; set b = name_idx via a raw Instr
                            let last = self.code.last_mut().expect("record export just emitted");
                            last.b = name_idx;
                        }
                        _ => {
                            return Err(IrError::new(
                                Some(a.span),
                                "export requires a simple name target",
                            ))
                        }
                    }
                }
                // `var`/`varip` on a plain name: restore the persisted binding
                // when it exists; otherwise persist the initializer.
                let is_var = matches!(
                    a.mode,
                    Some(crate::ast::DeclMode::Var) | Some(crate::ast::DeclMode::VarIp)
                ) && matches!(&a.target, Expr::Name(_));
                let persist_key = if is_var {
                    Some(self.intern_span(a.span))
                } else {
                    None
                };
                let persist_target = if is_var {
                    match &a.target {
                        Expr::Name(n) => Some(self.declare(&n.id)?),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(k) = persist_key {
                    self.emit(Op::PersistCheck(k), k, a.span);
                    // patched below to jump over the init path
                }
                let jump_restore = if persist_key.is_some() {
                    Some(self.emit(Op::JumpIfTrue, u32::MAX, a.span))
                } else {
                    None
                };
                match &a.value {
                    Some(v) => self.expr(v)?,
                    None => {
                        self.emit_const(Value::Na, a.span)?;
                    }
                }
                match &a.target {
                    Expr::Name(n) => {
                        let r = match persist_target {
                            Some(r) => r,
                            None => self.declare(&n.id)?,
                        };
                        if persist_key.is_some() {
                            self.emit_track_var(r, a.span);
                        } else {
                            self.emit_track(r, a.span, false);
                        }
                        self.emit_store(r, n.span);
                        // The slot holds the tracked history view for int/
                        // float/bool/na vars (PersistDefine keeps it); the
                        // statement value is that same view.
                        self.emit_load(r, n.span);
                        if let Some(k) = persist_key {
                            self.emit_persist_define(k, r, n.span);
                        }
                    }
                    Expr::Tuple(t) => {
                        let mut seen = std::collections::HashSet::new();
                        for elt in &t.elts {
                            if let Expr::Name(n) = elt {
                                if !seen.insert(n.id.clone()) {
                                    return Err(IrError::new(
                                        Some(n.span),
                                        format!("duplicate target `{}` in destructuring", n.id),
                                    ));
                                }
                            }
                        }
                        // The array value is on the stack (emitted before the match).
                        self.emit(Op::DestructureCheck(t.elts.len() as u16), 0, a.span);
                        for (i, elt) in t.elts.iter().enumerate() {
                            self.emit(Op::Dup, 0, elt.span());
                            let k = self.intern_const(Value::Int(i as i64))?;
                            self.emit(Op::Const(k), k, elt.span());
                            self.emit(Op::ArrayIdx, 0, elt.span());
                            match elt {
                                Expr::Name(n) => {
                                    let r = self.declare(&n.id)?;
                                    self.emit_store(r, n.span);
                                }
                                other => {
                                    return Err(IrError::new(
                                        Some(other.span()),
                                        "destructuring target must be a plain name",
                                    ))
                                }
                            }
                        }
                    }
                    Expr::Subscript(sub) => {
                        self.subscript_store(sub, a.span)?;
                    }
                    Expr::Attribute(attr) => {
                        self.expr(&attr.value)?;
                        let idx = self.intern_string(&attr.attr);
                        self.emit(Op::SetField(idx), idx, a.span);
                    }
                    other => {
                        return Err(IrError::new(
                            Some(a.span),
                            format!("unsupported assignment target `{}`", node_kind(other)),
                        ))
                    }
                }
                if let (Some(k), Some(jump_restore), Some(target)) =
                    (persist_key, jump_restore, persist_target)
                {
                    let j_end = self.emit(Op::Jump, u32::MAX, a.span);
                    let restore_ip = self.code.len() as u32;
                    self.patch(jump_restore, restore_ip);
                    self.emit(Op::PersistTake(k), k, a.span);
                    self.emit_track_var(target, a.span);
                    self.emit_store(target, a.span);
                    self.emit_persist_define(k, target, a.span);
                    self.emit_load(target, a.span);
                    let end = self.code.len() as u32;
                    self.patch(j_end, end);
                }
                if !is_last {
                    self.emit(Op::Pop, 0, a.span);
                }
                Ok(())
            }
            Stmt::ReAssign(r) => {
                // RHS evaluates before the target (declaration order, both forms).
                self.expr(&r.value)?;
                match &r.target {
                    Expr::Name(n) => {
                        match self.resolve(&n.id) {
                            Some(rref) => {
                                self.emit_track(rref, r.span, false);
                                self.emit_store(rref, n.span);
                                self.emit_load(rref, n.span);
                            }
                            None => {
                                // Undefined at this point: error only if this
                                // path actually runs (matches interpreter).
                                let msg = format!("cannot assign to `{}`: not defined", n.id);
                                let idx = self.intern_string(&msg);
                                self.emit(Op::Trap, idx, r.span);
                                self.emit(Op::Pop, 0, r.span); // unreachable, keeps stack discipline obvious
                            }
                        }
                    }
                    Expr::Subscript(sub) => {
                        self.subscript_store(sub, r.span)?;
                    }
                    Expr::Attribute(attr) => {
                        self.expr(&attr.value)?;
                        let idx = self.intern_string(&attr.attr);
                        self.emit(Op::SetField(idx), idx, r.span);
                    }
                    _ => return Err(IrError::new(Some(r.span), "unsupported assignment target")),
                }
                if !is_last {
                    self.emit(Op::Pop, 0, r.span);
                }
                Ok(())
            }
            Stmt::AugAssign(a) => {
                match &a.target {
                    Expr::Name(n) => {
                        match self.resolve(&n.id) {
                            Some(rref) => {
                                self.emit_load(rref, n.span);
                                self.expr(&a.value)?;
                                self.emit_binop(a.op, a.span)?;
                                self.emit_track(rref, a.span, true);
                                self.emit_store(rref, n.span);
                                self.emit_load(rref, n.span);
                            }
                            None => {
                                let msg = format!("cannot assign to `{}`: not defined", n.id);
                                self.trap_here(msg, a.span);
                                // unreachable; keep stack shape sane
                                self.expr(&a.value)?;
                                self.emit(Op::Pop, 0, a.span);
                                self.emit_const(Value::Na, a.span)?;
                            }
                        }
                    }
                    Expr::Subscript(_) | Expr::Attribute(_) => {
                        return Err(IrError::new(
                            Some(a.span),
                            "augmented assignment requires a simple name target",
                        ))
                    }
                    _ => {
                        return Err(IrError::new(
                            Some(a.span),
                            "unsupported augmented-assignment target",
                        ))
                    }
                }
                if !is_last {
                    self.emit(Op::Pop, 0, a.span);
                }
                Ok(())
            }
            Stmt::Break(b) => {
                if self.loop_depth() == 0 {
                    return Err(IrError::new(Some(b.span), "break outside of a loop"));
                }
                let j = self.emit(Op::Jump, u32::MAX, b.span);
                self.break_jumps_mut().push(j);
                Ok(())
            }
            Stmt::Continue(c) => {
                if self.loop_depth() == 0 {
                    return Err(IrError::new(Some(c.span), "continue outside of a loop"));
                }
                let j = self.emit(Op::Jump, u32::MAX, c.span);
                self.continue_jumps_mut().push(j);
                Ok(())
            }
            Stmt::Import(i) => {
                let version = crate::library::version_from_constant(&i.version)
                    .map_err(|m| IrError::new(Some(i.span), m))?;
                let alias = i.alias.clone().unwrap_or_else(|| i.name.clone());
                let idx = self.imports.len() as u32;
                self.imports.push(crate::ir::ImportSpec {
                    namespace: i.namespace.clone(),
                    name: i.name.clone(),
                    version,
                    alias: alias.clone(),
                });
                self.emit(Op::Import(idx), idx, i.span);
                let bound = self.declare(&alias)?;
                self.emit_store(bound, i.span);
                self.emit_load(bound, i.span);
                if !is_last {
                    self.emit(Op::Pop, 0, i.span);
                }
                Ok(())
            }
            Stmt::FunctionDef(f) => {
                if f.method == 1 && self.frame_is_script && self.scopes.len() == 1 {
                    self.methods.push(std::rc::Rc::new(f.clone()));
                }
                let (bound, fidx) = self.lower_function(f, stmt.span())?;
                self.emit(Op::FunctionValue(fidx), fidx, stmt.span());
                self.emit_store_function(bound, stmt.span());
                if f.export == 1 {
                    let name_idx = self.intern_string(&f.name);
                    self.emit(Op::RecordExport(0, name_idx), 0, stmt.span());
                    let last = self.code.last_mut().expect("record export just emitted");
                    last.b = name_idx;
                }
                self.emit_load(bound, stmt.span());
                if !is_last {
                    self.emit(Op::Pop, 0, stmt.span());
                }
                Ok(())
            }
            Stmt::TypeDef(t) => {
                // Field bodies are Assign statements to simple names only.
                let mut fields: Vec<(String, Option<Expr>)> = Vec::with_capacity(t.body.len());
                if t.export != 0 {
                    let name_idx = self.intern_string(&t.name);
                    self.emit(Op::RecordExport(1, name_idx), 1, t.span);
                    let last = self.code.last_mut().expect("record export just emitted");
                    last.b = name_idx;
                }
                for f in &t.body {
                    match f {
                        Stmt::Assign(a) => match &a.target {
                            Expr::Name(n) => {
                                if let Some(v) = &a.value {
                                    if !crate::eval::is_simple_field_default(v) {
                                        return Err(IrError::new(
                                            Some(a.span),
                                            format!(
                                                "field `{}` default must be a literal value or a built-in variable",
                                                n.id
                                            ),
                                        ));
                                    }
                                }
                                fields.push((n.id.clone(), a.value.clone()))
                            }
                            _ => {
                                return Err(IrError::new(
                                    Some(a.span),
                                    "type field must be a simple name",
                                ))
                            }
                        },
                        other => {
                            return Err(IrError::new(
                                Some(other.span()),
                                "only field declarations are allowed in a type body",
                            ))
                        }
                    }
                }
                let tidx = self.types.len() as u32;
                let ctor = self.synthesize_ctor(t, tidx, &fields)?;
                self.types.push(crate::ir::TypeInfo {
                    name: t.name.clone(),
                    fields: fields.iter().map(|(n, _)| n.clone()).collect(),
                    ctor,
                    td: std::rc::Rc::new(t.clone()),
                });
                // Bind the type name in the current scope.
                self.emit(Op::TypeValue(tidx), tidx, t.span);
                let bound = self.declare(&t.name)?;
                self.emit_store(bound, t.span);
                self.emit_load(bound, t.span);
                if !is_last {
                    self.emit(Op::Pop, 0, t.span);
                }
                Ok(())
            }
            Stmt::EnumDef(e) => {
                // PYNE binds the enum name to a dict of members: a member with
                // no value is the symbolic string `Enum.Member`, otherwise the
                // member expression is evaluated at declaration time. The IR
                // represents that dict as a UDT-style object (name + ordered
                // fields), which is exactly what `Enum.Member` resolves.
                if e.export != 0 {
                    let name_idx = self.intern_string(&e.name);
                    self.emit(Op::RecordExport(1, name_idx), 1, e.span);
                    let last = self.code.last_mut().expect("record export just emitted");
                    last.b = name_idx;
                }
                let mut members: Vec<String> = Vec::with_capacity(e.body.len());
                for m in &e.body {
                    let (name, value) = match m {
                        Stmt::Assign(a) => match &a.target {
                            Expr::Name(n) => (n.id.clone(), a.value.as_ref()),
                            _ => {
                                return Err(IrError::new(
                                    Some(a.span),
                                    "enum member must be a simple name",
                                ))
                            }
                        },
                        Stmt::Expr(es) => match &es.value {
                            Expr::Name(n) => (n.id.clone(), None),
                            _ => {
                                return Err(IrError::new(
                                    Some(es.span),
                                    "enum body allows only member declarations",
                                ))
                            }
                        },
                        other => {
                            return Err(IrError::new(
                                Some(other.span()),
                                "enum body allows only member declarations",
                            ))
                        }
                    };
                    match value {
                        Some(v) => self.expr(v)?,
                        None => {
                            let symbolic = format!("{}.{}", e.name, name);
                            self.emit_const(Value::Str(std::rc::Rc::from(symbolic)), m.span())?;
                        }
                    }
                    members.push(name);
                }
                let eidx = self.enums.len() as u32;
                self.enums.push(crate::ir::EnumInfo {
                    name: e.name.clone(),
                    members,
                });
                self.emit(Op::MakeEnum(eidx), eidx, e.span);
                let bound = self.declare(&e.name)?;
                self.emit_store(bound, e.span);
                self.emit_load(bound, e.span);
                if !is_last {
                    self.emit(Op::Pop, 0, e.span);
                }
                Ok(())
            }
        }
    }

    fn loop_depth(&self) -> usize {
        self.break_jumps.len()
    }
    fn break_jumps_mut(&mut self) -> &mut Vec<usize> {
        self.break_jumps.last_mut().expect("in loop")
    }
    fn continue_jumps_mut(&mut self) -> &mut Vec<usize> {
        self.continue_jumps.last_mut().expect("in loop")
    }

    // ──────────────────────────── control flow ────────────────────────────

    fn if_expr(
        &mut self,
        test: &Expr,
        body: &[Stmt],
        orelse: &[Stmt],
        span: Span,
    ) -> Result<(), IrError> {
        self.expr(test)?;
        let jf = self.emit(Op::JumpIfFalse, u32::MAX, span);
        self.block(body, span)?;
        let j_end = self.emit(Op::Jump, u32::MAX, span);
        let else_ip = self.code.len() as u32;
        self.patch(jf, else_ip);
        self.block(orelse, span)?;
        let end = self.code.len() as u32;
        self.patch(j_end, end);
        Ok(())
    }

    fn for_to(&mut self, f: &crate::ast::ForTo, span: Span) -> Result<(), IrError> {
        // Names resolve in the outer scope first; the loop variable lives in
        // the loop's own scope and shadows.
        let mut na_exit_jumps: Vec<usize> = Vec::new();
        let ival = self.fresh_slot()?;
        let endv = self.fresh_slot()?;
        let stepv = self.fresh_slot()?;
        let stepset = self.fresh_slot()?;
        let iters = self.fresh_slot()?;
        let lastv = self.fresh_slot()?;

        // start value (current value of the counter)
        self.expr(&f.start)?;
        self.emit(Op::MakeNumber, 0, span);
        self.emit(Op::Store(ival), ival as u32, span);
        // na start → zero iterations
        self.emit(Op::Load(ival), ival as u32, span);
        self.emit(Op::IsNa, 0, span);
        let j_na_start = self.emit(Op::JumpIfTrue, u32::MAX, span);

        // explicit step, evaluated once (before the loop)
        match &f.step {
            Some(se) => {
                self.expr(se)?; // [step]
                self.emit(Op::Dup, 0, span); // [step, step]
                self.emit(Op::IsNa, 0, span); // [step, is_na]
                let j_ok = self.emit(Op::JumpIfFalse, u32::MAX, span);
                // na step: drop the value and skip the loop entirely
                self.emit(Op::Pop, 0, span);
                let j_na_step = self.emit(Op::Jump, u32::MAX, span);
                na_exit_jumps.push(j_na_step);
                self.patch(j_ok, self.code.len() as u32);
                self.emit(Op::Store(stepv), stepv as u32, span);
                self.emit_one(span);
                self.emit(Op::Store(stepset), stepset as u32, span);
            }
            None => {
                let z = self.intern_const(Value::Int(0))?;
                self.emit(Op::Const(z), z, span);
                self.emit(Op::Store(stepset), stepset as u32, span);
                self.emit(Op::Const(z), z, span);
                self.emit(Op::Store(stepv), stepv as u32, span);
            }
        }

        // loop counter init
        let zero = self.intern_const(Value::Int(0))?;
        self.emit(Op::Const(zero), zero, span);
        self.emit(Op::Store(iters), iters as u32, span);
        // na marker for "no body ran yet"
        let na = self.intern_const(Value::Na)?;
        self.emit(Op::Const(na), na, span);
        self.emit(Op::Store(lastv), lastv as u32, span);

        self.break_jumps.push(Vec::new());
        self.continue_jumps.push(Vec::new());
        let header = self.code.len() as u32;
        // iteration cap
        self.emit(Op::Load(iters), iters as u32, span);
        let cap = self.intern_const(Value::Int(MAX_LOOP_ITERS as i64))?;
        self.emit(Op::Const(cap), cap, span);
        self.emit(Op::Cmp(5), 5, span); // GtE
        let j_cap = self.emit(Op::JumpIfFalse, u32::MAX, span);
        self.trap_here(format!("loop exceeded {MAX_LOOP_ITERS} iterations"), span);
        self.patch(j_cap, self.code.len() as u32);

        // re-evaluate `end` every iteration (Pine dynamic bounds)
        self.expr(&f.end)?;
        self.emit(Op::Store(endv), endv as u32, span);
        self.emit(Op::Load(endv), endv as u32, span);
        self.emit(Op::IsNa, 0, span);
        let j_na_end_jmp = self.emit(Op::JumpIfTrue, u32::MAX, span);

        // step latch: if step_set is falsy (0), derive implicit step from current vs end
        self.emit(Op::Load(stepset), stepset as u32, span);
        let j_have_step = self.emit(Op::JumpIfTrue, u32::MAX, span);
        {
            self.emit(Op::Load(ival), ival as u32, span);
            self.emit(Op::Load(endv), endv as u32, span);
            self.emit(Op::Cmp(3), 3, span); // LtE
            let j_neg = self.emit(Op::JumpIfFalse, u32::MAX, span);
            let one = self.intern_const(Value::Int(1))?;
            self.emit(Op::Const(one), one, span);
            self.emit(Op::Store(stepv), stepv as u32, span);
            let j_done = self.emit(Op::Jump, u32::MAX, span);
            let neg_ip = self.code.len() as u32;
            self.patch(j_neg, neg_ip);
            let minus_one = self.intern_const(Value::Int(-1))?;
            self.emit(Op::Const(minus_one), minus_one, span);
            self.emit(Op::Store(stepv), stepv as u32, span);
            let done_ip = self.code.len() as u32;
            self.patch(j_done, done_ip);
            let one2 = self.intern_const(Value::Int(1))?;
            self.emit(Op::Const(one2), one2, span);
            self.emit(Op::Store(stepset), stepset as u32, span);
        }
        let have_step = self.code.len() as u32;
        self.patch(j_have_step, have_step);

        // `by 0` → zero iterations
        self.emit(Op::Load(stepv), stepv as u32, span);
        let zero = self.intern_const(Value::Int(0))?;
        self.emit(Op::Const(zero), zero, span);
        self.emit(Op::Cmp(0), 0, span); // Eq
        let j_zero = self.emit(Op::JumpIfFalse, u32::MAX, span);
        let j_zero_exit = self.emit(Op::Jump, u32::MAX, span);
        self.patch(j_zero, self.code.len() as u32);

        // direction check
        self.emit(Op::Load(stepv), stepv as u32, span);
        let zero2 = self.intern_const(Value::Int(0))?;
        self.emit(Op::Const(zero2), zero2, span);
        self.emit(Op::Cmp(4), 4, span); // Gt
        let j_neg_dir = self.emit(Op::JumpIfFalse, u32::MAX, span);
        self.emit(Op::Load(ival), ival as u32, span);
        self.emit(Op::Load(endv), endv as u32, span);
        self.emit(Op::Cmp(3), 3, span); // LtE
        let j_goto_dir = self.emit(Op::Jump, u32::MAX, span);
        let neg_dir = self.code.len() as u32;
        self.patch(j_neg_dir, neg_dir);
        self.emit(Op::Load(ival), ival as u32, span);
        self.emit(Op::Load(endv), endv as u32, span);
        self.emit(Op::Cmp(5), 5, span); // GtE
        let have_dir = self.code.len() as u32;
        self.patch(j_goto_dir, have_dir);
        let j_exit = self.emit(Op::JumpIfFalse, u32::MAX, span);

        // bind loop variable into a fresh scope visible to the body
        self.push_scope();
        let target_slot = match &f.target {
            Expr::Name(n) => Some(self.declare(&n.id)?),
            _ => None,
        };
        let tslot = match target_slot {
            Some(s) => s,
            None => {
                return Err(IrError::new(
                    Some(span),
                    "for-loop target must be a simple name (destructuring lands in slice 5d)",
                ))
            }
        };
        self.emit(Op::Load(ival), ival as u32, span);
        self.emit(Op::MakeNumber, 0, span);
        self.emit_store(tslot, span);

        // body
        for (i, s) in f.body.iter().enumerate() {
            self.stmt(s, i == f.body.len() - 1)?;
        }
        self.pop_scope();
        // body's value → lastv slot
        self.emit(Op::Store(lastv), lastv as u32, span);

        // continue target: start of the increment sequence
        let cont_ip = self.code.len() as u32;
        // increment counter and iterate
        self.emit(Op::Load(iters), iters as u32, span);
        let one = self.intern_const(Value::Int(1))?;
        self.emit(Op::Const(one), one, span);
        self.emit(Op::Add, 0, span);
        self.emit(Op::Store(iters), iters as u32, span);
        self.emit(Op::Load(ival), ival as u32, span);
        self.emit(Op::Load(stepv), stepv as u32, span);
        self.emit(Op::Add, 0, span);
        self.emit(Op::Store(ival), ival as u32, span);
        self.emit(Op::Jump, header, span);

        // exit path
        let exit_ip = self.code.len() as u32;
        self.patch(j_na_start, exit_ip);
        self.patch(j_na_end_jmp, exit_ip);
        self.patch(j_zero_exit, exit_ip);
        self.patch(j_exit, exit_ip);
        for j in self.break_jumps.pop().unwrap() {
            self.patch(j, exit_ip);
        }
        for j in na_exit_jumps {
            self.patch(j, exit_ip);
        }
        self.emit(Op::Load(lastv), lastv as u32, span);
        let end_ip = self.code.len() as u32;
        // continue jumps land at the increment block (cont_ip)
        for j in self.continue_jumps.pop().unwrap() {
            self.patch(j, cont_ip);
        }
        let _ = end_ip;
        Ok(())
    }

    fn while_loop(&mut self, w: &crate::ast::While, span: Span) -> Result<(), IrError> {
        let iters = self.fresh_slot()?;
        let lastv = self.fresh_slot()?;
        let zero = self.intern_const(Value::Int(0))?;
        self.emit(Op::Const(zero), zero, span);
        self.emit(Op::Store(iters), iters as u32, span);
        let na = self.intern_const(Value::Na)?;
        self.emit(Op::Const(na), na, span);
        self.emit(Op::Store(lastv), lastv as u32, span);

        self.break_jumps.push(Vec::new());
        self.continue_jumps.push(Vec::new());

        let header = self.code.len() as u32;
        self.emit(Op::Load(iters), iters as u32, span);
        let cap = self.intern_const(Value::Int(MAX_LOOP_ITERS as i64))?;
        self.emit(Op::Const(cap), cap, span);
        self.emit(Op::Cmp(5), 5, span); // GtE
        let j_cap = self.emit(Op::JumpIfFalse, u32::MAX, span);
        self.trap_here(
            format!("while loop exceeded {MAX_LOOP_ITERS} iterations"),
            span,
        );
        self.patch(j_cap, self.code.len() as u32);

        self.expr(&w.test)?;
        let j_exit = self.emit(Op::JumpIfFalse, u32::MAX, span);

        self.push_scope();
        for (i, s) in w.body.iter().enumerate() {
            self.stmt(s, i == w.body.len() - 1)?;
        }
        self.pop_scope();
        self.emit(Op::Store(lastv), lastv as u32, span);
        let cont_ip = self.code.len() as u32;
        self.emit(Op::Load(iters), iters as u32, span);
        let one = self.intern_const(Value::Int(1))?;
        self.emit(Op::Const(one), one, span);
        self.emit(Op::Add, 0, span);
        self.emit(Op::Store(iters), iters as u32, span);
        self.emit(Op::Jump, header, span);

        let exit_ip = self.code.len() as u32;
        self.patch(j_exit, exit_ip);
        for j in self.break_jumps.pop().unwrap() {
            self.patch(j, exit_ip);
        }
        for j in self.continue_jumps.pop().unwrap() {
            self.patch(j, cont_ip);
        }
        self.emit(Op::Load(lastv), lastv as u32, span);
        Ok(())
    }

    fn switch_expr(&mut self, s: &crate::ast::Switch, span: Span) -> Result<(), IrError> {
        let subject_slot = self.fresh_slot()?;
        match &s.subject {
            Some(e) => {
                self.expr(e)?;
                self.emit(Op::Store(subject_slot), subject_slot as u32, span);
            }
            None => {
                let na = self.intern_const(Value::Na)?;
                self.emit(Op::Const(na), na, span);
                self.emit(Op::Store(subject_slot), subject_slot as u32, span);
            }
        }
        let mut arm_end_jumps = Vec::new();
        let mut next_arm = Vec::new();
        for case in &s.cases {
            // patch any "no match yet" jumps from previous arm to this arm's test
            let arm_ip = self.code.len() as u32;
            for j in next_arm.drain(..) {
                self.patch(j, arm_ip);
            }
            match &case.pattern {
                None => {
                    // default: unconditional body
                    self.block(&case.body, case.span)?;
                    arm_end_jumps.push(self.emit(Op::Jump, u32::MAX, span));
                }
                Some(_) => {
                    match &s.subject {
                        Some(_) => {
                            self.lower_pattern(case.pattern.as_ref().unwrap(), subject_slot, span)?;
                        }
                        None => {
                            // No subject: the pattern is the condition itself.
                            self.expr(case.pattern.as_ref().unwrap())?;
                        }
                    }
                    let j_next = self.emit(Op::JumpIfFalse, u32::MAX, span);
                    self.block(&case.body, case.span)?;
                    arm_end_jumps.push(self.emit(Op::Jump, u32::MAX, span));
                    next_arm.push(j_next);
                }
            }
        }
        // no arm matched: na
        let fallthrough_ip = self.code.len() as u32;
        for j in next_arm {
            self.patch(j, fallthrough_ip);
        }
        let na = self.intern_const(Value::Na)?;
        self.emit(Op::Const(na), na, span);
        let end_ip = self.code.len() as u32;
        for j in arm_end_jumps {
            self.patch(j, end_ip);
        }
        Ok(())
    }

    /// `once [expr] body` — fires at most once per VM run (flag slot, Na-init).
    fn once_expr(&mut self, o: &crate::ast::Once) -> Result<(), IrError> {
        let flag = self.fresh_slot()?;
        let na = self.intern_const(Value::Na)?;
        self.emit(Op::Load(flag), flag as u32, o.span);
        let j_fire = self.emit(Op::JumpIfFalse, u32::MAX, o.span);
        // already fired → na
        self.emit(Op::Const(na), na, o.span);
        let j_end = self.emit(Op::Jump, u32::MAX, o.span);
        let fire_ip = self.code.len() as u32;
        self.patch(j_fire, fire_ip);
        // set the flag before running the body
        let one = self.intern_const(Value::Int(1))?;
        self.emit(Op::Const(one), one, o.span);
        self.emit(Op::Store(flag), flag as u32, o.span);
        if let Some(test) = &o.test {
            self.expr(test)?;
            let j_skip = self.emit(Op::JumpIfFalse, u32::MAX, o.span);
            self.block(&o.body, o.span)?;
            let j_done = self.emit(Op::Jump, u32::MAX, o.span);
            let skip_ip = self.code.len() as u32;
            self.patch(j_skip, skip_ip);
            self.emit(Op::Const(na), na, o.span);
            let end_ip = self.code.len() as u32;
            self.patch(j_done, end_ip);
            self.patch(j_end, end_ip);
            return Ok(());
        }
        self.block(&o.body, o.span)?;
        let end_ip = self.code.len() as u32;
        self.patch(j_end, end_ip);
        Ok(())
    }

    /// Lower a pattern (single expr or tuple of exprs) to a bool on the stack.
    fn lower_pattern(&mut self, pat: &Expr, subject_slot: u16, span: Span) -> Result<(), IrError> {
        match pat {
            Expr::Tuple(t) => {
                // multi-value arm: match if any element matches (PYNE: OR)
                let mut first = true;
                for elt in &t.elts {
                    self.expr(elt)?;
                    self.emit(Op::Load(subject_slot), subject_slot as u32, span);
                    self.emit(Op::Match, 0, span);
                    if !first {
                        self.emit(Op::OrBool, 0, span);
                    }
                    first = false;
                }
                if first {
                    // empty tuple pattern matches nothing — na pattern semantics? be safe: false
                    let f = self.intern_const(Value::Bool(false))?;
                    self.emit(Op::Const(f), f, span);
                }
                Ok(())
            }
            other => {
                self.expr(other)?;
                self.emit(Op::Load(subject_slot), subject_slot as u32, span);
                self.emit(Op::Match, 0, span);
                Ok(())
            }
        }
    }

    // ──────────────────────────── expressions ────────────────────────────

    fn expr(&mut self, e: &Expr) -> Result<(), IrError> {
        match e {
            Expr::Constant(c) => {
                let v = const_value(c);
                let k = self.intern_const(v)?;
                self.emit(Op::Const(k), k, c.span);
                Ok(())
            }
            Expr::Param(p) => {
                self.emit(Op::LoadParam(p.slot), p.slot, p.span);
                Ok(())
            }
            Expr::Name(n) => {
                if n.id == "na" {
                    let k = self.intern_const(Value::Na)?;
                    self.emit(Op::Const(k), k, n.span);
                    return Ok(());
                }
                match self.resolve(&n.id) {
                    Some(rref) => {
                        self.emit_load(rref, n.span);
                    }
                    None => {
                        let idx = self.intern_string(&n.id);
                        self.emit(Op::LoadNamed(idx), idx, n.span);
                    }
                }
                Ok(())
            }
            Expr::BinOp(b) => {
                self.expr(&b.left)?;
                self.expr(&b.right)?;
                self.emit_binop(b.op, b.span)
            }
            Expr::Compare(c) => {
                // Evaluate all operands into scratch slots (all of them run,
                // matching the interpreter), then fold adjacent pairs.
                let n = c.comparators.len() + 1;
                let mut scratch = Vec::with_capacity(n);
                for _ in 0..n {
                    scratch.push(self.fresh_slot()?);
                }
                self.expr(&c.left)?;
                self.emit(Op::Store(scratch[0]), scratch[0] as u32, c.span);
                for (i, cmp) in c.comparators.iter().enumerate() {
                    self.expr(cmp)?;
                    self.emit(Op::Store(scratch[i + 1]), scratch[i + 1] as u32, c.span);
                }
                for (i, op) in c.ops.iter().enumerate() {
                    self.emit(Op::Load(scratch[i]), scratch[i] as u32, c.span);
                    self.emit(Op::Load(scratch[i + 1]), scratch[i + 1] as u32, c.span);
                    let t = cmp_op_tag(op);
                    self.emit(Op::Cmp(t), t as u32, c.span);
                    if i > 0 {
                        self.emit(Op::AndBool, 0, c.span);
                    }
                }
                Ok(())
            }
            Expr::BoolOp(b) => match b.op {
                BoolOp::And => self.short_circuit(b, false),
                BoolOp::Or => self.short_circuit(b, true),
            },
            Expr::UnaryOp(u) => {
                self.expr(&u.operand)?;
                self.emit(
                    match u.op {
                        UnaryOp::Not => Op::Not,
                        UnaryOp::USub => Op::Neg,
                        UnaryOp::UAdd => Op::Pos,
                        UnaryOp::Invert => Op::Invert,
                    },
                    0,
                    u.span,
                );
                Ok(())
            }
            Expr::Conditional(c) => {
                self.expr(&c.test)?;
                // The mark op leaves the test's series-ness on the stack for
                // SeriesWrap at the join point (Pine: a conditional with a
                // series test is a series).
                let jf = self.emit(Op::MarkedJumpIfFalse, u32::MAX, c.span);
                self.expr(&c.body)?;
                let j_end = self.emit(Op::Jump, u32::MAX, c.span);
                let else_ip = self.code.len() as u32;
                self.patch(jf, else_ip);
                self.expr(&c.orelse)?;
                let end_ip = self.code.len() as u32;
                self.patch(j_end, end_ip);
                self.emit(Op::SeriesWrap, 0, c.span);
                Ok(())
            }
            Expr::If(i) => self.if_expr(&i.test, &i.body, &i.orelse, i.span),
            Expr::Switch(sw) => self.switch_expr(sw, sw.span),
            Expr::Once(o) => self.once_expr(o),
            Expr::ForTo(f) => self.for_to(f, f.span),
            Expr::ForIn(f) => self.for_in(f, f.span),
            Expr::While(w) => self.while_loop(w, w.span),
            Expr::Call(call) => self.lower_call(call),
            Expr::Tuple(t) => {
                for elt in &t.elts {
                    self.expr(elt)?;
                }
                self.emit(
                    Op::MakeArray(t.elts.len() as u16),
                    t.elts.len() as u32,
                    t.span,
                );
                Ok(())
            }
            Expr::Subscript(sub) => {
                self.expr(&sub.value)?;
                match &sub.slice {
                    Some(s) => self.expr(s)?,
                    None => {
                        return Err(IrError::new(Some(sub.span), "subscript requires an index"))
                    }
                }
                self.emit(Op::ArrayIdx, 0, sub.span);
                Ok(())
            }
            Expr::Attribute(a) => {
                // PYNE qualified-path rule (slice 15a): a known
                // `ns.member` resolves against the built-in namespace even
                // when a local shadows `ns`. Push the namespace value
                // directly instead of evaluating the (shadowed) base.
                if let Expr::Name(n) = a.value.as_ref() {
                    if let Some(ns) = seed_namespace(&n.id) {
                        if crate::eval::namespace_member_known(ns, &a.attr) {
                            let k = self.intern_const(Value::Namespace(ns))?;
                            self.emit(Op::Const(k), k, a.span);
                            let idx = self.intern_string(&a.attr);
                            self.emit(Op::GetAttr(idx), idx, a.span);
                            return Ok(());
                        }
                    }
                }
                self.expr(&a.value)?;
                let idx = self.intern_string(&a.attr);
                self.emit(Op::GetAttr(idx), idx, a.span);
                Ok(())
            }
            Expr::Specialize(_) | Expr::Qualify(_) => Err(IrError::new(
                Some(e.span()),
                "type specialization syntax is not supported by the scalar compiler",
            )),
        }
    }

    /// `and`/`or` with short-circuit jumps. Pine scalar semantics: na is
    /// falsy; the result is a plain Bool (never the operand).
    /// Lower `and`/`or` as a series-aware short-circuit chain:
    /// value operands evaluate left-to-right; the VM keeps a per-chain
    /// (saw_series, saw_na) flag pair so the folded result is a series when
    /// any evaluated operand was one — matching the interpreter's Kleene rule.
    fn short_circuit(&mut self, b: &crate::ast::BoolOpExpr, is_or: bool) -> Result<(), IrError> {
        let jump_op = if is_or {
            Op::BoolOrJump
        } else {
            Op::BoolAndJump
        };
        // BoolFold `a` bits: bit0 = 1 for `or`; bits 1..=2 = 1 decided-true, 2 decided-false.
        let fold_undecided = (is_or as u8) & 1;
        let fold_decided = ((if is_or { 1u8 } else { 2u8 }) << 1) | (is_or as u8);
        self.emit(Op::BoolChainStart, 0, b.span);
        let mut jumps = Vec::with_capacity(b.values.len());
        for v in &b.values {
            self.expr(v)?;
            let j = self.emit(jump_op, u32::MAX, b.span);
            jumps.push(j);
        }
        // Fall-through: no operand was decisive.
        self.emit(Op::BoolFold(fold_undecided), fold_undecided as u32, b.span);
        let j_end = self.emit(Op::Jump, u32::MAX, b.span);
        // Decisive operand path.
        let decided = self.code.len() as u32;
        for j in jumps {
            self.patch(j, decided);
        }
        self.emit(Op::BoolFold(fold_decided), fold_decided as u32, b.span);
        let end = self.code.len() as u32;
        self.patch(j_end, end);
        Ok(())
    }

    /// Lower a function definition: registers it in the module, binds its name
    /// `if !bound(p) { p = default }` for every parameter with a default,
    /// in parameter order — defaults may reference earlier parameters.
    fn emit_default_prologue(&mut self, args: &[crate::ast::Param]) -> Result<(), IrError> {
        for (i, p) in args.iter().enumerate() {
            if let Some(d) = &p.default {
                self.emit(Op::TestBound(i as u16), i as u32, d.span());
                let jf = self.emit(Op::JumpIfTrue, u32::MAX, d.span());
                self.expr(d)?;
                self.emit(Op::Store(i as u16), i as u32, d.span());
                let end = self.code.len() as u32;
                self.patch(jf, end);
            }
        }
        Ok(())
    }

    /// in the defining scope, compiles the body into a fresh frame, and emits
    /// nothing itself (the caller emits the `FunctionValue` store).
    fn lower_function(
        &mut self,
        f: &crate::ast::FunctionDef,
        span: Span,
    ) -> Result<(NameRef, u32), IrError> {
        let params: Vec<crate::ir::FuncParam> = f
            .args
            .iter()
            .map(|p| crate::ir::FuncParam {
                name: p.name.clone(),
                has_default: p.default.is_some(),
            })
            .collect();
        if params.len() > 64 {
            return Err(IrError::new(
                Some(span),
                format!(
                    "function `{}` has {} parameters (max 64)",
                    f.name,
                    params.len()
                ),
            ));
        }
        let proto = std::rc::Rc::new(f.clone());
        let fidx = self.functions.len() as u32;
        self.functions.push(crate::ir::Function {
            name: f.name.clone(),
            code: Vec::new(),
            n_slots: 0,
            n_params: params.len() as u16,
            params: params.clone(),
            span,
            proto: std::rc::Rc::clone(&proto),
            is_ctor: false,
        });
        // Bind the function name in the defining scope (enables recursion and
        // top-level/global visibility per normal scoping).
        let binding = self.declare(&f.name)?;

        // Swap in a fresh frame for the callee.
        let saved_code = std::mem::take(&mut self.code);
        let saved_next_slot = self.next_slot;
        let saved_n_slots = self.n_slots_frame;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_is_script = self.frame_is_script;
        let saved_fn_name = std::mem::replace(&mut self.cur_fn_name, f.name.clone());
        let saved_params = std::mem::replace(&mut self.cur_params, params.clone());

        self.frame_is_script = false;
        self.scopes = vec![HashMap::new()];
        self.next_slot = 0;
        self.n_slots_frame = 0;

        // Parameters occupy slots 0..n; bind them.
        for (i, p) in f.args.iter().enumerate() {
            self.fresh_slot()?; // consume slot i
            self.scopes[0].insert(p.name.clone(), NameRef::Local(i as u16));
        }
        // Give the body access to its own name (self-recursion without a global).
        let self_slot = self.fresh_slot()?;
        self.scopes[0].insert(f.name.clone(), NameRef::Local(self_slot));

        self.emit_default_prologue(&f.args)?;
        // Self-binding so recursion works without going through the global map.
        self.emit(Op::FunctionValue(fidx), fidx, f.span);
        self.emit(Op::Store(self_slot), self_slot as u32, f.span);

        // Body.
        self.block(&f.body, f.span)?;
        self.emit(Op::Halt, 0, f.span);

        let func_code = std::mem::take(&mut self.code);
        let func_n_slots = self.n_slots_frame;

        // Restore the enclosing frame.
        self.code = saved_code;
        self.next_slot = saved_next_slot;
        self.n_slots_frame = saved_n_slots;
        self.scopes = saved_scopes;
        self.frame_is_script = saved_is_script;
        self.cur_fn_name = saved_fn_name;
        self.cur_params = saved_params;

        let f_rec = &mut self.functions[fidx as usize];
        f_rec.code = func_code;
        f_rec.n_slots = func_n_slots;
        Ok((binding, fidx))
    }

    /// Build the synthetic constructor `Type(...)` / `Type.new(...)` calls
    /// dispatch to. Params = fields (in declaration order, with defaults);
    /// the scope is deliberately empty — default expressions see globals only,
    /// matching the interpreter, where field defaults cannot see earlier fields.
    fn synthesize_ctor(
        &mut self,
        t: &crate::ast::TypeDef,
        tidx: u32,
        fields: &[(String, Option<Expr>)],
    ) -> Result<u32, IrError> {
        let fidx = self.functions.len() as u32;
        let params: Vec<crate::ast::Param> = fields
            .iter()
            .map(|(n, d)| crate::ast::Param {
                name: n.clone(),
                default: d.clone(),
                r#type: None,
                span: t.span,
            })
            .collect();
        let proto = std::rc::Rc::new(crate::ast::FunctionDef {
            name: t.name.clone(),
            args: params,
            body: Vec::new(),
            returns: None,
            method: 0,
            export: 0,
            annotations: Vec::new(),
            span: t.span,
        });
        self.functions.push(crate::ir::Function {
            name: t.name.clone(),
            code: Vec::new(),
            n_slots: 0,
            n_params: fields.len() as u16,
            params: fields
                .iter()
                .map(|(n, d)| crate::ir::FuncParam {
                    name: n.clone(),
                    has_default: d.is_some(),
                })
                .collect(),
            span: t.span,
            proto: std::rc::Rc::clone(&proto),
            is_ctor: true,
        });

        // Swap in a fresh frame for the constructor body.
        let saved_code = std::mem::take(&mut self.code);
        let saved_next_slot = self.next_slot;
        let saved_n_slots = self.n_slots_frame;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_is_script = self.frame_is_script;
        let saved_fn_name = std::mem::replace(&mut self.cur_fn_name, t.name.clone());
        let saved_params = std::mem::take(&mut self.cur_params);

        self.frame_is_script = false;
        self.scopes = vec![HashMap::new()];
        self.next_slot = 0;
        self.n_slots_frame = 0;

        for _ in 0..fields.len() {
            self.fresh_slot()?;
        }
        self.emit_default_prologue(&proto.args)?;
        for i in 0..fields.len() {
            self.emit(Op::Load(i as u16), i as u32, t.span);
        }
        self.emit(Op::MakeObject(tidx), tidx, t.span);
        self.emit(Op::Halt, 0, t.span);

        let ctor_code = std::mem::take(&mut self.code);
        let ctor_slots = self.n_slots_frame;

        self.code = saved_code;
        self.next_slot = saved_next_slot;
        self.n_slots_frame = saved_n_slots;
        self.scopes = saved_scopes;
        self.frame_is_script = saved_is_script;
        self.cur_fn_name = saved_fn_name;
        self.cur_params = saved_params;

        let f = &mut self.functions[fidx as usize];
        f.code = ctor_code;
        f.n_slots = ctor_slots;
        Ok(fidx)
    }

    /// Recognize `ta.{sma,ema,rsi,crossover,crossunder}(...)` with the exact
    /// fused-op pattern: builtin `ta.*` callee, positional args only, and for
    /// the windowed ops a compile-time constant integer length >= 1 that fits
    /// in a u32. Returns the op and the constant length (0 for crosses).
    fn match_ta_fused(&self, call: &crate::ast::Call) -> Option<(crate::ir::Op, u32)> {
        use crate::ast::{ConstantValue, Expr};
        // Callee must be `ta.<name>` resolved literally.
        let mut callee: &Expr = &call.func;
        loop {
            match callee {
                Expr::Specialize(sp) => callee = &sp.value,
                Expr::Qualify(q) => callee = &q.value,
                _ => break,
            }
        }
        let attr = match callee {
            Expr::Attribute(a) => a,
            _ => return None,
        };
        let ns = match attr.value.as_ref() {
            Expr::Name(n) => n.id.as_str(),
            _ => return None,
        };
        if ns != "ta" {
            return None;
        }
        if call.args.iter().any(|a| a.name.is_some()) {
            return None;
        }
        let int_len = |e: &Expr| -> Option<u32> {
            match e {
                Expr::Constant(c) => match &c.value {
                    ConstantValue::Int(i) if *i >= 1 && (*i as u128) <= u32::MAX as u128 => {
                        Some(*i as u32)
                    }
                    ConstantValue::Float(f)
                        if f.fract() == 0.0 && *f >= 1.0 && *f <= u32::MAX as f64 =>
                    {
                        Some(*f as u32)
                    }
                    _ => None,
                },
                _ => None,
            }
        };
        match attr.attr.as_str() {
            "sma" | "ema" | "rsi" => {
                if call.args.len() != 2 {
                    return None;
                }
                if let Some(len) = int_len(&call.args[1].value) {
                    let op = match attr.attr.as_str() {
                        "sma" => crate::ir::Op::TaSma,
                        "ema" => crate::ir::Op::TaEma,
                        _ => crate::ir::Op::TaRsi,
                    };
                    return Some((op, len));
                }
                // `ta.sma(src, param)` — sweep-parameter length, loaded at
                // runtime. `a` carries the param slot in the caller and is
                // ignored by TaSmaDyn.
                if attr.attr == "sma" {
                    if let crate::ast::Expr::Param(p) = &call.args[1].value {
                        return Some((crate::ir::Op::TaSmaDyn, p.slot));
                    }
                }
                None
            }
            "crossover" | "crossunder" => {
                if call.args.len() != 2 {
                    return None;
                }
                let op = if attr.attr == "crossover" {
                    crate::ir::Op::TaCrossover
                } else {
                    crate::ir::Op::TaCrossunder
                };
                Some((op, 0))
            }
            _ => None,
        }
    }

    /// Emit the fused ta op. Evaluates the source argument(s) in written
    /// order, baking the constant length into the operand; the generic
    /// `CallDyn` path is used for anything that does not match exactly.
    fn emit_ta_fused(
        &mut self,
        call: &crate::ast::Call,
        fused: (crate::ir::Op, u32),
    ) -> Result<(), IrError> {
        let (op, len) = fused;
        match op {
            crate::ir::Op::TaSmaDyn => {
                // Push source, then the parameter (stack: [src, len]).
                self.expr(&call.args[0].value)?;
                self.emit(crate::ir::Op::LoadParam(len), len, call.span);
                self.emit(crate::ir::Op::TaSmaDyn, 0, call.span);
            }
            crate::ir::Op::TaSma | crate::ir::Op::TaEma | crate::ir::Op::TaRsi => {
                // Only arg0 (the source) is evaluated; the length is baked
                // into the operand. Stack effect: pop 1, push 1.
                self.expr(&call.args[0].value)?;
                self.emit(op, len, call.span);
            }
            _ => {
                for arg in &call.args {
                    self.expr(&arg.value)?;
                }
                self.emit(op, 0, call.span);
            }
        }
        Ok(())
    }

    /// `f(args...)` — resolves the callee, evaluates args left-to-right in
    /// written order, and emits the dynamic call. Unresolved bare names become
    /// `LoadFnName` for the "unknown function" error.
    fn lower_call(&mut self, call: &crate::ast::Call) -> Result<(), IrError> {
        // Fused `ta.{sma,ema,rsi,crossover,crossunder}` shortcuts: an exact
        // syntactic match is emitted as one IR op instead of the generic
        // callee-push + args + CallDyn sequence. Everything else falls
        // through to the generic path unchanged.
        if let Some(fused) = self.match_ta_fused(call) {
            return self.emit_ta_fused(call, fused);
        }
        // `f<int>(...)` / qualified callees: unwrap type arguments (they are
        // parsed, never monomorphized — mirrors the interpreter).
        let mut callee: &Expr = &call.func;
        loop {
            match callee {
                Expr::Specialize(sp) => callee = &sp.value,
                Expr::Qualify(q) => callee = &q.value,
                _ => break,
            }
        }
        match callee {
            Expr::Name(n) => {
                // A binding produced by a `FunctionDef` wins over a bare
                // global builtin (PYNE `_SITE_B`); a non-function binding
                // loses to the builtin.
                let user_fn = self
                    .resolve(&n.id)
                    .is_some_and(|r| self.function_bindings.contains(&r));
                let builtin = if user_fn {
                    None
                } else {
                    // Same precedence as the interpreter: global builtins,
                    // then the plot family, then the bare legacy indicators
                    // (`ao`, `aroon`, …). The last one is interpreter-only in
                    // name resolution; the VM dispatches its `legacy.*` tag
                    // through `legacy::call`.
                    crate::eval::global_builtin(&n.id)
                        .or_else(|| crate::eval::plot_tag(&n.id))
                        .or_else(|| crate::eval::legacy::builtin_tag(&n.id))
                };
                if let Some(tag) = builtin {
                    let idx = self.intern_string(tag);
                    self.emit(Op::LoadBuiltin(idx), idx, n.span);
                } else {
                    match self.resolve(&n.id) {
                        Some(r) => self.emit_load(r, n.span),
                        None => {
                            let idx = self.intern_string(&n.id);
                            self.emit(Op::LoadFnName(idx), idx, call.span);
                        }
                    }
                }
            }
            other => {
                self.expr(other)?;
            }
        }
        let mut bindings = Vec::with_capacity(call.args.len());
        for arg in &call.args {
            self.expr(&arg.value)?;
            match &arg.name {
                None => bindings.push(crate::ir::ArgBinding::Positional),
                Some(name) => {
                    let idx = self.intern_string(name);
                    bindings.push(crate::ir::ArgBinding::Named(idx));
                }
            }
        }
        let site = self.call_sites.len() as u32;
        self.call_sites.push(bindings);
        let argc = call.args.len() as u32;
        let span = call.span;
        let ins = Instr {
            op: Op::CallDyn(site, argc),
            a: site,
            b: argc,
            c: 0,
            span: self.intern_span(span),
        };
        self.code.push(ins);
        Ok(())
    }

    /// `"target[index] = <value already evaluated>"` — emits base/index and the store.
    /// Assumes the RHS value is on top of stack (Assign/ReAssign evaluate it first).
    fn subscript_store(&mut self, sub: &crate::ast::Subscript, span: Span) -> Result<(), IrError> {
        self.expr(&sub.value)?;
        match &sub.slice {
            Some(s) => self.expr(s)?,
            None => return Err(IrError::new(Some(sub.span), "subscript requires an index")),
        }
        self.emit(Op::ArraySet, 0, span);
        Ok(())
    }

    /// `for x in it` — snapshots the iterable, iterates with a plain index.
    fn for_in(&mut self, f: &crate::ast::ForIn, span: Span) -> Result<(), IrError> {
        let src = self.fresh_slot()?;
        let idx = self.fresh_slot()?;
        let lastv = self.fresh_slot()?;

        // Validate the target up front so the snapshot op knows the shape it
        // must enforce: a map only iterates through `[key, value]`.
        let pair_target = match &f.target {
            Expr::Name(_) => false,
            Expr::Tuple(t) if t.elts.len() == 2 => match (&t.elts[0], &t.elts[1]) {
                (Expr::Name(_), Expr::Name(_)) => true,
                _ => {
                    return Err(IrError::new(
                        Some(t.span),
                        "for-in destructuring target must be [index, value] names",
                    ))
                }
            },
            Expr::Tuple(t) => {
                return Err(IrError::new(
                    Some(t.span),
                    "for-in destructuring target must be [index, value] names",
                ))
            }
            other => {
                return Err(IrError::new(
                    Some(other.span()),
                    "for-in target must be a name or [index, value]",
                ))
            }
        };

        // iterable → snapshot (Na passes through; non-array/map traps in the op)
        self.expr(&f.iter)?;
        self.emit(Op::ForInSnapshot(if pair_target { 1 } else { 0 }), 0, span);
        self.emit(Op::Store(src), src as u32, span);
        let zero = self.intern_const(Value::Int(0))?;
        self.emit(Op::Const(zero), zero, span);
        self.emit(Op::Store(idx), idx as u32, span);
        let na = self.intern_const(Value::Na)?;
        self.emit(Op::Const(na), na, span);
        self.emit(Op::Store(lastv), lastv as u32, span);

        self.break_jumps.push(Vec::new());
        self.continue_jumps.push(Vec::new());

        let header = self.code.len() as u32;
        // idx < len(src)  (Na length → comparison false → exit; zero iterations on na)
        self.emit(Op::Load(idx), idx as u32, span);
        self.emit(Op::Load(src), src as u32, span);
        self.emit(Op::ForInLen, 0, span);
        self.emit(Op::Cmp(2), 2, span); // Lt
        let j_exit = self.emit(Op::JumpIfFalse, u32::MAX, span);

        self.push_scope();
        match &f.target {
            Expr::Name(n) => {
                let target = self.declare(&n.id)?;
                self.emit(Op::Load(src), src as u32, span);
                self.emit(Op::Load(idx), idx as u32, span);
                self.emit(Op::ForInBind(0), 0, span);
                self.emit_store(target, span);
            }
            // PYNE `for [index, value] in array` is `enumerate`; over a map it
            // is `(key, value)` in insertion order.
            Expr::Tuple(t) if t.elts.len() == 2 => {
                let (a, b) = match (&t.elts[0], &t.elts[1]) {
                    (Expr::Name(a), Expr::Name(b)) => (a, b),
                    _ => unreachable!("target shape validated above"),
                };
                let ia = self.declare(&a.id)?;
                let ib = self.declare(&b.id)?;
                self.emit(Op::Load(src), src as u32, span);
                self.emit(Op::Load(idx), idx as u32, span);
                self.emit(Op::ForInBind(1), 1, span);
                self.emit_store(ia, span);
                self.emit(Op::Load(src), src as u32, span);
                self.emit(Op::Load(idx), idx as u32, span);
                self.emit(Op::ForInBind(2), 2, span);
                self.emit_store(ib, span);
            }
            _ => unreachable!("target shape validated above"),
        }

        for (i, s) in f.body.iter().enumerate() {
            self.stmt(s, i == f.body.len() - 1)?;
        }
        self.pop_scope();
        self.emit(Op::Store(lastv), lastv as u32, span);

        let cont_ip = self.code.len() as u32;
        self.emit(Op::Load(idx), idx as u32, span);
        let one = self.intern_const(Value::Int(1))?;
        self.emit(Op::Const(one), one, span);
        self.emit(Op::Add, 0, span);
        self.emit(Op::Store(idx), idx as u32, span);
        self.emit(Op::Jump, header, span);

        let exit_ip = self.code.len() as u32;
        self.patch(j_exit, exit_ip);
        for j in self.break_jumps.pop().unwrap() {
            self.patch(j, exit_ip);
        }
        self.emit(Op::Load(lastv), lastv as u32, span);
        for j in self.continue_jumps.pop().unwrap() {
            self.patch(j, cont_ip);
        }
        Ok(())
    }

    /// var/varip: persist the slot's current value under `span_idx` and
    /// register the slot for write-through on later stores.
    fn emit_persist_define(&mut self, span_idx: u32, target: NameRef, span: Span) {
        let enc = enc_ref(target);
        let ins = Instr {
            op: Op::PersistDefine,
            a: span_idx,
            b: enc,
            c: 0,
            span: self.intern_span(span),
        };
        self.code.push(ins);
    }

    /// Emit `Op::TrackBind` before a store to a simple name so the stored
    /// scalar binding carries per-variable bar history. `span` keys the
    /// variable's history buffer (span start); same statement → same buffer
    /// across bars. Tracking starts on the first int/float/bool bound by this
    /// statement; with `no_start` (augmented assignment) the op only writes
    /// through to an already-tracked binding and leaves untracked names alone
    /// (mirrors the interpreter: an int binding promoted by `/=` is not
    /// silently retyped).
    fn emit_track(&mut self, r: NameRef, span: Span, no_start: bool) {
        let a = self.intern_span(span);
        self.code.push(Instr {
            op: Op::TrackBind,
            a,
            b: enc_ref(r),
            c: u32::from(no_start),
            span: a,
        });
    }

    /// Emit `Op::TrackBind` for a `var`/`varip` declaration (c bit 1): the
    /// history buffer is keyed by the declaration's span (the persist key)
    /// and `na` values start history, so an unwritten `var x` reads `na`
    /// before its first write.
    fn emit_track_var(&mut self, r: NameRef, span: Span) {
        let a = self.intern_span(span);
        self.code.push(Instr {
            op: Op::TrackBind,
            a,
            b: enc_ref(r),
            c: 2,
            span: a,
        });
    }

    fn emit_binop(&mut self, op: BinOp, span: Span) -> Result<(), IrError> {
        let op = match op {
            BinOp::Add => Op::Add,
            BinOp::Sub => Op::Sub,
            BinOp::Mult => Op::Mul,
            BinOp::Div => Op::Div,
            BinOp::Mod => Op::Mod,
            BinOp::BitAnd => Op::BitAnd,
            BinOp::BitOr => Op::BitOr,
            BinOp::BitXor => Op::BitXor,
            BinOp::LShift => Op::Shl,
            BinOp::RShift => Op::Shr,
        };
        self.emit(op, 0, span);
        Ok(())
    }
}

/// Encode a name ref for slot-carrying ops (`PersistDefine`/`TrackBind`):
/// bit31 set = frame-local slot, otherwise the absolute global slot index.
fn enc_ref(r: NameRef) -> u32 {
    match r {
        NameRef::Global(g) => g as u32,
        NameRef::Local(l) => 0x8000_0000 | l as u32,
    }
}

fn cmp_op_tag(op: &CmpOp) -> u8 {
    match op {
        CmpOp::Eq => 0,
        CmpOp::NotEq => 1,
        CmpOp::Lt => 2,
        CmpOp::LtE => 3,
        CmpOp::Gt => 4,
        CmpOp::GtE => 5,
    }
}

fn node_kind(e: &Expr) -> &'static str {
    match e {
        Expr::Name(_) => "name",
        Expr::Constant(_) => "constant",
        Expr::BinOp(_) => "binary operation",
        Expr::Compare(_) => "comparison",
        Expr::BoolOp(_) => "boolean operation",
        Expr::UnaryOp(_) => "unary operation",
        Expr::Call(_) => "call",
        Expr::Subscript(_) => "subscript",
        Expr::Attribute(_) => "member access",
        Expr::Tuple(_) => "tuple",
        Expr::Conditional(_) => "conditional",
        Expr::If(_) => "if-expression",
        Expr::Switch(_) => "switch",
        Expr::Once(_) => "once",
        Expr::ForTo(_) => "for loop",
        Expr::ForIn(_) => "for-in loop",
        Expr::While(_) => "while loop",
        Expr::Specialize(_) | Expr::Qualify(_) => "qualified type",
        Expr::Param(_) => "sweep parameter",
    }
}

/// Interpreter-verbatim constant mapping (incl. color literals `#rrggbb`).
fn const_value(c: &Constant) -> Value {
    if c.kind.as_deref() == Some("#") {
        if let ConstantValue::Str(s) = &c.value {
            return Value::Color(std::rc::Rc::from(s.clone()));
        }
    }
    match &c.value {
        ConstantValue::Int(i) => Value::Int(*i),
        ConstantValue::Float(f) => Value::Float(*f),
        ConstantValue::Bool(b) => Value::Bool(*b),
        ConstantValue::Str(s) => Value::Str(std::rc::Rc::from(s.clone())),
    }
}
