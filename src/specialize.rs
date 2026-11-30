// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Compile-time specialization of `input.*` calls (phase 7b, approach A).
//!
//! A sweep override (`sweep::SweepSpec`) replaces an input's `defval` at
//! *evaluation* time, which keeps the script's `ta.sma(close, fast_len)`
//! argument a runtime value — the IR cannot fuse `TaSma` (the fused op bakes
//! the length in as an immediate). This module rewrites the script so the
//! overridden inputs become literal constants *in the AST*, which lets the
//! lowerer fuse windowed `ta.*` calls again. It exists to answer one
//! question: is per-cell recompilation cheap enough to beat the VM sweep?
//!
//! Scope (deliberately narrow — sufficient for sweep-style scripts):
//! * Recognizes `input.<kind>(...)` calls by the `input.` attribute prefix.
//! * The sweep key is the `title`, taken from the `title=` keyword argument,
//!   else from positional slot 1 (mirrors `input_kwarg_order`: slot 1 is
//!   always `title`), and only when it is a string literal.
//! * A binding `name = input.<kind>(...)` with an overridden title records
//!   `name → constant`; every later `Name(name)` in an expression (read
//!   position) is rewritten to the constant, and input calls whose title is
//!   overridden are replaced inline wherever they appear.
//! * Statements that declare the binding keep a (now-constant) initializer —
//!   harmless, and keeps spans stable for error messages.
//! * Names in store position (`=`, `:=`, `+=` targets) are never rewritten.
//! * Inputs without a matching override are left alone.

use std::collections::HashMap;

use crate::ast::*;
use crate::sweep::InputScalar;

fn constant_of(v: &InputScalar) -> ConstantValue {
    match v {
        InputScalar::Int(i) => ConstantValue::Int(*i),
        InputScalar::Float(f) => ConstantValue::Float(*f),
        InputScalar::Bool(b) => ConstantValue::Bool(*b),
        InputScalar::Str(s) | InputScalar::Color(s) => ConstantValue::Str(s.clone()),
    }
}

/// `input.<kind>` callee check; returns the kind (e.g. `int`) if this call
/// is an input call.
fn input_kind(call: &Call) -> Option<&str> {
    let mut callee: &Expr = &call.func;
    loop {
        match callee {
            Expr::Specialize(sp) => callee = &sp.value,
            Expr::Qualify(q) => callee = &q.value,
            _ => break,
        }
    }
    let Expr::Attribute(attr) = callee else {
        return None;
    };
    match attr.value.as_ref() {
        Expr::Name(n) if n.id == "input" => Some(attr.attr.as_str()),
        _ => None,
    }
}

/// Extract the literal `title` of an input call (keyword `title=` wins;
/// otherwise positional slot 1), mirroring `input_kwarg_order`.
fn input_title(call: &Call) -> Option<String> {
    for arg in &call.args {
        if arg.name.as_deref() == Some("title") {
            if let Expr::Constant(Constant {
                value: ConstantValue::Str(s),
                ..
            }) = &arg.value
            {
                return Some(s.clone());
            }
            return None;
        }
    }
    match call.args.get(1) {
        Some(arg) if arg.name.is_none() => {
            if let Expr::Constant(Constant {
                value: ConstantValue::Str(s),
                ..
            }) = &arg.value
            {
                return Some(s.clone());
            }
            None
        }
        _ => None,
    }
}

/// What an input should be rewritten to.
#[derive(Clone)]
enum Repl {
    /// Literal constant (approach A: fully specialized per cell).
    Const(ConstantValue),
    /// Compile-time parameter slot (approach B: runtime length lanes).
    Param(u32, String),
}

struct Rewriter<'a> {
    /// title -> replacement (for inline replacement of the input call itself)
    by_title: HashMap<&'a str, &'a Repl>,
    /// variable name -> replacement (for uses of the bound variable)
    by_name: HashMap<String, Repl>,
}

impl<'a> Rewriter<'a> {
    fn const_expr(&self, v: &ConstantValue, span: crate::lexer::Span) -> Expr {
        Expr::Constant(Constant {
            value: v.clone(),
            kind: None,
            span,
        })
    }

    fn repl_expr(&self, r: &Repl, span: crate::lexer::Span) -> Expr {
        match r {
            Repl::Const(c) => self.const_expr(c, span),
            Repl::Param(slot, name) => Expr::Param(Box::new(crate::ast::SweepParam {
                name: name.clone(),
                slot: *slot,
                span,
            })),
        }
    }

