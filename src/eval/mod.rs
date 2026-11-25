//! `pyne::eval` — scalar evaluator (slice 4a).
//!
//! Scope: constants, names, arithmetic/bitwise/comparison/bool operators,
//! ternaries, locals, `if`/`elif`/`else` (statement and expression),
//! `for … to/by`, `while`, `switch` (subject / no-subject / default arm),
//! `once`, `break`/`continue`, and block scoping. Calls, member access,
//! subscripts, tuples, for-in, builtins and series are out of scope —
//! `EvalError` names the node (slices 4c/4d).
//!
//! Control flow is threaded through an internal `Flow` type: `Value(v)` on
//! normal completion, `Break`/`Continue` as loop signals. Public functions
//! collapse an un-caught `break`/`continue` into `EvalError`.
//!
//! Semantics follow PYNE's `literal_eval` (Python), probed empirically. The
//! rules that differ from naive Rust intuition:
//!
//! - `na` is a first-class value. Arithmetic with `na` yields `na`; every
//!   comparison with `na` yields `false` — **including** `!=`. Ternary and
//!   `not` treat `na` as falsy, except `not na` is `na`.
//! - `and`/`or` always produce booleans and never return an operand
//!   (`1 and 2 == true`). They short-circuit (cheap and side-effect free);
//!   PYNE evaluates all operands eagerly but no scalar case can tell.
//! - `/` is always float division; division or modulo by zero yields `na`
//!   (never an error). Integer modulo truncates toward zero (C/Rust `%`, not
//!   Python `%` — PYNE compensates Python's floored mod to match).
//! - int op int stays int (except `/`); mixed int/float yields float.
//!   `bool` participates as 0/1. Float results follow f64.
//! - Strings add with `+` via "soft concat": any mix of string and number
//!   concatenates (`'x' + 2` → `"x2"`), booleans stringify as `true`/`false`.
//!   `'x' * int` repeats. Every other type mismatch in arithmetic yields
//!   `na` (PYNE maps Python's TypeError to `None`) — never a panic.
//! - Colors (`Value::Color`) compare and concatenate like strings; they keep
//!   their own variant only when they come from a `#rrggbb` literal.
//!
//! The one intentional divergence from PYNE is integer overflow: PYNE uses
//! Python bigints, this implementation errors out (`EvalError`) instead of
//! wrapping or silently losing precision.

use crate::ast::*;
use crate::lexer::Span;
use std::collections::HashMap;
use std::fmt;
mod builtins;

/// A scalar runtime value. `Na` is Pine's `na` (not a float NaN).
#[derive(Clone, Debug)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// `#rrggbb` / `#rrggbbaa`, carried as the literal text (no normalization).
    Color(String),
    Na,
    Function(std::rc::Rc<FunctionDef>),
    Tuple(Vec<Value>),
    /// A builtin namespace (`math`, `str`, `input`).
    Namespace(&'static str),
    /// A pure builtin callable (`math.abs`, `na`, …).
    Builtin(&'static str),
}

impl PartialEq for Value {
    /// PYNE/Python equality: numbers cross-compare (int/bool/float), strings
    /// compare by bytes, strings/colors intercompare, `na` never equals
    /// anything (not even itself).
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Na, _) | (_, Value::Na) => false,
            (Value::Function(a), Value::Function(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::Tuple(a), Value::Tuple(b)) => a == b,
            (Value::Namespace(a), Value::Namespace(b)) => a == b,
            (Value::Builtin(a), Value::Builtin(b)) => a == b,
            (Value::Function(_), _) | (_, Value::Function(_)) => false,
            (Value::Tuple(_), _) | (_, Value::Tuple(_)) => false,
            (Value::Namespace(_), _) | (_, Value::Namespace(_)) => false,
            (Value::Builtin(_), _) | (_, Value::Builtin(_)) => false,
            (Value::Str(a), Value::Str(b))
            | (Value::Color(a), Value::Color(b))
            | (Value::Str(a), Value::Color(b))
            | (Value::Color(a), Value::Str(b)) => a == b,
            (Value::Str(_), _)
            | (_, Value::Str(_))
            | (Value::Color(_), _)
            | (_, Value::Color(_)) => false,
            _ => numeric_eq(self, other),
        }
    }
}

fn numeric_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Int(x), Value::Bool(y)) | (Value::Bool(y), Value::Int(x)) => *x == *y as i64,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => int_f64_eq(*x, *y),
        (Value::Bool(x), Value::Float(y)) | (Value::Float(y), Value::Bool(x)) => {
            int_f64_eq(*x as i64, *y)
        }
        _ => false,
    }
}

fn int_f64_eq(i: i64, f: f64) -> bool {
    if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
        i == f as i64
    } else if f.is_infinite() {
        false
    } else {
        (i as f64) == f
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{}", crate::ast::py_repr_float(*x)),
            Value::Bool(b) => write!(f, "{}", if *b { "true" } else { "false" }),
            Value::Str(s) | Value::Color(s) => write!(f, "{s}"),
            Value::Function(func) => write!(f, "<function {}>", func.name),
            Value::Namespace(ns) => write!(f, "<namespace {ns}>"),
            Value::Builtin(tag) => write!(f, "<builtin {tag}>"),
            Value::Tuple(items) => {
                let inner: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                if items.len() == 1 {
                    write!(f, "({},)", inner[0])
                } else {
                    write!(f, "({})", inner.join(", "))
                }
            }
            Value::Na => write!(f, "na"),
        }
    }
}

