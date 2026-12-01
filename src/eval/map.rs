// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `map.*` — Pine's key/value map value and its core builtins.
//!
//! SoT: pynescript `ast/evaluator/builtins/map.py` (the data structure) and
//! `map_evaluator.py` (the dispatch). A map is an insertion-ordered key/value
//! store with reference semantics: cloning a binding aliases the same map, and
//! `map.put`/`map.put_all`/`map.remove`/`map.clear` mutate it in place.
//! `map.copy` is the shallow escape hatch.
//!
//! Engine conventions (kept from the `array.*`/`matrix.*` families,
//! documented divergence):
//! - a non-map argument — `na` included — is a spanned hard error, where PYNE
//!   soft-returns `na` (or silently no-ops) for most members;
//! - keys are scalars: number, bool, string/color, or `na`. A series key reads
//!   its current bar. Numeric keys cross-compare like Python (`1`, `1.0` and
//!   `true` are one key); a NaN float key folds to `na` (PYNE's `None` key);
//! - an unhashable key (array, matrix, map, function, …) is a spanned hard
//!   error, matching the Python `TypeError` PYNE raises for a list/dict key;
//! - `map.new` takes no runtime arguments: the `<key, value>` type parameters
//!   are compile-time and erased (PYNE ignores runtime args; this engine names
//!   the arity violation instead);
//! - `put`/`put_all`/`clear` return `na` (Pine void); `get`/`remove` return
//!   `na` for a missing key.
//!
//! Storage is an insertion-ordered `Vec` with linear key lookup. Pine maps in
//! the corpus are small per-symbol tables and `Value` has no `Hash` impl; the
//! vector keeps Python dict iteration order for `keys`/`values` exactly.

use super::{EvalError, Value};
use crate::lexer::Span;
use std::cell::RefCell;
use std::rc::Rc;

/// Builtin members exposed under the `map` namespace, paired with their
/// `&'static str` dispatch tag. The order is the order of `call`'s match arms;
/// nothing depends on it otherwise.
pub(crate) const MEMBERS: &[(&str, &str)] = &[
    ("new", "map.new"),
    ("get", "map.get"),
    ("put", "map.put"),
    ("put_all", "map.put_all"),
    ("remove", "map.remove"),
    ("clear", "map.clear"),
    ("contains", "map.contains"),
    ("keys", "map.keys"),
    ("values", "map.values"),
    ("size", "map.size"),
    ("copy", "map.copy"),
];

/// Resolve a receiver member (`m.get`) to its builtin tag (`map.get`).
pub(crate) fn member_tag(attr: &str) -> Option<&'static str> {
    MEMBERS
        .iter()
        .find(|(name, _)| *name == attr)
        .map(|(_, tag)| *tag)
}

/// A Pine map: insertion-ordered `(key, value)` pairs.
///
/// Reference semantics live in the `Rc<RefCell<_>>` wrapper carried by
/// `Value::Map`; this type is the plain storage and the pure kernels. Keys are
/// stored normalized (`key_of`): a series key is its current scalar, a NaN
/// float key is `na`, and unhashable values never reach storage.
#[derive(Clone, Debug, Default)]
pub struct Map {
    entries: Vec<(Value, Value)>,
}

impl Map {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// Stored value for `key`, or `None`. Cross-type numeric lookup matches
    /// Python dict semantics (`get(1.0)` finds an `Int(1)` key).
    pub fn get(&self, key: &Value) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(k, _)| key_eq(k, key))
            .map(|(_, v)| v)
    }

    pub fn contains(&self, key: &Value) -> bool {
        self.entries.iter().any(|(k, _)| key_eq(k, key))
    }

    /// Snapshot of the `(key, value)` pairs in insertion order. `for … in`
    /// iterates this clone so mutating the map inside the body does not
    /// extend or reorder the loop (PYNE snapshots `list(items)` at entry).
    pub fn entries(&self) -> Vec<(Value, Value)> {
        self.entries.clone()
    }

    /// Key/value pair at `i` in insertion order (for the IR `for … in`
    /// snapshot, which keeps the map representation).
    pub fn entry(&self, i: usize) -> Option<(&Value, &Value)> {
        self.entries.get(i).map(|(k, v)| (k, v))
    }

    /// Keys in insertion order (original key values, not canonicalized).
    pub fn keys(&self) -> Vec<Value> {
        self.entries.iter().map(|(k, _)| k.clone()).collect()
    }

    /// Values in insertion order.
    pub fn values(&self) -> Vec<Value> {
        self.entries.iter().map(|(_, v)| v.clone()).collect()
    }

    /// Insert or update. An existing key keeps its original position and key
    /// object (Python dict update), only its value is replaced.
    fn put(&mut self, key: Value, value: Value) {
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| key_eq(k, &key)) {
            slot.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }

    fn put_entries(&mut self, entries: Vec<(Value, Value)>) {
        for (key, value) in entries {
            self.put(key, value);
        }
    }

    /// Remove `key` and return its prior value (Python `dict.pop`).
    fn remove(&mut self, key: &Value) -> Option<Value> {
        let idx = self.entries.iter().position(|(k, _)| key_eq(k, key))?;
        Some(self.entries.remove(idx).1)
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    /// Shallow copy (Python `dict.copy`): nested containers are aliased.
    fn copy(&self) -> Self {
        Self {
            entries: self.entries.clone(),
        }
    }
}

