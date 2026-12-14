// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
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
mod args;
mod builtins;
pub(crate) mod methods;
#[cfg(test)]
mod namespace_known_tests;
pub(crate) use builtins::{
    call_builtin, call_builtin_named, call_input, global_builtin,
    namespace_member as builtins_namespace_member,
};
pub use request::{
    FundamentalKind, FundamentalParams, NoopRequestProvider, RequestError, RequestProvider,
};
pub use rng::DEFAULT_RANDOM_SEED;
mod alerts;
mod boxes;
pub(crate) mod chart_points;
mod drawing;
pub mod host;
pub(crate) mod host_columns;
mod labels;
pub(crate) mod legacy;
mod linefills;
mod lines;
pub(crate) mod map;
pub(crate) mod matrix;
mod plots;
mod polylines;
pub mod request;
mod rng;
mod strategy;
mod ta;
mod tables;
pub(crate) mod time_intrinsics;
pub(crate) mod timeframe;
mod timestamp;

pub use alerts::AlertConditionRecord;
pub use boxes::BoxRecord;
pub use chart_points::ChartPoint;
pub use host::{
    AlertEventRecord, DerivedFootprintProvider, Footprint, FootprintError, FootprintProvider,
    FootprintRequest, FootprintRow, LogLevel, LogRecord,
};
pub use host_columns::{HostColumnValue, HostColumns};
pub use labels::LabelRecord;
pub use linefills::LinefillRecord;
pub use lines::LineRecord;
pub use plots::{ExportKind, ExportRecord, LibraryInfo, PlotKind, PlotRecord};
pub use polylines::PolylineRecord;
pub use strategy::{StrategyResult, StrategyTrade};
pub use tables::{CellRecord, MergeRange, TableRecord};

/// One bar of series history. Ints stay ints and bools stay bools all the
/// way through the buffer, so `x[1]` on an int/bool series reads back the
/// same type — mirroring PYNE, where `dir[1]` is an int/bool series, never a
/// float. `Na` is Pine's `na` (out-of-range slots, skipped bars, NaN floats).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Slot {
    Na,
    Int(i64),
    Bool(bool),
    Float(f64),
}

impl Slot {
    fn as_f64(self) -> f64 {
        match self {
            Slot::Na => f64::NAN,
            Slot::Int(i) => i as f64,
            Slot::Bool(b) => b as i64 as f64,
            Slot::Float(f) => f,
        }
    }
    pub(crate) fn is_nan(self) -> bool {
        match self {
            Slot::Na => true,
            Slot::Float(f) => f.is_nan(),
            _ => false,
        }
    }
    fn to_value(self) -> Value {
        match self {
            Slot::Na => Value::Na,
            Slot::Int(i) => Value::Int(i),
            Slot::Bool(b) => Value::Bool(b),
            Slot::Float(f) if f.is_nan() => Value::Na,
            Slot::Float(f) => Value::Float(f),
        }
    }
    /// Slots that cannot be stored as a series slot (strings, arrays, …) —
    /// the caller leaves the value unwrapped, like `maybe_wrap_series`.
    fn from_value(v: &Value) -> Option<Slot> {
        match v {
            Value::Int(i) => Some(Slot::Int(*i)),
            Value::Bool(b) => Some(Slot::Bool(*b)),
            Value::Float(f) => Some(if f.is_nan() {
                Slot::Na
            } else {
                Slot::Float(*f)
            }),
            Value::Na => Some(Slot::Na),
            _ => None,
        }
    }
}

/// A scalar runtime value. `Na` is Pine's `na` (not a float NaN).
/// A bar series: every bar's value, indexed by absolute bar index
/// (slots before bar 0 / on skipped bars read as `na`). Clones share the
/// buffer, so `x = close * 2` followed by `x[1]` reads one bar back from the
/// same underlying buffer; aliases, aliased `var` bindings, and returned
/// values all observe the same history.
#[derive(Clone)]
pub struct Series {
    /// Shared buffer indexed by absolute bar index. Buffers are padded with
    /// `Slot::Na` up to the current bar at every bar boundary, so
    /// `len - 1` is always the current bar, even for views stored earlier.
    buf: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    /// Provenance tag for built-in series that expose members without being
    /// objects (`strategy.closedtrades` / `strategy.opentrades`): the value
    /// stays the numeric count, but `<tag>.<attr>(i)` dispatches to the
    /// trade-detail accessors (see `eval::strategy::trade_detail_tag`).
    strategy_tag: Option<&'static str>,
    /// Auxiliary per-bar buffer for a tagged strategy collection that exposes
    /// a property of its own (`strategy.opentrades.capital_held`). The main
    /// buffer stays the numeric collection count; the aux buffer backs the
    /// property without turning the collection into an object.
    strategy_aux: Option<std::rc::Rc<std::cell::RefCell<Vec<Slot>>>>,
}

impl Series {
    pub(crate) fn from_buf(buf: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>) -> std::rc::Rc<Series> {
        std::rc::Rc::new(Series {
            buf,
            strategy_tag: None,
            strategy_aux: None,
        })
    }

    /// A strategy-collection series (`closedtrades` / `opentrades`): numeric
    /// count with member dispatch on the tag.
    pub(crate) fn from_buf_tagged(
        buf: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
        tag: &'static str,
    ) -> std::rc::Rc<Series> {
        std::rc::Rc::new(Series {
            buf,
            strategy_tag: Some(tag),
            strategy_aux: None,
        })
    }

    /// A tagged strategy collection with an auxiliary per-bar property
    /// (`strategy.opentrades.capital_held`).
    pub(crate) fn from_buf_tagged_aux(
        buf: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
        tag: &'static str,
        aux: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    ) -> std::rc::Rc<Series> {
        std::rc::Rc::new(Series {
            buf,
            strategy_tag: Some(tag),
            strategy_aux: Some(aux),
        })
    }

    /// The `strategy.<collection>` tag, if this series is a trade collection.
    pub(crate) fn strategy_tag(&self) -> Option<&'static str> {
        self.strategy_tag
    }

    /// The auxiliary property buffer of a tagged strategy collection, if any.
    pub(crate) fn strategy_aux(&self) -> Option<&std::rc::Rc<std::cell::RefCell<Vec<Slot>>>> {
        self.strategy_aux.as_ref()
    }
    /// This bar's raw slot (`Slot::Na` if `na` or skipped this bar).
    pub(crate) fn current_slot(&self) -> Slot {
        self.buf.borrow().last().copied().unwrap_or(Slot::Na)
    }
    /// Append one bar's slot to the shared buffer.
    ///
    /// The bar loops push seed columns directly (`eval_bars_module_vm`); the
    /// compiled backend's legacy shim needs the same primitive so `legacy.*`
    /// handlers that read `env.get("close")[1]` (true range, EMV, UO, …) see
    /// the same history the VM builds.
    #[cfg(feature = "jit")]
    pub(crate) fn push_slot(&self, slot: Slot) {
        self.buf.borrow_mut().push(slot);
    }
    /// Number of slots ever pushed (current bar included).
    pub(crate) fn history_len(&self) -> usize {
        self.buf.borrow().len()
    }
    /// The value `back` bars ago as a slot (`Slot::Na` when out of range).
    pub(crate) fn slot_at(&self, back: usize) -> Slot {
        let b = self.buf.borrow();
        match b.len().checked_sub(1 + back) {
            Some(i) => b[i],
            None => Slot::Na,
        }
    }
    /// This bar's value with ints/bools preserved (`Na` when `na`).
    pub fn current_value(&self) -> Value {
        self.current_slot().to_value()
    }
    /// The value `back` bars ago with ints/bools preserved
    /// (`na` when before bar 0 or never computed).
    pub fn value_at(&self, back: usize) -> Value {
        self.slot_at(back).to_value()
    }
    /// This bar's value as `f64` (NaN if `na` or if the producing expression
    /// was skipped this bar).
    pub fn current(&self) -> f64 {
        self.current_slot().as_f64()
    }
    /// The value `back` bars ago as `f64` (NaN if before bar 0 or never computed).
    pub fn at(&self, back: usize) -> f64 {
        self.slot_at(back).as_f64()
    }
}

impl std::fmt::Debug for Series {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Series({:?})", self.buf.borrow())
    }
}

impl PartialEq for Series {
    fn eq(&self, other: &Series) -> bool {
        // Identity is the shared buffer; cross-buffer comparison by current value.
        std::rc::Rc::ptr_eq(&self.buf, &other.buf) || self.current() == other.current()
    }
}

/// Receiver + builtin name for a bound builtin (`arr.copy`). Kept behind an
/// `Rc` so `Value` stays 24 bytes: inline storage was `Box<Value>` +
/// `&'static str` (24 bytes payload, 32 with tag).
#[derive(Clone, Debug)]
pub struct BoundBuiltinDef {
    pub receiver: Value,
    pub name: &'static str,
}