impl Value {
    pub fn is_na(&self) -> bool {
        matches!(self, Value::Na)
    }
    /// Pine truthiness (`_pine_is_true`): `na`/`0`/`0.0`/`""` are falsy.
    fn truthy(&self) -> bool {
        match self {
            Value::Na => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(x) => *x != 0.0,
            Value::Str(s) | Value::Color(s) => !s.is_empty(),
            Value::Function(_) | Value::Namespace(_) | Value::Builtin(_) => true,
            Value::Tuple(t) => !t.is_empty(),
        }
    }
    fn is_str_like(&self) -> bool {
        matches!(self, Value::Str(_) | Value::Color(_))
    }
}

/// Normalized number (ints/bools stay integral; floats are f64).
#[derive(Clone, Copy, PartialEq)]
enum Num {
    I(i64),
    F(f64),
}

fn as_num(v: &Value) -> Option<Num> {
    match v {
        Value::Int(i) => Some(Num::I(*i)),
        Value::Bool(b) => Some(Num::I(*b as i64)),
        Value::Float(x) => Some(Num::F(*x)),
        _ => None,
    }
}

/// Errors carry a span whenever the failure is tied to a source node.
#[derive(Debug)]
pub struct EvalError {
    pub message: String,
    pub span: Option<Span>,
}

impl EvalError {
    fn at(span: Span, msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            span: Some(span),
        }
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.span {
            Some(s) => write!(f, "{} (at {}:{})", self.message, s.line, s.column),
            None => write!(f, "{}", self.message),
        }
    }
}
impl std::error::Error for EvalError {}

/// Lexical scopes. Scope 0 is the global scope; `push_scope`/`pop_scope`
/// add/remove nested scopes (block scopes arrive with slice 4b). The global
/// scope is pre-seeded with `na`.
#[derive(Debug)]
pub struct Env {
    frames: Vec<Frame>,
    /// Index of the innermost frame. `frames[0]` is the global frame; block and
    /// function frames hang off it via `parent` links, so a function frame does
    /// not see caller frames (Pine function scope ≡ globals + params + locals).
    current: usize,
    /// Number of live function frames (recursion guard).
    call_depth: u32,
    /// Span starts of `once` nodes whose body already fired in this environment.
    once_fired: std::collections::HashSet<usize>,
}

/// Hard cap on nested function calls. PYNE has no limit (it hits Python's
/// recursion limit eventually); we bound it and error instead.
pub const MAX_CALL_DEPTH: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
enum FrameKind {
    Global,
    Block,
    Function,
}

#[derive(Debug)]
struct Frame {
    vars: HashMap<String, Value>,
    parent: Option<usize>,
    kind: FrameKind,
}

impl Default for Env {
    fn default() -> Self {
        Self::new()
    }
}

impl Env {
    pub fn new() -> Self {
        let mut global = HashMap::new();
        global.insert("na".to_string(), Value::Na);
        global.insert("math".to_string(), Value::Namespace("math"));
        global.insert("str".to_string(), Value::Namespace("str"));
        global.insert("input".to_string(), Value::Namespace("input"));
        Env {
            frames: vec![Frame {
                vars: global,
                parent: None,
                kind: FrameKind::Global,
            }],
            current: 0,
            call_depth: 0,
            once_fired: std::collections::HashSet::new(),
        }
    }

    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    pub fn call_depth(&self) -> u32 {
        self.call_depth
    }

    /// Mark an `once` node (by span start) as fired; true the first time.
    fn mark_once_fired(&mut self, key: usize) -> bool {
        self.once_fired.insert(key)
    }

    /// Push a block scope as a child of the current frame.
    pub fn push_scope(&mut self) {
        self.frames.push(Frame {
            vars: HashMap::new(),
            parent: Some(self.current),
            kind: FrameKind::Block,
        });
        self.current = self.frames.len() - 1;
    }

    /// Push a function frame as a child of the global frame (functions do not
    /// close over caller locals). Caller must have checked `call_depth`.
    fn push_function_frame(&mut self) {
        self.call_depth += 1;
        self.frames.push(Frame {
            vars: HashMap::new(),
            parent: Some(0),
            kind: FrameKind::Function,
        });
        self.current = self.frames.len() - 1;
    }

    /// Remove the innermost scope. Fails on the global scope.
    pub fn pop_scope(&mut self) -> Result<(), EvalError> {
        if self.frames.len() <= 1 {
            return Err(EvalError {
                message: "cannot pop the global scope".into(),
                span: None,
            });
        }
        let popped = self.frames.pop().expect("checked non-empty");
        if popped.kind == FrameKind::Function {
            self.call_depth -= 1;
        }
        self.current = self.frames.len() - 1;
        Ok(())
    }

    /// Bind `name` in the innermost frame (shadowing outer frames).
    pub fn define(&mut self, name: &str, value: Value) {
        self.frames[self.current]
            .vars
            .insert(name.to_string(), value);
    }

    /// Nearest binding wins; function frames see only globals, not caller frames.
    pub fn get(&self, name: &str) -> Option<&Value> {
        let mut idx = Some(self.current);
        while let Some(i) = idx {
            let frame = &self.frames[i];
            if let Some(v) = frame.vars.get(name) {
                return Some(v);
            }
            idx = frame.parent;
        }
        None
    }

    /// Overwrite the nearest existing binding; error if none exists.
    pub fn assign(&mut self, name: &str, value: Value) -> Result<(), EvalError> {
        let mut idx = Some(self.current);
        while let Some(i) = idx {
            let frame = &mut self.frames[i];
            if frame.vars.contains_key(name) {
                frame.vars.insert(name.to_string(), value);
                return Ok(());
            }
            idx = frame.parent;
        }
        Err(EvalError {
            message: format!("cannot assign to `{name}`: not defined"),
            span: None,
        })
    }
}

