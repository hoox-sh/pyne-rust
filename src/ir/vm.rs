// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Stack VM: scalar + control flow + functions (slice 5d).
//!
//! Frame model: the script is frame 0; each `CallDyn` pushes a frame.
//! Locals are addressed relative to the frame's slot base; globals are
//! absolute slot indices (`LoadGlobal`/`StoreGlobal`). Slots are Na-initialized
//! when allocated and truncated on return, so recursion just works.

use super::{Module, Op};
use crate::ast::UnaryOp;
use crate::eval::{binop, compare, unary_op, EvalError, Value, VarKey};

const GLOBAL_SEEDS: &[(&str, Value)] = super::lower::GLOBAL_SEEDS;
const MAX_CALL_DEPTH: u32 = 256;

/// Per-run execution context: the interpreter environment ta.*, plots,
/// request.security and var/varip persistence run against, plus the bar
/// position (barstate and the series constructors).
pub(crate) struct Cx<'a> {
    pub env: &'a mut crate::eval::Env,
    pub bar_index: usize,
    pub bar_total: usize,
}

/// Headless entry (no bar context): seeds globals and runs the script once.
pub fn run(module: &Module) -> Result<Value, EvalError> {
    run_with_options(module, &crate::eval::EvalOptions::default())
}

/// [`run`] with explicit import options (library search paths).
pub(crate) fn run_with_options(
    module: &Module,
    options: &crate::eval::EvalOptions,
) -> Result<Value, EvalError> {
    let mut env = crate::eval::Env::new();
    env.set_import_state(std::rc::Rc::new(std::cell::RefCell::new(
        crate::library::ImportState::new(options.library_paths.clone()),
    )));
    env.set_random_seed(options.random_seed);
    env.set_input_overrides(std::rc::Rc::new(options.input_overrides.clone()));
    let mut vm = Vm::new(module, None);
    vm.reset();
    let mut cx = Cx {
        env: &mut env,
        bar_index: 0,
        bar_total: 0,
    };
    // Mirror the bar-loop boundary: script consumers see scalars, not the
    // detached series view of a tracked scalar binding.
    Ok(crate::eval::unbox_series(vm.exec(&mut cx)?))
}

/// Reusable execution context for the IR bar loop. Slots, the operand
/// stack, the frame stack and the bound-bits vector are reset per bar
/// instead of re-allocated, so a steady-state bar performs no heap
/// allocation for the VM's own state.
///
/// `slot_init`/`bound_init` are the templates built from the bar seeds once
/// at construction; `reset` re-applies them, which reproduces the historical
/// per-bar "fresh VM" semantics exactly (globals re-seeded, script slots Na,
/// `bound` back to seed-only, script frame cleared).
pub(crate) struct Vm<'m> {
    module: &'m Module,
    slot_init: Vec<Value>,
    bound_init: Vec<bool>,
    slots: Vec<Value>,
    bound: Vec<bool>,
    stack: Vec<Value>,
    bool_chains: Vec<(bool, bool)>,
    frames: Vec<Frame>,
    script_base: usize,
    /// Scratch buffer reused by `Op::CallDyn` (avoids 1–2 allocations per
    /// call). Named arguments get a fresh `Vec` only when a call site
    /// actually carries them.
    call_args: Vec<Value>,
}

impl<'m> Vm<'m> {
    /// Build a context for `module`. `seeds` overwrites absolute global
    /// slots once (OHLCV series, time, bar_index); they are re-applied on
    /// every `reset`.
    pub(crate) fn new(module: &'m Module, seeds: Option<&[(u16, Value)]>) -> Self {
        let g = module.n_globals as usize;
        let mut slot_init: Vec<Value> = (0..g)
            .map(|i| {
                GLOBAL_SEEDS
                    .get(i)
                    .map(|(_, v)| v.clone())
                    .unwrap_or(Value::Na)
            })
            .collect();
        let mut bound_init: Vec<bool> = vec![false; g];
        for b in bound_init.iter_mut().take(GLOBAL_SEEDS.len().min(g)) {
            *b = true;
        }
        if let Some(seeds) = seeds {
            for (idx, v) in seeds {
                slot_init[*idx as usize] = v.clone();
                bound_init[*idx as usize] = true;
            }
        }
        let script_base = slot_init.len();
        slot_init.resize(script_base + module.n_slots as usize, Value::Na);
        let frames = vec![Frame {
            func: None,
            pc: 0,
            base: script_base,
            stack_base: 0,
            bound: 0,
            persist: std::collections::HashMap::new(),
            tracked: std::collections::HashMap::new(),
            call_site: None,
        }];
        Vm {
            module,
            slot_init: slot_init.clone(),
            bound: bound_init.clone(),
            slots: slot_init,
            bound_init,
            stack: Vec::with_capacity(64),
            bool_chains: Vec::with_capacity(4),
            frames,
            script_base,
            call_args: Vec::new(),
        }
    }

    /// Reset for the next bar: re-apply the seed template, clear the stack
    /// and the script frame (keeping their capacity). No heap allocation in
    /// steady state.
    pub(crate) fn reset(&mut self) {
        // `return_from` truncates `slots` to the base of the returning
        // frame, so a bar that called functions ends shorter than the
        // template. Re-extend (the tail is Na anyway) before copying.
        if self.slots.len() < self.slot_init.len() {
            self.slots.resize(self.slot_init.len(), Value::Na);
        }
        self.slots.clone_from_slice(&self.slot_init);
        self.bound.clone_from_slice(&self.bound_init);
        self.stack.clear();
        self.bool_chains.clear();
        // Function frames pushed during the bar are dropped; the script
        // frame is recycled in place (its maps keep their capacity but are
        // emptied, preserving the old fresh-frame-per-bar semantics). A
        // clean `Halt` pops the script frame entirely, so push it afresh.
        self.frames.truncate(1);
        if self.frames.is_empty() {
            self.frames.push(Frame {
                func: None,
                pc: 0,
                base: self.script_base,
                stack_base: 0,
                bound: 0,
                persist: std::collections::HashMap::new(),
                tracked: std::collections::HashMap::new(),
                call_site: None,
            });
        } else {
            let f = &mut self.frames[0];
            f.func = None;
            f.pc = 0;
            f.base = self.script_base;
            f.stack_base = 0;
            f.bound = 0;
            f.call_site = None;
            f.persist.clear();
            f.tracked.clear();
        }
    }

    /// Run one bar. `bar_index`/`bar_total` feed `barstate` and the ta
    /// memo; `env` carries the shared session (borrowed mutably per op).
    pub(crate) fn run_bar(
        &mut self,
        bar_index: usize,
        bar_total: usize,
        env: &mut crate::eval::Env,
    ) -> Result<Value, EvalError> {
        self.reset();
        let mut cx = Cx {
            env,
            bar_index,
            bar_total,
        };
        self.exec(&mut cx)
    }
}

struct Frame {
    /// Index into `module.functions`, or `None` for the script frame.
    func: Option<usize>,
    /// Instruction pointer within this frame's code.
    pc: usize,
    /// Absolute index of this frame's first local slot.
    base: usize,
    /// Operand-stack height at frame entry; truncated on return.
    stack_base: usize,
    /// Bound-argument bitmask (bit i = param i bound).
    bound: u64,
    /// var/varip bindings in this frame: slot → persist key.
    persist: std::collections::HashMap<u16, VarKey>,
    /// Tracked scalar-binding history: slot → history-buffer key.
    /// Locals: keyed by this frame's slot; globals: frames[0]'s map, keyed by
    /// the global slot. See `Op::TrackBind`.
    tracked: std::collections::HashMap<u16, VarKey>,
    /// Span start of the call expression that created this frame
    /// (`None` for the script frame). Composed into [`VarKey`] for
    /// `var`/`varip` state, mirroring PYNE's per-call-site clones.
    call_site: Option<u64>,
}