#[derive(Clone, Debug)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    /// Interned-ish string payload: shared immutable buffer. Cloning a
    /// `Str` value bumps a refcount instead of copying bytes, which is what
    /// makes the per-bar `Op::Const` of string literals allocation-free.
    Str(std::rc::Rc<str>),
    /// `#rrggbb` / `#rrggbbaa`, carried as the literal text (no normalization).
    Color(std::rc::Rc<str>),
    Na,
    Function(std::rc::Rc<FunctionDef>),
    /// A Pine array: reference semantics (aliased on clone), ordered, mutable.
    Array(std::rc::Rc<std::cell::RefCell<Vec<Value>>>),
    /// A Pine matrix: reference semantics (aliased on clone), rectangular,
    /// mutable. `matrix.set`/`matrix.fill` mutate the shared grid.
    Matrix(std::rc::Rc<std::cell::RefCell<matrix::Matrix>>),
    /// A Pine map: reference semantics (aliased on clone), insertion-ordered,
    /// mutable. `map.put`/`map.remove`/`map.clear` mutate the shared store.
    Map(std::rc::Rc<std::cell::RefCell<map::Map>>),
    /// A `box.*` drawing handle (per-run index into the run's box table).
    /// Distinct from `Int` so `type_name`/display/errors identify drawings;
    /// `set_*`/`delete` mutate the record in place.
    Box(usize),
    /// A `polyline.*` drawing handle (per-run index into the run's polyline
    /// table). Distinct from `Int` for the same reasons as [`Value::Box`].
    Polyline(usize),
    /// A `linefill.*` drawing handle (per-run index into the run's linefill
    /// table). Distinct from `Int` for the same reasons as [`Value::Box`].
    Linefill(usize),
    /// A `chart.point` value (immutable time/index/price triple). `Rc` so
    /// clones are cheap and `Value` stays 24 bytes; no per-run table.
    ChartPoint(std::rc::Rc<chart_points::ChartPoint>),
    /// One bar's order-flow footprint (`request.footprint`), a value with
    /// reference semantics. `Rc` so clones are cheap.
    Footprint(std::rc::Rc<host::Footprint>),
    /// One price row of a footprint (`footprint.rows()` / value model for
    /// `volume_row.*`), carried as its own value kind so the methods are
    /// unambiguous.
    VolumeRow(std::rc::Rc<host::FootprintRow>),
    /// A bar series (OHLCV in this slice). Scalar contexts coerce to `current`.
    Series(std::rc::Rc<Series>),
    /// A builtin namespace (`math`, `str`, `input`).
    Namespace(&'static str),
    /// A pure builtin callable (`math.abs`, `na`, …).
    Builtin(&'static str),
    /// A builtin with a receiver bound (`arr.copy()` → `array.copy(arr)`).
    BoundBuiltin(std::rc::Rc<BoundBuiltinDef>),
    /// A user-defined type object (`Point`); call it (or `.new`) to construct.
    Type(std::rc::Rc<TypeDef>),
    /// A live UDT instance. Reference semantics: clones share the same object.
    Object(std::rc::Rc<std::cell::RefCell<UdtInstance>>),
    /// A method bound to a receiver (UDT instance or built-in value);
    /// calling passes the receiver as the first parameter.
    BoundMethod(Box<Value>, std::rc::Rc<FunctionDef>),
    /// A loaded library (the value an `import … as alias` binds). Member
    /// access resolves against the library's exported symbols.
    Library(std::rc::Rc<crate::library::LibraryModule>),
    /// A function exported by an imported library, bound to the library's
    /// own global frame (see `library::LibraryFn`).
    LibraryFn(std::rc::Rc<crate::library::LibraryFn>),
}

/// A live UDT instance. Field order is declaration order (display only).
#[derive(Debug)]
pub struct UdtInstance {
    pub type_name: String,
    /// Declaration order preserved.
    pub fields: Vec<(String, Value)>,
}

impl PartialEq for Value {
    /// PYNE/Python equality: numbers cross-compare (int/bool/float), strings
    /// compare by bytes, strings/colors intercompare, `na` never equals
    /// anything (not even itself).
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Na, _) | (_, Value::Na) => false,
            (Value::Function(a), Value::Function(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::Array(a), Value::Array(b)) => a.borrow().as_slice() == b.borrow().as_slice(),
            // PYNE `Matrix`/`Map` define no `__eq__`, so Python compares by
            // identity; clones share the `Rc`, distinct objects never match.
            (Value::Matrix(a), Value::Matrix(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::Map(a), Value::Map(b)) => std::rc::Rc::ptr_eq(a, b),
            // Drawing handles compare by their per-run id (like line handles,
            // which are plain `Int`s).
            (Value::Box(a), Value::Box(b)) => a == b,
            (Value::Polyline(a), Value::Polyline(b)) => a == b,
            (Value::Linefill(a), Value::Linefill(b)) => a == b,
            // Points are values: field-by-field (na fields never compare
            // equal, same rule as every other `Value`).
            (Value::ChartPoint(a), Value::ChartPoint(b)) => a == b,
            (Value::Footprint(a), Value::Footprint(b)) => a == b,
            (Value::VolumeRow(a), Value::VolumeRow(b)) => a == b,
            (Value::Series(a), Value::Series(b)) => a.current() == b.current(),
            (Value::Series(a), other) | (other, Value::Series(a)) => {
                compare_eq(&Value::Float(a.current()), other)
            }
            (Value::Namespace(a), Value::Namespace(b)) => a == b,
            (Value::Builtin(a), Value::Builtin(b)) => a == b,
            (Value::BoundBuiltin(a), Value::BoundBuiltin(b)) => {
                a.name == b.name && a.receiver == b.receiver
            }
            (Value::Type(a), Value::Type(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::Object(a), Value::Object(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::BoundMethod(a0, a1), Value::BoundMethod(b0, b1)) => {
                a0 == b0 && std::rc::Rc::ptr_eq(a1, b1)
            }
            (Value::Library(a), Value::Library(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::LibraryFn(a), Value::LibraryFn(b)) => std::rc::Rc::ptr_eq(a, b),
            (Value::Function(_), _) | (_, Value::Function(_)) => false,
            (Value::Array(_), _) | (_, Value::Array(_)) => false,
            (Value::Matrix(_), _) | (_, Value::Matrix(_)) => false,
            (Value::Map(_), _) | (_, Value::Map(_)) => false,
            (Value::Box(_), _) | (_, Value::Box(_)) => false,
            (Value::Polyline(_), _) | (_, Value::Polyline(_)) => false,
            (Value::Linefill(_), _) | (_, Value::Linefill(_)) => false,
            (Value::ChartPoint(_), _) | (_, Value::ChartPoint(_)) => false,
            (Value::Footprint(_), _) | (_, Value::Footprint(_)) => false,
            (Value::VolumeRow(_), _) | (_, Value::VolumeRow(_)) => false,
            (Value::Namespace(_), _) | (_, Value::Namespace(_)) => false,
            (Value::Builtin(_), _) | (_, Value::Builtin(_)) => false,
            (Value::BoundBuiltin(_), _) | (_, Value::BoundBuiltin(_)) => false,
            (Value::Type(_), _) | (_, Value::Type(_)) => false,
            (Value::Object(_), _) | (_, Value::Object(_)) => false,
            (Value::BoundMethod(_, _), _) | (_, Value::BoundMethod(_, _)) => false,
            (Value::Library(_), _) | (_, Value::Library(_)) => false,
            (Value::LibraryFn(_), _) | (_, Value::LibraryFn(_)) => false,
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

pub(crate) fn int_f64_eq(i: i64, f: f64) -> bool {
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
            Value::Series(sr) => write!(f, "series({})", sr.current_value()),
            Value::Builtin(tag) => write!(f, "<builtin {tag}>"),
            Value::BoundBuiltin(def) => write!(f, "<builtin {}>", def.name),
            Value::Type(t) => write!(f, "<type {}>", t.name),
            Value::Object(o) => write!(f, "{}", o.borrow().to_display()),
            Value::BoundMethod(o, m) => write!(f, "<method {}.{}>", type_name(o), m.name),
            Value::Library(m) => write!(f, "<library {m}>"),
            Value::LibraryFn(lf) => write!(f, "<function {}>", lf.name),
            Value::Array(items) => {
                let inner: Vec<String> = items.borrow().iter().map(|v| v.to_string()).collect();
                write!(f, "[{}]", inner.join(", "))
            }
            // PYNE `Matrix.__repr__` → `matrix(rowsxcols)`.
            Value::Matrix(m) => {
                let m = m.borrow();
                write!(f, "matrix({}x{})", m.rows(), m.cols())
            }
            // PYNE `Map.__repr__` → `map(size)`.
            Value::Map(m) => write!(f, "map({})", m.borrow().size()),
            Value::Box(h) => write!(f, "<box {h}>"),
            Value::Polyline(h) => write!(f, "<polyline {h}>"),
            Value::Linefill(h) => write!(f, "<linefill {h}>"),
            Value::ChartPoint(p) => write!(
                f,
                "chart.point(time={}, index={}, price={})",
                p.time, p.index, p.price
            ),
            Value::Footprint(fp) => write!(
                f,
                "footprint(symbol={:?}, rows={}, poc={}, vah={}, val={})",
                fp.symbol,
                fp.rows.len(),
                fp.poc,
                fp.vah,
                fp.val
            ),
            Value::VolumeRow(row) => write!(
                f,
                "volume_row(price={}, buy={}, sell={})",
                row.price, row.buy_volume, row.sell_volume
            ),
            Value::Na => write!(f, "na"),
        }
    }
}

impl Value {
    pub fn is_na(&self) -> bool {
        matches!(self, Value::Na)
    }
    /// Pine truthiness (`_pine_is_true`): `na`/`0`/`0.0`/`""` are falsy.
    pub(crate) fn truthy(&self) -> bool {
        match self {
            Value::Na => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(x) => *x != 0.0,
            Value::Str(s) | Value::Color(s) => !s.is_empty(),
            Value::Series(s) => {
                let c = s.current();
                c != 0.0 && !c.is_nan()
            }
            Value::Function(_)
            | Value::Namespace(_)
            | Value::Builtin(_)
            | Value::BoundBuiltin(..)
            | Value::Type(_)
            | Value::Object(_)
            | Value::BoundMethod(..)
            | Value::Library(_)
            | Value::LibraryFn(_) => true,
            Value::Array(a) => !a.borrow().is_empty(),
            // A matrix/map/box/polyline/linefill/chart.point object is
            // truthy even when empty (Python object).
            Value::Matrix(_)
            | Value::Map(_)
            | Value::Box(_)
            | Value::Polyline(_)
            | Value::Linefill(_)
            | Value::ChartPoint(_)
            | Value::Footprint(_)
            | Value::VolumeRow(_) => true,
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
        Value::Series(sr) => match sr.current_slot() {
            Slot::Int(i) => Some(Num::I(i)),
            Slot::Bool(b) => Some(Num::I(b as i64)),
            Slot::Float(f) => Some(Num::F(f)),
            Slot::Na => Some(Num::F(f64::NAN)),
        },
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
    pub(crate) fn at(span: Span, msg: impl Into<String>) -> Self {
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
    /// Registered methods (script-global), in definition order.
    methods: Vec<std::rc::Rc<FunctionDef>>,
    /// Bar-loop metadata when running under `eval_bars` (else 1 bar, index 0).
    bar_meta: Option<BarMeta>,
    /// Cross-bar persistence for `var`/`varip` (None outside `eval_bars`).
    session: Option<std::rc::Rc<std::cell::RefCell<BarSession>>>,
    /// Monotonic id bumped on every session install. Lets the compiled
    /// backend detect a stale session pointer even if the old `Rc` was
    /// freed and a new one landed at the same address (RunState carries
    /// the generation captured at run start; the shims compare it in
    /// debug builds).
    session_generation: u64,
    /// Shared import-resolution state for this run (search paths, resolution
    /// cache, loading stack). Cloned into every library environment created
    /// while resolving imports. `None` outside runs created via `eval_*`
    /// entry points (created lazily with empty search paths).
    pub(crate) import_state: Option<std::rc::Rc<std::cell::RefCell<crate::library::ImportState>>>,
    /// alias → library id for imports bound in this environment; used to
    /// reject two different libraries bound to one alias in one scope.
    import_aliases: std::collections::HashMap<String, String>,
    /// Seed used if this environment has to lazily create the run's
    /// `BarSession` (headless paths set one eagerly; this is the fallback).
    random_seed: u64,
    /// Phase 5b: per-run `input.*` overrides (keyed by input `title`).
    /// Shared by `Rc` so fresh per-bar `Env`s can adopt it in O(1).
    input_overrides: std::rc::Rc<std::collections::HashMap<String, crate::sweep::InputScalar>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BarMeta {
    pub index: usize,
    pub total: usize,
    /// Chart timeframe (`timeframe.period`), e.g. `"D"`, `"4H"`, `"15"`.
    pub timeframe: String,
    /// Previous bar's `time` (epoch seconds), or `None` on the first bar.
    /// Feeds `timeframe.change` — `time` is a series in bar mode; the
    /// previous bar's stamp is threaded through the bar driver.
    pub prev_time: Option<i64>,
}

impl Default for BarMeta {
    fn default() -> Self {
        BarMeta {
            index: 0,
            total: 0,
            timeframe: "D".to_string(),
            prev_time: None,
        }
    }
}

impl BarMeta {
    pub(crate) fn new(index: usize, total: usize, timeframe: &str, prev_time: Option<i64>) -> Self {
        BarMeta {
            index,
            total,
            timeframe: normalize_timeframe(timeframe),
            prev_time,
        }
    }
}

/// Trim a chart-timeframe argument; empty/whitespace means the daily default
/// (mirrors PYNE's `_chart_timeframe`: empty → daily chart).
pub(crate) fn normalize_timeframe(timeframe: &str) -> String {
    let t = timeframe.trim();
    if t.is_empty() {
        "D".to_string()
    } else {
        t.to_string()
    }
}

/// Identity of a stateful evaluation site (a `ta.*` call, a series-producing
/// expression, a tracked-binding anchor). Two shapes:
///
/// - `Span(start, end)` — the interpreter's key: raw source span bytes. Same
///   span always maps to the same key; two sites sharing a `start` share
///   state (the historical semantics).
/// - `Slot(n)` — a dense per-module id assigned at lower time (indices the
///   `ta`/`series_sites` tables directly). Assigned per distinct
///   `(start, end)` pair for series sites and per distinct `start` for ta
///   sites, so it reproduces the interpreter's sharing behaviour exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SiteKey {
    Span(usize, usize),
    Slot(u32),
}

/// Dense, per-run lookup tables for the IR hot path. Populated lazily on
/// first use from the module's site slots and reused across bars; the
/// interpreter never touches them. Indexed by the site slot the lowerer
/// assigned; `None` until the site is first hit this run.
#[derive(Debug, Default)]
pub(crate) struct SiteTables {
    ta: Vec<Option<crate::eval::ta::TaState>>,
    ta_memo: Vec<Option<(u64, Value)>>,
    series: Vec<Option<SeriesSite>>,
}

impl SiteTables {
    fn ensure<T>(v: &mut Vec<Option<T>>, slot: u32) {
        if (slot as usize) >= v.len() {
            v.resize_with(slot as usize + 1, || None);
        }
    }
}

/// Key for `var`/`varip` persistence and history: the declaration
/// statement's span start plus the call site of the enclosing function
/// (`None` at the top level). Pine clones a UDF's `var` state once per
/// *call site* of the function (`__st_f_x_c1`, `__st_f_x_c2`, …); two calls
/// from the same site share one state, different sites get independent
/// ones. Plain (non-`var`) tracked bindings use `site: None` and stay keyed
/// by their statement's span alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VarKey {
    pub decl: u64,
    pub site: Option<u64>,
}

/// Shared buffer for one series-producing expression site (span-keyed).
/// Slots are absolute bar indices; a site may write the same bar's slot
/// more than once (loops) — last write wins, like an ordinary variable.
/// `series` caches the `Series` view over `buf` so per-bar writes hand out
/// an `Rc` clone instead of allocating a fresh `Series` each bar.
#[derive(Debug)]
pub(crate) struct SeriesSite {
    pub buf: std::rc::Rc<std::cell::RefCell<Vec<Slot>>>,
    pub series: std::rc::Rc<Series>,
}

/// A snapshot of the last script declaration the run executed
/// (`indicator`/`study`/`strategy`/`library`), used by the VM to skip the
/// whole re-declaration path when the declaration is re-executed unchanged
/// on a later bar. Pine re-executes declaration statements every bar; the
/// keyword/arguments are compile-time constants in practice. Compared by
/// value (`args`, then each `Named` site binding in written order) — a
/// mismatch falls back to the full declaration path, so semantics are
/// unchanged, and NaN arguments simply never hit the cache.
#[derive(Debug)]
pub(crate) struct DeclCache {
    pub tag: &'static str,
    pub args: Vec<Value>,
    pub named: Vec<(String, Value)>,
}

impl std::fmt::Debug for BarSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarSession").finish_non_exhaustive()
    }
}

pub(crate) struct BarSession {
    /// var-declaration (span, call site) → persisted value (survives across bars).
    persist: std::collections::HashMap<VarKey, Value>,
    /// See [`DeclCache`].
    pub(crate) decl_cache: Option<DeclCache>,
    /// Per-call-site ta.* state, keyed by the call's span start.
    ta: std::collections::HashMap<u64, crate::eval::ta::TaState>,
    /// Per-call-site state for the bare legacy indicators (`ao`, `apo`,
    /// `aroon`, `bb_pct`, `cmo`, `dev`). They need composite state (two
    /// SMAs / two EMAs / paired high-low windows) that one `TaState` cannot
    /// hold, so they keep their own span-start-keyed map.
    legacy: std::collections::HashMap<u64, crate::eval::legacy::LegacyState>,
    /// Per-bar memo: call-site → (bar index, result).
    ta_memo: std::collections::HashMap<u64, (u64, Value)>,
    /// Span-keyed buffers for derived series (expressions whose value or a
    /// direct operand is a series). Buffers are absolute-bar-indexed and
    /// padded with NaN up to the current bar at every bar boundary.
    series_sites: std::collections::HashMap<(usize, usize), SeriesSite>,
    /// Per-variable history buffers for tracked scalar bindings (`x = 0.0`, `n = 0`, `b = false`),
    /// keyed by statement span (plain bindings) or [`VarKey`] (`var`/`varip`,
    /// per call site). Same padding rules and
    /// bar-absolute indexing as `series_sites`; see `tracked_bind`.
    tracked: std::collections::HashMap<VarKey, SeriesSite>,
    /// Recorded plot-family calls, in execution order (one per call).
    pub(crate) plots: Vec<plots::PlotRecord>,
    /// The script declaration (`indicator`/`study`/`strategy`/`library`), at
    /// most one per run. Field name is historical — it carries any script
    /// declaration, not just `library`. See [`plots::LibraryInfo`].
    pub(crate) library: Option<plots::LibraryInfo>,
    /// `export` declarations, in source order.
    pub(crate) exports: Vec<plots::ExportRecord>,
    /// Recorded `alertcondition(...)` calls, in execution order (one record
    /// per call, per bar). No alert runtime — hosts consume the records.
    pub(crate) alerts: Vec<alerts::AlertConditionRecord>,
    /// Recorded `alert(...)` delivery events, in execution order (one record
    /// per call, per bar). The engine never sends; the host gates by `freq`.
    pub(crate) alert_events: Vec<host::AlertEventRecord>,
    /// Recorded `log.*` calls, in execution order (one record per call, per
    /// bar). The engine never writes to stdout/stderr.
    pub(crate) logs: Vec<host::LogRecord>,
    /// Recorded `line.*` drawing objects (one record per `line.new`,
    /// mutated in place by `set_*`/`delete`). See [`lines::LineRecord`].
    pub(crate) lines: Vec<lines::LineRecord>,
    /// Recorded `label.*` drawing objects (one record per `label.new`,
    /// mutated in place by `set_*`/`delete`). See [`labels::LabelRecord`].
    pub(crate) labels: Vec<labels::LabelRecord>,
    /// Recorded `table.*` drawing objects (one record per `table.new`,
    /// mutated in place by `set_*`/`cell`/`clear`/`delete`). See
    /// [`tables::TableRecord`].
    pub(crate) tables: Vec<tables::TableRecord>,
    /// Recorded `box.*` drawing objects (one record per `box.new`, mutated
    /// in place by `set_*`/`delete`). See [`boxes::BoxRecord`].
    pub(crate) boxes: Vec<boxes::BoxRecord>,
    /// Recorded `polyline.*` drawing objects (one record per `polyline.new`,
    /// mutated in place by `set_*`/`delete`). See
    /// [`polylines::PolylineRecord`].
    pub(crate) polylines: Vec<polylines::PolylineRecord>,
    /// Recorded `linefill.*` drawing objects (one record per `linefill.new`,
    /// mutated in place by `set_color`/`delete`). See
    /// [`linefills::LinefillRecord`].
    pub(crate) linefills: Vec<linefills::LinefillRecord>,
    /// Flat state tables for the IR path (the interpreter never touches
    /// them). Created lazily on first IR use, sized to the site slots.
    site_tables: SiteTables,
    /// Strategy runtime state (orders, legs, stats, per-bar series buffers).
    pub(crate) strategy: strategy::StrategyState,
    /// Per-run PRNG for `math.random` (slice 19a). Seeded from
    /// [`EvalOptions::random_seed`] at run creation; one stream per run,
    /// shared by the interpreter and the IR.
    rng: rng::SplitMix64,
    /// Host-provided data source for `request.*` builtins. Defaults to
    /// [`request::NoopRequestProvider`]; set from [`EvalOptions::request_provider`]
    /// at run creation.
    pub(crate) request_provider: std::sync::Arc<dyn request::RequestProvider>,
    /// Chart bars of this run (`None` in headless single-shot mode).
    pub(crate) chart_bars: Option<std::rc::Rc<Vec<Bar>>>,
    /// Symbol name used for same-symbol detection in `request.*`.
    pub(crate) chart_symbol: Option<String>,
    /// Per-run caches for request resolution (provider bars, alignments).
    pub(crate) request_cache: request::RequestCache,
    /// Host-provided order-flow source for `request.footprint`. Defaults to
    /// [`host::DerivedFootprintProvider`] (OHLCV-derived rows).
    pub(crate) footprint_provider: std::sync::Arc<dyn host::FootprintProvider>,
    /// Per-run memo of provider-backed footprint series.
    pub(crate) footprint_cache: host::FootprintCache,
}

impl Default for BarSession {
    fn default() -> Self {
        Self {
            persist: std::collections::HashMap::new(),
            decl_cache: None,
            ta: std::collections::HashMap::new(),
            ta_memo: std::collections::HashMap::new(),
            legacy: std::collections::HashMap::new(),
            series_sites: std::collections::HashMap::new(),
            tracked: std::collections::HashMap::new(),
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
            site_tables: SiteTables::default(),
            strategy: strategy::StrategyState::default(),
            rng: rng::SplitMix64::default(),
            request_provider: std::sync::Arc::new(request::NoopRequestProvider),
            chart_bars: None,
            chart_symbol: None,
            request_cache: request::RequestCache::new(),
            footprint_provider: std::sync::Arc::new(host::DerivedFootprintProvider),
            footprint_cache: host::FootprintCache::new(),
        }
    }
}

impl BarSession {
    /// A session whose PRNG draws from `seed` (used by the run entry points,
    /// which pass [`EvalOptions::random_seed`]).
    pub(crate) fn with_seed(seed: u64) -> Self {
        Self {
            rng: rng::SplitMix64::new(seed),
            ..Self::default()
        }
    }

    /// Reseed the run PRNG (`request.seed`). Takes effect for all draws
    /// after the call; earlier draws keep their values.
    pub(crate) fn reseed_rng(&mut self, seed: u64) {
        self.rng = rng::SplitMix64::new(seed);
    }

    /// Draw the next `[0, 1)` uniform sample for `math.random`.
    pub(crate) fn next_random_open01(&mut self) -> f64 {
        self.rng.next_open01()
    }

    /// Pad every derived-series site buffer with NaN up to `bar` (inclusive).
    pub(crate) fn pad_series_sites(&mut self, bar: usize) {
        for site in self.series_sites.values_mut() {
            let mut b = site.buf.borrow_mut();
            if b.len() < bar + 1 {
                b.resize(bar + 1, Slot::Na);
            }
        }
        for site in self.tracked.values_mut() {
            let mut b = site.buf.borrow_mut();
            if b.len() < bar + 1 {
                b.resize(bar + 1, Slot::Na);
            }
        }
    }

    pub(crate) fn persist_get(&self, key: VarKey) -> Option<Value> {
        self.persist.get(&key).cloned()
    }

    pub(crate) fn persist_set(&mut self, key: VarKey, v: Value) {
        self.persist.insert(key, v);
    }
}

/// Borrow-only check for the script-declaration fast path: is `args` (plus
/// the `Named` bindings in `site`, in written order) identical to the cached
/// declaration? No allocation either way; a mismatch just means "run the
/// normal declaration path". Series-typed arguments compare by current
/// value, so a declaration reading a moving series never hits this cache —
/// it takes the full path, as it must.
pub(crate) fn decl_cache_matches(
    sess: &BarSession,
    tag: &str,
    args: &[Value],
    site: &[crate::ir::ArgBinding],
    strings: &[String],
) -> bool {
    let Some(cache) = &sess.decl_cache else {
        return false;
    };
    if cache.tag != tag || cache.args.len() != args.len() || cache.args[..] != args[..] {
        return false;
    }
    let mut cached = cache.named.iter();
    for (i, binding) in site.iter().enumerate() {
        if let crate::ir::ArgBinding::Named(idx) = binding {
            match cached.next() {
                Some((k, v)) if k == &strings[*idx as usize] && *v == args[i] => {}
                _ => return false,
            }
        }
    }
    cached.next().is_none()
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
    /// name → persist key for `var`/`varip` bindings created in this frame,
    /// so every later write can write through to the session.
    persist_keys: HashMap<String, VarKey>,
    /// name → tracked-buffer key for int/float/bool-scalar bindings that
    /// carry bar history. Frame-local; rebuilt when the assignment
    /// re-executes on a later bar.
    tracked: HashMap<String, VarKey>,
    /// Span start of the call expression that created this frame
    /// (`None` for the global frame and blocks at the top level). Keys
    /// `var`/`varip` persistence per call site, mirroring PYNE's
    /// per-call-site state cloning.
    call_site: Option<u64>,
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
        global.insert("array".to_string(), Value::Namespace("array"));
        global.insert("map".to_string(), Value::Namespace("map"));
        global.insert("matrix".to_string(), Value::Namespace("matrix"));
        global.insert("barstate".to_string(), Value::Namespace("barstate"));
        global.insert("timeframe".to_string(), Value::Namespace("timeframe"));
        global.insert("ta".to_string(), Value::Namespace("ta"));
        global.insert("ticker".to_string(), Value::Namespace("ticker"));
        global.insert("request".to_string(), Value::Namespace("request"));
        global.insert("runtime".to_string(), Value::Namespace("runtime"));
        global.insert("alert".to_string(), Value::Namespace("alert"));
        global.insert("log".to_string(), Value::Namespace("log"));
        global.insert("footprint".to_string(), Value::Namespace("footprint"));
        global.insert("volume_row".to_string(), Value::Namespace("volume_row"));
        global.insert("color".to_string(), Value::Namespace("color"));
        global.insert("format".to_string(), Value::Namespace("format"));
        global.insert("currency".to_string(), Value::Namespace("currency"));
        global.insert("strategy".to_string(), Value::Namespace("strategy"));
        global.insert("syminfo".to_string(), Value::Namespace("syminfo"));
        global.insert("plot".to_string(), Value::Namespace("plot"));
        global.insert("hline".to_string(), Value::Namespace("hline"));
        global.insert("shape".to_string(), Value::Namespace("shape"));
        global.insert("location".to_string(), Value::Namespace("location"));
        global.insert("size".to_string(), Value::Namespace("size"));
        global.insert("text".to_string(), Value::Namespace("text"));
        global.insert("display".to_string(), Value::Namespace("display"));
        global.insert("xloc".to_string(), Value::Namespace("xloc"));
        global.insert("extend".to_string(), Value::Namespace("extend"));
        global.insert("line".to_string(), Value::Namespace("line"));
        global.insert("label".to_string(), Value::Namespace("label"));
        global.insert("table".to_string(), Value::Namespace("table"));
        global.insert("box".to_string(), Value::Namespace("box"));
        global.insert("polyline".to_string(), Value::Namespace("polyline"));
        global.insert("linefill".to_string(), Value::Namespace("linefill"));
        global.insert("chart".to_string(), Value::Namespace("chart"));
        global.insert("aggressor".to_string(), Value::Namespace("aggressor"));
        global.insert("position".to_string(), Value::Namespace("position"));
        global.insert("yloc".to_string(), Value::Namespace("yloc"));
        global.insert("time".to_string(), Value::Int(0));
        global.insert("bar_index".to_string(), Value::Int(0));
        global.insert("aggressor_side".to_string(), Value::Na);
        global.insert("bid".to_string(), Value::Na);
        global.insert("ask".to_string(), Value::Na);
        for name in time_intrinsics::NAMES {
            global.insert((*name).to_string(), Value::Int(0));
        }
        Env {
            frames: vec![Frame {
                vars: global,
                parent: None,
                persist_keys: HashMap::new(),
                tracked: HashMap::new(),
                call_site: None,
                kind: FrameKind::Global,
            }],
            current: 0,
            call_depth: 0,
            once_fired: std::collections::HashSet::new(),
            methods: Vec::new(),
            bar_meta: Some(BarMeta::default()),
            session: None,
            session_generation: 0,
            import_state: None,
            import_aliases: std::collections::HashMap::new(),
            random_seed: DEFAULT_RANDOM_SEED,
            input_overrides: std::rc::Rc::new(std::collections::HashMap::new()),
        }
    }

    /// Set the seed used for this environment's lazily-created `BarSession`
    /// (no effect once a session exists — the run entry points create the
    /// session up front with the configured seed).
    pub(crate) fn set_random_seed(&mut self, seed: u64) {
        self.random_seed = seed;
    }

    /// The seed configured for this environment (the run's `random_seed`).
    pub(crate) fn random_seed(&self) -> u64 {
        self.random_seed
    }

    /// Install per-run input overrides (shared, O(1)).
    pub(crate) fn set_input_overrides(
        &mut self,
        overrides: std::rc::Rc<std::collections::HashMap<String, crate::sweep::InputScalar>>,
    ) {
        self.input_overrides = overrides;
    }

    /// Shared handle for cloning into derived environments (per-bar envs,
    /// library envs).
    pub(crate) fn input_overrides_rc(
        &self,
    ) -> std::rc::Rc<std::collections::HashMap<String, crate::sweep::InputScalar>> {
        std::rc::Rc::clone(&self.input_overrides)
    }

    /// Overrides when non-empty; `None` on the hot path otherwise.
    pub(crate) fn input_overrides_opt(
        &self,
    ) -> Option<&std::collections::HashMap<String, crate::sweep::InputScalar>> {
        if self.input_overrides.is_empty() {
            None
        } else {
            Some(&self.input_overrides)
        }
    }

    /// Draw the next `[0, 1)` uniform sample for `math.random` (slice 19a).
    /// The stream lives in the run's [`BarSession`]; a missing session is
    /// created on demand with this environment's seed.
    pub(crate) fn next_random_open01(&mut self) -> f64 {
        let seed = self.random_seed;
        let sess = match &self.session {
            Some(s) => std::rc::Rc::clone(s),
            None => self.install_session(std::rc::Rc::new(std::cell::RefCell::new(
                BarSession::with_seed(seed),
            ))),
        };
        let v = sess.borrow_mut().next_random_open01();
        v
    }

    /// Install a session and bump the generation counter. Every path that
    /// installs a session goes through this.
    fn install_session(
        &mut self,
        session: std::rc::Rc<std::cell::RefCell<BarSession>>,
    ) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
        self.session = Some(session);
        self.session_generation = self.session_generation.wrapping_add(1);
        self.session.clone().expect("just installed")
    }

    pub(crate) fn set_session(&mut self, session: std::rc::Rc<std::cell::RefCell<BarSession>>) {
        self.install_session(session);
    }

    /// Session-or-create-default, generation-bumping like `install_session`.
    pub(crate) fn ensure_session_default(&mut self) -> std::rc::Rc<std::cell::RefCell<BarSession>> {
        match &self.session {
            Some(s) => std::rc::Rc::clone(s),
            None => self.install_session(std::rc::Rc::new(std::cell::RefCell::new(
                BarSession::default(),
            ))),
        }
    }

    #[cfg(feature = "jit")]
    pub(crate) fn session_generation(&self) -> u64 {
        self.session_generation
    }

    pub(crate) fn session_rc(&self) -> Option<std::rc::Rc<std::cell::RefCell<BarSession>>> {
        self.session.clone()
    }

    /// Raw pointer to the session for the compiled backend's run loop. The
    /// `Rc` is owned by the `Env`, which outlives the JIT run, so the
    /// pointer stays valid; the compiled path only ever reborrows it while
    /// that run is on the stack.
    #[cfg(feature = "jit")]
    pub(crate) fn session_ptr(&self) -> Option<*const std::cell::RefCell<BarSession>> {
        self.session.as_ref().map(std::rc::Rc::as_ptr)
    }

    pub(crate) fn set_bar_meta(&mut self, meta: BarMeta) {
        self.bar_meta = Some(meta);
    }

    /// The bar metadata, if any (unlike `bar_meta_cloned` this does not
    /// fall back to a default).
    pub(crate) fn bar_meta_opt(&self) -> Option<BarMeta> {
        self.bar_meta.clone()
    }

    pub(crate) fn set_import_state(
        &mut self,
        state: std::rc::Rc<std::cell::RefCell<crate::library::ImportState>>,
    ) {
        self.import_state = Some(state);
    }

    pub(crate) fn import_state_rc(
        &self,
    ) -> Option<std::rc::Rc<std::cell::RefCell<crate::library::ImportState>>> {
        self.import_state.clone()
    }

    /// The run's import state, creating a fresh empty-search-path state when
    /// missing (plain `Env::new()` users). Entry points install a shared
    /// state so the resolution cache survives across bars and libraries.
    pub(crate) fn import_state_or_init(
        &mut self,
    ) -> std::rc::Rc<std::cell::RefCell<crate::library::ImportState>> {
        self.import_state
            .get_or_insert_with(|| {
                std::rc::Rc::new(std::cell::RefCell::new(
                    crate::library::ImportState::default(),
                ))
            })
            .clone()
    }

    /// Clone of the global frame's bindings (used to snapshot a library's
    /// globals so calls can rebuild an isolated frame).
    pub(crate) fn frame0_snapshot(&self) -> std::collections::HashMap<String, Value> {
        self.frames[0].vars.clone()
    }

    /// Replace the global frame's bindings wholesale (no persist hooks).
    pub(crate) fn frame0_replace(&mut self, vars: std::collections::HashMap<String, Value>) {
        self.frames[0].vars = vars;
        self.frames[0].persist_keys.clear();
    }

    /// Duplicate-alias rule: an alias may be (re)bound to the same library
    /// (re-execution of the same import statement), never to a different one
    /// within the same environment.
    pub(crate) fn import_alias_check(
        &mut self,
        alias: &str,
        module_id: &str,
        span: Span,
    ) -> Result<(), EvalError> {
        match self.import_aliases.get(alias) {
            Some(prev) if prev != module_id => Err(EvalError::at(
                span,
                format!("duplicate import alias `{alias}` (already bound to library `{prev}`)"),
            )),
            Some(_) => Ok(()),
            None => {
                self.import_aliases
                    .insert(alias.to_string(), module_id.to_string());
                Ok(())
            }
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
        let call_site = self.frames[self.current].call_site;
        self.frames.push(Frame {
            vars: HashMap::new(),
            parent: Some(self.current),
            persist_keys: HashMap::new(),
            tracked: HashMap::new(),
            call_site,
            kind: FrameKind::Block,
        });
        self.current = self.frames.len() - 1;
    }

    /// Push a function frame as a child of the global frame (functions do not
    /// close over caller locals). Caller must have checked `call_depth`.
    /// `call_site` is the span start of the call expression, used to key
    /// `var`/`varip` state per call site (PYNE clones UDF var state per
    /// call site).
    fn push_function_frame(&mut self, call_site: Option<u64>) {
        self.call_depth += 1;
        self.frames.push(Frame {
            vars: HashMap::new(),
            parent: Some(0),
            persist_keys: HashMap::new(),
            tracked: HashMap::new(),
            call_site,
            kind: FrameKind::Function,
        });
        self.current = self.frames.len() - 1;
    }

    /// The call site of the frame `name` resolves in — used to compose
    /// per-call-site `var` keys. `None` at the top level.
    pub(crate) fn var_key(&self, decl: u64) -> VarKey {
        VarKey {
            decl,
            site: self.frames[self.current].call_site,
        }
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
        let frame = &mut self.frames[self.current];
        frame.vars.insert(name.to_string(), value.clone());
        if let Some(&key) = frame.persist_keys.get(name) {
            if let Some(sess) = &self.session {
                sess.borrow_mut()
                    .persist
                    .insert(key, scalar_snapshot(&value));
            }
        }
    }

    /// Bind `name` as a persisted `var`/`varip` binding for `key`.
    pub(crate) fn define_persisted(&mut self, name: &str, value: Value, key: VarKey) {
        let frame = &mut self.frames[self.current];
        frame.vars.insert(name.to_string(), value.clone());
        frame.persist_keys.insert(name.to_string(), key);
        if let Some(sess) = &self.session {
            sess.borrow_mut()
                .persist
                .insert(key, scalar_snapshot(&value));
        }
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

    /// Register a `method` definition. Methods are script-global (like Pine);
    /// they are only registered at the top level (see `at_global_scope`).
    pub fn register_method(&mut self, m: std::rc::Rc<FunctionDef>) {
        self.methods.push(m);
    }

    /// Index of the bar being evaluated (0 for single-shot `eval_script`).
    pub(crate) fn bar_index(&self) -> usize {
        self.bar_meta.as_ref().map(|m| m.index).unwrap_or(0)
    }

    /// Total bars in the run (`1` for single-shot `eval_script`). Used to
    /// pre-size series buffers so they never re-allocate during the run.
    pub(crate) fn bar_total(&self) -> usize {
        self.bar_meta.as_ref().map(|m| m.total).unwrap_or(1).max(1)
    }

    /// Advance the bar position without allocating a new `BarMeta` (the
    /// timeframe string is kept). Used by the bar loops, which mutate the
    /// index/prev_time in place once per bar.
    pub(crate) fn set_bar_position(&mut self, index: usize, prev_time: Option<i64>) {
        if let Some(meta) = self.bar_meta.as_mut() {
            meta.index = index;
            meta.prev_time = prev_time;
        }
    }

    /// Cloned bar metadata (index/total/timeframe/prev_time).
    pub(crate) fn bar_meta_cloned(&self) -> BarMeta {
        self.bar_meta.clone().unwrap_or_default()
    }

    /// The chart timeframe (`timeframe.period`) for this run (`"D"` default).
    pub(crate) fn chart_timeframe(&self) -> String {
        self.bar_meta
            .as_ref()
            .map(|m| m.timeframe.clone())
            .unwrap_or_else(|| "D".to_string())
    }

    /// Fetch (or create) the ta.* state for one call site.
    pub(crate) fn ta_state(
        &mut self,
        key: SiteKey,
        init: impl FnOnce() -> crate::eval::ta::TaState,
    ) -> std::cell::RefMut<'_, crate::eval::ta::TaState> {
        if self.session.is_none() {
            self.install_session(std::rc::Rc::new(std::cell::RefCell::new(
                BarSession::default(),
            )));
        }
        let sess = self.session.as_ref().expect("session installed");
        std::cell::RefMut::map(sess.borrow_mut(), |s| match key {
            SiteKey::Slot(slot) => {
                let tables = &mut s.site_tables;
                SiteTables::ensure(&mut tables.ta, slot);
                tables.ta[slot as usize].get_or_insert_with(init)
            }
            SiteKey::Span(start, _) => s.ta.entry(start as u64).or_insert_with(init),
        })
    }

    /// Fetch (or create) the legacy-indicator state for one call site.
    ///
    /// Mirrors [`Self::ta_state`], but the bare legacy indicators need
    /// composite state (two SMAs / two EMAs / paired high-low windows) that a
    /// single [`crate::eval::ta::TaState`] cannot represent, so they get their
    /// own span-start-keyed map.
    pub(crate) fn legacy_state(
        &mut self,
        key: SiteKey,
        init: impl FnOnce() -> crate::eval::legacy::LegacyState,
    ) -> std::cell::RefMut<'_, crate::eval::legacy::LegacyState> {
        if self.session.is_none() {
            self.install_session(std::rc::Rc::new(std::cell::RefCell::new(
                BarSession::default(),
            )));
        }
        let sess = self.session.as_ref().expect("session installed");
        std::cell::RefMut::map(sess.borrow_mut(), |s| match key {
            SiteKey::Span(start, _) => s.legacy.entry(start as u64).or_insert_with(init),
            // The IR (src/ir/vm.rs) dispatches `legacy.*` and wraps the
            // result with `maybe_wrap_series(... SiteKey::Slot(module.site_series[ins.span as usize]) ...)`;
            // `legacy::call` still keys its own state and memo by
            // `SiteKey::Span`. Slot keys reaching this map therefore reflect
            // the VM wrapper's site index, not a legacy call-site key.
            // Kept total via reserved high-range parking. No behavior change.
            SiteKey::Slot(slot) => s
                .legacy
                .entry(u64::MAX - u64::from(slot))
                .or_insert_with(init),
        })
    }

    pub(crate) fn ta_memo_get(&self, key: SiteKey) -> Option<(u64, Value)> {
        let s = self.session.as_ref()?.borrow();
        match key {
            SiteKey::Slot(slot) => s
                .site_tables
                .ta_memo
                .get(slot as usize)
                .and_then(|m| m.clone()),
            SiteKey::Span(start, _) => s.ta_memo.get(&(start as u64)).cloned(),
        }
    }

    pub(crate) fn ta_memo_set(&mut self, key: SiteKey, bar: u64, value: Value) {
        let sess = self.ensure_session_default();
        let mut s = sess.borrow_mut();
        match key {
            SiteKey::Slot(slot) => {
                let tables = &mut s.site_tables;
                SiteTables::ensure(&mut tables.ta_memo, slot);
                tables.ta_memo[slot as usize] = Some((bar, value));
            }
            SiteKey::Span(start, _) => {
                s.ta_memo.insert(start as u64, (bar, value));
            }
        }
    }

    /// One-borrow fused `ta.*` step for the IR hot path.
    ///
    /// The separate helpers (`ta_memo_get` → `ta_state` → `ta_memo_set` →
    /// `maybe_wrap_series`) take four `BarSession` borrows per series call
    /// (one shared, three mutable) and clone the session `Rc` once. This
    /// performs the same sequence under a single borrow. Invariants are
    /// unchanged: the memo holds the unwrapped scalar, a memo hit still
    /// writes the series slot (last write wins within a bar), the series view
    /// is created once per site, and bool results are stored as 0.0/1.0.
    pub(crate) fn ta_fused_step(
        &mut self,
        ta_key: SiteKey,
        series_key: SiteKey,
        bar: u64,
        is_series: bool,
        init: impl FnOnce() -> crate::eval::ta::TaState,
        step: impl FnOnce(&mut crate::eval::ta::TaState) -> Value,
    ) -> Value {
        let total = self.bar_total();
        let sess = self.ensure_session_default();
        let mut session = sess.borrow_mut();
        let s = &mut *session;

        // Memo probe: a hit must not advance the state, but must still write
        // the series slot for this bar.
        let cached = match ta_key {
            SiteKey::Slot(slot) => {
                SiteTables::ensure(&mut s.site_tables.ta_memo, slot);
                match &s.site_tables.ta_memo[slot as usize] {
                    Some((memo_bar, v)) if *memo_bar == bar => Some(v.clone()),
                    _ => None,
                }
            }
            SiteKey::Span(start, _) => match s.ta_memo.get(&(start as u64)) {
                Some((memo_bar, v)) if *memo_bar == bar => Some(v.clone()),
                _ => None,
            },
        };
        if let Some(v) = cached {
            return write_series_value(s, series_key, bar, total, is_series, v);
        }

        // Advance the site's state exactly once for this bar.
        let out = match ta_key {
            SiteKey::Slot(slot) => {
                SiteTables::ensure(&mut s.site_tables.ta, slot);
                let st = s.site_tables.ta[slot as usize].get_or_insert_with(init);
                step(st)
            }
            SiteKey::Span(start, _) => {
                let st = s.ta.entry(start as u64).or_insert_with(init);
                step(st)
            }
        };

        // The memo stores the unwrapped scalar, never the series view.
        match ta_key {
            SiteKey::Slot(slot) => {
                SiteTables::ensure(&mut s.site_tables.ta_memo, slot);
                s.site_tables.ta_memo[slot as usize] = Some((bar, out.clone()));
            }
            SiteKey::Span(start, _) => {
                s.ta_memo.insert(start as u64, (bar, out.clone()));
            }
        }

        write_series_value(s, series_key, bar, total, is_series, out)
    }

    pub fn at_global_scope(&self) -> bool {
        self.frames[self.current].kind == FrameKind::Global
    }

    /// Overwrite the nearest existing binding; error if none exists.
    pub fn assign(&mut self, name: &str, value: Value) -> Result<(), EvalError> {
        let mut idx = Some(self.current);
        while let Some(i) = idx {
            let frame = &mut self.frames[i];
            if frame.vars.contains_key(name) {
                frame.vars.insert(name.to_string(), value.clone());
                if let Some(&key) = frame.persist_keys.get(name) {
                    if let Some(sess) = &self.session {
                        sess.borrow_mut()
                            .persist
                            .insert(key, scalar_snapshot(&value));
                    }
                }
                return Ok(());
            }
            idx = frame.parent;
        }
        Err(EvalError {
            message: format!("cannot assign to `{name}`: not defined"),
            span: None,
        })
    }

    /// The persist key for `name` in the nearest visible frame, if `name`
    /// is a `var`/`varip` binding.
    /// Persist key for `name` in the **current frame only** — the plain
    /// `=` case binds in the current scope, so an outer `var` must not
    /// capture the write.
    pub(crate) fn persist_key_lookup_current(&self, name: &str) -> Option<VarKey> {
        self.frames[self.current].persist_keys.get(name).copied()
    }

    pub(crate) fn persist_key_lookup(&self, name: &str) -> Option<VarKey> {
        for i in (0..=self.current).rev() {
            if let Some(&k) = self.frames[i].persist_keys.get(name) {
                return Some(k);
            }
        }
        None
    }

    /// Nearest tracked-buffer key for `name` (innermost frame wins).
    pub(crate) fn tracked_lookup(&self, name: &str) -> Option<VarKey> {
        for i in (0..=self.current).rev() {
            if let Some(&k) = self.frames[i].tracked.get(name) {
                return Some(k);
            }
        }
        None
    }

    /// Tracked-buffer key for `name` in the **current frame only**. Plain
    /// `=` must not write through to an outer tracked binding: `=` binds
    /// in the current scope, so the lookup stops at the innermost frame.
    pub(crate) fn tracked_lookup_current(&self, name: &str) -> Option<VarKey> {
        self.frames[self.current].tracked.get(name).copied()
    }

    /// Register `name` → tracked-buffer `key` in the innermost frame.
    pub(crate) fn tracked_register(&mut self, name: &str, key: VarKey) {
        self.frames[self.current]
            .tracked
            .insert(name.to_string(), key);
    }
}

fn soft_str(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Str(s) | Value::Color(s) => s.to_string(),
        Value::Na => "na".to_string(), // unreachable: na is handled before concat
        Value::Function(func) => format!("<function {}>", func.name),
        Value::Namespace(ns) => format!("<namespace {ns}>"),
        Value::Series(sr) => crate::ast::py_repr_float(sr.current()),
        Value::Builtin(tag) => format!("<builtin {tag}>"),
        Value::BoundBuiltin(def) => format!("<builtin {}>", def.name),
        Value::Type(t) => format!("<type {}>", t.name),
        Value::Object(o) => o.borrow().to_display(),
        Value::BoundMethod(o, m) => format!("<method {}.{}>", type_name(o), m.name),
        Value::Library(m) => format!("<library {m}>"),
        Value::LibraryFn(f) => format!("<function {}>", f.name),
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(soft_str).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Matrix(m) => {
            let m = m.borrow();
            format!("matrix({}x{})", m.rows(), m.cols())
        }
        Value::Map(m) => format!("map({})", m.borrow().size()),
        Value::Box(h) => format!("<box {h}>"),
        Value::Polyline(h) => format!("<polyline {h}>"),
        Value::Linefill(h) => format!("<linefill {h}>"),
        Value::ChartPoint(p) => format!(
            "chart.point(time={}, index={}, price={})",
            p.time, p.index, p.price
        ),
        Value::Footprint(fp) => format!(
            "footprint(symbol={:?}, rows={}, poc={}, vah={}, val={})",
            fp.symbol,
            fp.rows.len(),
            fp.poc,
            fp.vah,
            fp.val
        ),
        Value::VolumeRow(row) => format!(
            "volume_row(price={}, buy={}, sell={})",
            row.price, row.buy_volume, row.sell_volume
        ),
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

pub(crate) fn binop(op: BinOp, lhs: &Value, rhs: &Value) -> Result<Value, EvalError> {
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
                    Ok(Value::Str(std::rc::Rc::from(format!(
                        "{}{}",
                        soft_str(lhs),
                        soft_str(rhs)
                    ))))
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
                        Value::Int(i) => Ok(Value::Str(std::rc::Rc::from(
                            s.repeat((*i).max(0) as usize),
                        ))),
                        Value::Bool(b) => Ok(Value::Str(std::rc::Rc::from(s.repeat(*b as usize)))),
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

/// Shared unary-op kernel (interpreter and IR VM both use this).
/// Returns the unwrapped result; series wrapping is the caller's job.
pub(crate) fn unary_op(op: &UnaryOp, v: Value, span: Span) -> Result<Value, EvalError> {
    match op {
        UnaryOp::Not => Ok(match v {
            Value::Na => Value::Na, // `not na` is na (PYNE)
            Value::Series(ref sr) if sr.current().is_nan() => Value::Na, // series na
            other => Value::Bool(!other.truthy()),
        }),
        UnaryOp::USub => match v {
            Value::Na => Ok(Value::Na),
            Value::Int(i) => i
                .checked_neg()
                .map(Value::Int)
                .ok_or_else(|| EvalError::at(span, "integer overflow in unary `-`")),
            Value::Float(f) => Ok(Value::Float(-f)),
            Value::Series(sr) => match sr.current_slot() {
                Slot::Na => Ok(Value::Na),
                Slot::Int(i) => i
                    .checked_neg()
                    .map(Value::Int)
                    .ok_or_else(|| EvalError::at(span, "integer overflow in unary `-`")),
                Slot::Bool(b) => Ok(Value::Int(-(b as i64))),
                Slot::Float(f) => Ok(Value::Float(-f)),
            },
            Value::Bool(b) => Ok(Value::Int(-(b as i64))),
            other => Err(EvalError::at(
                span,
                format!("unary `-` requires a number, got {}", type_name(&other)),
            )),
        },
        UnaryOp::UAdd => match v {
            Value::Na => Ok(Value::Na),
            Value::Int(i) => Ok(Value::Int(i)),
            Value::Float(f) => Ok(Value::Float(f)),
            Value::Series(sr) => match sr.current_slot() {
                Slot::Na => Ok(Value::Na),
                Slot::Int(i) => Ok(Value::Int(i)),
                Slot::Bool(b) => Ok(Value::Int(b as i64)),
                Slot::Float(f) => Ok(Value::Float(f)),
            },
            Value::Bool(b) => Ok(Value::Int(b as i64)),
            other => Err(EvalError::at(
                span,
                format!("unary `+` requires a number, got {}", type_name(&other)),
            )),
        },
        UnaryOp::Invert => match v {
            Value::Na => Ok(Value::Na),
            Value::Int(i) => Ok(Value::Int(!i)),
            Value::Bool(b) => Ok(Value::Int(!(b as i64))),
            other => Err(EvalError::at(
                span,
                format!("unary `~` requires an integer, got {}", type_name(&other)),
            )),
        },
    }
}

fn cmp_ord(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    if a.is_na() || b.is_na() {
        return None;
    }
    // numerics (a series compares by its current value, type preserved)
    let unbox = |v: &Value| -> Value {
        match v {
            Value::Series(s) => s.current_value(),
            other => other.clone(),
        }
    };
    if let (Some(x), Some(y)) = (as_num(&unbox(a)), as_num(&unbox(b))) {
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
        (Value::Array(x), Value::Array(y)) => {
            for (lhs, rhs) in x.borrow().iter().zip(y.borrow().iter()) {
                match cmp_ord(lhs, rhs)? {
                    std::cmp::Ordering::Equal => continue,
                    ord => return Some(ord),
                }
            }
            Some(x.borrow().len().cmp(&y.borrow().len()))
        }
        _ => None, // mixed types are incomparable (PYNE: False)
    }
}

pub(crate) fn compare_eq(a: &Value, b: &Value) -> bool {
    if a.is_na() || b.is_na() {
        return false; // PYNE: any comparison with na is falsy, including !=
    }
    a == b
}

pub(crate) fn compare(op: &CmpOp, a: &Value, b: &Value) -> bool {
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

/// Pure probe: is `attr` a known member of built-in namespace `ns`?
///
/// PYNE's qualified-path rule resolves `ns.member` against the built-in
/// namespace registry *before* looking at any local binding of `ns`; this
/// predicate is the membership question behind that rule. It never errors,
/// never touches the environment, and allocates nothing: each arm consults
/// the same tables the resolver uses (`builtins::member_known`, the
/// `timeframe`/`strategy` member tables). The `namespace_known_tests`
/// module asserts this predicate agrees with resolution for every member
/// the resolvers accept.
pub(crate) fn namespace_member_known(ns: &str, attr: &str) -> bool {
    match ns {
        "barstate" => matches!(
            attr,
            "isfirst"
                | "islast"
                | "isnew"
                | "ishistory"
                | "isconfirmed"
                | "isrealtime"
                | "islastconfirmedhistory"
        ),
        "timeframe" => timeframe::member_known(attr),
        "strategy" => strategy::member_known(attr),
        _ => builtins::member_known(ns, attr),
    }
}

/// Resolve `ns.member` against a built-in namespace, routing
/// `strategy.<inner>.<member>` (e.g. `strategy.risk.max_drawdown`) through the
/// strategy module before falling back to the builtin tables.
///
/// The VM's `GetAttr` calls this for every `Value::Namespace` receiver, so the
/// nested strategy namespaces resolve identically in both engines.
pub(crate) fn namespace_member(ns: &str, attr: &str, span: Span) -> Result<Value, EvalError> {
    if let Some(inner) = ns.strip_prefix("strategy.") {
        if let Some(res) = strategy::nested_member(inner, attr, span) {
            return res;
        }
    }
    builtins_namespace_member(ns, attr, span)
}

/// Resolve `barstate.<attr>` against the chart's bar metadata. Shared by the
/// interpreter ([`resolve_namespace_member`]) and the IR VM (`Op::GetAttr`),
/// so the two engines cannot drift on the flag definitions.
///
/// PYNE host (host.py, historical replay): isnew/ishistory/isconfirmed are
/// true, isrealtime is false, and islastconfirmedhistory == islast.
/// With no bars (`total == 0`) every bar reports `islast` — the empty chart
/// is its own last bar.
pub(crate) fn barstate_member(meta: &BarMeta, attr: &str, span: Span) -> Result<Value, EvalError> {
    let is_last = meta.index + 1 >= meta.total;
    match attr {
        "isfirst" => Ok(Value::Bool(meta.index == 0)),
        "islast" => Ok(Value::Bool(is_last)),
        "isnew" => Ok(Value::Bool(true)),
        "ishistory" => Ok(Value::Bool(true)),
        "isconfirmed" => Ok(Value::Bool(true)),
        "isrealtime" => Ok(Value::Bool(false)),
        "islastconfirmedhistory" => Ok(Value::Bool(is_last)),
        _ => Err(EvalError::at(
            span,
            format!(
                "unknown member `barstate.{attr}` (supported: `isfirst`, `islast`, `isnew`, `ishistory`, `isconfirmed`, `isrealtime`, `islastconfirmedhistory`)"
            ),
        )),
    }
}

/// Resolve `ns.member` against the built-in namespace `ns`.
/// Shared by the interpreter's normal attribute path (receiver is the
/// `Value::Namespace`) and the qualified-path shortcut for shadowed bases.
fn resolve_namespace_member(
    ns: &str,
    attr: &str,
    env: &Env,
    span: Span,
) -> Result<Value, EvalError> {
    match ns {
        "barstate" => {
            let meta = env.bar_meta_cloned();
            barstate_member(&meta, attr, span)
        }
        "timeframe" => {
            // PYNE host parity: flat `timeframe.*` context keys derived
            // from the chart timeframe (`_period_flags`).
            let meta = env.bar_meta_cloned();
            timeframe::member(&meta, attr, span)
        }
        "strategy" => {
            // Strategy state reads (per-bar series) and the
            // strategy.entry/close/close_all builtin handles.
            strategy::member(env, attr, span)
        }
        other => {
            // Nested strategy namespaces (`strategy.risk.*`); the VM reaches
            // this same wrapper, so the two engines agree.
            if let Some(inner) = other.strip_prefix("strategy.") {
                if let Some(res) = strategy::nested_member(inner, attr, span) {
                    return res;
                }
            }
            builtins_namespace_member(ns, attr, span)
        }
    }
}

/// PYNE qualified-path rule (slice 15a): when the attribute's base is a bare
/// name that is a built-in namespace and `ns.member` is a known member, the
/// namespace member wins over any same-named local/parameter binding —
/// PYNE resolves the qualified path against its builtin registry/context
/// before ever evaluating the base expression.
///
/// Returns `None` when the member is not a known member of the namespace;
/// the caller then falls back to evaluating the base (the user binding
/// governs: user field access, or a member-access error).
fn qualified_namespace_member(
    value: &Expr,
    attr: &str,
    env: &Env,
    span: Span,
) -> Option<Result<Value, EvalError>> {
    let Expr::Name(n) = value else {
        return None;
    };
    let ns = n.id.as_str();
    if !namespace_member_known(ns, attr) {
        return None;
    }
    Some(resolve_namespace_member(ns, attr, env, span))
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
        Expr::Param(p) => Err(EvalError::at(
            p.span,
            format!(
                "sweep parameter `{}` reached the interpreter; run with backend=compiled \
                 (the interpreter cannot evaluate sweep parameter references)",
                p.name
            ),
        )),
        Expr::UnaryOp(u) => {
            let v = ev!(env, &u.operand);
            let was_series = value_is_series(&v);
            let out = unary_op(&u.op, v, u.span)?;
            Ok(Flow::Value(Some(maybe_wrap_series(
                env,
                SiteKey::Span(u.span.start, u.span.end),
                was_series,
                out,
            ))))
        }
        Expr::BinOp(b) => {
            let l = ev!(env, &b.left);
            let r = ev!(env, &b.right);
            let was_series = value_is_series(&l) || value_is_series(&r);
            let out = binop(b.op, &l, &r).map_err(|mut e| {
                if e.span.is_none() {
                    e.span = Some(b.span);
                }
                e
            })?;
            Ok(Flow::Value(Some(maybe_wrap_series(
                env,
                SiteKey::Span(b.span.start, b.span.end),
                was_series,
                out,
            ))))
        }
        Expr::BoolOp(b) => {
            // Scalar semantics stay PYNE's: na is falsy and short-circuits.
            // A na-valued *series* is not decisive on its own (Kleene): `x and
            // false` is false, `true and x` is na, `na-or-true` is true — for
            // series operands the result is a series carrying 1.0 / 0.0 / na.
            let mut saw_series = false;
            let mut saw_na = false;
            let mut decisive: Option<bool> = None;
            for v in &b.values {
                if decisive.is_some() {
                    break; // short-circuit: skip the rest entirely
                }
                let val = ev!(env, v);
                let nan = value_is_nan(&val);
                let is_ser = value_is_series(&val);
                saw_series |= is_ser;
                match b.op {
                    BoolOp::And => {
                        if nan {
                            if !is_ser {
                                // scalar na is plain falsy (PYNE): absorbs
                                decisive = Some(false);
                            } else {
                                saw_na = true;
                            }
                        } else if !val.truthy() {
                            decisive = Some(false);
                        }
                    }
                    BoolOp::Or => {
                        if val.truthy() {
                            decisive = Some(true);
                        } else if nan {
                            saw_na = true; // na is never truthy; not decisive
                        }
                    }
                }
            }
            // Kleene fold: -1 false, 0 na, +1 true.
            let tri: i8 = match decisive {
                Some(true) => 1,
                Some(false) => -1,
                None => {
                    if saw_na {
                        0
                    } else if matches!(b.op, BoolOp::And) {
                        1
                    } else {
                        -1
                    }
                }
            };
            if saw_series {
                let f = match tri {
                    -1 => 0.0,
                    0 => f64::NAN,
                    _ => 1.0,
                };
                Ok(Flow::Value(Some(make_series(
                    env,
                    SiteKey::Span(b.span.start, b.span.end),
                    f,
                ))))
            } else {
                // Scalar: PYNE result (na collapses to false).
                Ok(Flow::Value(Some(Value::Bool(tri == 1))))
            }
        }
        Expr::Compare(c) => {
            let mut operands = Vec::with_capacity(c.comparators.len() + 1);
            operands.push(ev!(env, &c.left));
            for cmp in &c.comparators {
                operands.push(ev!(env, cmp));
            }
            let saw_series = operands.iter().any(value_is_series);
            let saw_nan = operands.iter().any(value_is_nan);
            let mut result = true;
            for (i, op) in c.ops.iter().enumerate() {
                if !compare(op, &operands[i], &operands[i + 1]) {
                    result = false;
                }
            }
            if saw_series {
                let v = if saw_nan {
                    f64::NAN
                } else if result {
                    1.0
                } else {
                    0.0
                };
                Ok(Flow::Value(Some(make_series(
                    env,
                    SiteKey::Span(c.span.start, c.span.end),
                    v,
                ))))
            } else {
                Ok(Flow::Value(Some(Value::Bool(result))))
            }
        }
        Expr::Conditional(c) => {
            let test = ev!(env, &c.test);
            // Pine: a conditional whose test is a series is itself a series
            // (`dir = cond ? 1 : -1` is an int series). Wrap the taken branch
            // so `x[1]` works and the value keeps its own type. A branch that
            // is already a series passes through untouched.
            let test_is_series = value_is_series(&test);
            let out = if test.truthy() {
                eval_expr_flow(&c.body, env)?
            } else {
                eval_expr_flow(&c.orelse, env)?
            };
            if !test_is_series {
                return Ok(out);
            }
            match out {
                Flow::Value(Some(v)) => Ok(Flow::Value(Some(if matches!(v, Value::Series(_)) {
                    v
                } else {
                    make_series_typed(env, SiteKey::Span(c.span.start, c.span.end), v)
                }))),
                other => Ok(other),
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
        Expr::ForIn(f) => eval_for_in(f, env),
        Expr::Call(call) => {
            // Callee: `f<T>(...)` unwraps to `f` (template args are parsed but
            // never monomorphized — the type system is a compiler-slice concern).
            let callee_expr = match call.func.as_ref() {
                Expr::Specialize(sp) => sp.value.as_ref(),
                other => other,
            };
            // Callee: a plain name resolves to a bare builtin (`na`/`nz`,
            // the casts, the plot family), a user function, or (via scope) a
            // builtin namespace; anything else evaluates as an expression.
            // PYNE `_SITE_B`: a user-defined function binding wins over a
            // global builtin of the same name; a non-function binding loses
            // to the builtin.
            let callee_value = match callee_expr {
                Expr::Name(n) => {
                    let binding = env.get(&n.id).cloned();
                    let builtin = plots::plot_tag(&n.id)
                        .or_else(|| builtins::global_builtin(&n.id))
                        .or_else(|| legacy::builtin_tag(&n.id));
                    let user_fn = matches!(&binding, Some(Value::Function(_)));
                    match (user_fn, builtin) {
                        (true, _) | (false, None) => match binding {
                            Some(v) => v,
                            None => {
                                return Err(EvalError::at(
                                    call.span,
                                    format!("unknown function `{}`", n.id),
                                ))
                            }
                        },
                        (false, Some(tag)) => Value::Builtin(tag),
                    }
                }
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
                    let value = eval_call(&f, call.span, &positional, &named, env, 0)?;
                    Ok(Flow::Value(Some(value)))
                }
                Value::BoundMethod(recv, def) => {
                    let mut pos = Vec::with_capacity(positional.len() + 1);
                    pos.push(*recv);
                    pos.extend(positional);
                    let value = eval_call(&def, call.span, &pos, &named, env, 1)?;
                    Ok(Flow::Value(Some(value)))
                }
                Value::LibraryFn(f) => {
                    let value =
                        crate::library::call_library_fn(&f, call.span, &positional, &named, env)?;
                    Ok(Flow::Value(Some(value)))
                }
                Value::Type(td) => {
                    let value = construct_udt(&td, call.span, &positional, &named, env)?;
                    Ok(Flow::Value(Some(value)))
                }
                Value::Builtin(tag) => {
                    if tag.starts_with("strategy.") {
                        let v = strategy::call(tag, &positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if plots::tag_is_plot(tag) {
                        let v = plots::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if request::is_request_tag(tag) {
                        let v = request::call_request(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if tag == "alertcondition" {
                        let v = alerts::call(positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if host::is_host_tag(tag) {
                        if !named.is_empty() {
                            return Err(EvalError::at(
                                call.span,
                                format!("builtin `{tag}` does not accept named arguments"),
                            ));
                        }
                        let v = host::call(tag, &positional, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if lines::is_line_tag(tag) {
                        let v = lines::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if labels::is_label_tag(tag) {
                        let v = labels::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if tables::is_table_tag(tag) {
                        let v = tables::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if boxes::is_box_tag(tag) {
                        let v = boxes::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if polylines::is_polyline_tag(tag) {
                        let v = polylines::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if linefills::is_linefill_tag(tag) {
                        let v = linefills::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    if chart_points::is_tag(tag) {
                        let v = chart_points::call(tag, positional, named, call.span, env)?;
                        return Ok(Flow::Value(Some(v)));
                    }
                    // Builtins accept positional args; input.* merges named
                    // args (UI parameters are inert headless) and the
                    // `array.*` family maps them onto parameter slots via its
                    // spec table. Everything else rejects named args inside
                    // `call_builtin_named`.
                    let is_input = tag.starts_with("input.");
                    let any_series = positional.iter().any(value_is_series);
                    let span_key = SiteKey::Span(call.span.start, call.span.end);
                    if let Some(rest) = tag.strip_prefix("timeframe.") {
                        let v = timeframe::call(rest, &positional, call.span, env)?;
                        return Ok(Flow::Value(Some(maybe_wrap_series(
                            env, span_key, any_series, v,
                        ))));
                    }
                    if let Some(rest) = tag.strip_prefix("legacy.") {
                        if !named.is_empty() {
                            return Err(EvalError::at(
                                call.span,
                                format!("builtin `{tag}` does not accept named arguments"),
                            ));
                        }
                        let v = legacy::call(rest, &positional, call.span, env)?;
                        return Ok(Flow::Value(Some(maybe_wrap_series(
                            env, span_key, any_series, v,
                        ))));
                    }
                    if let Some(rest) = tag.strip_prefix("ta.") {
                        let v = ta::call(rest, &positional, call.span, env)?;
                        return Ok(Flow::Value(Some(maybe_wrap_series(
                            env, span_key, any_series, v,
                        ))));
                    }
                    let v = if is_input {
                        let close = env.get("close").cloned().unwrap_or(Value::Na);
                        builtins::call_input(
                            tag,
                            &positional,
                            named,
                            call.span,
                            close,
                            env.input_overrides_opt(),
                        )?
                    } else {
                        builtins::call_builtin_named(tag, &positional, named, call.span, env)?
                    };
                    Ok(Flow::Value(Some(maybe_wrap_series(
                        env, span_key, any_series, v,
                    ))))
                }
                Value::BoundBuiltin(def) => {
                    if !named.is_empty() {
                        return Err(EvalError::at(
                            call.span,
                            format!("builtin `{}` does not accept named arguments", def.name),
                        ));
                    }
                    let mut pos = Vec::with_capacity(positional.len() + 1);
                    pos.push(def.receiver.clone());
                    pos.extend(positional);
                    Ok(Flow::Value(Some(builtins::call_builtin(
                        def.name, &pos, call.span, env,
                    )?)))
                }
                Value::Namespace(ns) => {
                    // Bare `input(...)` is a real call in Pine: it routes to
                    // `_handle_input` in PYNE — the value is the defval with
                    // no coercion (its type follows the defval's type).
                    if ns == "input" {
                        let any_series = positional.iter().any(value_is_series);
                        let span_key = SiteKey::Span(call.span.start, call.span.end);
                        let close = env.get("close").cloned().unwrap_or(Value::Na);
                        let v = builtins::call_input(
                            "input",
                            &positional,
                            named,
                            call.span,
                            close,
                            env.input_overrides_opt(),
                        )?;
                        return Ok(Flow::Value(Some(maybe_wrap_series(
                            env, span_key, any_series, v,
                        ))));
                    }
                    Err(EvalError::at(
                        call.span,
                        format!("`{ns}` is a namespace, not a function"),
                    ))
                }
                // PYNE: a non-callable callee soft-fails to `na`; member
                // access on a built-in scalar with no matching method is
                // `na` (see `methods.rs`), so `x.foo(...)` where `foo` is
                // nowhere declared evaluates to `na` instead of erroring.
                Value::Na => Ok(Flow::Value(Some(Value::Na))),
                other => Err(EvalError::at(
                    call.span,
                    format!("`{}` is not callable ({})", type_name(&other), other),
                )),
            }
        }
        Expr::Attribute(a) => {
            // PYNE qualified-path rule (slice 15a): a known `ns.member`
            // resolves against the built-in namespace even when a
            // local/parameter shadows `ns`. Only an unknown member falls back
            // to evaluating the base (user binding wins: field access, or a
            // member-access error for non-object bindings).
            if let Some(res) = qualified_namespace_member(&a.value, &a.attr, env, a.span) {
                return res.map(|v| Flow::Value(Some(v)));
            }
            let base = ev!(env, &a.value);
            match base {
                Value::Namespace(ns) => {
                    resolve_namespace_member(ns, &a.attr, env, a.span).map(|v| Flow::Value(Some(v)))
                }
                Value::Library(lib) => crate::library::library_member(&lib, &a.attr, a.span)
                    .map(|v| Flow::Value(Some(v))),
                Value::Type(td) => {
                    if a.attr == "new" {
                        Ok(Flow::Value(Some(Value::Type(td.clone()))))
                    } else {
                        Err(EvalError::at(
                            a.span,
                            format!(
                                "unknown member `{}` on type `{}` (only `.new` is supported)",
                                a.attr, td.name
                            ),
                        ))
                    }
                }
                Value::Array(_) => match a.attr.as_str() {
                    // Builtin wins over user methods (PYNE array dispatch).
                    "copy" => Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                        BoundBuiltinDef {
                            receiver: base,
                            name: "array.copy",
                        },
                    ))))),
                    _ => match methods::resolve_builtin_receiver(
                        &env.methods,
                        &a.attr,
                        "array",
                        base,
                        None,
                    ) {
                        methods::BuiltinResolution::Bound(v) => Ok(Flow::Value(Some(v))),
                        methods::BuiltinResolution::WrongType(msg) => {
                            Err(EvalError::at(a.span, msg))
                        }
                        methods::BuiltinResolution::Unknown => Err(EvalError::at(
                            a.span,
                            format!(
                                "no method or property `{}` on array (try array.* functions)",
                                a.attr
                            ),
                        )),
                    },
                },
                Value::Matrix(m) => match matrix::member_tag(&a.attr) {
                    Some(tag) => Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                        BoundBuiltinDef {
                            receiver: Value::Matrix(m),
                            name: tag,
                        },
                    ))))),
                    None => Err(EvalError::at(
                        a.span,
                        format!(
                            "no method or property `{}` on matrix (try matrix.* functions)",
                            a.attr
                        ),
                    )),
                },
                // Pine v6 method-call form (`m.put(k, v)`) is the same builtin
                // with the receiver prepended: PYNE exposes the `Map` methods
                // directly, and its compiler rewrites the call to `map.put`.
                Value::Map(m) => match map::member_tag(&a.attr) {
                    Some(tag) => Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                        BoundBuiltinDef {
                            receiver: Value::Map(m),
                            name: tag,
                        },
                    ))))),
                    None => Err(EvalError::at(
                        a.span,
                        format!(
                            "no method or property `{}` on map (try map.* functions)",
                            a.attr
                        ),
                    )),
                },
                Value::ChartPoint(p) => match chart_points::field(&p, &a.attr) {
                    Some(v) => Ok(Flow::Value(Some(v))),
                    None => Err(EvalError::at(
                        a.span,
                        format!(
                            "unknown member `{}` on chart.point (supported: time, index, price)",
                            a.attr
                        ),
                    )),
                },
                Value::Footprint(fp) => match host::footprint_method_tag(&a.attr) {
                    Some(tag) => Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                        BoundBuiltinDef {
                            receiver: Value::Footprint(fp),
                            name: tag,
                        },
                    ))))),
                    None => Err(EvalError::at(
                        a.span,
                        format!(
                            "unknown member `{}` on footprint (supported: {})",
                            a.attr,
                            host::FOOTPRINT_MEMBERS.join(", ")
                        ),
                    )),
                },
                Value::VolumeRow(row) => match host::volume_row_method_tag(&a.attr) {
                    Some(tag) => Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                        BoundBuiltinDef {
                            receiver: Value::VolumeRow(row),
                            name: tag,
                        },
                    ))))),
                    None => Err(EvalError::at(
                        a.span,
                        format!(
                            "unknown member `{}` on volume_row (supported: {})",
                            a.attr,
                            host::VOLUME_ROW_MEMBERS.join(", ")
                        ),
                    )),
                },
                Value::Int(_)
                | Value::Float(_)
                | Value::Bool(_)
                | Value::Str(_)
                | Value::Color(_) => {
                    let rty = match &base {
                        Value::Int(_) => "int",
                        Value::Float(_) => "float",
                        Value::Bool(_) => "bool",
                        Value::Str(_) => "string",
                        Value::Color(_) => "color",
                        _ => unreachable!(),
                    };
                    match methods::resolve_builtin_receiver(&env.methods, &a.attr, rty, base, None)
                    {
                        methods::BuiltinResolution::Bound(v) => Ok(Flow::Value(Some(v))),
                        methods::BuiltinResolution::WrongType(msg) => {
                            Err(EvalError::at(a.span, msg))
                        }
                        // PYNE: a scalar member naming no declared method is
                        // `na`, not an error — this is what lets a shadowed
                        // library alias (`op.add` where `op` is a string
                        // parameter) evaluate instead of raising.
                        methods::BuiltinResolution::Unknown => Ok(Flow::Value(Some(Value::Na))),
                    }
                }
                Value::Series(sr) => {
                    // Pine tracked scalars are series; a scalar-typed
                    // `self` receives the current bar's value (PYNE unwrap),
                    // an untyped `self` receives the series itself.
                    let base = Value::Series(std::rc::Rc::clone(&sr));
                    match sr.current_slot() {
                        Slot::Na => Ok(Flow::Value(Some(Value::Na))),
                        slot => {
                            let rty = methods::slot_rty(slot).expect("na handled above");
                            match methods::resolve_builtin_receiver(
                                &env.methods,
                                &a.attr,
                                rty,
                                base,
                                Some(slot),
                            ) {
                                methods::BuiltinResolution::Bound(v) => Ok(Flow::Value(Some(v))),
                                methods::BuiltinResolution::WrongType(msg) => {
                                    Err(EvalError::at(a.span, msg))
                                }
                                methods::BuiltinResolution::Unknown => {
                                    Ok(Flow::Value(Some(Value::Na)))
                                }
                            }
                        }
                    }
                }
                Value::Na => Ok(Flow::Value(Some(Value::Na))),
                Value::Object(obj) => {
                    let type_name = obj.borrow().type_name.clone();
                    // methods win over fields (PYNE attribute resolution order)
                    match methods::resolve_method(
                        &env.methods,
                        methods::Receiver::Named(&type_name),
                        &a.attr,
                    ) {
                        methods::MethodResolution::Resolved(m) => {
                            return Ok(Flow::Value(Some(Value::BoundMethod(
                                Box::new(Value::Object(obj.clone())),
                                m,
                            ))));
                        }
                        // UDT receivers keep the historic fall-through:
                        // inapplicable methods fall back to field lookup,
                        // then the classic `no field or method` error. The
                        // hard "not applicable" error is reserved for
                        // built-in receivers (slice 25a ruling).
                        methods::MethodResolution::WrongType
                        | methods::MethodResolution::Undeclared => {}
                    }
                    if let Some(v) = obj.borrow().field(&a.attr).cloned() {
                        return Ok(Flow::Value(Some(v)));
                    }
                    if a.attr == "copy" {
                        return Ok(Flow::Value(Some(Value::BoundBuiltin(std::rc::Rc::new(
                            BoundBuiltinDef {
                                receiver: Value::Object(obj.clone()),
                                name: "udt.copy",
                            },
                        )))));
                    }
                    Err(EvalError::at(
                        a.span,
                        format!("no field or method `{}` on type `{}`", a.attr, type_name),
                    ))
                }
                Value::Builtin("ta.stdev") if a.attr == "p" => {
                    Ok(Flow::Value(Some(Value::Builtin("ta.stdev.p"))))
                }
                other => Err(EvalError::at(
                    a.span,
                    format!("member access on {} is out of scope", type_name(&other)),
                )),
            }
        }
        Expr::Subscript(sub) => {
            let base = ev!(env, &sub.value);
            let idx_v = match &sub.slice {
                Some(s) => ev!(env, s),
                None => return Err(EvalError::at(sub.span, "subscript requires an index")),
            };
            let idx = match index_value(&idx_v, "subscript", sub.span)? {
                Some(i) => i,
                None => return Ok(Flow::Value(Some(Value::Na))), // na index → na
            };
            match base {
                Value::Array(arr) => {
                    let elems = arr.borrow();
                    let v = match wrap_index(idx, elems.len()) {
                        Some(i) => elems[i].clone(),
                        None => Value::Na,
                    };
                    Ok(Flow::Value(Some(v)))
                }
                Value::Series(sr) => {
                    // close[n]: 0 = current bar, n > 0 = n bars ago; else na.
                    // The result is itself a series (Pine): one site buffer
                    // per subscript site, holding the shifted values, with the
                    // base series' element type (int/bool stay int/bool).
                    let v = if idx < 0 {
                        Value::Na // negative offsets are na (PYNE)
                    } else {
                        sr.value_at(idx as usize)
                    };
                    Ok(Flow::Value(Some(make_series_typed(
                        env,
                        SiteKey::Span(sub.span.start, sub.span.end),
                        v,
                    ))))
                }
                other => Err(EvalError::at(
                    sub.span,
                    format!(
                        "subscripting {} is out of scope (slice 4g)",
                        type_name(&other)
                    ),
                )),
            }
        }
        Expr::Tuple(t) => {
            // Pine has one collection literal: `[a, b]` is an array.
            let mut items = Vec::with_capacity(t.elts.len());
            for elt in &t.elts {
                items.push(ev!(env, elt));
            }
            Ok(Flow::Value(Some(Value::Array(std::rc::Rc::new(
                std::cell::RefCell::new(items),
            )))))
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

impl UdtInstance {
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }
    pub(crate) fn set_field(&mut self, name: &str, value: Value) -> bool {
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| k == name) {
            slot.1 = value;
            true
        } else {
            false
        }
    }
    fn to_display(&self) -> String {
        let inner: Vec<String> = self
            .fields
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        format!("{}({})", self.type_name, inner.join(", "))
    }
}