fn soft_str(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Str(s) | Value::Color(s) => s.clone(),
        Value::Na => "na".to_string(), // unreachable: na is handled before concat
        Value::Function(func) => format!("<function {}>", func.name),
        Value::Namespace(ns) => format!("<namespace {ns}>"),
        Value::Builtin(tag) => format!("<builtin {tag}>"),
        Value::Tuple(items) => {
            let inner: Vec<String> = items.iter().map(soft_str).collect();
            if items.len() == 1 {
                format!("({},)", inner[0])
            } else {
                format!("({})", inner.join(", "))
            }
        }
    }
}

fn num_binop(op: BinOp, a: Num, b: Num) -> Result<Num, EvalError> {
    use BinOp::*;
    let checked =
        |x: i64, y: i64, f: fn(i64, i64) -> Option<i64>, what: &str| -> Result<i64, EvalError> {
            f(x, y).ok_or_else(|| EvalError {
                message: format!("integer overflow in {what}"),
                span: None,
            })
        };
    match (a, b) {
        (Num::I(x), Num::I(y)) => match op {
            Add => Ok(Num::I(checked(x, y, i64::checked_add, "+")?)),
            Sub => Ok(Num::I(checked(x, y, i64::checked_sub, "-")?)),
            Mult => Ok(Num::I(checked(x, y, i64::checked_mul, "*")?)),
            Div => {
                if y == 0 {
                    return Ok(Num::F(f64::NAN)); // caller maps to Na
                }
                // force float division (7 / 2 == 3.5)
                Ok(Num::F(x as f64 / y as f64))
            }
            Mod => {
                if y == 0 {
                    return Ok(Num::F(f64::NAN)); // caller maps to Na
                }
                Ok(Num::I(x.checked_rem(y).unwrap_or(0))) // MIN % -1 == 0 (Python)
            }
            BitAnd => Ok(Num::I(x & y)),
            BitOr => Ok(Num::I(x | y)),
            BitXor => Ok(Num::I(x ^ y)),
            LShift => Ok(Num::I(x.wrapping_shl(y as u32))),
            RShift => Ok(Num::I(x.wrapping_shr(y as u32))),
        },
        (x, y) => {
            let (xf, yf) = (num_f64(x), num_f64(y));
            match op {
                Add => Ok(Num::F(xf + yf)),
                Sub => Ok(Num::F(xf - yf)),
                Mult => Ok(Num::F(xf * yf)),
                Div => {
                    if yf == 0.0 {
                        Ok(Num::F(f64::NAN))
                    } else {
                        Ok(Num::F(xf / yf))
                    }
                }
                Mod => {
                    if yf == 0.0 {
                        Ok(Num::F(f64::NAN))
                    } else {
                        Ok(Num::F(xf % yf)) // fmod semantics, like PYNE
                    }
                }
                // Bitwise on non-ints: EvalError is raised by the caller
                // (PYNE raises ValueError here).
                BitAnd | BitOr | BitXor | LShift | RShift => Err(EvalError {
                    message: "bitwise operator requires integer operands".into(),
                    span: None,
                }),
            }
        }
    }
}

fn num_f64(n: Num) -> f64 {
    match n {
        Num::I(i) => i as f64,
        Num::F(f) => f,
    }
}

fn binop(op: BinOp, lhs: &Value, rhs: &Value) -> Result<Value, EvalError> {
    if lhs.is_na() || rhs.is_na() {
        return Ok(Value::Na);
    }
    if matches!(
        op,
        BinOp::Add | BinOp::Sub | BinOp::Mult | BinOp::Div | BinOp::Mod
    ) {
        if let (Some(x), Some(y)) = (as_num(lhs), as_num(rhs)) {
            return match num_binop(op, x, y)? {
                Num::I(i) => Ok(Value::Int(i)),
                Num::F(f) => {
                    if f.is_nan() {
                        Ok(Value::Na) // 0/0, x % 0 — PYNE returns na
                    } else {
                        Ok(Value::Float(f))
                    }
                }
            };
        }
        // String-ish handling
        return match op {
            BinOp::Add => {
                if lhs.is_str_like() || rhs.is_str_like() {
                    // PYNE soft concat: any side may be number/bool/color
                    Ok(Value::Str(format!("{}{}", soft_str(lhs), soft_str(rhs))))
                } else {
                    Ok(Value::Na) // e.g. tuple operands — out of scope
                }
            }
            BinOp::Mult => {
                // str * int (either order) repeats; anything else → na
                let (s, n) = if lhs.is_str_like() {
                    (lhs, rhs)
                } else {
                    (rhs, lhs)
                };
                if let Value::Str(s) | Value::Color(s) = s {
                    match n {
                        Value::Int(i) => Ok(Value::Str(s.repeat((*i).max(0) as usize))),
                        Value::Bool(b) => Ok(Value::Str(s.repeat(*b as usize))),
                        _ => Ok(Value::Na),
                    }
                } else {
                    Ok(Value::Na)
                }
            }
            // Sub / Div / Mod on strings → na (PYNE maps TypeError → None)
            _ => Ok(Value::Na),
        };
    }
    // Bitwise: coerce bools; error on anything else
    let ix = as_num(lhs);
    let iy = as_num(rhs);
    match (ix, iy) {
        (Some(Num::I(x)), Some(Num::I(y))) => Ok(Value::Int(match op {
            BinOp::BitAnd => x & y,
            BinOp::BitOr => x | y,
            BinOp::BitXor => x ^ y,
            BinOp::LShift => x.wrapping_shl(y as u32),
            BinOp::RShift => x.wrapping_shr(y as u32),
            _ => unreachable!(),
        })),
        (Some(Num::F(_)), _) | (_, Some(Num::F(_))) => Err(EvalError {
            message: "bitwise operator requires integer operands".into(),
            span: None,
        }),
        _ => Err(EvalError {
            message: "bitwise operator requires integer operands".into(),
            span: None,
        }),
    }
}

