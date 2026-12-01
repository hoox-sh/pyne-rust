// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! User-defined `method` dispatch on built-in receiver types (slice 25a).
//!
//! One matcher shared by the tree-walking interpreter (`eval`) and the IR
//! VM (`ir::vm`), so both engines resolve `receiver.method(args)` the same
//! way. A `method` declaration is an ordinary `FunctionDef` with `method = 1`
//! whose first parameter is the receiver; the tag of that parameter's type
//! annotation decides which receivers it binds to.
//!
//! Rules (PYNE, with the slice-25a ruling where PYNE is silent):
//!
//! - **Tags.** `string` → "string", `int` → "int", `float` → "float",
//!   `bool` → "bool", `color` → "color", `array` / `array<float>` /
//!   `float[]` → "array" (the element type is not tracked — matching PYNE is
//!   best-effort; any array matches any array tag), a dotted UDT name → that
//!   name (case-sensitive). `array<float>` and `float[]` both collapse to the
//!   base tag `array`.
//! - **Tiers.** Exact built-in match = 3; built-in widening (int receiver →
//!   `float` parameter, `color` receiver → `string` parameter) = 2; untyped
//!   `self` = 1; anything else = no match. A typed match always beats an
//!   untyped `self`. Ties within a tier go to the later declaration
//!   (Pine redefinition semantics), like the pre-existing UDT rule.
//! - **`na` receiver.** Member access on `na` yields `na`, and calling `na`
//!   yields `na` — never an error, never a method binding.
//! - **Unknown member (PYNE divergence ruled by the card).** If *no* method
//!   with the name is declared anywhere, a built-in scalar/`color`/`array`
//!   receiver resolves the member to `na` instead of erroring — this is what
//!   lets `op.add(...)` in the StringEvaluation library run to completion
//!   (the library shadows its own import alias with a string parameter).
//!   This deliberately diverges from the card's literal "unknown method
//!   still errors"; the board ruling on this card keeps PYNE's soft-`na`.
//!   UDT receivers keep the old behavior (fall through to field lookup,
//!   then the existing `no field or method` error).
//! - **Declared, wrong receiver type** (e.g. only `int self` declared, string
//!   receiver) is a hard error with a span — never a silent `na`.
//! - Builtin namespace/member lookup is unchanged and runs before this
//!   (qualified-path rule); `array.copy` remains a bound builtin that wins
//!   over a user-defined `copy` method on arrays.
//! - Calling `na` itself yields `na` (PYNE: a non-callable callee is a
//!   soft-`na`, not an error) — the interpreter and IR both special-case a
//!   `Value::Na` callee.

use crate::ast::{Expr, FunctionDef};
use crate::eval::{Slot, Value};
use std::rc::Rc;