/// Build the value bound by an `enum` declaration. PYNE binds the enum name to
/// a dict of members; the engine reuses the UDT instance representation so
/// `Enum.Member` resolves through the ordinary attribute path. Duplicate
/// member names keep the first position and the last value (Python dict
/// update order).
pub(crate) fn make_enum_value(name: &str, members: Vec<(String, Value)>) -> Value {
    let mut fields: Vec<(String, Value)> = Vec::with_capacity(members.len());
    for (member, value) in members {
        if let Some(slot) = fields.iter_mut().find(|(k, _)| *k == member) {
            slot.1 = value;
        } else {
            fields.push((member, value));
        }
    }
    Value::Object(std::rc::Rc::new(std::cell::RefCell::new(UdtInstance {
        type_name: name.to_string(),
        fields,
    })))
}

/// Built-in variable names legal as a UDT field default (Pine: a default
/// "cannot be the result of a function call or any other expression; only a
/// literal value or a compatible built-in variable is allowed").
/// OHLCV series names are included: with bars loaded they evaluate to the
/// current bar's value; headless they raise `undefined name` at construction,
/// which is still a runtime error, never a silent wrong value.
const BUILTIN_FIELD_DEFAULT_NAMES: &[&str] = &[
    "na",
    "time",
    "bar_index",
    "open",
    "high",
    "low",
    "close",
    "volume",
    "hl2",
    "hlc3",
    "ohlc4",
    "hlcc4",
];