    fn rewrite_expr(&mut self, e: &mut Expr, in_target: bool) {
        match e {
            Expr::Name(n) => {
                if !in_target {
                    if let Some(r) = self.by_name.get(&n.id).cloned() {
                        let span = n.span;
                        *e = self.repl_expr(&r, span);
                    }
                }
            }
            Expr::Constant(_) => {}
            Expr::Attribute(a) => self.rewrite_expr(&mut a.value, false),
            Expr::Subscript(s) => {
                self.rewrite_expr(&mut s.value, false);
                if let Some(idx) = &mut s.slice {
                    self.rewrite_expr(idx, false);
                }
            }
            Expr::Call(c) => {
                if let Some(kind) = input_kind(c) {
                    if let Some(title) = input_title(c) {
                        if let Some(r) = self.by_title.get(title.as_str()) {
                            let repl = (*r).clone();
                            let span = c.span;
                            let _ = kind;
                            *e = self.repl_expr(&repl, span);
                            return;
                        }
                    }
                }
                self.rewrite_expr(&mut c.func, false);
                for arg in &mut c.args {
                    self.rewrite_expr(&mut arg.value, false);
                }
            }
            Expr::Tuple(t) => {
                for x in &mut t.elts {
                    self.rewrite_expr(x, false);
                }
            }
            Expr::BinOp(b) => {
                self.rewrite_expr(&mut b.left, false);
                self.rewrite_expr(&mut b.right, false);
            }
            Expr::BoolOp(b) => {
                for x in &mut b.values {
                    self.rewrite_expr(x, false);
                }
            }
            Expr::UnaryOp(u) => self.rewrite_expr(&mut u.operand, false),
            Expr::Compare(c) => {
                self.rewrite_expr(&mut c.left, false);
                for x in &mut c.comparators {
                    self.rewrite_expr(x, false);
                }
            }
            Expr::Conditional(c) => {
                self.rewrite_expr(&mut c.test, false);
                self.rewrite_expr(&mut c.body, false);
                self.rewrite_expr(&mut c.orelse, false);
            }
            Expr::If(i) => {
                self.rewrite_expr(&mut i.test, false);
                for s in &mut i.body {
                    self.rewrite_stmt(s);
                }
                for s in &mut i.orelse {
                    self.rewrite_stmt(s);
                }
            }
            Expr::ForTo(f) => {
                self.rewrite_expr(&mut f.target, true);
                self.rewrite_expr(&mut f.start, false);
                self.rewrite_expr(&mut f.end, false);
                if let Some(step) = &mut f.step {
                    self.rewrite_expr(step, false);
                }
                for s in &mut f.body {
                    self.rewrite_stmt(s);
                }
            }
            Expr::ForIn(f) => {
                self.rewrite_expr(&mut f.target, true);
                self.rewrite_expr(&mut f.iter, false);
                for s in &mut f.body {
                    self.rewrite_stmt(s);
                }
            }
            Expr::While(w) => {
                self.rewrite_expr(&mut w.test, false);
                for s in &mut w.body {
                    self.rewrite_stmt(s);
                }
            }
            Expr::Switch(s) => {
                if let Some(subj) = &mut s.subject {
                    self.rewrite_expr(subj, false);
                }
                for case in &mut s.cases {
                    if let Some(p) = &mut case.pattern {
                        self.rewrite_expr(p, false);
                    }
                    for st in &mut case.body {
                        self.rewrite_stmt(st);
                    }
                }
            }
            Expr::Once(o) => {
                if let Some(t) = &mut o.test {
                    self.rewrite_expr(t, false);
                }
                for s in &mut o.body {
                    self.rewrite_stmt(s);
                }
            }
            Expr::Qualify(q) => self.rewrite_expr(&mut q.value, false),
            Expr::Param(_) => {}
            Expr::Specialize(sp) => {
                self.rewrite_expr(&mut sp.value, false);
                if let Some(a) = &mut sp.args {
                    self.rewrite_expr(a, false);
                }
            }
        }
    }