fn cmp_ord(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    if a.is_na() || b.is_na() {
        return None;
    }
    // numerics
    if let (Some(x), Some(y)) = (as_num(a), as_num(b)) {
        return Some(match (x, y) {
            (Num::I(i), Num::I(j)) => i.cmp(&j),
            _ => {
                let (xf, yf) = (num_f64(x), num_f64(y));
                xf.partial_cmp(&yf)?
            }
        });
    }
    // strings/colors compare lexicographically by payload
    match (a, b) {
        (Value::Str(x), Value::Str(y))
        | (Value::Color(x), Value::Color(y))
        | (Value::Str(x), Value::Color(y))
        | (Value::Color(x), Value::Str(y)) => Some(x.cmp(y)),
        (Value::Tuple(x), Value::Tuple(y)) => {
            for (lhs, rhs) in x.iter().zip(y.iter()) {
                match cmp_ord(lhs, rhs)? {
                    std::cmp::Ordering::Equal => continue,
                    ord => return Some(ord),
                }
            }
            Some(x.len().cmp(&y.len()))
        }
        _ => None, // mixed types are incomparable (PYNE: False)
    }
}

fn compare_eq(a: &Value, b: &Value) -> bool {
    if a.is_na() || b.is_na() {
        return false; // PYNE: any comparison with na is falsy, including !=
    }
    a == b
}

fn compare(op: &CmpOp, a: &Value, b: &Value) -> bool {
    match op {
        CmpOp::Eq => compare_eq(a, b),
        CmpOp::NotEq => {
            if a.is_na() || b.is_na() {
                false
            } else {
                !compare_eq(a, b)
            }
        }
        CmpOp::Lt => cmp_ord(a, b) == Some(std::cmp::Ordering::Less),
        CmpOp::LtE => matches!(
            cmp_ord(a, b),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        ),
        CmpOp::Gt => cmp_ord(a, b) == Some(std::cmp::Ordering::Greater),
        CmpOp::GtE => matches!(
            cmp_ord(a, b),
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
        ),
    }
}

// ------------------------------------------------------------- control flow

/// Internal control-flow signal threaded through the evaluator.
/// `Value` carries the statement/expression's value (`None` = no value,
/// surfaced as `na`). `Break`/`Continue` unwind to the enclosing loop.
#[derive(Clone, Debug)]
enum Flow {
    Value(Option<Value>),
    Break,
    Continue,
}

/// Hard cap on loop iterations. PYNE silently stops at 1_000_000; we stop
/// loudly with an `EvalError` instead of hanging (documented divergence).
const MAX_LOOP_ITERS: u64 = 1_000_000;

/// Evaluate `expr`; propagate break/continue as `Flow`.
macro_rules! ev {
    ($env:expr, $e:expr) => {
        match eval_expr_flow($e, $env)? {
            Flow::Value(Some(v)) => v,
            Flow::Value(None) => Value::Na,
            other => return Ok(other),
        }
    };
}