/// Constant namespace members of `math` usable as bare built-in variables.
const MATH_CONST_MEMBERS: &[&str] = &["pi", "e", "phi", "rphi"];

/// The Pine rule for a UDT field default: a literal value or a built-in
/// variable reference. Literals are constant expressions (numbers, strings,
/// bools, colors, `na`), optionally behind a unary `+`/`-` (`-1.5`).
/// Everything else — locals, globals, calls, composite expressions — is rejected.
pub(crate) fn is_simple_field_default(e: &crate::ast::Expr) -> bool {
    use crate::ast::Expr;
    match e {
        Expr::Constant(_) => true,
        Expr::UnaryOp(u) => {
            matches!(u.op, crate::ast::UnaryOp::USub | crate::ast::UnaryOp::UAdd)
                && is_simple_field_default(&u.operand)
        }
        Expr::Name(n) => BUILTIN_FIELD_DEFAULT_NAMES.contains(&n.id.as_str()),
        Expr::Attribute(a) => {
            MATH_CONST_MEMBERS.contains(&a.attr.as_str())
                && matches!(a.value.as_ref(), Expr::Name(n) if n.id == "math")
        }
        _ => false,
    }
}

pub(crate) fn type_name(v: &Value) -> String {
    match v {
        Value::Int(_) => "int".into(),
        Value::Float(_) => "float".into(),
        Value::Bool(_) => "bool".into(),
        Value::Str(_) => "string".into(),
        Value::Color(_) => "color".into(),
        Value::Na => "na".into(),
        Value::Function(_) => "function".into(),
        Value::Array(_) => "array".into(),
        Value::Matrix(_) => "matrix".into(),
        Value::Map(_) => "map".into(),
        Value::Box(_) => "box".into(),
        Value::Polyline(_) => "polyline".into(),
        Value::Linefill(_) => "linefill".into(),
        Value::ChartPoint(_) => "chart.point".into(),
        Value::Footprint(_) => "footprint".into(),
        Value::VolumeRow(_) => "volume_row".into(),
        Value::Series(_) => "series".into(),
        Value::Namespace(_) => "namespace".into(),
        Value::Builtin(_) | Value::BoundBuiltin(..) => "builtin".into(),
        Value::Type(t) => format!("type {}", t.name),
        Value::Object(o) => o.borrow().type_name.clone(),
        Value::BoundMethod(_, _) => "method".into(),
        Value::Library(_) => "library".into(),
        Value::LibraryFn(_) => "function".into(),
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
pub(crate) fn eval_call(
    func: &FunctionDef,
    call_span: Span,
    positional: &[Value],
    named: &[(String, Value)],
    env: &mut Env,
    receiver_slots: usize,
) -> Result<Value, EvalError> {
    if positional.len() > func.args.len() {
        return Err(EvalError::at(
            call_span,
            format!(
                "`{}` takes at most {} argument(s), got {}",
                func.name,
                func.args.len() - receiver_slots,
                positional.len() - receiver_slots
            ),
        ));
    }
    env.push_function_frame(Some(call_span.start as u64));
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
        Expr::Tuple(t) => match &value {
            Value::Array(items) => {
                let items = items.borrow();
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
                for (elt, item) in t.elts.iter().zip(items.iter()) {
                    bind_pattern(elt, item.clone(), mode, seen, span, env)?;
                }
                Ok(())
            }
            other => Err(EvalError::at(
                span,
                format!(
                    "cannot destructure {} into a tuple pattern",
                    type_name(other)
                ),
            )),
        },
        Expr::Attribute(_) => Err(EvalError::at(
            span,
            "attribute targets in destructuring are out of scope (slice 4f)",
        )),
        Expr::Subscript(sub) => assign_subscript(sub, &value, env, span),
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

/// Store into a UDT instance field (no autovivification).
fn assign_attribute(
    attr: &Attribute,
    value: &Value,
    env: &mut Env,
    span: Span,
) -> Result<(), EvalError> {
    let receiver = eval_strict(&attr.value, env)?;
    match receiver {
        Value::Object(obj) => {
            let ok = obj.borrow_mut().set_field(&attr.attr, value.clone());
            if ok {
                return Ok(());
            }
            let type_name = obj.borrow().type_name.clone();
            Err(EvalError::at(
                span,
                format!("no field `{}` on type `{type_name}`", attr.attr),
            ))
        }
        other => Err(EvalError::at(
            span,
            format!(
                "cannot assign member on {} (only UDT instances support field assignment)",
                type_name(&other)
            ),
        )),
    }
}

/// Construct a UDT instance, in field order. Defaults evaluate in a fresh
/// child scope at construction time (globals visible).
fn construct_fields(
    td: &TypeDef,
    positional: &[Value],
    named: &[(String, Value)],
    span: Span,
    env: &mut Env,
) -> Result<Vec<(String, Value)>, EvalError> {
    let fields: Vec<&Assign> = td
        .body
        .iter()
        .filter_map(|s| match s {
            Stmt::Assign(a) => Some(a),
            _ => None,
        })
        .collect();
    let field_name = |a: &Assign| -> String {
        match &a.target {
            Expr::Name(n) => n.id.clone(),
            _ => unreachable!("type fields are validated at registration"),
        }
    };
    if positional.len() > fields.len() {
        return Err(EvalError::at(
            span,
            format!(
                "`{}` takes at most {} field argument(s), got {}",
                td.name,
                fields.len(),
                positional.len()
            ),
        ));
    }
    let mut provided: Vec<Option<Value>> = fields.iter().map(|_| None).collect();
    for (i, v) in positional.iter().enumerate() {
        provided[i] = Some(v.clone());
    }
    for (name, v) in named {
        match fields.iter().position(|f| field_name(f) == *name) {
            Some(i) => {
                if provided[i].is_some() {
                    return Err(EvalError::at(
                        span,
                        format!("duplicate argument `{name}` for type `{}`", td.name),
                    ));
                }
                provided[i] = Some(v.clone());
            }
            None => {
                return Err(EvalError::at(
                    span,
                    format!("unknown argument `{name}` for type `{}`", td.name),
                ));
            }
        }
    }
    let mut out = Vec::with_capacity(fields.len());
    for (i, f) in fields.iter().enumerate() {
        let name = field_name(f);
        let value = match provided[i].take() {
            Some(v) => v,
            None => match &f.value {
                Some(expr) => eval_strict(expr, env)?,
                None => Value::Na, // missing, no default → na (PYNE)
            },
        };
        out.push((name, value));
    }
    Ok(out)
}

pub(crate) fn construct_udt(
    td: &std::rc::Rc<TypeDef>,
    span: Span,
    positional: &[Value],
    named: &[(String, Value)],
    env: &mut Env,
) -> Result<Value, EvalError> {
    env.push_scope();
    let fields = construct_fields(td, positional, named, span, env);
    env.pop_scope().expect("udt scope underflow");
    let fields = fields?;
    Ok(Value::Object(std::rc::Rc::new(std::cell::RefCell::new(
        UdtInstance {
            type_name: td.name.clone(),
            fields,
        },
    ))))
}

/// Index coercion shared by subscripts and array builtins:
/// ints pass through, floats truncate toward zero, numeric strings parse,
/// `na` yields `None` (caller decides Na semantics). A non-finite float
/// (NaN/inf) is `na`, never a truncated saturation and never an error —
/// PYNE soft-fails any non-finite offset to `na`.
pub(crate) fn index_value(v: &Value, what: &str, span: Span) -> Result<Option<i64>, EvalError> {
    match v {
        Value::Na => Ok(None),
        Value::Int(i) => Ok(Some(*i)),
        Value::Bool(b) => Ok(Some(*b as i64)),
        Value::Float(f) => {
            if f.is_finite() {
                Ok(Some(f.trunc() as i64))
            } else {
                Ok(None)
            }
        }
        Value::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) => {
                if f.is_finite() {
                    Ok(Some(f.trunc() as i64))
                } else {
                    Ok(None)
                }
            }
            Err(_) => Err(EvalError::at(
                span,
                format!("{what}: index must be a number, got string {s:?}"),
            )),
        },
        // A series offset reads at the current bar (Pine: `x[i]` uses the
        // current value of `i`). A tracked scalar int binding is a series by
        // construction, so this is what keeps `osc[lbR]` with `lbR =
        // input.int(5)` legal. na slot → na; mirrors the scalar rules above.
        // A non-finite float slot is `na` (PYNE soft-fail), never an error.
        Value::Series(s) => match s.current_slot() {
            Slot::Na => Ok(None),
            Slot::Int(i) => Ok(Some(i)),
            Slot::Bool(b) => Ok(Some(b as i64)),
            Slot::Float(f) => {
                if f.is_finite() {
                    Ok(Some(f.trunc() as i64))
                } else {
                    Ok(None)
                }
            }
        },
        other => Err(EvalError::at(
            span,
            format!("{what}: index must be a number, got {}", type_name(other)),
        )),
    }
}

/// Wrap a possibly-negative index into `0..len`, or `None` if out of range.
pub(crate) fn wrap_index(i: i64, len: usize) -> Option<usize> {
    let len = len as i64;
    let j = if i < 0 { i.checked_add(len)? } else { i };
    if j < 0 || j >= len {
        None
    } else {
        Some(j as usize)
    }
}

fn eval_for_in(f: &ForIn, env: &mut Env) -> Result<Flow, EvalError> {
    env.push_scope();
    let r = for_in_body(f, env);
    env.pop_scope().expect("for-in scope underflow");
    r
}

fn for_in_body(f: &ForIn, env: &mut Env) -> Result<Flow, EvalError> {
    let span = f.span;
    enum Target {
        Name(String),
        /// `for [index, value] in array` (PYNE enumerate).
        IndexValue(String, String),
    }
    let target = match &f.target {
        Expr::Name(n) => Target::Name(n.id.clone()),
        Expr::Tuple(t) if t.elts.len() == 2 => match (&t.elts[0], &t.elts[1]) {
            (Expr::Name(a), Expr::Name(b)) => Target::IndexValue(a.id.clone(), b.id.clone()),
            _ => {
                return Err(EvalError::at(
                    t.span,
                    "for-in destructuring target must be [index, value] names",
                ))
            }
        },
        Expr::Tuple(t) => {
            return Err(EvalError::at(
                t.span,
                "for-in destructuring target must be [index, value] names",
            ))
        }
        other => {
            return Err(EvalError::at(
                other.span(),
                "for-in target must be a name or [index, value]",
            ))
        }
    };
    let iter = match eval_expr_flow(&f.iter, env)? {
        Flow::Value(Some(v)) => v,
        Flow::Value(None) => Value::Na,
        other => return Ok(other),
    };
    // Snapshot at entry (PYNE): pushing onto the array — or mutating the map —
    // inside the body does not extend the iteration.
    //
    // A map yields `(key, value)` pairs in insertion order, so it requires the
    // `[key, value]` target. PYNE would bind a Python tuple to a single name;
    // this engine has no tuple value, so that form is an explicit hard error
    // (checked before the loop, so even an empty map rejects it).
    enum Iterable {
        Array(Vec<Value>),
        Map(Vec<(Value, Value)>),
    }
    let items = match iter {
        Value::Na => Iterable::Array(Vec::new()),
        Value::Array(a) => Iterable::Array(a.borrow().clone()),
        Value::Map(m) => {
            if matches!(&target, Target::Name(_)) {
                return Err(EvalError::at(
                    span,
                    "for-in over a map requires [key, value] destructuring",
                ));
            }
            Iterable::Map(m.borrow().entries())
        }
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "for-in over {} is not supported (expected an array or map)",
                    type_name(&other)
                ),
            ))
        }
    };
    let len = match &items {
        Iterable::Array(v) => v.len(),
        Iterable::Map(v) => v.len(),
    };
    let mut last: Option<Value> = None;
    for i in 0..len {
        match (&target, &items) {
            (Target::Name(name), Iterable::Array(items)) => env.define(name, items[i].clone()),
            (Target::IndexValue(index, value), Iterable::Array(items)) => {
                env.define(index, Value::Int(i as i64));
                env.define(value, items[i].clone());
            }
            (Target::IndexValue(key, value), Iterable::Map(entries)) => {
                env.define(key, entries[i].0.clone());
                env.define(value, entries[i].1.clone());
            }
            // Rejected above before the snapshot is taken.
            (Target::Name(_), Iterable::Map(_)) => unreachable!(),
        }
        env.push_scope();
        let body = eval_body(&f.body, env);
        env.pop_scope().expect("for-in body scope underflow");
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

/// Assignment to `arr[i] = v` / `arr[i] := v`. OOB reads yield `na`; OOB
/// writes pad the array with `na` up to the target index (PYNE behavior);
/// negative indices wrap; negative-out-of-range writes are ignored (PYNE).
fn assign_subscript(
    sub: &Subscript,
    value: &Value,
    env: &mut Env,
    span: Span,
) -> Result<(), EvalError> {
    let base = eval_strict(&sub.value, env)?;
    let arr = match base {
        Value::Array(a) => a,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "subscript assignment on {} is out of scope",
                    type_name(&other)
                ),
            ))
        }
    };
    let idx_v = match &sub.slice {
        Some(s) => eval_strict(s, env)?,
        None => return Err(EvalError::at(span, "subscript requires an index")),
    };
    let idx = match index_value(&idx_v, "subscript", span)? {
        Some(i) => i,
        None => return Ok(()), // na index: no-op (documented)
    };
    let mut elems = arr.borrow_mut();
    let len = elems.len() as i64;
    let j = if idx < 0 {
        match idx.checked_add(len) {
            Some(j) => j,
            None => return Ok(()), // far negative: ignored (PYNE)
        }
    } else {
        idx
    };
    if j < 0 {
        return Ok(()); // negative beyond start: ignored (PYNE)
    }
    if j >= 100_000 {
        return Err(EvalError::at(
            span,
            "subscript index out of range (max 100000)",
        ));
    }
    let j = j as usize;
    if j >= elems.len() {
        elems.resize(j + 1, Value::Na);
    }
    elems[j] = value.clone();
    Ok(())
}