impl<'m> Vm<'m> {
    fn exec(&mut self, cx: &mut Cx<'_>) -> Result<Value, EvalError> {
        let module = self.module;
        let slots = &mut self.slots;
        let bound = &mut self.bound;
        let stack = &mut self.stack;
        let bool_chains = &mut self.bool_chains;
        let frames = &mut self.frames;
        let call_args = &mut self.call_args;

        macro_rules! underflow {
            ($ins:expr) => {
                return Err(EvalError {
                    message: format!("stack underflow — verifier bug"),
                    span: Some(module.spans[$ins.span as usize]),
                })
            };
        }
        macro_rules! pop {
            ($ins:expr) => {
                match stack.pop() {
                    Some(v) => v,
                    None => underflow!($ins),
                }
            };
        }

        let mut cur = 0usize; // index into frames
        loop {
            // Resolve current frame code.
            let code: &[crate::ir::Instr] = match frames[cur].func {
                None => &module.code,
                Some(fi) => &module.functions[fi].code,
            };
            let pc = frames[cur].pc;
            if pc >= code.len() {
                // Implicit halt: fall off the end.
                return_from(&mut *frames, &mut *stack, &mut *slots, module)?;
                if frames.is_empty() {
                    return Ok(stack.pop().unwrap_or(Value::Na));
                }
                cur = frames.len() - 1;
                continue;
            }
            let ins = &code[pc];
            let span = module.spans[ins.span as usize];
            match ins.op {
                Op::Const(i) => stack.push(module.consts[i as usize].clone()),
                Op::Import(i) => {
                    let spec = &module.imports[i as usize];
                    match crate::library::load(
                        &spec.namespace,
                        &spec.name,
                        spec.version,
                        &spec.alias,
                        span,
                        cx.env,
                    ) {
                        Ok(m) => stack.push(crate::eval::Value::Library(m)),
                        Err(e) => return Err(e),
                    }
                }
                Op::Load(s) => stack.push(slots[frame_base(frames[cur].base) + s as usize].clone()),
                Op::Store(s) => {
                    let v = pop!(ins);
                    if let Some(&key) = frames[cur].persist.get(&s) {
                        persist_write(cx, key, &v);
                    }
                    slots[frame_base(frames[cur].base) + s as usize] = v;
                }
                Op::LoadGlobal(s) => {
                    if !bound[s as usize] {
                        let name = module
                            .globals
                            .iter()
                            .find(|(_, slot)| *slot == s)
                            .map(|(n, _)| n.as_str())
                            .unwrap_or("?");
                        return Err(EvalError {
                            message: format!("undefined name `{name}`"),
                            span: Some(span),
                        });
                    }
                    stack.push(slots[s as usize].clone());
                }
                Op::StoreGlobal(s) => {
                    let v = pop!(ins);
                    if let Some(&key) = frames[0].persist.get(&s) {
                        persist_write(cx, key, &v);
                    }
                    slots[s as usize] = v;
                    bound[s as usize] = true;
                }
                Op::LoadNamed(i) | Op::LoadFnName(i) => {
                    let name = &module.strings[i as usize];
                    match module.fn_lookup(name).filter(|slot| bound[*slot as usize]) {
                        Some(slot) => stack.push(slots[slot as usize].clone()),
                        None => {
                            let msg = if matches!(ins.op, Op::LoadFnName(_)) {
                                format!("unknown function `{name}`")
                            } else {
                                format!("undefined name `{name}`")
                            };
                            return Err(EvalError {
                                message: msg,
                                span: Some(span),
                            });
                        }
                    }
                }
                Op::TestBound(p) => {
                    let bound = (frames[cur].bound >> p) & 1 == 1;
                    stack.push(Value::Bool(bound));
                }
                Op::FunctionValue(i) => {
                    stack.push(Value::Function(std::rc::Rc::clone(
                        &module.functions[i as usize].proto,
                    )));
                }
                Op::TypeValue(t) => {
                    stack.push(Value::Type(std::rc::Rc::clone(
                        &module.types[t as usize].td,
                    )));
                }
                Op::MakeObject(t) => {
                    let ty = &module.types[t as usize];
                    let n = ty.fields.len();
                    let mut fields: Vec<(String, Value)> = Vec::with_capacity(n);
                    for name in ty.fields.iter().rev() {
                        fields.push((name.clone(), stack.pop().unwrap_or(Value::Na)));
                    }
                    fields.reverse();
                    stack.push(Value::Object(std::rc::Rc::new(std::cell::RefCell::new(
                        crate::eval::UdtInstance {
                            type_name: ty.name.clone(),
                            fields,
                        },
                    ))));
                }
                Op::MakeEnum(e) => {
                    let info = &module.enums[e as usize];
                    let n = info.members.len();
                    let mut values: Vec<Value> = Vec::with_capacity(n);
                    for _ in 0..n {
                        values.push(pop!(ins));
                    }
                    values.reverse();
                    let fields = info.members.iter().cloned().zip(values).collect();
                    stack.push(crate::eval::make_enum_value(&info.name, fields));
                }
                Op::SetField(attr_idx) => {
                    let attr = module.strings[attr_idx as usize].as_str();
                    // Stack is [value, receiver] with the receiver on top
                    // (RHS evaluates before the receiver, mirroring the interpreter).
                    let recv = pop!(ins);
                    let v = pop!(ins);
                    match recv {
                    Value::Object(obj) => {
                        let ok = obj.borrow_mut().set_field(attr, v.clone());
                        if !ok {
                            let t = obj.borrow().type_name.clone();
                            return Err(EvalError {
                                message: format!("no field `{attr}` on type `{t}`"),
                                span: Some(span),
                            });
                        }
                        stack.push(v);
                    }
                    other => {
                        return Err(EvalError {
                            message: format!(
                                "cannot assign member on {} (only UDT instances support field assignment)",
                                crate::eval::type_name(&other)
                            ),
                            span: Some(span),
                        })
                    }
                }
                }
                Op::CallDyn(_, _) => {
                    // Caller resumes at the next instruction after the call.
                    frames[cur].pc = pc + 1;
                    let argc = ins.b as usize;
                    let site = &module.call_sites[ins.a as usize];
                    call_args.clear();
                    for _ in 0..argc {
                        call_args.push(pop!(ins));
                    }
                    call_args.reverse();
                    let args: &[Value] = &call_args[..];
                    let callee = pop!(ins);
                    if frames.len() >= MAX_CALL_DEPTH as usize {
                        return Err(EvalError {
                            message: format!(
                                "maximum call depth of {MAX_CALL_DEPTH} exceeded (recursion limit)"
                            ),
                            span: Some(span),
                        });
                    }
                    // Script declarations (`indicator`/`strategy`/`library`)
                    // re-execute every bar. If the declaration is unchanged
                    // since the previous bar, skip the whole path without
                    // building named/args vectors — comparing is borrow-only.
                    if let Value::Builtin(tag) = &callee {
                        if matches!(*tag, "indicator" | "study" | "strategy" | "library") {
                            if let Some(sess) = cx.env.session_rc() {
                                let hit = crate::eval::decl_cache_matches(
                                    &sess.borrow(),
                                    tag,
                                    args,
                                    site,
                                    &module.strings,
                                );
                                drop(sess);
                                if hit {
                                    stack.push(Value::Na);
                                    continue;
                                }
                            }
                        }
                    }
                    // Builtins execute inline (no frame). `input.*` tolerates
                    // (and drops) named args; `array.*` binds them via its spec
                    // table; everything else rejects them, mirroring the
                    // interpreter. `ta.*` / `request.*` are not in this IR — they
                    // need series state (slice 5g).
                    // Split written-order args into positional / named once.
                    // The common all-positional case borrows the reused scratch
                    // buffer; a compact owned Vec is built only when the call
                    // site actually carries named arguments.
                    let has_any_named = site
                        .iter()
                        .any(|b| matches!(b, super::ArgBinding::Named(_)));
                    let mut named: Vec<(String, Value)> = Vec::new();
                    let positional: std::borrow::Cow<'_, [Value]> = if has_any_named {
                        let mut v = Vec::with_capacity(args.len());
                        for (binding, value) in site.iter().zip(args.iter()) {
                            match binding {
                                super::ArgBinding::Positional => v.push(value.clone()),
                                super::ArgBinding::Named(idx) => named
                                    .push((module.strings[*idx as usize].clone(), value.clone())),
                            }
                        }
                        std::borrow::Cow::Owned(v)
                    } else {
                        std::borrow::Cow::Borrowed(args)
                    };
                    let has_named = !named.is_empty();
                    let any_series = positional.iter().any(crate::eval::value_is_series);
                    match &callee {
                        Value::Builtin(tag) => {
                            // Plot-family and request.security take named args;
                            // everything outside input.* rejects them.
                            if tag.starts_with("strategy.") {
                                let v = crate::eval::strategy_call(
                                    tag,
                                    &positional,
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::tag_is_plot(tag) {
                                let decl_snap =
                                    matches!(*tag, "indicator" | "study" | "strategy" | "library")
                                        .then(|| (args.to_vec(), named.clone(), *tag));
                                let v = crate::eval::plots_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                if let Some((args_snap, named_snap, decl_tag)) = decl_snap {
                                    if let Some(sess) = cx.env.session_rc() {
                                        sess.borrow_mut().decl_cache =
                                            Some(crate::eval::DeclCache {
                                                tag: decl_tag,
                                                args: args_snap,
                                                named: named_snap,
                                            });
                                    }
                                }
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::request::is_request_tag(tag) {
                                let v = crate::eval::request::call_request(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if *tag == "alertcondition" {
                                let v = crate::eval::alerts_call(
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_host_tag(tag) {
                                if !named.is_empty() {
                                    return Err(EvalError {
                                        message: format!(
                                            "builtin `{tag}` does not accept named arguments"
                                        ),
                                        span: Some(span),
                                    });
                                }
                                let v = crate::eval::host_call(tag, &positional, span, cx.env)?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_label_tag(tag) {
                                let v = crate::eval::labels_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_line_tag(tag) {
                                let v = crate::eval::lines_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_table_tag(tag) {
                                let v = crate::eval::tables_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_box_tag(tag) {
                                let v = crate::eval::boxes_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_polyline_tag(tag) {
                                let v = crate::eval::polylines_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_linefill_tag(tag) {
                                let v = crate::eval::linefills_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            if crate::eval::is_chart_point_tag(tag) {
                                let v = crate::eval::chart_points_call(
                                    tag,
                                    positional.into_owned(),
                                    named,
                                    span,
                                    cx.env,
                                )?;
                                stack.push(v);
                                continue;
                            }
                            // Bare legacy indicators (`ao`, `aroon`, …) lower to
                            // `legacy.<name>`; dispatch exactly like the
                            // interpreter — no named args, span-keyed state and
                            // memo inside `legacy::call`, series-wrapped here.
                            if let Some(rest) = tag.strip_prefix("legacy.") {
                                if !named.is_empty() {
                                    return Err(EvalError {
                                        message: format!(
                                            "builtin `{tag}` does not accept named arguments"
                                        ),
                                        span: Some(span),
                                    });
                                }
                                let v = crate::eval::legacy::call(rest, &positional, span, cx.env)?;
                                stack.push(crate::eval::maybe_wrap_series(
                                    cx.env,
                                    crate::eval::SiteKey::Slot(
                                        module.site_series[ins.span as usize],
                                    ),
                                    any_series,
                                    v,
                                ));
                                continue;
                            }
                            // `input.*` accepts named args (merged PYNE-style by
                            // call_input); `array.*` maps them onto parameter slots
                            // via its spec table; everything else rejects them
                            // inside `call_builtin_named`.
                            if let Some(rest) = tag.strip_prefix("ta.") {
                                let v = crate::eval::ta_call_site(
                                    rest,
                                    &positional,
                                    span,
                                    cx.env,
                                    Some(module.site_ta[ins.span as usize]),
                                    Some(module.site_series[ins.span as usize]),
                                )?;
                                stack.push(crate::eval::maybe_wrap_series(
                                    cx.env,
                                    crate::eval::SiteKey::Slot(
                                        module.site_series[ins.span as usize],
                                    ),
                                    any_series,
                                    v,
                                ));
                                continue;
                            }
                            if let Some(rest) = tag.strip_prefix("timeframe.") {
                                let v =
                                    crate::eval::timeframe::call(rest, &positional, span, cx.env)?;
                                stack.push(crate::eval::maybe_wrap_series(
                                    cx.env,
                                    crate::eval::SiteKey::Slot(
                                        module.site_series[ins.span as usize],
                                    ),
                                    any_series,
                                    v,
                                ));
                                continue;
                            }
                            if tag.starts_with("input.") {
                                let close = cx.env.get("close").cloned().unwrap_or(Value::Na);
                                match crate::eval::call_input(
                                    tag,
                                    &positional,
                                    named,
                                    span,
                                    close,
                                    cx.env.input_overrides_opt(),
                                ) {
                                    Ok(v) => {
                                        stack.push(crate::eval::maybe_wrap_series(
                                            cx.env,
                                            crate::eval::SiteKey::Slot(
                                                module.site_series[ins.span as usize],
                                            ),
                                            any_series,
                                            v,
                                        ));
                                        continue;
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            match crate::eval::call_builtin_named(
                                tag,
                                &positional,
                                named,
                                span,
                                cx.env,
                            ) {
                                Ok(v) => {
                                    stack.push(crate::eval::maybe_wrap_series(
                                        cx.env,
                                        crate::eval::SiteKey::Slot(
                                            module.site_series[ins.span as usize],
                                        ),
                                        any_series,
                                        v,
                                    ));
                                    continue;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        Value::BoundBuiltin(def) => {
                            if has_named {
                                return Err(EvalError {
                                    message: format!(
                                        "builtin `{}` does not accept named arguments",
                                        def.name
                                    ),
                                    span: Some(span),
                                });
                            }
                            let mut pos = Vec::with_capacity(positional.len() + 1);
                            pos.push(def.receiver.clone());
                            pos.extend(positional.iter().cloned());
                            match crate::eval::call_builtin(def.name, &pos, span, cx.env) {
                                Ok(v) => {
                                    stack.push(v);
                                    continue;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        Value::Na => {
                            // PYNE: a non-callable callee soft-fails to `na`
                            // (member access on a built-in scalar with no
                            // matching method yields `na`, and calling it is
                            // also `na`).
                            stack.push(Value::Na);
                            continue;
                        }
                        Value::LibraryFn(f) => {
                            match crate::library::call_library_fn(
                                f,
                                span,
                                &positional,
                                &named,
                                cx.env,
                            ) {
                                Ok(v) => {
                                    stack.push(v);
                                    continue;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        Value::Namespace(ns) => {
                            // Bare `input(...)` routes like the interpreter: the
                            // defval is returned unchanged.
                            if &**ns == "input" {
                                let close = cx.env.get("close").cloned().unwrap_or(Value::Na);
                                match crate::eval::call_input(
                                    "input",
                                    &positional,
                                    named,
                                    span,
                                    close,
                                    cx.env.input_overrides_opt(),
                                ) {
                                    Ok(v) => {
                                        stack.push(crate::eval::maybe_wrap_series(
                                            cx.env,
                                            crate::eval::SiteKey::Slot(
                                                module.site_series[ins.span as usize],
                                            ),
                                            any_series,
                                            v,
                                        ));
                                        continue;
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            return Err(EvalError {
                                message: format!("`{ns}` is a namespace, not a function"),
                                span: Some(span),
                            });
                        }
                        _ => {}
                    }
                    // Unified dispatch: plain functions, bound methods (receiver is
                    // prepended as slot 0) and UDT constructors (synthetic function
                    // tagged `is_ctor`, parameterized by field count).
                    let (fi_idx, func, receiver, receiver_slots): (
                        usize,
                        &crate::ir::Function,
                        Option<Value>,
                        usize,
                    ) = match &callee {
                        Value::Function(f) => match module.fn_index(f) {
                            Some(fi) => (fi, &module.functions[fi], None, 0),
                            None => {
                                return Err(EvalError {
                                    message: format!("unknown function `{}`", f.name),
                                    span: Some(span),
                                })
                            }
                        },
                        Value::BoundMethod(recv, def) => match module.fn_index(def) {
                            Some(fi) => (fi, &module.functions[fi], Some((**recv).clone()), 1),
                            None => {
                                return Err(EvalError {
                                    message: format!("unknown method `{}`", def.name),
                                    span: Some(span),
                                })
                            }
                        },
                        Value::Type(td) => {
                            match module
                                .types
                                .iter()
                                .position(|t| std::rc::Rc::ptr_eq(&t.td, td))
                            {
                                Some(ti) => {
                                    let ci = module.types[ti].ctor as usize;
                                    (ci, &module.functions[ci], None, 0)
                                }
                                None => {
                                    // A `Type` value imported from a library:
                                    // construction runs through the interpreter.
                                    match crate::eval::construct_udt(
                                        td,
                                        span,
                                        &positional,
                                        &named,
                                        cx.env,
                                    ) {
                                        Ok(v) => {
                                            stack.push(v);
                                            continue;
                                        }
                                        Err(e) => return Err(e),
                                    }
                                }
                            }
                        }
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "`{}` is not callable ({})",
                                    crate::eval::type_name(other),
                                    other
                                ),
                                span: Some(span),
                            })
                        }
                    };
                    // Frame for the callee
                    let base = slots.len();
                    slots.resize(base + func.n_slots as usize, Value::Na);
                    // Bind arguments (written order). Receiver (if any) occupies
                    // slot 0 first, then positional, then named — the interpreter's
                    // order, and the basis for its duplicate detection.
                    let n_params = func.params.len();
                    let n_positional = site
                        .iter()
                        .filter(|b| matches!(b, super::ArgBinding::Positional))
                        .count();
                    if n_positional + receiver_slots > n_params {
                        let msg = if func.is_ctor {
                            format!(
                                "`{}` takes at most {} field argument(s), got {}",
                                func.name, n_params, n_positional
                            )
                        } else {
                            format!(
                                "`{}` takes at most {} argument(s), got {}",
                                func.name,
                                n_params - receiver_slots,
                                n_positional
                            )
                        };
                        return Err(EvalError {
                            message: msg,
                            span: Some(span),
                        });
                    }
                    let mut pbound = vec![false; n_params];
                    if receiver_slots == 1 {
                        slots[base] = receiver.expect("receiver");
                        pbound[0] = true;
                    }
                    let mut positional_idx = receiver_slots;
                    for (i, binding) in site.iter().enumerate() {
                        match binding {
                            super::ArgBinding::Positional => {
                                slots[base + positional_idx] = args[i].clone();
                                pbound[positional_idx] = true;
                                positional_idx += 1;
                            }
                            super::ArgBinding::Named(nidx) => {
                                let name = module.strings[*nidx as usize].as_str();
                                match func.params.iter().position(|p| p.name == name) {
                                    Some(pi) => {
                                        if pbound[pi] {
                                            let msg = if func.is_ctor {
                                                format!(
                                                    "duplicate argument `{name}` for type `{}`",
                                                    func.name
                                                )
                                            } else {
                                                format!(
                                                    "duplicate argument `{name}` in call to `{}`",
                                                    func.name
                                                )
                                            };
                                            return Err(EvalError {
                                                message: msg,
                                                span: Some(span),
                                            });
                                        }
                                        slots[base + pi] = args[i].clone();
                                        pbound[pi] = true;
                                    }
                                    None => {
                                        let msg = if func.is_ctor {
                                            format!(
                                                "unknown argument `{name}` for type `{}`",
                                                func.name
                                            )
                                        } else {
                                            format!(
                                                "unknown argument `{name}` for function `{}`",
                                                func.name
                                            )
                                        };
                                        return Err(EvalError {
                                            message: msg,
                                            span: Some(span),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    let mut bmask = 0u64;
                    for (i, b) in pbound.iter().enumerate() {
                        if *b {
                            bmask |= 1 << i;
                        }
                    }
                    // Missing required arguments are an error only after all
                    // argument binding ran (interpreter order), before the body.
                    // Constructors never error: absent fields default to `na`.
                    if !func.is_ctor {
                        for (i, p) in func.params.iter().enumerate() {
                            if !pbound[i] && !p.has_default {
                                return Err(EvalError {
                                    message: format!(
                                        "missing argument `{}` for function `{}`",
                                        p.name, func.name
                                    ),
                                    span: Some(span),
                                });
                            }
                        }
                    }
                    // The callee runs at pc 0; the caller resumes just after the call.
                    frames.push(Frame {
                        func: Some(fi_idx),
                        pc: 0,
                        base,
                        stack_base: stack.len(),
                        bound: bmask,
                        persist: std::collections::HashMap::new(),
                        tracked: std::collections::HashMap::new(),
                        call_site: Some(module.spans[ins.span as usize].start as u64),
                    });
                    cur = frames.len() - 1;
                    continue;
                }
                // Fused ta.* steps: pop the source(s), run the shared ta
                // math against the site's persistent state, wrap the result
                // exactly like the CallDyn path (memo + series wrap), push.
                Op::TaSma | Op::TaEma | Op::TaRsi => {
                    let src = pop!(ins);
                    let is_series = crate::eval::value_is_series(&src);
                    let ta_slot = module.site_ta[ins.span as usize];
                    let series_slot = module.site_series[ins.span as usize];
                    let key = crate::eval::SiteKey::Slot(ta_slot);
                    let bar = cx.bar_index as u64;
                    let len = ins.a as usize;
                    let src_f = crate::eval::ta_src_val(&src);
                    // One session borrow for memo probe + state step + memo
                    // write + series wrap (see `Env::ta_fused_step`).
                    let out = cx.env.ta_fused_step(
                        key,
                        crate::eval::SiteKey::Slot(series_slot),
                        bar,
                        is_series,
                        || match ins.op {
                            Op::TaSma => crate::eval::TaState::Sma {
                                buf: std::collections::VecDeque::new(),
                                sum: 0.0,
                                nan: 0,
                            },
                            Op::TaEma => crate::eval::TaState::Smoothed {
                                prev: None,
                                seed: Vec::new(),
                            },
                            _ => crate::eval::TaState::Rsi {
                                prev: None,
                                avg_gain: None,
                                avg_loss: None,
                                seed_gain: Vec::new(),
                                seed_loss: Vec::new(),
                            },
                        },
                        |st| match ins.op {
                            Op::TaSma => crate::eval::ta_sma_step(st, src_f, len),
                            Op::TaEma => crate::eval::ta_smoothed_step(st, src_f, len, true),
                            _ => crate::eval::ta_rsi_step(st, src_f, len),
                        },
                    );
                    stack.push(out);
                }
                Op::TaCrossover | Op::TaCrossunder => {
                    let b = pop!(ins);
                    let a = pop!(ins);
                    let is_series =
                        crate::eval::value_is_series(&a) || crate::eval::value_is_series(&b);
                    let ta_slot = module.site_ta[ins.span as usize];
                    let series_slot = module.site_series[ins.span as usize];
                    let key = crate::eval::SiteKey::Slot(ta_slot);
                    let bar = cx.bar_index as u64;
                    let (fa, fb) = (crate::eval::ta_src_val(&a), crate::eval::ta_src_val(&b));
                    let kind = if ins.op == Op::TaCrossover {
                        crate::eval::TaCrossKind::Over
                    } else {
                        crate::eval::TaCrossKind::Under
                    };
                    let out = cx.env.ta_fused_step(
                        key,
                        crate::eval::SiteKey::Slot(series_slot),
                        bar,
                        is_series,
                        || crate::eval::TaState::Cross {
                            prev_a: None,
                            prev_b: None,
                        },
                        |st| Value::Bool(crate::eval::ta_cross_step(st, fa, fb, kind)),
                    );
                    stack.push(out);
                }
                Op::Jump => {
                    frames[cur].pc = ins.a as usize;
                    continue;
                }
                Op::JumpIfFalse => {
                    let c = pop!(ins);
                    if !c.truthy() {
                        frames[cur].pc = ins.a as usize;
                        continue;
                    }
                }
                Op::MarkedJumpIfFalse => {
                    // Pine: a conditional whose test is a series is a series —
                    // leave a mark on the stack for `Op::SeriesWrap` at the join.
                    let c = pop!(ins);
                    let mark = Value::Bool(crate::eval::value_is_series(&c));
                    stack.push(mark);
                    if !c.truthy() {
                        frames[cur].pc = ins.a as usize;
                        continue;
                    }
                }
                Op::SeriesWrap => {
                    // [mark, branch-value] -> wrapped branch value.
                    let v = pop!(ins);
                    let mark = pop!(ins);
                    let was_series = matches!(mark, Value::Bool(true));
                    let wrapped = if was_series && !crate::eval::value_is_series(&v) {
                        crate::eval::make_series_typed(
                            cx.env,
                            crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                            v,
                        )
                    } else {
                        v
                    };
                    stack.push(wrapped);
                }
                Op::TrackBind => {
                    // [value] -> [value (maybe series-view over the variable's
                    // tracked history buffer)]
                    let v = pop!(ins);
                    let local = ins.b & 0x8000_0000 != 0;
                    let idx = (ins.b & 0x7fff_ffff) as u16;
                    let frame_idx = if local { cur } else { 0 };
                    let span_start = module.spans[ins.a as usize].start as u64;
                    let no_start = ins.c & 1 == 1;
                    let is_var_decl = ins.c & 2 != 0;
                    // `var`/`varip` bindings track under their declaration span
                    // composed with this frame's call site (per-call-site state,
                    // like PYNE). `frames[].persist` only holds slots whose
                    // declaration already executed this bar, so the declaration's
                    // own TrackBind passes `is_var_decl` to be treated as
                    // persisted before PersistDefine runs.
                    let var_key = VarKey {
                        decl: span_start,
                        site: frames[frame_idx].call_site,
                    };
                    let persist_key = frames[frame_idx]
                        .persist
                        .get(&idx)
                        .copied()
                        .or(if is_var_decl { Some(var_key) } else { None });
                    let out = match frames[frame_idx].tracked.get(&idx).copied() {
                        Some(k) => crate::eval::tracked_bind(cx.env, k, v),
                        None => {
                            let storable = crate::eval::slot_of_value(&v).is_some();
                            // A persisted var may start (or resume) tracking on any
                            // storable value, including `na` (unwritten `var x`);
                            // a plain binding only starts on int/float/bool.
                            let start = if no_start {
                                None
                            } else if let Some(pk) = persist_key {
                                storable.then_some(pk)
                            } else {
                                match &v {
                                    crate::eval::Value::Int(_)
                                    | crate::eval::Value::Float(_)
                                    | crate::eval::Value::Bool(_) => Some(VarKey {
                                        decl: span_start,
                                        site: None,
                                    }),
                                    _ => None,
                                }
                            };
                            match start {
                                Some(k) => {
                                    frames[frame_idx].tracked.insert(idx, k);
                                    crate::eval::tracked_bind(cx.env, k, v)
                                }
                                None => v,
                            }
                        }
                    };
                    stack.push(out);
                }
                Op::JumpIfTrue => {
                    let c = pop!(ins);
                    if c.truthy() {
                        frames[cur].pc = ins.a as usize;
                        continue;
                    }
                }
                Op::PersistCheck(a) => {
                    let key = VarKey {
                        decl: module.spans[a as usize].start as u64,
                        site: frames[cur].call_site,
                    };
                    let hit = cx
                        .env
                        .session_rc()
                        .map(|s| s.borrow().persist_get(key).is_some())
                        .unwrap_or(false);
                    stack.push(Value::Bool(hit));
                }
                Op::PersistTake(a) => {
                    let key = VarKey {
                        decl: module.spans[a as usize].start as u64,
                        site: frames[cur].call_site,
                    };
                    let v = cx
                        .env
                        .session_rc()
                        .and_then(|s| s.borrow().persist_get(key))
                        .unwrap_or(Value::Na);
                    stack.push(v);
                }
                Op::PersistDefine => {
                    let key = VarKey {
                        decl: module.spans[ins.a as usize].start as u64,
                        site: frames[cur].call_site,
                    };
                    let local = ins.b & 0x8000_0000 != 0;
                    let idx = (ins.b & 0x7fff_ffff) as u16;
                    let v = if local {
                        slots[frame_base(frames[cur].base) + idx as usize].clone()
                    } else {
                        slots[idx as usize].clone()
                    };
                    let snap = crate::eval::scalar_snapshot(&v);
                    if let Some(sess) = cx.env.session_rc() {
                        sess.borrow_mut().persist_set(key, snap.clone());
                    }
                    // Int/float/bool vars hold a tracked history view in the slot
                    // (emitted by TrackBind); keep it so reads see the current
                    // bar and `x[1]` reads the var's own buffer. Only overwrite
                    // the slot with the scalar snapshot for untracked values.
                    let keep_view = matches!(v, Value::Series(_));
                    if local {
                        if !keep_view {
                            slots[frame_base(frames[cur].base) + idx as usize] = snap;
                        }
                        frames[cur].persist.insert(idx, key);
                    } else {
                        if !keep_view {
                            slots[idx as usize] = snap;
                        }
                        bound[idx as usize] = true;
                        frames[0].persist.insert(idx, key);
                    }
                }
                Op::BoolChainStart => {
                    bool_chains.push((false, false));
                }
                Op::BoolAndJump => {
                    let v = pop!(ins);
                    let is_series = matches!(&v, Value::Series(_));
                    let is_nan = crate::eval::value_is_nan(&v);
                    if let Some(top) = bool_chains.last_mut() {
                        top.0 |= is_series;
                        top.1 |= is_nan;
                    }
                    let decisive = if is_series {
                        !is_nan && !v.truthy()
                    } else {
                        !v.truthy()
                    };
                    if decisive {
                        frames[cur].pc = ins.a as usize;
                        continue;
                    }
                }
                Op::BoolOrJump => {
                    let v = pop!(ins);
                    let is_series = matches!(&v, Value::Series(_));
                    let is_nan = crate::eval::value_is_nan(&v);
                    if let Some(top) = bool_chains.last_mut() {
                        top.0 |= is_series;
                        top.1 |= is_nan;
                    }
                    if v.truthy() {
                        frames[cur].pc = ins.a as usize;
                        continue;
                    }
                }
                Op::BoolFold(spec) => {
                    let is_or = spec & 1 != 0;
                    let decided = (spec >> 1) & 0b11; // 0 undecided, 1 decided-true, 2 decided-false
                    let (saw_series, saw_na) = bool_chains.pop().unwrap_or((false, false));
                    let tri: i8 = match decided {
                        1 => 1,
                        2 => -1,
                        _ => {
                            if saw_na {
                                0
                            } else if is_or {
                                -1
                            } else {
                                1
                            }
                        }
                    };
                    if saw_series {
                        let f = match tri {
                            1 => 1.0,
                            -1 => 0.0,
                            _ => f64::NAN,
                        };
                        stack.push(crate::eval::make_series(
                            cx.env,
                            crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                            f,
                        ));
                    } else {
                        stack.push(Value::Bool(tri == 1));
                    }
                }
                Op::RecordExport(kind, name_idx) => {
                    if let Some(sess) = cx.env.session_rc() {
                        let name = module.strings[name_idx as usize].clone();
                        let kind = match kind {
                            0 => crate::eval::ExportKind::Function,
                            1 => crate::eval::ExportKind::Type,
                            _ => crate::eval::ExportKind::Variable,
                        };
                        let mut s = sess.borrow_mut();
                        if !s.exports.iter().any(|e| e.name == name && e.kind == kind) {
                            s.exports.push(crate::eval::ExportRecord { name, kind });
                        }
                    }
                }
                Op::Halt => {
                    return_from(&mut *frames, &mut *stack, &mut *slots, module)?;
                    if frames.is_empty() {
                        return Ok(stack.pop().unwrap_or(Value::Na));
                    }
                    cur = frames.len() - 1;
                    continue;
                }
                Op::Pop => {
                    let _ = pop!(ins);
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Mod
                | Op::BitAnd
                | Op::BitOr
                | Op::BitXor
                | Op::Shl
                | Op::Shr => {
                    let r = pop!(ins);
                    let l = pop!(ins);
                    let was_series =
                        crate::eval::value_is_series(&l) || crate::eval::value_is_series(&r);
                    let op = ins.op.binop_tag().expect("arith");
                    let v = binop(op, &l, &r).map_err(|mut e| {
                        if e.span.is_none() {
                            e.span = Some(span);
                        }
                        e
                    })?;
                    stack.push(crate::eval::maybe_wrap_series(
                        cx.env,
                        crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                        was_series,
                        v,
                    ));
                }
                Op::Neg => {
                    let v = pop!(ins);
                    let ws = crate::eval::value_is_series(&v);
                    let out = unary_op(&UnaryOp::USub, v, span)?;
                    stack.push(crate::eval::maybe_wrap_series(
                        cx.env,
                        crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                        ws,
                        out,
                    ));
                }
                Op::Pos => {
                    let v = pop!(ins);
                    let ws = crate::eval::value_is_series(&v);
                    let out = unary_op(&UnaryOp::UAdd, v, span)?;
                    stack.push(crate::eval::maybe_wrap_series(
                        cx.env,
                        crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                        ws,
                        out,
                    ));
                }
                Op::Not => {
                    let v = pop!(ins);
                    let ws = crate::eval::value_is_series(&v);
                    let out = unary_op(&UnaryOp::Not, v, span)?;
                    stack.push(crate::eval::maybe_wrap_series(
                        cx.env,
                        crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                        ws,
                        out,
                    ));
                }
                Op::Invert => {
                    let v = pop!(ins);
                    let ws = crate::eval::value_is_series(&v);
                    let out = unary_op(&UnaryOp::Invert, v, span)?;
                    stack.push(crate::eval::maybe_wrap_series(
                        cx.env,
                        crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                        ws,
                        out,
                    ));
                }
                Op::Cmp(_) => {
                    let r = pop!(ins);
                    let l = pop!(ins);
                    let saw_series =
                        crate::eval::value_is_series(&l) || crate::eval::value_is_series(&r);
                    let saw_nan = crate::eval::value_is_nan(&l) || crate::eval::value_is_nan(&r);
                    let op = ins.op.cmp_tag().expect("cmp tag");
                    let result = compare(&op, &l, &r);
                    if saw_series {
                        let f = if saw_nan {
                            f64::NAN
                        } else if result {
                            1.0
                        } else {
                            0.0
                        };
                        stack.push(crate::eval::make_series(
                            cx.env,
                            crate::eval::SiteKey::Slot(module.site_series[ins.span as usize]),
                            f,
                        ));
                    } else {
                        stack.push(Value::Bool(result));
                    }
                }
                Op::AndBool => {
                    let r = pop!(ins);
                    let l = pop!(ins);
                    stack.push(Value::Bool(l.truthy() && r.truthy()));
                }
                Op::OrBool => {
                    let r = pop!(ins);
                    let l = pop!(ins);
                    stack.push(Value::Bool(l.truthy() || r.truthy()));
                }
                Op::IsNa => {
                    let v = pop!(ins);
                    stack.push(Value::Bool(v.is_na()));
                }
                Op::MakeNumber => {
                    let v = pop!(ins);
                    let out = match v {
                        Value::Float(f) => {
                            if f.fract() == 0.0 && f.abs() < 9.223372036854776e18 {
                                Value::Int(f as i64)
                            } else {
                                Value::Float(f)
                            }
                        }
                        Value::Int(_) | Value::Bool(_) => v,
                        _ => Value::Na,
                    };
                    stack.push(out);
                }
                Op::Match => {
                    let sbj = pop!(ins);
                    let pat = pop!(ins);
                    let m = match (sbj.is_na(), pat.is_na()) {
                        (true, true) => true,
                        (true, false) | (false, true) => false,
                        (false, false) => sbj == pat,
                    };
                    stack.push(Value::Bool(m));
                }
                Op::Dup => {
                    let v = stack.last().cloned();
                    match v {
                        Some(v) => stack.push(v),
                        None => {
                            return Err(EvalError {
                                message: format!("stack underflow at pc {pc} — verifier bug"),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::MakeArray(n) => {
                    let n = n as usize;
                    let mut items = Vec::with_capacity(n);
                    for _ in 0..n {
                        items.push(pop!(ins));
                    }
                    items.reverse();
                    stack.push(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                        items,
                    ))));
                }
                Op::ArrayLen(_) => {
                    let v = pop!(ins);
                    stack.push(match v {
                        Value::Array(a) => Value::Int(a.borrow().len() as i64),
                        _ => Value::Na,
                    });
                }
                Op::ArrayIdx => {
                    let idx_v = pop!(ins);
                    let base = pop!(ins);
                    match base {
                        Value::Series(sr) => {
                            // interpreter: `sr[n]` is a fresh series at the sub site,
                            // element type preserved (int/bool stay int/bool)
                            let out = match crate::eval::index_value(&idx_v, "subscript", span)? {
                                Some(i) if i >= 0 => {
                                    let v = sr.value_at(i as usize);
                                    crate::eval::make_series_typed(
                                        cx.env,
                                        crate::eval::SiteKey::Slot(
                                            module.site_series[ins.span as usize],
                                        ),
                                        v,
                                    )
                                }
                                Some(_) => crate::eval::make_series_typed(
                                    cx.env,
                                    crate::eval::SiteKey::Slot(
                                        module.site_series[ins.span as usize],
                                    ),
                                    Value::Na,
                                ),
                                None => Value::Na,
                            };
                            stack.push(out);
                        }
                        Value::Array(a) => {
                            let idx = crate::eval::index_value(&idx_v, "subscript", span)?;
                            let out = match idx {
                                Some(i) => {
                                    let elems = a.borrow();
                                    match crate::eval::wrap_index(i, elems.len()) {
                                        Some(i) => elems[i].clone(),
                                        None => Value::Na,
                                    }
                                }
                                None => Value::Na,
                            };
                            stack.push(out);
                        }
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "subscripting {} is out of scope (slice 4g)",
                                    crate::eval::type_name(&other)
                                ),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::ArraySet => {
                    let idx_v = pop!(ins);
                    let arr = pop!(ins);
                    let v = pop!(ins);
                    let a = match arr {
                        Value::Array(a) => a,
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "subscript assignment on {} is out of scope",
                                    crate::eval::type_name(&other)
                                ),
                                span: Some(span),
                            })
                        }
                    };
                    let idx = crate::eval::index_value(&idx_v, "subscript", span)?;
                    if let Some(i) = idx {
                        let mut elems = a.borrow_mut();
                        let len = elems.len() as i64;
                        // checked_add: i64::MIN + len would overflow; treat far-negative as a no-op (j = -1)
                        let j = if i < 0 {
                            i.checked_add(len).unwrap_or(-1)
                        } else {
                            i
                        };
                        if j >= 0 {
                            if j >= 100_000 {
                                return Err(EvalError {
                                    message: "subscript index out of range (max 100000)".into(),
                                    span: Some(span),
                                });
                            }
                            let j = j as usize;
                            if j >= elems.len() {
                                elems.resize(j + 1, Value::Na);
                            }
                            elems[j] = v.clone();
                        }
                        // j < 0 (too negative): no-op, like the interpreter (PYNE)
                    }
                    // Statement value is the assigned value (PYNE).
                    stack.push(v);
                }
                Op::ForInSnapshot(kind) => {
                    let v = pop!(ins);
                    match v {
                        Value::Array(a) => {
                            let snap = a.borrow().clone();
                            stack.push(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                                snap,
                            ))));
                        }
                        Value::Map(m) => {
                            if kind == 0 {
                                return Err(EvalError {
                                    message:
                                        "for-in over a map requires [key, value] destructuring"
                                            .into(),
                                    span: Some(span),
                                });
                            }
                            // Snapshot the insertion-ordered entries at entry,
                            // exactly like the interpreter.
                            let snap = m.borrow().clone();
                            stack.push(Value::Map(std::rc::Rc::new(std::cell::RefCell::new(snap))));
                        }
                        Value::Na => stack.push(Value::Na),
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "for-in over {} is not supported (expected an array or map)",
                                    crate::eval::type_name(&other)
                                ),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::ForInLen => {
                    let v = pop!(ins);
                    stack.push(match v {
                        Value::Array(a) => Value::Int(a.borrow().len() as i64),
                        Value::Map(m) => Value::Int(m.borrow().size() as i64),
                        _ => Value::Na,
                    });
                }
                Op::ForInBind(kind) => {
                    let idx_v = pop!(ins);
                    let src = pop!(ins);
                    let i = crate::eval::index_value(&idx_v, "for-in", span)?
                        .filter(|i| *i >= 0)
                        .map(|i| i as usize);
                    let out = match (i, &src) {
                        (Some(i), Value::Array(a)) => match kind {
                            0 | 2 => a.borrow().get(i).cloned().unwrap_or(Value::Na),
                            1 => Value::Int(i as i64),
                            _ => Value::Na,
                        },
                        (Some(i), Value::Map(m)) => {
                            if kind == 0 {
                                return Err(EvalError {
                                    message:
                                        "for-in over a map requires [key, value] destructuring"
                                            .into(),
                                    span: Some(span),
                                });
                            }
                            let m = m.borrow();
                            match m.entry(i) {
                                Some((k, _)) if kind == 1 => k.clone(),
                                Some((_, v)) => v.clone(),
                                None => Value::Na,
                            }
                        }
                        _ => Value::Na,
                    };
                    stack.push(out);
                }
                Op::GetAttr(attr_idx) => {
                    let attr = module.strings[attr_idx as usize].as_str();
                    let recv = pop!(ins);
                    match &recv {
                        Value::Namespace(ns) => {
                            if *ns == "strategy" {
                                match crate::eval::strategy_member(cx.env, attr, span) {
                                    Ok(v) => stack.push(v),
                                    Err(e) => return Err(e),
                                }
                            } else if *ns == "timeframe" {
                                let meta = cx.env.bar_meta_cloned();
                                match crate::eval::timeframe::member(&meta, attr, span) {
                                    Ok(v) => stack.push(v),
                                    Err(e) => return Err(e),
                                }
                            } else if *ns == "barstate" {
                                // PYNE host (host.py, historical replay): isnew/ishistory/
                                // isconfirmed are true, isrealtime is false, and
                                // islastconfirmedhistory == islast.
                                let is_last =
                                    cx.bar_index + 1 >= cx.bar_total.max(1) || cx.bar_total == 0;
                                match attr {
                                "isfirst" => {
                                    stack.push(Value::Bool(cx.bar_index == 0));
                                }
                                "islast" => {
                                    stack.push(Value::Bool(is_last));
                                }
                                "isnew" => {
                                    stack.push(Value::Bool(true));
                                }
                                "ishistory" => {
                                    stack.push(Value::Bool(true));
                                }
                                "isconfirmed" => {
                                    stack.push(Value::Bool(true));
                                }
                                "isrealtime" => {
                                    stack.push(Value::Bool(false));
                                }
                                "islastconfirmedhistory" => {
                                    stack.push(Value::Bool(is_last));
                                }
                                _ => {
                                    return Err(EvalError {
                                        message: format!(
                                            "unknown member `barstate.{attr}` (supported: `isfirst`, `islast`, `isnew`, `ishistory`, `isconfirmed`, `isrealtime`, `islastconfirmedhistory`)"
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                            } else {
                                match crate::eval::namespace_member(ns, attr, span) {
                                    Ok(v) => stack.push(v),
                                    Err(e) => return Err(e),
                                }
                            }
                        }
                        Value::Array(_) => {
                            if attr == "copy" {
                                stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                    crate::eval::BoundBuiltinDef {
                                        receiver: recv.clone(),
                                        name: "array.copy",
                                    },
                                )));
                            } else {
                                match crate::eval::methods::resolve_builtin_receiver(
                                &module.methods,
                                attr,
                                "array",
                                recv,
                                None,
                            ) {
                                crate::eval::methods::BuiltinResolution::Bound(v) => {
                                    stack.push(v)
                                }
                                crate::eval::methods::BuiltinResolution::WrongType(msg) => {
                                    return Err(EvalError {
                                        message: msg,
                                        span: Some(span),
                                    })
                                }
                                crate::eval::methods::BuiltinResolution::Unknown => {
                                    return Err(EvalError {
                                        message: format!(
                                            "no method or property `{attr}` on array (try array.* functions)"
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                            }
                        }
                        Value::Matrix(m) => {
                            match crate::eval::matrix::member_tag(attr) {
                                Some(tag) => stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                    crate::eval::BoundBuiltinDef {
                                        receiver: Value::Matrix(m.clone()),
                                        name: tag,
                                    },
                                ))),
                                None => {
                                    return Err(EvalError {
                                        message: format!(
                                            "no method or property `{attr}` on matrix (try matrix.* functions)"
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                        }
                        // `m.put(k, v)` → `map.put(m, k, v)` (Pine v6 method
                        // form; same dispatch as the interpreter).
                        Value::Map(m) => match crate::eval::map::member_tag(attr) {
                            Some(tag) => stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                crate::eval::BoundBuiltinDef {
                                    receiver: Value::Map(m.clone()),
                                    name: tag,
                                },
                            ))),
                            None => {
                                return Err(EvalError {
                                    message: format!(
                                        "no method or property `{attr}` on map (try map.* functions)"
                                    ),
                                    span: Some(span),
                                })
                            }
                        },
                        Value::ChartPoint(p) => {
                            match crate::eval::chart_points::field(p, attr) {
                                Some(v) => stack.push(v),
                                None => {
                                    return Err(EvalError {
                                        message: format!(
                                            "unknown member `{attr}` on chart.point (supported: time, index, price)"
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                        }
                        Value::Footprint(fp) => {
                            match crate::eval::host::footprint_method_tag(attr) {
                                Some(tag) => stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                    crate::eval::BoundBuiltinDef {
                                        receiver: Value::Footprint(fp.clone()),
                                        name: tag,
                                    },
                                ))),
                                None => {
                                    return Err(EvalError {
                                        message: format!(
                                            "unknown member `{attr}` on footprint (supported: {})",
                                            crate::eval::host::FOOTPRINT_MEMBERS.join(", ")
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                        }
                        Value::VolumeRow(row) => {
                            match crate::eval::host::volume_row_method_tag(attr) {
                                Some(tag) => stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                    crate::eval::BoundBuiltinDef {
                                        receiver: Value::VolumeRow(row.clone()),
                                        name: tag,
                                    },
                                ))),
                                None => {
                                    return Err(EvalError {
                                        message: format!(
                                            "unknown member `{attr}` on volume_row (supported: {})",
                                            crate::eval::host::VOLUME_ROW_MEMBERS.join(", ")
                                        ),
                                        span: Some(span),
                                    })
                                }
                            }
                        }
                        Value::Int(_)
                        | Value::Float(_)
                        | Value::Bool(_)
                        | Value::Str(_)
                        | Value::Color(_) => {
                            let rty = match &recv {
                                Value::Int(_) => "int",
                                Value::Float(_) => "float",
                                Value::Bool(_) => "bool",
                                Value::Str(_) => "string",
                                Value::Color(_) => "color",
                                _ => unreachable!(),
                            };
                            match crate::eval::methods::resolve_builtin_receiver(
                                &module.methods,
                                attr,
                                rty,
                                recv,
                                None,
                            ) {
                                crate::eval::methods::BuiltinResolution::Bound(v) => stack.push(v),
                                crate::eval::methods::BuiltinResolution::WrongType(msg) => {
                                    return Err(EvalError {
                                        message: msg,
                                        span: Some(span),
                                    })
                                }
                                // PYNE: unknown scalar member is `na`, not an error.
                                crate::eval::methods::BuiltinResolution::Unknown => {
                                    stack.push(Value::Na)
                                }
                            }
                        }
                        Value::Series(sr) => {
                            // Tracked scalars are series; scalar-typed `self`
                            // receives the current slot (PYNE unwrap), an untyped
                            // `self` receives the series itself.
                            let slot = sr.current_slot();
                            match crate::eval::methods::slot_rty(slot) {
                                None => stack.push(Value::Na),
                                Some(rty) => {
                                    let recv = Value::Series(std::rc::Rc::clone(sr));
                                    match crate::eval::methods::resolve_builtin_receiver(
                                        &module.methods,
                                        attr,
                                        rty,
                                        recv,
                                        Some(slot),
                                    ) {
                                        crate::eval::methods::BuiltinResolution::Bound(v) => {
                                            stack.push(v)
                                        }
                                        crate::eval::methods::BuiltinResolution::WrongType(msg) => {
                                            return Err(EvalError {
                                                message: msg,
                                                span: Some(span),
                                            })
                                        }
                                        crate::eval::methods::BuiltinResolution::Unknown => {
                                            stack.push(Value::Na)
                                        }
                                    }
                                }
                            }
                        }
                        Value::Na => stack.push(Value::Na),
                        Value::Object(obj) => {
                            let tname = obj.borrow().type_name.clone();
                            // Methods win over fields (PYNE order).
                            match crate::eval::methods::resolve_method(
                                &module.methods,
                                crate::eval::methods::Receiver::Named(&tname),
                                attr,
                            ) {
                                crate::eval::methods::MethodResolution::Resolved(m) => {
                                    stack.push(Value::BoundMethod(
                                        Box::new(Value::Object(std::rc::Rc::clone(obj))),
                                        m,
                                    ))
                                }
                                // UDT receivers keep the historic fall-through:
                                // inapplicable methods fall back to field lookup,
                                // then the classic `no field or method` error. The
                                // hard "not applicable" error is reserved for
                                // built-in receivers (slice 25a ruling).
                                crate::eval::methods::MethodResolution::WrongType
                                | crate::eval::methods::MethodResolution::Undeclared => {
                                    if let Some(v) = obj.borrow().field(attr) {
                                        stack.push(v.clone());
                                    } else if attr == "copy" {
                                        stack.push(Value::BoundBuiltin(std::rc::Rc::new(
                                            crate::eval::BoundBuiltinDef {
                                                receiver: Value::Object(std::rc::Rc::clone(obj)),
                                                name: "udt.copy",
                                            },
                                        )));
                                    } else {
                                        return Err(EvalError {
                                            message: format!(
                                                "no field or method `{attr}` on type `{tname}`"
                                            ),
                                            span: Some(span),
                                        });
                                    }
                                }
                            }
                        }
                        Value::Library(lib) => {
                            match crate::library::library_member(lib, attr, span) {
                                Ok(v) => stack.push(v),
                                Err(e) => return Err(e),
                            }
                        }
                        Value::Type(td) => {
                            if attr == "new" {
                                stack.push(Value::Type(std::rc::Rc::clone(td)));
                            } else {
                                return Err(EvalError {
                                message: format!(
                                    "unknown member `{attr}` on type `{}` (only `.new` is supported)",
                                    td.name
                                ),
                                span: Some(span),
                            });
                            }
                        }
                        Value::Builtin("ta.stdev") if attr == "p" => {
                            stack.push(Value::Builtin("ta.stdev.p"))
                        }
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "member access on {} is out of scope",
                                    crate::eval::type_name(other)
                                ),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::LoadBuiltin(tag_idx) => {
                    let tag = module.strings[tag_idx as usize].as_str();
                    let v = match tag {
                        "na" => Some(Value::Builtin("na")),
                        "nz" => Some(Value::Builtin("nz")),
                        "int" => Some(Value::Builtin("int")),
                        "float" => Some(Value::Builtin("float")),
                        "bool" => Some(Value::Builtin("bool")),
                        "string" => Some(Value::Builtin("string")),
                        "iff" => Some(Value::Builtin("iff")),
                        "plot.plot" => Some(Value::Builtin("plot.plot")),
                        "plot.plotshape" => Some(Value::Builtin("plot.plotshape")),
                        "plot.plotchar" => Some(Value::Builtin("plot.plotchar")),
                        "plot.plotcandle" => Some(Value::Builtin("plot.plotcandle")),
                        "plot.plotbar" => Some(Value::Builtin("plot.plotbar")),
                        "plot.hline" => Some(Value::Builtin("plot.hline")),
                        "plot.fill" => Some(Value::Builtin("plot.fill")),
                        "plot.bgcolor" => Some(Value::Builtin("plot.bgcolor")),
                        "plot.barcolor" => Some(Value::Builtin("plot.barcolor")),
                        "library" => Some(Value::Builtin("library")),
                        "indicator" => Some(Value::Builtin("indicator")),
                        "study" => Some(Value::Builtin("study")),
                        "strategy" => Some(Value::Builtin("strategy")),
                        "alertcondition" => Some(Value::Builtin("alertcondition")),
                        "alert" => Some(Value::Builtin("alert")),
                        "timestamp" => Some(Value::Builtin("timestamp")),
                        "offset" => Some(Value::Builtin("offset")),
                        "max_bars_back" => Some(Value::Builtin("max_bars_back")),
                        "plot.plotarrow" => Some(Value::Builtin("plot.plotarrow")),
                        // Bare legacy indicators lower to `legacy.<name>`; map
                        // the tag back through the canonical table so it stays
                        // a `&'static str` (there is no `legacy` namespace to
                        // route through `namespace_member`).
                        t if t.starts_with("legacy.") => {
                            crate::eval::legacy::builtin_tag(&t["legacy.".len()..])
                                .map(Value::Builtin)
                        }
                        // Bare v3/v4 alias targets (`sma` → `ta.sma`, `abs`
                        // → `math.abs`, `security` → `request.security`, …):
                        // resolve the namespaced tag through the same table as
                        // `ns.member` attribute access. The interpreter uses
                        // the tag directly; this keeps the IR in step.
                        _ => match tag.split_once('.') {
                            Some((ns, attr)) => {
                                Some(crate::eval::namespace_member(ns, attr, span)?)
                            }
                            None => None,
                        },
                    };
                    match v {
                        Some(v) => stack.push(v),
                        None => {
                            return Err(EvalError {
                                message: format!("internal error: unknown builtin tag `{tag}`"),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::DestructureCheck(expected) => {
                    let v = pop!(ins);
                    match v {
                        Value::Array(a) => {
                            let got = a.borrow().len();
                            if got != expected as usize {
                                return Err(EvalError {
                                message: format!(
                                    "tuple pattern has {expected} element(s) but the value has {got}"
                                ),
                                span: Some(span),
                            });
                            }
                            stack.push(Value::Array(a));
                        }
                        other => {
                            return Err(EvalError {
                                message: format!(
                                    "cannot destructure {} into a tuple pattern",
                                    crate::eval::type_name(&other)
                                ),
                                span: Some(span),
                            })
                        }
                    }
                }
                Op::TaSmaDyn | Op::LoadParam(_) => {
                    return Err(EvalError {
                        message: "sweep-parameter ops require the compiled backend (backend=compiled/jit); run the constant-specialized script on the VM instead".to_string(),
                        span: Some(span),
                    });
                }
                Op::Trap => {
                    return Err(EvalError {
                        message: module.strings[ins.a as usize].clone(),
                        span: Some(span),
                    });
                }
            }
            frames[cur].pc += 1;
        }
    }
}

fn frame_base(b: usize) -> usize {
    b
}

fn persist_write(cx: &mut Cx<'_>, key: VarKey, v: &Value) {
    if let Some(sess) = cx.env.session_rc() {
        let snap = crate::eval::scalar_snapshot(v);
        sess.borrow_mut().persist_set(key, snap);
    }
}

fn return_from(
    frames: &mut Vec<Frame>,
    stack: &mut Vec<Value>,
    slots: &mut Vec<Value>,
    _module: &Module,
) -> Result<(), EvalError> {
    let frame = match frames.pop() {
        Some(f) => f,
        None => return Ok(()),
    };
    let value = if stack.len() > frame.stack_base {
        stack.pop().unwrap()
    } else {
        Value::Na
    };
    stack.truncate(frame.stack_base);
    slots.truncate(frame.base);
    stack.push(value);
    Ok(())
}