fn eval_expr_flow(expr: &Expr, env: &mut Env) -> Result<Flow, EvalError> {
    match expr {
        Expr::Constant(c) => Ok(Flow::Value(Some(const_value(c)))),
        Expr::Name(n) => {
            let v = env
                .get(&n.id)
                .cloned()
                .ok_or_else(|| EvalError::at(n.span, format!("undefined name `{}`", n.id)))?;
            Ok(Flow::Value(Some(v)))
        }
        Expr::UnaryOp(u) => {
            let v = ev!(env, &u.operand);
            let out = match u.op {
                UnaryOp::Not => match v {
                    Value::Na => Value::Na, // `not na` is na (PYNE)
                    _ => Value::Bool(!v.truthy()),
                },
                UnaryOp::USub => match v {
                    Value::Na => Value::Na,
                    Value::Int(i) => i
                        .checked_neg()
                        .map(Value::Int)
                        .ok_or_else(|| EvalError::at(u.span, "integer overflow in unary `-`"))?,
                    Value::Float(f) => Value::Float(-f),
                    Value::Bool(b) => Value::Int(-(b as i64)),
                    other => {
                        return Err(EvalError::at(
                            u.span,
                            format!("unary `-` requires a number, got {}", type_name(&other)),
                        ))
                    }
                },
                UnaryOp::UAdd => match v {
                    Value::Na => Value::Na,
                    Value::Int(i) => Value::Int(i),
                    Value::Float(f) => Value::Float(f),
                    Value::Bool(b) => Value::Int(b as i64),
                    other => {
                        return Err(EvalError::at(
                            u.span,
                            format!("unary `+` requires a number, got {}", type_name(&other)),
                        ))
                    }
                },
                UnaryOp::Invert => match v {
                    Value::Na => Value::Na,
                    Value::Int(i) => Value::Int(!i),
                    Value::Bool(b) => Value::Int(!(b as i64)),
                    other => {
                        return Err(EvalError::at(
                            u.span,
                            format!("unary `~` requires an integer, got {}", type_name(&other)),
                        ))
                    }
                },
            };
            Ok(Flow::Value(Some(out)))
        }
        Expr::BinOp(b) => {
            let l = ev!(env, &b.left);
            let r = ev!(env, &b.right);
            let out = binop(b.op, &l, &r).map_err(|mut e| {
                if e.span.is_none() {
                    e.span = Some(b.span);
                }
                e
            })?;
            Ok(Flow::Value(Some(out)))
        }
        Expr::BoolOp(b) => match b.op {
            BoolOp::And => {
                for v in &b.values {
                    let val = ev!(env, v);
                    if !val.truthy() {
                        return Ok(Flow::Value(Some(Value::Bool(false))));
                    }
                }
                Ok(Flow::Value(Some(Value::Bool(true))))
            }
            BoolOp::Or => {
                for v in &b.values {
                    let val = ev!(env, v);
                    if val.truthy() {
                        return Ok(Flow::Value(Some(Value::Bool(true))));
                    }
                }
                Ok(Flow::Value(Some(Value::Bool(false))))
            }
        },
        Expr::Compare(c) => {
            let mut left = ev!(env, &c.left);
            for (op, cmp) in c.ops.iter().zip(&c.comparators) {
                let right = ev!(env, cmp);
                if !compare(op, &left, &right) {
                    return Ok(Flow::Value(Some(Value::Bool(false))));
                }
                left = right;
            }
            Ok(Flow::Value(Some(Value::Bool(true))))
        }
        Expr::Conditional(c) => {
            let test = ev!(env, &c.test);
            if test.truthy() {
                eval_expr_flow(&c.body, env)
            } else {
                eval_expr_flow(&c.orelse, env)
            }
        }
        Expr::If(i) => {
            let test = ev!(env, &i.test);
            let branch = if test.truthy() { &i.body } else { &i.orelse };
            eval_block(branch, env)
        }
        Expr::Switch(s) => eval_switch(s, env),
        Expr::Once(o) => {
            let key = o.span.start;
            if env.once_fired.contains(&key) {
                // Already fired in this environment (per script run).
                return Ok(Flow::Value(Some(Value::Na)));
            }
            let fire = match &o.test {
                None => true,
                Some(t) => ev!(env, t).truthy(),
            };
            if !fire {
                return Ok(Flow::Value(Some(Value::Na)));
            }
            let out = eval_block(&o.body, env)?;
            env.mark_once_fired(key);
            Ok(out)
        }
        Expr::ForTo(f) => eval_for_to(f, env),
        Expr::While(w) => eval_while(w, env),
        // out of scope — name the node, do not guess
        Expr::ForIn(_) => Err(EvalError::at(
            expr.span(),
            "for-in loops are out of scope (slice 4c)",
        )),
        Expr::Call(call) => {
            // Callee: a plain name resolves to a bare builtin (`na`/`nz`), a
            // user function, or (via scope) a builtin namespace; anything else
            // evaluates as an expression.
            let callee_value = match call.func.as_ref() {
                Expr::Name(n) => match builtins::global_builtin(&n.id) {
                    Some(tag) => Value::Builtin(tag),
                    None => match env.get(&n.id) {
                        Some(v) => v.clone(),
                        None => {
                            return Err(EvalError::at(
                                call.span,
                                format!("unknown function `{}`", n.id),
                            ))
                        }
                    },
                },
                other => ev!(env, other),
            };
            if env.call_depth() >= MAX_CALL_DEPTH {
                return Err(EvalError::at(
                    call.span,
                    format!("maximum call depth of {MAX_CALL_DEPTH} exceeded (recursion limit)"),
                ));
            }
            // Arguments evaluate left-to-right in written order.
            let mut positional: Vec<Value> = Vec::new();
            let mut named: Vec<(String, Value)> = Vec::new();
            for arg in &call.args {
                let v = ev!(env, &arg.value);
                match &arg.name {
                    Some(n) => named.push((n.clone(), v)),
                    None => positional.push(v),
                }
            }
            match callee_value {
                Value::Function(f) => {
                    let value = eval_call(&f, call.span, &positional, &named, env)?;
                    Ok(Flow::Value(Some(value)))
                }
                Value::Builtin(tag) => {
                    // Builtins accept positional args; only input.* tolerates
                    // extra named args (UI parameters are inert headless).
                    if !tag.starts_with("input.") && !named.is_empty() {
                        return Err(EvalError::at(
                            call.span,
                            format!("builtin `{tag}` does not accept named arguments"),
                        ));
                    }
                    Ok(Flow::Value(Some(builtins::call_builtin(
                        tag, positional, call.span,
                    )?)))
                }
                Value::Namespace(ns) => Err(EvalError::at(
                    call.span,
                    format!("`{ns}` is a namespace, not a function"),
                )),
                other => Err(EvalError::at(
                    call.span,
                    format!("`{}` is not callable ({})", type_name(&other), &other),
                )),
            }
        }
        Expr::Attribute(a) => {
            let base = ev!(env, &a.value);
            match base {
                Value::Namespace(ns) => {
                    builtins::namespace_member(ns, &a.attr, a.span).map(|v| Flow::Value(Some(v)))
                }
                other => Err(EvalError::at(
                    a.span,
                    format!(
                        "member access on {} is out of scope (slice 4e)",
                        type_name(&other)
                    ),
                )),
            }
        }
        Expr::Subscript(_) => Err(EvalError::at(
            expr.span(),
            "subscripts are out of scope (slice 4d)",
        )),
        Expr::Tuple(t) => {
            let mut items = Vec::with_capacity(t.elts.len());
            for elt in &t.elts {
                items.push(ev!(env, elt));
            }
            Ok(Flow::Value(Some(Value::Tuple(items))))
        }
        Expr::Specialize(_) => Err(EvalError::at(
            expr.span(),
            "type specialization is out of scope (slice 4c)",
        )),
        Expr::Qualify(_) => Err(EvalError::at(
            expr.span(),
            "type qualifiers cannot be evaluated (slice 4c)",
        )),
    }
}