/// Receiver classification for method resolution. (`na` receivers never
/// reach the resolver — member access on a `na` base short-circuits to
/// `na`, like a non-callable `na` callee.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Receiver<'a> {
    /// `string` | `int` | `float` | `bool` | `color` | `array`.
    Builtin(&'a str),
    /// A UDT name (case-sensitive), borrowed from the instance.
    Named(&'a str),
}

/// Outcome of resolving `Receiver::method` against the registered methods.
pub(crate) enum MethodResolution {
    /// Best match (typed exact > widening > untyped; last registration wins
    /// ties).
    Resolved(Rc<FunctionDef>),
    /// At least one method with this name exists, but none accepts this
    /// receiver type.
    WrongType,
    /// No method with this name is declared anywhere.
    Undeclared,
}

/// Extract the receiver-type tag from a first-parameter annotation.
///
/// `array`, `array<float>` and `float[]` all yield `"array"`; `Specialize`
/// and subscripted forms keep only the base name. Returns `None` for tags we
/// cannot recognize — those parameters never match a receiver.
pub(crate) fn receiver_tag(ty: &Expr) -> Option<String> {
    match ty {
        Expr::Name(n) => Some(n.id.clone()),
        Expr::Attribute(a) => Some(a.attr.clone()),
        Expr::Specialize(s) => match s.value.as_ref() {
            Expr::Name(n) => Some(n.id.clone()),
            _ => None,
        },
        Expr::Subscript { .. } => Some("array".to_string()),
        _ => None,
    }
}

/// Tier of (receiver, parameter tag): 3 exact, 2 widening, 1 untyped handled
/// by the caller, 0 no match.
fn tag_tier(receiver: Receiver<'_>, tag: &str) -> u8 {
    let t = tag.to_ascii_lowercase();
    match receiver {
        Receiver::Named(name) => {
            if tag == name {
                3
            } else {
                0
            }
        }
        Receiver::Builtin(r) => match (r, t.as_str()) {
            ("string", "string") => 3,
            ("int", "int") => 3,
            ("int", "float") => 2, // int widens to float (PYNE score 50 < 80)
            ("float", "float") => 3,
            ("bool", "bool") => 3,
            ("color", "color") => 3,
            ("color", "string") => 2, // colors are strings in PYNE
            ("array", "array") => 3,
            _ => 0,
        },
    }
}

/// Resolve `methods` (registration order) for `receiver` + `name`.
pub(crate) fn resolve_method(
    methods: &[Rc<FunctionDef>],
    receiver: Receiver<'_>,
    name: &str,
) -> MethodResolution {
    let mut found = false;
    let mut best: Option<(u8, Rc<FunctionDef>)> = None;
    for m in methods {
        if m.name != name {
            continue;
        }
        found = true;
        let tier = match m.args.first().and_then(|p| p.r#type.as_ref()) {
            // Untyped `self` (no annotation) accepts any receiver, but
            // always loses to any typed match.
            None => 1,
            Some(ty) => match receiver_tag(ty) {
                Some(tag) => tag_tier(receiver, &tag),
                None => 0,
            },
        };
        if tier == 0 {
            continue;
        }
        match &best {
            Some((t, _)) if *t > tier => {}
            _ => best = Some((tier, m.clone())),
        }
    }
    match best {
        Some((_, m)) => MethodResolution::Resolved(m),
        None if found => MethodResolution::WrongType,
        None => MethodResolution::Undeclared,
    }
}

/// `self`-parameter tag of a method, if any (`array<float>` → `array`).
fn first_param_tag(def: &FunctionDef) -> Option<String> {
    def.args
        .first()
        .and_then(|p| p.r#type.as_ref())
        .and_then(receiver_tag)
}

/// True when the method's `self` parameter is scalar-typed
/// (`string`/`int`/`float`/`bool`/`color`). PYNE unwraps a series receiver
/// to its current scalar in exactly this case; otherwise the series itself
/// is passed through (so `data[1]`-style history works inside the callee).
pub(crate) fn first_param_is_scalar(def: &FunctionDef) -> bool {
    matches!(
        first_param_tag(def)
            .map(|t| t.to_ascii_lowercase())
            .as_deref(),
        Some("string" | "int" | "float" | "bool" | "color")
    )
}

/// The built-in type tag of a series slot, or `None` for `na` slots.
pub(crate) fn slot_rty(slot: Slot) -> Option<&'static str> {
    match slot {
        Slot::Int(_) => Some("int"),
        Slot::Float(_) => Some("float"),
        Slot::Bool(_) => Some("bool"),
        Slot::Na => None,
    }
}

/// The slot as a plain scalar value.
pub(crate) fn slot_value(slot: Slot) -> Value {
    match slot {
        Slot::Int(i) => Value::Int(i),
        Slot::Float(f) => Value::Float(f),
        Slot::Bool(b) => Value::Bool(b),
        Slot::Na => Value::Na,
    }
}

/// Outcome of resolving `receiver.attr(...)` against a built-in receiver
/// type. Shared by the interpreter and the IR VM.
pub(crate) enum BuiltinResolution {
    /// Bind the method; the value to pass as the receiver is boxed inside.
    Bound(Value),
    /// No method with this name is declared: member access yields `na`
    /// (PYNE), not an error.
    Unknown,
    /// A same-named method exists but none accepts this receiver type.
    /// Carries the ready-made, spanless error message.
    WrongType(String),
}

/// Resolve `attr` for a built-in receiver. `receiver` is the value as
/// written (a `Value::Series` for tracked scalar bindings); `series_slot`
/// is `Some(slot)` when it was a series, driving the PYNE unbox rule.
pub(crate) fn resolve_builtin_receiver(
    methods: &[Rc<FunctionDef>],
    attr: &str,
    rty: &str,
    receiver: Value,
    series_slot: Option<Slot>,
) -> BuiltinResolution {
    // Strategy trade collections are numeric series that also expose the
    // per-trade accessors: `strategy.closedtrades.entry_price(i)`. The tag
    // carries the provenance so the count stays usable as a number.
    if let Value::Series(sr) = &receiver {
        if let Some(collection) = sr.strategy_tag() {
            if let Some(tag) = crate::eval::strategy::trade_detail_tag(collection, attr) {
                return BuiltinResolution::Bound(Value::Builtin(tag));
            }
            // `strategy.opentrades.capital_held` is a plain per-bar property,
            // not an `(i)` accessor: return its own series (the aux buffer)
            // so history reads (`…capital_held[1]`) keep working.
            if collection == "opentrades" && attr == "capital_held" {
                if let Some(aux) = sr.strategy_aux() {
                    return BuiltinResolution::Bound(Value::Series(crate::eval::Series::from_buf(
                        std::rc::Rc::clone(aux),
                    )));
                }
            }
            if collection == "closedtrades" && attr == "first_index" {
                // Plain property: the list is never truncated, so the first
                // available closed trade is always index 0.
                return BuiltinResolution::Bound(Value::Int(0));
            }
        }
    }
    match resolve_method(methods, Receiver::Builtin(rty), attr) {
        MethodResolution::Resolved(def) => {
            let pass = match (series_slot, first_param_is_scalar(&def)) {
                (Some(slot), true) => slot_value(slot),
                _ => receiver,
            };
            BuiltinResolution::Bound(Value::BoundMethod(Box::new(pass), def))
        }
        MethodResolution::Undeclared => BuiltinResolution::Unknown,
        MethodResolution::WrongType => BuiltinResolution::WrongType(format!(
            "no applicable method `{attr}` for `{rty}` receiver"
        )),
    }
}