    fn rewrite_stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Expr(e) => self.rewrite_expr(&mut e.value, false),
            Stmt::Assign(a) => {
                if let Some(v) = &mut a.value {
                    self.rewrite_expr(v, false);
                }
                self.rewrite_expr(&mut a.target, true);
                if let Some(t) = &mut a.r#type {
                    self.rewrite_expr(t, false);
                }
            }
            Stmt::ReAssign(r) => {
                self.rewrite_expr(&mut r.value, false);
                self.rewrite_expr(&mut r.target, true);
            }
            Stmt::AugAssign(a) => {
                self.rewrite_expr(&mut a.value, false);
                self.rewrite_expr(&mut a.target, true);
            }
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Import(_) => {}
            Stmt::FunctionDef(f) => {
                for p in &mut f.args {
                    if let Some(d) = &mut p.default {
                        self.rewrite_expr(d, false);
                    }
                    if let Some(t) = &mut p.r#type {
                        self.rewrite_expr(t, false);
                    }
                }
                if let Some(r) = &mut f.returns {
                    self.rewrite_expr(r, false);
                }
                for st in &mut f.body {
                    self.rewrite_stmt(st);
                }
            }
            Stmt::TypeDef(t) => {
                for st in &mut t.body {
                    self.rewrite_stmt(st);
                }
            }
            Stmt::EnumDef(e) => {
                for st in &mut e.body {
                    self.rewrite_stmt(st);
                }
            }
        }
    }
}

/// Pass 1: find `name = input.<kind>(...)` bindings whose input's title is
/// overridden.
fn collect_names(script: &Script, by_title: &HashMap<String, Repl>) -> HashMap<String, Repl> {
    fn visit(stmts: &[Stmt], by_title: &HashMap<String, Repl>, out: &mut HashMap<String, Repl>) {
        for s in stmts {
            match s {
                Stmt::Assign(a) => {
                    if let Expr::Name(target) = &a.target {
                        if let Some(Expr::Call(call)) = &a.value {
                            if input_kind(call).is_some() {
                                if let Some(title) = input_title(call) {
                                    if let Some(c) = by_title.get(&title) {
                                        out.insert(target.id.clone(), c.clone());
                                    }
                                }
                            }
                        }
                    }
                    // nested bodies still scanned below
                    if let Some(v) = &a.value {
                        visit_expr(v, by_title, out);
                    }
                }
                Stmt::Expr(e) => visit_expr(&e.value, by_title, out),
                Stmt::ReAssign(r) => {
                    visit_expr(&r.value, by_title, out);
                    visit_expr(&r.target, by_title, out);
                }
                Stmt::AugAssign(a) => {
                    visit_expr(&a.value, by_title, out);
                    visit_expr(&a.target, by_title, out);
                }
                Stmt::FunctionDef(f) => {
                    for p in &f.args {
                        if let Some(d) = &p.default {
                            visit_expr(d, by_title, out);
                        }
                    }
                    visit(&f.body, by_title, out);
                }
                Stmt::TypeDef(t) => visit(&t.body, by_title, out),
                Stmt::EnumDef(e) => visit(&e.body, by_title, out),
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Import(_) => {}
            }
        }
    }
    fn visit_expr(e: &Expr, by_title: &HashMap<String, Repl>, out: &mut HashMap<String, Repl>) {
        match e {
            Expr::Call(c) => {
                // Inline `input.int(..., "Fast")` used directly (not bound to a name):
                // nothing to register here — pass 2 rewrites the call itself.
                for a in &c.args {
                    visit_expr(&a.value, by_title, out);
                }
                visit_expr(&c.func, by_title, out);
            }
            Expr::Name(_) | Expr::Constant(_) => {}
            Expr::Attribute(a) => visit_expr(&a.value, by_title, out),
            Expr::Subscript(s) => {
                visit_expr(&s.value, by_title, out);
                if let Some(idx) = &s.slice {
                    visit_expr(idx, by_title, out);
                }
            }
            Expr::Tuple(t) => t.elts.iter().for_each(|x| visit_expr(x, by_title, out)),
            Expr::BinOp(b) => {
                visit_expr(&b.left, by_title, out);
                visit_expr(&b.right, by_title, out);
            }
            Expr::BoolOp(b) => b.values.iter().for_each(|x| visit_expr(x, by_title, out)),
            Expr::UnaryOp(u) => visit_expr(&u.operand, by_title, out),
            Expr::Compare(c) => {
                visit_expr(&c.left, by_title, out);
                c.comparators
                    .iter()
                    .for_each(|x| visit_expr(x, by_title, out));
            }
            Expr::Conditional(c) => {
                visit_expr(&c.test, by_title, out);
                visit_expr(&c.body, by_title, out);
                visit_expr(&c.orelse, by_title, out);
            }
            Expr::If(i) => {
                visit_expr(&i.test, by_title, out);
                visit(&i.body, by_title, out);
                visit(&i.orelse, by_title, out);
            }
            Expr::ForTo(f) => {
                visit_expr(&f.start, by_title, out);
                visit_expr(&f.end, by_title, out);
                if let Some(st) = &f.step {
                    visit_expr(st, by_title, out);
                }
                visit(&f.body, by_title, out);
            }
            Expr::ForIn(f) => {
                visit_expr(&f.iter, by_title, out);
                visit(&f.body, by_title, out);
            }
            Expr::While(w) => {
                visit_expr(&w.test, by_title, out);
                visit(&w.body, by_title, out);
            }
            Expr::Switch(s) => {
                if let Some(subj) = &s.subject {
                    visit_expr(subj, by_title, out);
                }
                for case in &s.cases {
                    if let Some(p) = &case.pattern {
                        visit_expr(p, by_title, out);
                    }
                    visit(&case.body, by_title, out);
                }
            }
            Expr::Once(o) => {
                if let Some(t) = &o.test {
                    visit_expr(t, by_title, out);
                }
                visit(&o.body, by_title, out);
            }
            Expr::Qualify(q) => visit_expr(&q.value, by_title, out),
            Expr::Param(_) => {}
            Expr::Specialize(sp) => {
                visit_expr(&sp.value, by_title, out);
                if let Some(a) = &sp.args {
                    visit_expr(a, by_title, out);
                }
            }
        }
    }
    let mut out = HashMap::new();
    visit(&script.body, by_title, &mut out);
    out
}