/// Evaluate to a plain value; `break`/`continue` become an error naming the node.
fn eval_strict(expr: &Expr, env: &mut Env) -> Result<Value, EvalError> {
    match eval_expr_flow(expr, env)? {
        Flow::Value(Some(v)) => Ok(v),
        Flow::Value(None) => Ok(Value::Na),
        Flow::Break | Flow::Continue => Err(EvalError::at(
            expr.span(),
            "break/continue is not allowed in a default value",
        )),
    }
}

fn const_value(c: &Constant) -> Value {
    if c.kind.as_deref() == Some("#") {
        if let ConstantValue::Str(s) = &c.value {
            return Value::Color(s.clone());
        }
    }
    match &c.value {
        ConstantValue::Int(i) => Value::Int(*i),
        ConstantValue::Float(f) => Value::Float(*f),
        ConstantValue::Bool(b) => Value::Bool(*b),
        ConstantValue::Str(s) => Value::Str(s.clone()),
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Bool(_) => "bool",
        Value::Str(_) => "string",
        Value::Color(_) => "color",
        Value::Na => "na",
        Value::Function(_) => "function",
        Value::Tuple(_) => "tuple",
        Value::Namespace(_) => "namespace",
        Value::Builtin(_) => "builtin",
    }
}

fn as_f64_value(v: &Value) -> Option<f64> {
    match as_num(v)? {
        Num::I(i) => Some(i as f64),
        Num::F(f) => Some(f),
    }
}

fn loop_counter(current: f64) -> Value {
    if current.fract() == 0.0 && current.abs() < 9.22e18 {
        Value::Int(current as i64)
    } else {
        Value::Float(current)
    }
}

/// Execute a block in a fresh child scope. Push first, pop on every path.
fn eval_block(stmts: &[Stmt], env: &mut Env) -> Result<Flow, EvalError> {
    env.push_scope();
    let r = eval_body(stmts, env);
    env.pop_scope().expect("block scope underflow");
    r
}

fn eval_body(stmts: &[Stmt], env: &mut Env) -> Result<Flow, EvalError> {
    let mut last: Option<Value> = None;
    for stmt in stmts {
        match eval_stmt_flow(stmt, env)? {
            Flow::Value(v) => last = v,
            other => return Ok(other), // break / continue
        }
    }
    Ok(Flow::Value(last))
}

fn eval_for_to(f: &ForTo, env: &mut Env) -> Result<Flow, EvalError> {
    env.push_scope();
    let r = for_to_body(f, env);
    env.pop_scope().expect("loop scope underflow");
    r
}

fn for_to_body(f: &ForTo, env: &mut Env) -> Result<Flow, EvalError> {
    let span = f.span;
    let name = match &f.target {
        Expr::Name(n) => n.id.clone(),
        _ => {
            return Err(EvalError::at(
                span,
                "for-loop target must be a simple name (slice 4c for destructuring)",
            ))
        }
    };
    let start_v = ev!(env, &f.start);
    let mut current = match as_f64_value(&start_v) {
        Some(v) => v,
        None => return Ok(Flow::Value(Some(Value::Na))), // na start: no iterations
    };
    // An explicit step is evaluated once (like PYNE). The implicit default is
    // chosen on the first iteration from start <= end, then latched.
    let explicit_step = match &f.step {
        Some(s) => match as_f64_value(&ev!(env, s)) {
            Some(s) => Some(s),
            None => return Ok(Flow::Value(None)), // na step: no iterations (PYNE)
        },
        None => None,
    };
    let mut latched_step = explicit_step;
    let mut last: Option<Value> = None;
    let mut iters: u64 = 0;
    loop {
        // `end` is re-evaluated every iteration (Pine v6 dynamic bounds)
        let end_v = ev!(env, &f.end);
        let end = match as_f64_value(&end_v) {
            Some(e) => e,
            None => break, // na bound: stop (PYNE behavior)
        };
        let step = match latched_step {
            Some(s) => s,
            None => {
                let s = if current <= end { 1.0 } else { -1.0 };
                latched_step = Some(s);
                s
            }
        };
        if step == 0.0 {
            break; // `by 0` — PYNE: zero iterations, not an error
        }
        let keep_going = if step > 0.0 {
            current <= end
        } else {
            current >= end
        };
        if !keep_going {
            break;
        }
        if iters >= MAX_LOOP_ITERS {
            return Err(EvalError::at(
                span,
                format!("loop exceeded {MAX_LOOP_ITERS} iterations"),
            ));
        }
        iters += 1;
        env.define(&name, loop_counter(current));
        env.push_scope();
        let body = eval_body(&f.body, env);
        env.pop_scope().expect("loop body scope underflow");
        match body? {
            Flow::Value(v) => {
                if v.is_some() {
                    last = v;
                }
            }
            Flow::Break => break,
            Flow::Continue => {}
        }
        current += step;
    }
    Ok(Flow::Value(last))
}

fn eval_while(w: &While, env: &mut Env) -> Result<Flow, EvalError> {
    env.push_scope();
    let r = while_body(w, env);
    env.pop_scope().expect("loop scope underflow");
    r
}

fn while_body(w: &While, env: &mut Env) -> Result<Flow, EvalError> {
    let mut last: Option<Value> = None;
    let mut iters: u64 = 0;
    loop {
        let test = ev!(env, &w.test);
        if !test.truthy() {
            break;
        }
        if iters >= MAX_LOOP_ITERS {
            return Err(EvalError::at(
                w.span,
                format!("while loop exceeded {MAX_LOOP_ITERS} iterations"),
            ));
        }
        iters += 1;
        env.push_scope();
        let body = eval_body(&w.body, env);
        env.pop_scope().expect("loop body scope underflow");
        match body? {
            Flow::Value(v) => {
                if v.is_some() {
                    last = v;
                }
            }
            Flow::Break => break,
            Flow::Continue => {}
        }
    }
    Ok(Flow::Value(last))
}