/// Accepted declaration-time type annotations. Qualifiers (`series`, …) are
/// accepted as no-ops (qualifier enforcement is slice 5/compiler territory).
fn is_type_annotation(e: &Expr) -> bool {
    match e {
        Expr::Name(_) => true,
        Expr::Qualify(q) => is_type_annotation(&q.value),
        Expr::Specialize(sp) => {
            is_type_annotation(&sp.value)
                && sp
                    .args
                    .as_ref()
                    .map(|a| is_type_annotation(a))
                    .unwrap_or(true)
        }
        Expr::Subscript(sub) => sub.ctx.is_none() && is_type_annotation(&sub.value),
        Expr::Tuple(t) => t.elts.iter().all(is_type_annotation),
        _ => false,
    }
}

/// Convert output values for script consumers: series unbox to their current
/// value, ints/bools preserved, `na` for missing bars; tuples unbox element-wise.
pub(crate) fn unbox_series(v: Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        Value::Array(items) => {
            let u: Vec<Value> = items.borrow().iter().cloned().map(unbox_series).collect();
            Value::Array(std::rc::Rc::new(std::cell::RefCell::new(u)))
        }
        other => other,
    }
}

/// Record an `export` declaration for the run (no-op outside `eval_bars*`).
fn record_export(env: &mut Env, name: String, kind: plots::ExportKind) {
    if let Some(sess) = env.session.as_ref().map(std::rc::Rc::clone) {
        let mut s = sess.borrow_mut();
        // The declaration re-executes on every bar; record it once.
        if !s.exports.iter().any(|e| e.name == name && e.kind == kind) {
            s.exports.push(plots::ExportRecord { name, kind });
        }
    }
}