/// Rewrite `script` so every `input.*` call (or a variable bound directly to
/// one) whose `title` appears in `overrides` becomes the override constant.
/// Scripts without matching inputs are returned unchanged (cloned).
pub fn specialize_inputs(script: &Script, overrides: &[(String, InputScalar)]) -> Script {
    let repls: HashMap<String, Repl> = overrides
        .iter()
        .map(|(k, v)| (k.clone(), Repl::Const(constant_of(v))))
        .collect();
    specialize_with(script, repls, true)
}

/// Rewrite `input.*` calls whose `title` is in `axes` into [`crate::ast::Expr::Param`]
/// references to the parameter slot with the same index in `axes`. The result
/// must run on a backend filled with one f64 per axis (`RunState::params`).
/// Binding declarations are dropped (all uses become direct `Param` nodes),
/// like the constant specialization.
pub fn specialize_inputs_dynamic(script: &Script, axes: &[String]) -> Script {
    let repls: HashMap<String, Repl> = axes
        .iter()
        .enumerate()
        .map(|(i, t)| (t.clone(), Repl::Param(i as u32, t.clone())))
        .collect();
    // Bindings must be dropped so uses are *directly* `Param` nodes —
    // the fused `ta.*` matcher requires a literal or param at the argument
    // position, not a name bound to one.
    specialize_with(script, repls, true)
}

fn specialize_with(script: &Script, repls: HashMap<String, Repl>, drop_decl: bool) -> Script {
    let by_name = collect_names(script, &repls);
    let mut out = script.clone();
    let by_title: HashMap<&str, &Repl> = repls.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let mut rw = Rewriter { by_title, by_name };
    // Drop the declaration when every use was rewritten to a constant (a
    // dead store of a non-float global is tier-1-ineligible). Kept in the
    // dynamic case (the store is an eligible F64 `LoadParam`) and for
    // exported declarations.
    if drop_decl {
        out.body = std::mem::take(&mut out.body)
            .into_iter()
            .filter(|s| !matches_named_input_decl(s, &repls))
            .collect();
    }
    for stmt in &mut out.body {
        rw.rewrite_stmt(stmt);
    }
    out
}

/// True for `name = input.<kind>(...)` where the call's title is being
/// specialized (and the statement is not an export).
fn matches_named_input_decl(s: &Stmt, by_title: &std::collections::HashMap<String, Repl>) -> bool {
    let Stmt::Assign(a) = s else { return false };
    if a.export.is_some() {
        return false;
    }
    let Expr::Name(_) = &a.target else {
        return false;
    };
    let Some(Expr::Call(c)) = &a.value else {
        return false;
    };
    if input_kind(c).is_none() {
        return false;
    }
    match input_title(c) {
        Some(t) => by_title.contains_key(&t),
        None => false,
    }
}