fn match_single_pattern(
    pattern: &Expr,
    subject: Option<&Value>,
    env: &mut Env,
) -> Result<bool, EvalError> {
    let pv = match eval_expr_flow(pattern, env)? {
        Flow::Value(Some(v)) => v,
        Flow::Value(None) => Value::Na,
        Flow::Break | Flow::Continue => {
            return Err(EvalError::at(
                pattern.span(),
                "break/continue is not allowed in a switch pattern",
            ))
        }
    };
    match subject {
        None => Ok(pv.truthy()), // no subject: pattern is a condition
        Some(s) => {
            // PYNE: na subject matches only na pattern, never truthy-patterns
            match (s.is_na(), pv.is_na()) {
                (true, true) => Ok(true),
                (true, false) | (false, true) => Ok(false),
                (false, false) => Ok(s == &pv),
            }
        }
    }
}

fn eval_switch(s: &Switch, env: &mut Env) -> Result<Flow, EvalError> {
    let subject = match &s.subject {
        Some(expr) => match eval_expr_flow(expr, env)? {
            Flow::Value(Some(v)) => Some(v),
            Flow::Value(None) => Some(Value::Na),
            other => return Ok(other),
        },
        None => None,
    };
    for case in &s.cases {
        let matched = match &case.pattern {
            None => true, // default arm
            Some(Expr::Tuple(t)) => {
                // multi-value arm: `1, 2 => …` — matches if any element matches
                let mut any = false;
                for elt in &t.elts {
                    if match_single_pattern(elt, subject.as_ref(), env)? {
                        any = true;
                        break;
                    }
                }
                any
            }
            Some(p) => match_single_pattern(p, subject.as_ref(), env)?,
        };
        if matched {
            return eval_block(&case.body, env);
        }
    }
    Ok(Flow::Value(Some(Value::Na))) // no arm matched — na (PYNE)
}

/// Execute a function call: validate arity/binding, run the frame, return the
/// body's value. Function frames are children of the global frame (Pine
/// function scope: globals + params + locals, never caller's locals).
fn eval_call(
    func: &FunctionDef,
    call_span: Span,
    positional: &[Value],
    named: &[(String, Value)],
    env: &mut Env,
) -> Result<Value, EvalError> {
    if positional.len() > func.args.len() {
        return Err(EvalError::at(
            call_span,
            format!(
                "`{}` takes at most {} argument(s), got {}",
                func.name,
                func.args.len(),
                positional.len()
            ),
        ));
    }
    env.push_function_frame();
    let result = bind_and_run(func, call_span, positional, named, env);
    env.pop_scope().expect("function frame underflow");
    result
}

fn bind_and_run(
    func: &FunctionDef,
    call_span: Span,
    positional: &[Value],
    named: &[(String, Value)],
    env: &mut Env,
) -> Result<Value, EvalError> {
    // Bind provided arguments: positionals by index, then named by name.
    let mut bound: Vec<Option<Value>> = vec![None; func.args.len()];
    for (i, v) in positional.iter().enumerate() {
        bound[i] = Some(v.clone());
    }
    for (name, value) in named {
        match func.args.iter().position(|p| &p.name == name) {
            Some(i) => {
                if bound[i].is_some() {
                    return Err(EvalError::at(
                        call_span,
                        format!("duplicate argument `{name}` in call to `{}`", func.name),
                    ));
                }
                bound[i] = Some(value.clone());
            }
            None => {
                return Err(EvalError::at(
                    call_span,
                    format!("unknown argument `{name}` for function `{}`", func.name),
                ));
            }
        }
    }
    // Bind provided args first (in parameter order) so later defaults can
    // reference earlier parameters — PYNE behavior (`c = a + b`).
    let mut bound_flags = vec![false; func.args.len()];
    for (i, (arg, slot)) in func.args.iter().zip(bound.iter_mut()).enumerate() {
        if let Some(v) = slot.take() {
            env.define(&arg.name, v);
            bound_flags[i] = true;
        }
    }
    // Then defaults, in declaration order, evaluating in the callee frame.
    for (i, p) in func.args.iter().enumerate() {
        if bound_flags[i] {
            continue;
        }
        match &p.default {
            Some(d) => {
                let v = eval_strict(d, env)?;
                env.define(&p.name, v);
            }
            None => {
                return Err(EvalError::at(
                    call_span,
                    format!("missing argument `{}` for function `{}`", p.name, func.name),
                ));
            }
        }
    }
    match eval_body(&func.body, env)? {
        Flow::Value(v) => Ok(v.unwrap_or(Value::Na)),
        Flow::Break | Flow::Continue => Err(EvalError::at(
            func.span,
            "break/continue outside of a loop (in function body)",
        )),
    }
}