/// Snapshot for `var`/`varip` persistence: the current scalar of a series
/// (`na` when the series is `na`), anything else unchanged.
pub(crate) fn scalar_snapshot(v: &Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        other => other.clone(),
    }
}

/// True when a value participates in series arithmetic (drives site wrapping).
pub(crate) fn value_is_series(v: &Value) -> bool {
    matches!(v, Value::Series(_))
}

/// True when a value's numeric payload is `na` (Na or a NaN float).
pub(crate) fn value_is_nan(v: &Value) -> bool {
    match v {
        Value::Na => true,
        Value::Float(f) => f.is_nan(),
        Value::Series(s) => s.current_slot().is_nan(),
        _ => false,
    }
}

/// If `site` already produced a series this bar, reuse it; otherwise write
/// `value` into the site buffer (padding with na slots first) and return a
/// Series view onto it. Outside `eval_bars` (no session) returns a detached
/// single-bar series.
pub(crate) fn make_series(env: &mut Env, site: SiteKey, value: f64) -> Value {
    make_series_slot(env, site, Slot::Float(value))
}

/// Typed sibling of [`make_series`]: stores ints/bools as-is so the result
/// series carries the value's type through history reads. Values that carry
/// no scalar bar payload (strings, arrays, …) are returned unwrapped —
/// series of non-numeric scalars are out of scope (same rule as
/// [`maybe_wrap_series`]).
pub(crate) fn make_series_typed(env: &mut Env, site: SiteKey, value: Value) -> Value {
    match Slot::from_value(&value) {
        Some(slot) => make_series_slot(env, site, slot),
        None => value,
    }
}

/// Create a series site sized for `total` bars, padded through `bar`.
fn new_series_site(total: usize, bar: usize) -> SeriesSite {
    let mut v = Vec::with_capacity(total.max(bar + 1));
    v.resize(bar + 1, Slot::Na);
    let buf = std::rc::Rc::new(std::cell::RefCell::new(v));
    SeriesSite {
        series: Series::from_buf(std::rc::Rc::clone(&buf)),
        buf,
    }
}

/// Write one bar's slot into `site` and return the shared series view.
fn write_series_slot(
    s: &mut BarSession,
    site: SiteKey,
    bar: usize,
    total: usize,
    slot: Slot,
) -> Value {
    let entry: &mut SeriesSite = match site {
        SiteKey::Slot(idx) => {
            SiteTables::ensure(&mut s.site_tables.series, idx);
            s.site_tables.series[idx as usize].get_or_insert_with(|| new_series_site(total, bar))
        }
        SiteKey::Span(start, end) => s
            .series_sites
            .entry((start, end))
            .or_insert_with(|| new_series_site(total, bar)),
    };
    let mut b = entry.buf.borrow_mut();
    if b.len() <= bar {
        b.resize(bar + 1, Slot::Na);
    }
    b[bar] = slot; // last write wins within the bar (loops)
    Value::Series(std::rc::Rc::clone(&entry.series))
}

/// Write `v` into `site` at `bar` and return the series view. Returns `v`
/// unwrapped when `is_series` is false or `v` has no scalar slot
/// (strings/arrays/…), matching [`maybe_wrap_series`].
fn write_series_value(
    s: &mut BarSession,
    site: SiteKey,
    bar: u64,
    total: usize,
    is_series: bool,
    v: Value,
) -> Value {
    if !is_series {
        return v;
    }
    let slot = match &v {
        Value::Bool(b) => Slot::Float(if *b { 1.0 } else { 0.0 }),
        other => match Slot::from_value(other) {
            Some(slot) => slot,
            None => return v,
        },
    };
    write_series_slot(s, site, bar as usize, total, slot)
}

fn make_series_slot(env: &mut Env, site: SiteKey, slot: Slot) -> Value {
    let bar = env.bar_index();
    let total = env.bar_total();
    match env.session.as_ref().map(std::rc::Rc::clone) {
        Some(sess) => {
            let mut sess = sess.borrow_mut();
            write_series_slot(&mut sess, site, bar, total, slot)
        }
        None => Value::Series(Series::from_buf(std::rc::Rc::new(std::cell::RefCell::new(
            vec![slot],
        )))),
    }
}

/// Slot used to store `v` in a tracked binding's history buffer.
/// Series keep their current slot (na-aware); strings/arrays/objects are
/// unstorable (`None`) and store as `na` instead.
pub(crate) fn slot_of_value(v: &Value) -> Option<Slot> {
    match v {
        Value::Series(s) => Some(s.current_slot()),
        other => Slot::from_value(other),
    }
}

/// Write `value`'s slot into the tracked history buffer `key` for the current
/// bar and return the value to bind: a series view over that buffer when the
/// value is storable, the value itself otherwise (its history reads `na`).
/// Shared by the interpreter and the IR (`Op::TrackBind`) so both paths keep
/// one notion of tracked history. With no session (single-shot eval) the
/// buffer is detached and holds only this bar — history starts empty, like
/// detached series elsewhere.
pub(crate) fn tracked_bind(env: &mut Env, key: VarKey, value: Value) -> Value {
    let bar = env.bar_index();
    let total = env.bar_total();
    let slot = slot_of_value(&value);
    let write_slot = slot.unwrap_or(Slot::Na);
    let (buf, series) = match env.session_rc() {
        Some(sess) => {
            let (buf, series) = {
                let mut s = sess.borrow_mut();
                let site = s.tracked.entry(key).or_insert_with(|| {
                    let mut v = Vec::with_capacity(total.max(bar + 1));
                    v.resize(bar + 1, Slot::Na);
                    let buf = std::rc::Rc::new(std::cell::RefCell::new(v));
                    SeriesSite {
                        series: Series::from_buf(std::rc::Rc::clone(&buf)),
                        buf,
                    }
                });
                (
                    std::rc::Rc::clone(&site.buf),
                    std::rc::Rc::clone(&site.series),
                )
            };
            {
                let mut b = buf.borrow_mut();
                if b.len() <= bar {
                    b.resize(bar + 1, Slot::Na);
                }
                b[bar] = write_slot;
            }
            (buf, Some(series))
        }
        None => (
            std::rc::Rc::new(std::cell::RefCell::new(vec![write_slot])),
            None,
        ),
    };
    match (slot, series) {
        (Some(_), Some(series)) => Value::Series(series),
        (Some(_), None) => Value::Series(Series::from_buf(buf)),
        (None, _) => value,
    }
}

/// Route a `var`/`varip` binding through the tracked history machinery so
/// the declaration site carries bar history: `x[1]` reads the prior bar's
/// value, `x[0]` the current one. `key` is the declaration statement's span
/// start (the same key the persist map uses), so the buffer survives across
/// bars and the declaration re-executing on a later bar refreshes that
/// bar's slot with the carried value. `na` slots start history (an
/// uninitialized `var x` reads `na` until the first write); values that
/// cannot be slotted (strings, arrays, …) pass through untracked. Returns
/// the value to bind (a series view over the var's history buffer, or the
/// value unchanged when it is untrackable). The name is registered so later
/// `:=`/`+=` write through to the same buffer.
pub(crate) fn track_persisted_binding(
    env: &mut Env,
    name: &str,
    value: Value,
    key: VarKey,
) -> Value {
    if slot_of_value(&value).is_some() {
        env.tracked_register(name, key);
        tracked_bind(env, key, value)
    } else {
        value
    }
}