/// Key equality with Python dict semantics: `na` equals `na` (PYNE's `None`
/// key), numbers cross-compare across int/bool/float, and string/color
/// intercompare. Two distinct NaN floats never reach here — `key_of` folds
/// them to `na`.
fn key_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Na, Value::Na) => true,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Bool(y)) | (Value::Bool(y), Value::Int(x)) => *x == *y as i64,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => {
            super::int_f64_eq(*x, *y)
        }
        (Value::Bool(x), Value::Float(y)) | (Value::Float(y), Value::Bool(x)) => {
            super::int_f64_eq(*x as i64, *y)
        }
        (Value::Str(x), Value::Str(y))
        | (Value::Str(x), Value::Color(y))
        | (Value::Color(x), Value::Str(y))
        | (Value::Color(x), Value::Color(y)) => x == y,
        _ => false,
    }
}

/// Normalize a key argument: unwrap a series to its current scalar, fold a NaN
/// float to `na`, and reject unhashable values with a spanned error.
fn key_of(v: &Value, span: Span) -> Result<Value, EvalError> {
    match v {
        Value::Series(s) => key_of(&s.current_value(), span),
        Value::Na => Ok(Value::Na),
        Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Color(_) => Ok(v.clone()),
        Value::Float(f) if f.is_nan() => Ok(Value::Na),
        Value::Float(_) => Ok(v.clone()),
        other => Err(EvalError::at(
            span,
            format!(
                "map key must be a number, bool, string, color, or na, got {}",
                super::type_name(other)
            ),
        )),
    }
}

fn arity(what: &str, args: &[Value], min: usize, max: usize, span: Span) -> Result<(), EvalError> {
    let n = args.len();
    if n < min || n > max {
        let expected = if min == max {
            format!("exactly {min}")
        } else {
            format!("{min}–{max}")
        };
        return Err(EvalError::at(
            span,
            format!("{what} takes {expected} argument(s), got {n}"),
        ));
    }
    Ok(())
}

/// Hard-erroring map accessor (engine convention: `na` is not a map).
fn expect_map<'a>(v: &'a Value, what: &str, span: Span) -> Result<&'a Rc<RefCell<Map>>, EvalError> {
    match v {
        Value::Map(m) => Ok(m),
        other => Err(EvalError::at(
            span,
            format!("{what} expects a map, got {}", super::type_name(other)),
        )),
    }
}

fn new_map() -> Value {
    Value::Map(Rc::new(RefCell::new(Map::new())))
}

/// Dispatch a `map.*` builtin. `member` is the tag without the `map.` prefix
/// (`get`, `new`, …).
pub(crate) fn call(member: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    match member {
        "new" => {
            arity("map.new", args, 0, 0, span)?;
            Ok(new_map())
        }
        "get" => {
            arity("map.get", args, 2, 2, span)?;
            let m = expect_map(&args[0], "map.get", span)?;
            let key = key_of(&args[1], span)?;
            Ok(m.borrow().get(&key).cloned().unwrap_or(Value::Na))
        }
        "put" => {
            arity("map.put", args, 3, 3, span)?;
            let m = expect_map(&args[0], "map.put", span)?;
            let key = key_of(&args[1], span)?;
            let value = args[2].clone();
            m.borrow_mut().put(key, value);
            Ok(Value::Na)
        }
        "put_all" => {
            arity("map.put_all", args, 2, 2, span)?;
            let target = expect_map(&args[0], "map.put_all", span)?;
            let source = expect_map(&args[1], "map.put_all", span)?;
            // Snapshot first: `map.put_all(m, m)` must not hold a shared
            // borrow while the target is mutated.
            let entries = source.borrow().entries.clone();
            target.borrow_mut().put_entries(entries);
            Ok(Value::Na)
        }
        "remove" => {
            arity("map.remove", args, 2, 2, span)?;
            let m = expect_map(&args[0], "map.remove", span)?;
            let key = key_of(&args[1], span)?;
            Ok(m.borrow_mut().remove(&key).unwrap_or(Value::Na))
        }
        "clear" => {
            arity("map.clear", args, 1, 1, span)?;
            let m = expect_map(&args[0], "map.clear", span)?;
            m.borrow_mut().clear();
            Ok(Value::Na)
        }
        "contains" => {
            arity("map.contains", args, 2, 2, span)?;
            let m = expect_map(&args[0], "map.contains", span)?;
            let key = key_of(&args[1], span)?;
            Ok(Value::Bool(m.borrow().contains(&key)))
        }
        "keys" => {
            arity("map.keys", args, 1, 1, span)?;
            let m = expect_map(&args[0], "map.keys", span)?;
            let keys = m.borrow().keys();
            Ok(Value::Array(Rc::new(RefCell::new(keys))))
        }
        "values" => {
            arity("map.values", args, 1, 1, span)?;
            let m = expect_map(&args[0], "map.values", span)?;
            let values = m.borrow().values();
            Ok(Value::Array(Rc::new(RefCell::new(values))))
        }
        "size" => {
            arity("map.size", args, 1, 1, span)?;
            let m = expect_map(&args[0], "map.size", span)?;
            Ok(Value::Int(m.borrow().size() as i64))
        }
        "copy" => {
            arity("map.copy", args, 1, 1, span)?;
            let m = expect_map(&args[0], "map.copy", span)?;
            let out = m.borrow().copy();
            Ok(Value::Map(Rc::new(RefCell::new(out))))
        }
        other => Err(EvalError::at(
            span,
            format!("unknown map builtin `map.{other}`"),
        )),
    }
}