/// Bind one destructuring target against a value.
fn bind_pattern(
    target: &Expr,
    value: Value,
    mode: BindMode,
    seen: &mut std::collections::HashSet<String>,
    span: Span,
    env: &mut Env,
) -> Result<(), EvalError> {
    match target {
        Expr::Name(n) => {
            if !seen.insert(n.id.clone()) {
                return Err(EvalError::at(
                    span,
                    format!("duplicate target `{}` in destructuring", n.id),
                ));
            }
            match mode {
                BindMode::Define => env.define(&n.id, value),
                BindMode::Assign => env.assign(&n.id, value).map_err(|e| EvalError {
                    message: e.message,
                    span: Some(span),
                })?,
            }
            Ok(())
        }
        Expr::Tuple(t) => match value {
            Value::Tuple(items) => {
                if t.elts.len() != items.len() {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "tuple pattern has {} element(s) but the value has {}",
                            t.elts.len(),
                            items.len()
                        ),
                    ));
                }
                for (elt, item) in t.elts.iter().zip(items) {
                    bind_pattern(elt, item, mode, seen, span, env)?;
                }
                Ok(())
            }
            other => Err(EvalError::at(
                span,
                format!(
                    "cannot destructure {} into a tuple pattern",
                    type_name(&other)
                ),
            )),
        },
        Expr::Attribute(_) | Expr::Subscript(_) => Err(EvalError::at(
            span,
            "tuple targets cannot be attributes/subscripts (slice 4d)",
        )),
        other => Err(EvalError::at(
            other.span(),
            "unsupported assignment target in destructuring",
        )),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BindMode {
    Define,
    Assign,
}

fn eval_stmt_flow(stmt: &Stmt, env: &mut Env) -> Result<Flow, EvalError> {
    match stmt {
        Stmt::Expr(e) => eval_expr_flow(&e.value, env),
        Stmt::Assign(a) => {
            let span = stmt.span();
            if a.export.is_some() {
                return Err(EvalError::at(
                    span,
                    "export assignments are out of scope (slice 4c)",
                ));
            }
            let value = match &a.value {
                Some(v) => ev!(env, v),
                None => Value::Na, // bare declaration, e.g. `int x`
            };
            bind_pattern(
                &a.target,
                value.clone(),
                BindMode::Define,
                &mut std::collections::HashSet::new(),
                span,
                env,
            )?;
            Ok(Flow::Value(Some(value)))
        }
        Stmt::ReAssign(r) => {
            let value = ev!(env, &r.value);
            let span = stmt.span();
            bind_pattern(
                &r.target,
                value.clone(),
                BindMode::Assign,
                &mut std::collections::HashSet::new(),
                span,
                env,
            )?;
            Ok(Flow::Value(Some(value)))
        }
        Stmt::AugAssign(a) => {
            let span = stmt.span();
            let name = match &a.target {
                Expr::Name(n) => n.id.as_str(),
                other => {
                    return Err(EvalError::at(
                        other.span(),
                        "augmented assignment requires a simple name target",
                    ))
                }
            }
            .to_string();
            let current = env.get(&name).cloned().ok_or_else(|| {
                EvalError::at(span, format!("cannot augment `{name}`: not defined"))
            })?;
            let rhs = ev!(env, &a.value);
            let updated = binop(a.op, &current, &rhs)?;
            env.assign(&name, updated.clone()).map_err(|e| EvalError {
                message: e.message,
                span: Some(span),
            })?;
            Ok(Flow::Value(Some(updated)))
        }
        Stmt::Break(_) => Ok(Flow::Break),
        Stmt::Continue(_) => Ok(Flow::Continue),
        Stmt::Import(i) => Err(EvalError::at(i.span, "imports are out of scope (slice 4c)")),
        Stmt::FunctionDef(f) => {
            let span = stmt.span();
            if f.export == 1 {
                return Err(EvalError::at(
                    span,
                    "export function declarations are out of scope (slice 4c)",
                ));
            }
            if f.method == 1 {
                return Err(EvalError::at(
                    span,
                    "method declarations are out of scope (slice 4d)",
                ));
            }
            let value = Value::Function(std::rc::Rc::new(f.clone()));
            env.define(&f.name, value.clone());
            Ok(Flow::Value(Some(value)))
        }
        Stmt::TypeDef(t) => Err(EvalError::at(
            t.span,
            "type declarations are out of scope (slice 4c)",
        )),
        Stmt::EnumDef(e) => Err(EvalError::at(
            e.span,
            "enum declarations are out of scope (slice 4c)",
        )),
    }
}

/// Evaluate an expression (break/continue inside it propagate to the
/// enclosing statement position; at the top level they become an error).
pub fn eval_expr(expr: &Expr, env: &mut Env) -> Result<Value, EvalError> {
    match eval_expr_flow(expr, env)? {
        Flow::Value(Some(v)) => Ok(v),
        Flow::Value(None) => Ok(Value::Na),
        Flow::Break => Err(EvalError::at(expr.span(), "break outside of a loop")),
        Flow::Continue => Err(EvalError::at(expr.span(), "continue outside of a loop")),
    }
}

/// Evaluate one statement. Returns the statement's value when it has one
/// (expressions, assignments, if/switch/loop bodies) or `None`.
/// `break`/`continue` outside a loop is an error.
pub fn eval_stmt(stmt: &Stmt, env: &mut Env) -> Result<Option<Value>, EvalError> {
    match eval_stmt_flow(stmt, env)? {
        Flow::Value(v) => Ok(v),
        Flow::Break => Err(EvalError::at(stmt.span(), "break outside of a loop")),
        Flow::Continue => Err(EvalError::at(stmt.span(), "continue outside of a loop")),
    }
}

/// Evaluate a whole script in a fresh global environment.
/// Returns the value of the last statement, or `na` if the script is empty.
pub fn eval_script(script: &Script) -> Result<Value, EvalError> {
    let mut env = Env::new();
    let mut last = None;
    for stmt in &script.body {
        match eval_stmt_flow(stmt, &mut env)? {
            Flow::Value(v) => last = v,
            Flow::Break => return Err(EvalError::at(stmt.span(), "break outside of a loop")),
            Flow::Continue => return Err(EvalError::at(stmt.span(), "continue outside of a loop")),
        }
    }
    Ok(last.unwrap_or(Value::Na))
}