/// Pine's "all values are series", scoped to simple-name int/float/bool
/// bindings: a scalar bound by `=`/`:=` is tracked — every later binding of
/// the name writes through to the same per-variable buffer, keyed by the
/// first tracking statement's span. The name then carries bar history
/// (`x[1]`) no matter which assignment wrote the slot last. Strings are not
/// tracked (they keep today's behavior, even unsubscriptable). `var`/`varip`
/// bindings are tracked too, keyed by their declaration span (see
/// [`track_persisted_binding`]); write-through on a later `:=` keeps that
/// same buffer.
/// Which frames the tracked-buffer lookup may consult.
/// `Visible` — innermost-out, for write-through operators (`:=`, `+=`).
/// `Current` — current frame only, for plain `=` (it binds in the current scope).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackScope {
    Current,
    Visible,
}

fn track_scalar_binding(
    env: &mut Env,
    name: &str,
    value: Value,
    site: u64,
    allow_start: bool,
    scope: TrackScope,
) -> Value {
    // `var`/`varip` bindings track under their declaration key (declaration
    // span + enclosing call site), not under the current statement's span.
    // Write through when the declaration (or an earlier `:=`) registered the
    // name this bar; otherwise start tracking on this statement (never on
    // `+=`, which passes allow_start=false). `na` is a fine start for a
    // declared var (unwritten `var x` reads as `na`), unlike a fresh plain
    // binding.
    let persist_key = match scope {
        TrackScope::Current => env.persist_key_lookup_current(name),
        TrackScope::Visible => env.persist_key_lookup(name),
    };
    if let Some(persist_key) = persist_key {
        if let Some(key) = env.tracked_lookup(name) {
            return tracked_bind(env, key, value);
        }
        if allow_start && slot_of_value(&value).is_some() {
            env.tracked_register(name, persist_key);
            return tracked_bind(env, persist_key, value);
        }
        return value;
    }
    let tracked = match scope {
        TrackScope::Current => env.tracked_lookup_current(name),
        TrackScope::Visible => env.tracked_lookup(name),
    };
    if let Some(key) = tracked {
        return tracked_bind(env, key, value);
    }
    match &value {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) if allow_start => {
            let key = VarKey {
                decl: site,
                site: None,
            };
            env.tracked_register(name, key);
            tracked_bind(env, key, value)
        }
        _ => value,
    }
}

/// Wrap a numeric-ish result as a series when any operand was a series.
/// Int/Float/na keep their own slot kind; Bool results keep the historic
/// float (0.0/1.0) representation so existing float-typed bool series are
/// unchanged. Int/bool series also enter through `Expr::Conditional` and the
/// subscript site, which wrap typed values directly.
pub(crate) fn maybe_wrap_series(env: &mut Env, site: SiteKey, any_series: bool, v: Value) -> Value {
    if !any_series {
        return v;
    }
    match v {
        Value::Bool(b) => make_series(env, site, if b { 1.0 } else { 0.0 }),
        other => make_series_typed(env, site, other),
    }
}

/// Name of a simple assignment target, if any (used for var persistence keys).
fn target_name_of(target: &Expr) -> Option<String> {
    match target {
        Expr::Name(n) => Some(n.id.clone()),
        _ => None,
    }
}

fn eval_stmt_flow(stmt: &Stmt, env: &mut Env) -> Result<Flow, EvalError> {
    match stmt {
        Stmt::Expr(e) => eval_expr_flow(&e.value, env),
        Stmt::Assign(a) => {
            let span = stmt.span();
            if a.export.is_some() {
                match &a.target {
                    Expr::Name(n) => record_export(env, n.id.clone(), plots::ExportKind::Variable),
                    _ => return Err(EvalError::at(span, "export requires a simple name target")),
                }
            }
            if let Some(ty) = &a.r#type {
                if !is_type_annotation(ty) {
                    return Err(EvalError::at(
                        span,
                        "unsupported type annotation (expected a name, qualifier, or collection type)",
                    ));
                }
            }
            // `var`/`varip`: the initializer runs once ever; afterwards the
            // persisted value is re-bound. Persistence is keyed by the
            // declaration span composed with the enclosing call site (PYNE's
            // per-call-site var state); plain `:=` write-throughs keep it
            // consistent. It works identically at global scope and inside
            // function bodies.
            let is_persistent = matches!(a.mode, Some(DeclMode::Var) | Some(DeclMode::VarIp));
            let var_key = is_persistent.then(|| env.var_key(span.start as u64));
            if let Some(key) = var_key {
                if let Some(name) = target_name_of(&a.target) {
                    let persisted = env
                        .session
                        .as_ref()
                        .and_then(|sess| sess.borrow().persist.get(&key).cloned());
                    if let Some(v) = persisted {
                        // Re-executing declaration: re-bind the carried value
                        // and write it into this bar's slot of the var's
                        // history buffer (init-once; the persisted value is
                        // the bar-carrying state).
                        let bound = track_persisted_binding(env, &name, v, key);
                        env.define_persisted(&name, bound.clone(), key);
                        return Ok(Flow::Value(Some(bound)));
                    }
                }
            }
            let value = match &a.value {
                Some(v) => ev!(env, v),
                None => Value::Na, // bare declaration, e.g. `int x`
            };
            // Track simple-name int/float/bool bindings so the name carries
            // bar history (`x = 0.0`, `n = 0`, `b = false`, then `x[1]`).
            let value = if is_persistent {
                value
            } else {
                match &a.target {
                    Expr::Name(n) => track_scalar_binding(
                        env,
                        &n.id,
                        value,
                        span.start as u64,
                        true,
                        TrackScope::Current,
                    ),
                    _ => value,
                }
            };
            // Persist via define_persisted so later `:=`/rebind writes write through.
            // Series values snapshot to their current scalar (Pine var semantics:
            // the initializer's current value persists; the series object does not).
            // The binding itself is a tracked history view, so `var` names are
            // subscriptable (`x[1]`); the initializer runs once ever.
            if let Some(key) = var_key {
                if let Some(name) = target_name_of(&a.target) {
                    let bound = track_persisted_binding(env, &name, value, key);
                    env.define_persisted(&name, bound.clone(), key);
                    return Ok(Flow::Value(Some(bound)));
                }
            }
            if let Expr::Attribute(attr) = &a.target {
                assign_attribute(attr, &value, env, span)?;
                return Ok(Flow::Value(Some(value)));
            }
            if let Expr::Subscript(sub) = &a.target {
                assign_subscript(sub, &value, env, span)?;
                return Ok(Flow::Value(Some(value)));
            }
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
            let value = match &r.target {
                Expr::Name(n) => track_scalar_binding(
                    env,
                    &n.id,
                    value,
                    span.start as u64,
                    true,
                    TrackScope::Visible,
                ),
                _ => value,
            };
            if let Expr::Attribute(attr) = &r.target {
                assign_attribute(attr, &value, env, span)?;
                return Ok(Flow::Value(Some(value)));
            }
            if let Expr::Subscript(sub) = &r.target {
                assign_subscript(sub, &value, env, span)?;
                return Ok(Flow::Value(Some(value)));
            }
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
            let updated = track_scalar_binding(
                env,
                &name,
                updated,
                span.start as u64,
                false,
                TrackScope::Visible,
            );
            env.assign(&name, updated.clone()).map_err(|e| EvalError {
                message: e.message,
                span: Some(span),
            })?;
            Ok(Flow::Value(Some(updated)))
        }
        Stmt::Break(_) => Ok(Flow::Break),
        Stmt::Continue(_) => Ok(Flow::Continue),
        Stmt::Import(i) => {
            let version = crate::library::version_from_constant(&i.version)
                .map_err(|m| EvalError::at(i.span, m))?;
            let alias = i.alias.clone().unwrap_or_else(|| i.name.clone());
            let module = crate::library::load(&i.namespace, &i.name, version, &alias, i.span, env)?;
            let value = Value::Library(module);
            env.define(&alias, value.clone());
            Ok(Flow::Value(Some(value)))
        }
        Stmt::FunctionDef(f) => {
            if f.export == 1 {
                record_export(env, f.name.clone(), plots::ExportKind::Function);
            }
            let value = Value::Function(std::rc::Rc::new(f.clone()));
            env.define(&f.name, value.clone());
            // Methods dispatch by receiver type; register only at top level.
            if f.method == 1 && env.at_global_scope() {
                env.register_method(std::rc::Rc::new(f.clone()));
            }
            Ok(Flow::Value(Some(value)))
        }
        Stmt::TypeDef(t) => {
            if t.export == 1 {
                record_export(env, t.name.clone(), plots::ExportKind::Type);
            }
            for f in &t.body {
                match f {
                    Stmt::Assign(a) => {
                        if !matches!(a.target, Expr::Name(_)) {
                            return Err(EvalError::at(a.span, "type field must be a simple name"));
                        }
                        if let (Expr::Name(n), Some(v)) = (&a.target, &a.value) {
                            if !is_simple_field_default(v) {
                                return Err(EvalError::at(
                                    a.span,
                                    format!(
                                        "field `{}` default must be a literal value or a built-in variable",
                                        n.id
                                    ),
                                ));
                            }
                        }
                    }
                    other => {
                        return Err(EvalError::at(
                            other.span(),
                            "only field declarations are allowed in a type body",
                        ));
                    }
                }
            }
            let td = std::rc::Rc::new(t.clone());
            env.define(&t.name, Value::Type(td.clone()));
            Ok(Flow::Value(Some(Value::Type(td))))
        }
        Stmt::EnumDef(e) => {
            // PYNE binds the enum name to a dict of members: a member with no
            // value is the symbolic string `Enum.Member`; otherwise the member
            // expression is evaluated at declaration time.
            if e.export == 1 {
                record_export(env, e.name.clone(), plots::ExportKind::Type);
            }
            let mut members: Vec<(String, Value)> = Vec::with_capacity(e.body.len());
            for m in &e.body {
                let (name, value) = match m {
                    Stmt::Assign(a) => match &a.target {
                        Expr::Name(n) => (n.id.clone(), a.value.as_ref()),
                        _ => {
                            return Err(EvalError::at(a.span, "enum member must be a simple name"))
                        }
                    },
                    Stmt::Expr(es) => match &es.value {
                        Expr::Name(n) => (n.id.clone(), None),
                        _ => {
                            return Err(EvalError::at(
                                es.span,
                                "enum body allows only member declarations",
                            ))
                        }
                    },
                    other => {
                        return Err(EvalError::at(
                            other.span(),
                            "enum body allows only member declarations",
                        ))
                    }
                };
                let value = match value {
                    Some(v) => eval_expr(v, env)?,
                    None => Value::Str(std::rc::Rc::from(format!("{}.{}", e.name, name))),
                };
                members.push((name, value));
            }
            let value = make_enum_value(&e.name, members);
            env.define(&e.name, value.clone());
            Ok(Flow::Value(Some(value)))
        }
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
/// Like [`eval_stmt`] but for internal use (library loading): runs one
/// statement and discards its value.
pub(crate) fn eval_stmt_discard(stmt: &Stmt, env: &mut Env) -> Result<(), EvalError> {
    eval_stmt(stmt, env).map(|_| ())
}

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
    eval_script_with_options(script, &EvalOptions::default())
}

/// [`eval_script`] with explicit [`EvalOptions`] (library search paths).
pub fn eval_script_with_options(
    script: &Script,
    options: &EvalOptions,
) -> Result<Value, EvalError> {
    let mut env = Env::new();
    env.set_import_state(std::rc::Rc::new(std::cell::RefCell::new(
        crate::library::ImportState::new(options.library_paths.clone()),
    )));
    env.set_random_seed(options.random_seed);
    env.set_input_overrides(std::rc::Rc::new(options.input_overrides.clone()));
    let mut last = None;
    for stmt in &script.body {
        match eval_stmt_flow(stmt, &mut env)? {
            Flow::Value(v) => last = v,
            Flow::Break => return Err(EvalError::at(stmt.span(), "break outside of a loop")),
            Flow::Continue => return Err(EvalError::at(stmt.span(), "continue outside of a loop")),
        }
    }
    // Mirror the bar-loop boundary: script consumers see scalars, not the
    // detached series view of a tracked scalar binding.
    Ok(unbox_series(last.unwrap_or(Value::Na)))
}

// ------------------------------------------------------------------ bars

/// One bar of OHLCV data plus a timestamp (epoch seconds).
///
/// `host` carries the optional per-bar host columns (`aggressor_side`,
/// `bid`, `ask`); see [`HostColumns`]. Absent for plain OHLCV feeds.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub time: i64,
    pub host: HostColumns,
}

impl Bar {
    pub fn new(open: f64, high: f64, low: f64, close: f64, volume: f64, time: i64) -> Self {
        Bar {
            open,
            high,
            low,
            close,
            volume,
            time,
            host: HostColumns::default(),
        }
    }

    /// Attach per-bar host columns (`aggressor_side` / `bid` / `ask`).
    pub fn with_host(mut self, host: HostColumns) -> Self {
        self.host = host;
        self
    }
}

/// Execution backend for the bar loop (phase 6b compiled-backend spike).
///
/// The default is [`Backend::Vm`] and is byte-for-byte the historical path.
/// The compiled path exists for trusted/first-party scripts or out-of-process
/// workers only; untrusted scripts stay on the VM (see
/// `.oo/perf/phase6a-compiled-backend.md` §7.3). Selected either by setting
/// [`EvalOptions::backend`] explicitly or via the `PYNE_BACKEND` environment
/// variable (`vm` | `auto` | `compiled`; unknown values are a hard error at
/// option-construction time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// Interpreted VM — the default, unchanged behaviour.
    #[default]
    Vm,
    /// Use the compiled backend when the module is eligible; otherwise fall
    /// back to the VM for the whole run (never mid-run) and count the
    /// fallback in [`jit_stats`].
    Auto,
    /// The compiled backend is mandatory: an ineligible module, a missing
    /// `jit` feature, or a JIT failure is a hard error — never a silent
    /// fallback to the VM.
    Compiled,
}

impl Backend {
    /// Parse a `PYNE_BACKEND` value. Pure and total; unknown values are an
    /// error (the caller decides how to escalate — [`Default`] for
    /// [`EvalOptions`] panics with the message, which is the intended
    /// "hard error" behaviour for a misconfigured environment).
    pub fn from_env_value(v: &str) -> Result<Backend, String> {
        match v.trim().to_ascii_lowercase().as_str() {
            "" | "vm" => Ok(Backend::Vm),
            "auto" => Ok(Backend::Auto),
            "compiled" | "jit" => Ok(Backend::Compiled),
            other => Err(format!(
                "PYNE_BACKEND={other:?} is not one of \"vm\", \"auto\", \"compiled\""
            )),
        }
    }

    fn from_env() -> Backend {
        match std::env::var("PYNE_BACKEND") {
            Ok(v) => match Backend::from_env_value(&v) {
                Ok(b) => b,
                Err(msg) => panic!("{msg}"),
            },
            Err(_) => Backend::Vm,
        }
    }
}

/// Counters for the compiled backend (phase 6b). The VM path never touches
/// them. Reset with [`reset_jit_stats`] (tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JitStats {
    /// Runs executed by the compiled backend.
    pub compiled_runs: u64,
    /// `Auto` runs that fell back to the VM (module ineligible, missing
    /// `jit` feature, or JIT failure). Never counts mid-run switches (there
    /// are none by construction).
    pub vm_fallbacks: u64,
}

static COMPILED_RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static VM_FALLBACKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FALLBACK_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Snapshot the compiled-backend counters.
pub fn jit_stats() -> JitStats {
    JitStats {
        compiled_runs: COMPILED_RUNS.load(std::sync::atomic::Ordering::Relaxed),
        vm_fallbacks: VM_FALLBACKS.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// Zero the counters (tests only).
pub fn reset_jit_stats() {
    COMPILED_RUNS.store(0, std::sync::atomic::Ordering::Relaxed);
    VM_FALLBACKS.store(0, std::sync::atomic::Ordering::Relaxed);
    FALLBACK_LOGGED.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "jit")]
pub(crate) fn note_compiled_run() {
    COMPILED_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn note_vm_fallback(reason: &str) {
    VM_FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if !FALLBACK_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!(
            "pyne: backend=auto: falling back to the VM for this run ({reason}); \
             further fallbacks in this process are logged once only"
        );
    }
}

/// Take the session out of the run and build the [`EvalOutput`] both the VM
/// and the compiled backend return. Shared so the two paths can never drift
/// on the trailing shape (plots/strategy/exports).
pub(crate) fn finish_session(
    session: std::rc::Rc<std::cell::RefCell<BarSession>>,
    values: Vec<Value>,
) -> EvalOutput {
    let sess = std::mem::take(&mut *session.borrow_mut());
    let strategy = matches!(&sess.library, Some(info) if info.script_type == "strategy")
        .then(|| sess.strategy.into_result());
    EvalOutput {
        values,
        plots: sess.plots,
        library: sess.library,
        exports: sess.exports,
        alerts: sess.alerts,
        alert_events: sess.alert_events,
        logs: sess.logs,
        lines: sess.lines,
        labels: sess.labels,
        tables: sess.tables,
        boxes: sess.boxes,
        polylines: sess.polylines,
        linefills: sess.linefills,
        strategy,
    }
}

/// Output of a full bar-loop run: per-bar output values plus everything a
/// host needs to consume the run: recorded plot calls (`plots`, one record
/// per call site execution, in execution order, each with its bar index), the
/// script declaration if present (`indicator`/`study`/`strategy`/`library`;
/// the field is named `library` for historical reasons and carries any of
/// them, see [`plots::LibraryInfo`]), the `export`ed names, the recorded
/// `alertcondition(...)` calls (`alerts`, one record per call, in execution
/// order — alert semantics live in the host, not here), the recorded
/// `line.*` drawing objects (`lines`, one record per `line.new`, mutated in
/// place by `set_*`/`delete` — see [`crate::eval::LineRecord`]), the recorded
/// `label.*` drawing objects (`labels`, one record per `label.new`, mutated
/// in place by `set_*`/`delete` — see [`crate::eval::LabelRecord`]), and the
/// recorded `table.*` drawing objects (`tables`, one record per `table.new`,
/// mutated in place by `set_*`/`cell`/`clear`/`delete` — see
/// [`crate::eval::TableRecord`]), and the recorded `box.*` drawing objects
/// (`boxes`, one record per `box.new`, mutated in place by `set_*`/`delete` —
/// see [`crate::eval::BoxRecord`]), plus the recorded `polyline.*` drawing
/// objects (`polylines`, one record per `polyline.new`/`polyline.copy`) and
/// `linefill.*` drawing objects (`linefills`, one record per `linefill.new`),
/// both mutated in place by their setters and `delete`.
#[derive(Debug)]
pub struct EvalOutput {
    pub values: Vec<Value>,
    pub plots: Vec<plots::PlotRecord>,
    pub library: Option<plots::LibraryInfo>,
    pub exports: Vec<plots::ExportRecord>,
    pub alerts: Vec<alerts::AlertConditionRecord>,
    /// Recorded `alert(...)` delivery events, one per executed call (per
    /// bar), in execution order. The engine never sends: the host applies
    /// the recorded `freq` and performs delivery.
    pub alert_events: Vec<host::AlertEventRecord>,
    /// Recorded `log.info`/`log.warning`/`log.error` calls, one per executed
    /// call (per bar), in execution order. The engine never writes logs.
    pub logs: Vec<host::LogRecord>,
    /// Recorded `line.*` drawing objects (one record per `line.new`), in
    /// execution order. `set_*`/`delete` mutate a record in place, so a
    /// deleted line stays in the vector with `deleted = true`.
    pub lines: Vec<lines::LineRecord>,
    /// Recorded `label.*` drawing objects (one record per `label.new`), in
    /// execution order. `set_*`/`delete` mutate a record in place, so a
    /// deleted label stays in the vector with `deleted = true`.
    pub labels: Vec<labels::LabelRecord>,
    /// Recorded `table.*` drawing objects (one record per `table.new`), in
    /// execution order. Cells live inline on the record; `table.cell`/
    /// `cell_set_*`/`clear`/`delete` mutate it in place, so a deleted table
    /// stays in the vector with `deleted = true`.
    pub tables: Vec<tables::TableRecord>,
    /// Recorded `box.*` drawing objects (one record per `box.new`), in
    /// execution order. `set_*`/`delete` mutate a record in place, so a
    /// deleted box stays in the vector with `deleted = true`.
    pub boxes: Vec<boxes::BoxRecord>,
    /// Recorded `polyline.*` drawing objects (one record per
    /// `polyline.new`), in execution order. `set_*`/`delete` mutate a record
    /// in place, so a deleted polyline stays in the vector with
    /// `deleted = true`.
    pub polylines: Vec<polylines::PolylineRecord>,
    /// Recorded `linefill.*` drawing objects (one record per
    /// `linefill.new`), in execution order. `set_color`/`delete` mutate a
    /// record in place, so a deleted linefill stays in the vector with
    /// `deleted = true`.
    pub linefills: Vec<linefills::LinefillRecord>,
    /// Strategy ledger for the run — present iff the script declared
    /// `strategy(...)`. See [`StrategyResult`].
    pub strategy: Option<StrategyResult>,
}

/// Options for the `eval_bars*` entry points.
///
/// `library_paths` are the directories searched for `import`ed libraries, in
/// order: `import ns/name/version` resolves to `<path>/ns/name/<version>.pine`
/// under the first path that has it. The default is empty, i.e. imports do
/// not resolve — callers that want libraries must set the paths explicitly.
/// (Resolution details: see the `library` module docs.)
/// `random_seed` seeds the per-run PRNG behind `math.random` (slice 19a):
/// one seed per run, default [`DEFAULT_RANDOM_SEED`]; PYNE is unseeded.
#[derive(Clone, Debug)]
pub struct EvalOptions {
    /// Directories to search for local `.pine` libraries, in priority order.
    pub library_paths: Vec<std::path::PathBuf>,
    /// Seed for the per-run PRNG behind `math.random` (slice 19a).
    ///
    /// One seed per run; the same seed produces the same `math.random`
    /// sequence for the same script and bars in both the interpreter and
    /// the IR. Defaults to [`DEFAULT_RANDOM_SEED`] so a plain run is
    /// reproducible. PYNE itself is unseeded (Python's global RNG); this
    /// engine deliberately fixes a seed instead. Set a different value for
    /// a different (still deterministic) stream.
    pub random_seed: u64,
    /// Phase 5b: per-run overrides for `input.*` defvals, keyed by the
    /// input's `title` (positional slot 1 or the `title=` kwarg). An
    /// override replaces the defval and flows through the same coercion as
    /// a literal defval. Inputs without a `title` are not sweepable.
    /// Empty by default; empty maps add one hash lookup per `input.*`
    /// call and nothing else.
    pub input_overrides: std::collections::HashMap<String, crate::sweep::InputScalar>,
    /// Which backend executes the bar loop (phase 6b). Defaults from the
    /// `PYNE_BACKEND` environment variable (`vm` | `auto` | `compiled`);
    /// unset means `vm`. An unknown value is a hard error at construction
    /// (panic in [`Default`]), never a silent fall-through to the VM.
    pub backend: Backend,
    /// Data provider for `request.*` builtins. Defaults to
    /// [`NoopRequestProvider`] (all requests resolve to `na`/empty — the
    /// engine performs no I/O itself). Hosts wire a real provider (or the
    /// `MockRequestProvider`-style test double) here. `Arc` so one provider
    /// instance can be shared across runs.
    pub request_provider: std::sync::Arc<dyn RequestProvider>,
    /// Order-flow source for `request.footprint` / `volume_row.*`. Defaults
    /// to [`DerivedFootprintProvider`], which derives deterministic rows
    /// from each chart bar's OHLCV+volume. Hosts with real order-flow data
    /// wire their own [`FootprintProvider`] here. `Arc` so one provider can
    /// be shared across runs.
    pub footprint_provider: std::sync::Arc<dyn FootprintProvider>,
}

impl Default for EvalOptions {
    fn default() -> Self {
        Self {
            library_paths: Vec::new(),
            random_seed: DEFAULT_RANDOM_SEED,
            input_overrides: std::collections::HashMap::new(),
            backend: Backend::from_env(),
            request_provider: std::sync::Arc::new(NoopRequestProvider),
            footprint_provider: std::sync::Arc::new(DerivedFootprintProvider),
        }
    }
}

impl EvalOptions {
    /// Options with no search paths (the default).
    pub fn new() -> Self {
        Self::default()
    }

    /// Options with the given search paths, in priority order.
    /// Uses the default [`DEFAULT_RANDOM_SEED`].
    pub fn with_library_paths(paths: Vec<std::path::PathBuf>) -> Self {
        EvalOptions {
            library_paths: paths,
            random_seed: DEFAULT_RANDOM_SEED,
            input_overrides: std::collections::HashMap::new(),
            backend: Backend::Vm,
            request_provider: std::sync::Arc::new(NoopRequestProvider),
            footprint_provider: std::sync::Arc::new(DerivedFootprintProvider),
        }
    }

    /// Options with a specific PRNG seed for `math.random`
    /// (see [`EvalOptions::random_seed`]).
    pub fn with_random_seed(mut self, seed: u64) -> Self {
        self.random_seed = seed;
        self
    }

    /// Options with a [`RequestProvider`] for `request.*` builtins.
    pub fn with_request_provider(mut self, provider: std::sync::Arc<dyn RequestProvider>) -> Self {
        self.request_provider = provider;
        self
    }

    /// Options with a [`FootprintProvider`] for `request.footprint`.
    pub fn with_footprint_provider(
        mut self,
        provider: std::sync::Arc<dyn FootprintProvider>,
    ) -> Self {
        self.footprint_provider = provider;
        self
    }
}

/// Run a script once per bar and return only the per-bar output values.
/// See [`eval_bars_full`] for the full output including plots and exports.
///
/// The chart timeframe defaults to `"D"` (daily); use
/// [`eval_bars_with_timeframe`] to pick another.
pub fn eval_bars(script: &Script, bars: &[Bar]) -> Result<Vec<Value>, EvalError> {
    Ok(eval_bars_full(script, bars)?.values)
}

/// [`eval_bars`] with explicit [`EvalOptions`] (library search paths).
pub fn eval_bars_with_options(
    script: &Script,
    bars: &[Bar],
    options: &EvalOptions,
) -> Result<Vec<Value>, EvalError> {
    Ok(eval_bars_full_with_options(script, bars, options)?.values)
}

/// [`eval_bars`] with an explicit chart timeframe (`timeframe.period`),
/// e.g. `"D"`, `"4H"`, `"15"`, `"1S"`, `"W"`, `"M"`. Empty/whitespace → `"D"`.
pub fn eval_bars_with_timeframe(
    script: &Script,
    bars: &[Bar],
    timeframe: &str,
) -> Result<Vec<Value>, EvalError> {
    Ok(eval_bars_full_with_timeframe(script, bars, timeframe)?.values)
}

/// [`eval_bars_with_timeframe`] with explicit [`EvalOptions`].
pub fn eval_bars_with_timeframe_and_options(
    script: &Script,
    bars: &[Bar],
    timeframe: &str,
    options: &EvalOptions,
) -> Result<Vec<Value>, EvalError> {
    Ok(eval_bars_full_with_timeframe_and_options(script, bars, timeframe, options)?.values)
}

/// Run a script once per bar, as [`eval_bars_full_with_timeframe`] with the
/// default daily chart timeframe.
pub fn eval_bars_full(script: &Script, bars: &[Bar]) -> Result<EvalOutput, EvalError> {
    eval_bars_full_with_timeframe(script, bars, "D")
}

/// [`eval_bars_full`] with explicit [`EvalOptions`] (library search paths).
pub fn eval_bars_full_with_options(
    script: &Script,
    bars: &[Bar],
    options: &EvalOptions,
) -> Result<EvalOutput, EvalError> {
    eval_bars_full_with_timeframe_and_options(script, bars, "D", options)
}

/// [`eval_bars_full`] with an explicit chart timeframe (`timeframe.period`):
/// `"D"`, `"4H"`, `"15"`, `"1S"`, `"W"`, `"M"`, … — empty/whitespace → `"D"`.
///
/// Run a script once per bar. Each bar gets a fresh environment (locals do not
/// leak across bars); `var`/`varip` declarations and the OHLCV series persist.
///
/// Returns the last statement's value per bar (`na` if none), the plot calls
/// recorded during the run, the `library(...)` declaration (if any) and the
/// registered `export`s. Series values are unboxed to their current-bar
/// floats in `values`. Any error aborts the run and carries the bar index
/// (`bar N: …`) plus the original span.
pub fn eval_bars_full_with_timeframe(
    script: &Script,
    bars: &[Bar],
    timeframe: &str,
) -> Result<EvalOutput, EvalError> {
    eval_bars_full_with_timeframe_and_options(script, bars, timeframe, &EvalOptions::default())
}

/// [`eval_bars_full_with_timeframe`] with explicit [`EvalOptions`]
/// (library search paths). Pass `EvalOptions::default()` for the historical
/// behavior (no library resolution).
pub fn eval_bars_full_with_timeframe_and_options(
    script: &Script,
    bars: &[Bar],
    timeframe: &str,
    options: &EvalOptions,
) -> Result<EvalOutput, EvalError> {
    let timeframe = normalize_timeframe(timeframe);
    let opens: Vec<f64> = bars.iter().map(|b| b.open).collect();
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();

    let session = std::rc::Rc::new(std::cell::RefCell::new(BarSession::with_seed(
        options.random_seed,
    )));
    // Request provider + chart bars for `request.*` (slice 29c).
    {
        let mut sess = session.borrow_mut();
        sess.request_provider = std::sync::Arc::clone(&options.request_provider);
        sess.footprint_provider = std::sync::Arc::clone(&options.footprint_provider);
        sess.chart_bars = Some(std::rc::Rc::new(bars.to_vec()));
    }
    // Pine derived source series (hl2/hlc3/ohlc4/hlcc4), per-bar OHLCV combos.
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
    type SeriesBuf = std::rc::Rc<std::cell::RefCell<Vec<Slot>>>;
    let derived: Vec<(&str, SeriesBuf, Vec<f64>)> = derived_cols
        .into_iter()
        .map(|(n, col)| {
            (
                n,
                std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
                col,
            )
        })
        .collect();
    // OHLCV buffers are shared with the `close`-family series values so
    // `close[1]` and derived series all index absolute bars.
    let mut ohlcv: Vec<(&str, std::rc::Rc<std::cell::RefCell<Vec<Slot>>>)> = [
        ("open", &opens),
        ("high", &highs),
        ("low", &lows),
        ("close", &closes),
        ("volume", &volumes),
    ]
    .into_iter()
    .map(|(name, col)| {
        let _ = col;
        (
            name,
            std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))),
        )
    })
    .collect();
    // `time`/`bar_index` are full-history Int series like OHLCV (slice 14a):
    // per-bar slots so `time[1]`/`bar_index[1]` read prior bars. Headless
    // mode (`Env::new`) keeps scalar `Value::Int(0)` seeds.
    let time_buf: SeriesBuf =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len())));
    let bar_index_buf: SeriesBuf =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len())));
    let intrinsic_bufs: Vec<SeriesBuf> = time_intrinsics::NAMES
        .iter()
        .map(|_| std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))))
        .collect();
    // Host columns (pynescript `host_columns.py`): resolved per bar up front
    // (aggressor gating needs the chart timeframe; bid/ask carry forward).
    let host_slots = host_columns::resolve(bars, &timeframe);
    let host_bufs: Vec<SeriesBuf> = (0..3)
        .map(|_| std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(bars.len()))))
        .collect();
    let run_now = time_intrinsics::now_secs();
    let bar_times: Vec<i64> = bars.iter().map(|b| b.time).collect();
    let import_state = std::rc::Rc::new(std::cell::RefCell::new(crate::library::ImportState::new(
        options.library_paths.clone(),
    )));
    let input_overrides = std::rc::Rc::new(options.input_overrides.clone());
    let mut out = Vec::with_capacity(bars.len());

    for (i, bar) in bars.iter().enumerate() {
        // Pad every derived-series and tracked-binding buffer up to this
        // bar (NaN = na), so a site skipped this bar reads as na and views
        // see the full prefix.
        session.borrow_mut().pad_series_sites(i);
        // Strategy: fill pending market orders at this bar's open, then
        // push the per-bar strategy series before the body runs.
        {
            let mut sess = session.borrow_mut();
            sess.strategy
                .begin_bar(i, bar.time, bar.open, bar.high, bar.low, bar.close);
        }
        let mut env = Env::new();
        env.set_random_seed(options.random_seed);
        env.set_input_overrides(std::rc::Rc::clone(&input_overrides));
        env.set_session(std::rc::Rc::clone(&session));
        env.set_import_state(std::rc::Rc::clone(&import_state));
        env.bar_meta = Some(BarMeta::new(
            i,
            bars.len(),
            &timeframe,
            if i > 0 { Some(bars[i - 1].time) } else { None },
        ));
        for ((name, buf), column) in ohlcv
            .iter_mut()
            .zip([&opens, &highs, &lows, &closes, &volumes])
        {
            buf.borrow_mut().push(Slot::Float(column[i]));
            env.define(
                name,
                Value::Series(Series::from_buf(std::rc::Rc::clone(buf))),
            );
        }
        for (name, buf, column) in &derived {
            buf.borrow_mut().push(Slot::Float(column[i]));
            env.define(
                name,
                Value::Series(Series::from_buf(std::rc::Rc::clone(buf))),
            );
        }
        time_buf.borrow_mut().push(Slot::Int(bar.time));
        bar_index_buf.borrow_mut().push(Slot::Int(i as i64));
        {
            let vals = time_intrinsics::values(i, &bar_times, run_now);
            for (buf, v) in intrinsic_bufs.iter().zip(vals) {
                buf.borrow_mut().push(Slot::Int(v));
            }
        }
        host_bufs[0].borrow_mut().push(host_slots.aggressor_side[i]);
        host_bufs[1].borrow_mut().push(host_slots.bid[i]);
        host_bufs[2].borrow_mut().push(host_slots.ask[i]);
        env.define(
            "time",
            Value::Series(Series::from_buf(std::rc::Rc::clone(&time_buf))),
        );
        env.define(
            "bar_index",
            Value::Series(Series::from_buf(std::rc::Rc::clone(&bar_index_buf))),
        );
        for (name, buf) in time_intrinsics::NAMES.iter().zip(intrinsic_bufs.iter()) {
            env.define(
                name,
                Value::Series(Series::from_buf(std::rc::Rc::clone(buf))),
            );
        }
        for (name, buf) in host_columns::HOST_COLUMN_NAMES.iter().zip(host_bufs.iter()) {
            env.define(
                name,
                Value::Series(Series::from_buf(std::rc::Rc::clone(buf))),
            );
        }

        let mut last = Value::Na;
        for stmt in &script.body {
            match eval_stmt_flow(stmt, &mut env) {
                Ok(Flow::Value(v)) => {
                    if let Some(v) = v {
                        last = v;
                    }
                }
                Ok(Flow::Break) => {
                    return Err(EvalError::at(
                        stmt.span(),
                        format!("bar {i}: break outside of a loop"),
                    ))
                }
                Ok(Flow::Continue) => {
                    return Err(EvalError::at(
                        stmt.span(),
                        format!("bar {i}: continue outside of a loop"),
                    ))
                }
                Err(e) => {
                    return Err(EvalError {
                        message: format!("bar {i}: {}", e.message),
                        span: e.span,
                    });
                }
            }
        }
        {
            let mut sess = session.borrow_mut();
            sess.strategy.end_bar(bar.close);
        }
        out.push(unbox_series(last));
    }
    let sess = std::mem::take(&mut *session.borrow_mut());
    let strategy = matches!(&sess.library, Some(info) if info.script_type == "strategy")
        .then(|| sess.strategy.into_result());
    Ok(EvalOutput {
        values: out,
        plots: sess.plots,
        library: sess.library,
        exports: sess.exports,
        alerts: sess.alerts,
        alert_events: sess.alert_events,
        logs: sess.logs,
        lines: sess.lines,
        labels: sess.labels,
        tables: sess.tables,
        boxes: sess.boxes,
        polylines: sess.polylines,
        linefills: sess.linefills,
        strategy,
    })
}

pub(crate) use alerts::call as alerts_call;
pub(crate) use boxes::{call as boxes_call, is_box_tag};
pub(crate) use chart_points::{call as chart_points_call, is_tag as is_chart_point_tag};
pub(crate) use host::{call as host_call, is_host_tag};
pub(crate) use labels::{call as labels_call, is_label_tag};
pub(crate) use linefills::{call as linefills_call, is_linefill_tag};
pub(crate) use lines::{call as lines_call, is_line_tag};
pub(crate) use plots::{call as plots_call, plot_tag, tag_is_plot};
pub(crate) use polylines::{call as polylines_call, is_polyline_tag};
pub(crate) use strategy::{call as strategy_call, member as strategy_member};
pub(crate) use ta::call_site as ta_call_site;
#[allow(unused_imports)]
pub(crate) use ta::{
    cross_step as ta_cross_step, rsi_step as ta_rsi_step, sma_step as ta_sma_step,
    smoothed_step as ta_smoothed_step, src_val as ta_src_val,
};
#[allow(unused_imports)]
pub(crate) use ta::{CrossKind as TaCrossKind, TaState};
pub(crate) use tables::{call as tables_call, is_table_tag};
