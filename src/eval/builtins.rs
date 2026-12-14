// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Pure scalar builtins (slice 4d): `math.*`, `str.*`, `na`, `nz`, `input.*`.
//!
//! Semantics follow PYNE's `NodeLiteralEvaluator` (probed via `literal_eval`):
//!
//! - Numbers are computed in f64; `na` arguments propagate as `na`.
//! - Slice 19a — `math.random()` → `[0, 1)`, `math.random(max)` → `[0, max)`,
//!   `math.random(min, max)` → `[min, max)`. PYNE delegates to Python's
//!   unseeded `random`; this engine runs one SplitMix64 stream per run
//!   (`EvalOptions::random_seed`, default `DEFAULT_RANDOM_SEED`) shared by
//!   the interpreter and the IR, so runs are reproducible. `na` args
//!   propagate without consuming the stream; >2 args is an arity error.
//!   `min > max` is tolerated (same interpolation as `random.uniform`).
//! - Slice 28a — `math.sin`/`math.cos`/`math.atan`/`math.asin`/`math.acos`
//!   (trig + inverse trig, SoT `math` entries in `builtins/numeric.py`, all
//!   `_math_unary`): NaN results (e.g. `asin`/`acos` outside `[-1, 1]`) map to
//!   `na` like every other domain error here; `math.atan` is total
//!   (`±∞ → ±π/2`). `sin`/`cos` were pulled in because the 001 dependency
//!   chain (`MathComplexCore`, `MathComplexOperator`) calls them.
//! - Arity violations raise `EvalError` with a span (PYNE raises too).
//! - A value of the wrong kind where a number is required (e.g. an
//!   unparseable string) raises `EvalError` too — PYNE absorbs these as `na`,
//!   a documented divergence (Pine statically rejects the program instead).
//! - Numeric strings coerce (`math.abs("5") == 5.0`), matching PYNE.
//! - Domain errors (`log(0)`, `sqrt(-1)`, `pow(0, -1)`…) yield `na`.
//!   PYNE's `pow` raises instead; we normalize to `na` (documented).
//! - `input.*` returns the declared default untouched (headless: no UI).
//!   Named args are merged into positional slots per PYNE's `_KWARG_ORDER`
//!   (`defval`, `title`, `minval`, `maxval`, `step`, …); unknown named args
//!   are dropped silently and positional wins on conflict — mirroring PYNE's
//!   `_merge_via_kwarg_order`. Non-`defval` slots are UI metadata and are
//!   accepted but ignored (headless). A missing `defval` yields the built-in
//!   per-kind default.
//!   - `input.time`: the defval unchanged, except an integral float is
//!     tightened to `int` (PYNE `isinstance(raw, float) and raw == int(raw)`).
//!     Default `0`. `input.timeframe`: `str(defval)` (Python spelling), default `""`.
//! - Constant namespaces (slice 7c): `format.*`, `currency.*`, `color.*` and
//!   `strategy.*` (declaration kwargs / enum sentinels; no order API).
//! - Slice 7g — plot-family constant namespaces: `plot.style_*` (value is the
//!   `style_*` wire tag, e.g. `style_circles`), `hline.style_solid|dashed|dotted`
//!   (PYNE has no `hline.style_line`/`style_stepline`), `shape.*` and
//!   `location.*` (values are the member name). Unknown members error with the
//!   supported list.
//! - Slice 7h — `size.*` (v6 text/marker size): `size.auto` is the string
//!   `"auto"`; `size.tiny`/`small`/`normal`/`large`/`huge` are the ints
//!   8/10/12/16/20 (PYNE `_MATH_CONSTANTS`; v6 sizes are point sizes, `int`).
//!   Unknown members error with the supported list.
//! - Slice 7i — `text.*` (v6 text alignment constants for `textalign`):
//!   `text.align_left`/`align_center`/`align_right`/`align_top`/`align_bottom`,
//!   values are the member name (PYNE `_MATH_CONSTANTS`, the suffix after the
//!   first dot). `text.formatting.*` is not seeded yet (nested namespace).
//! - Slice 7k — `display.*` (v6 display bitfield, PYNE `base.py`): `none`=0,
//!   `pane`=1, `data_window`=2, `price_scale`=4, `status_line`=8, `all`=15.
//!   Integers, so `display.pane + display.data_window` adds the bits.
//! - Slice 7k — `alertcondition` resolves from a bare name like `plot`; the
//!   call itself lives in `alerts.rs` and only records (no alert runtime).
//! - Slice 10a — `timestamp` resolves from a bare name like `plot`; the call
//!   lives in `timestamp.rs` (components + string forms, UTC, epoch seconds —
//!   not PYNE's milliseconds; see that module's docs for the full delta list).
//!   - `format` is a closed set: `mintick`, `price`, `volume`, `percent`,
//!     `inherit`, each evaluating to its own name (PYNE `_MATH_CONSTANTS`;
//!     `inherit` is a compiler-only fold in PYNE, kept for corpus parity).
//!     Anything else is an error.
//!   - `currency.*` is an OPEN set: `currency.<name>` → `"<name>"` for any
//!     member name (PYNE's compiler folds `currency.X` to `"X"` via `_STUB_NS`;
//!     its evaluator leaves it `na`). We follow the compiler arm so
//!     declaration kwargs round-trip (`currency=currency.USD` → `"USD"`).
//!     PYNE defines no closed currency list; none was invented here.
//!   - `color` holds the Pine v6 named colors (`_NAMED_COLORS`, lowercase
//!     hex) plus the `color.new` / `color.rgb` builders. Opaque colors
//!     print as `#rrggbb`, translucent ones as `#rrggbbaa` (8-digit);
//!     PYNE always prints 8. Comparisons are byte-wise in this engine.
//!   - `strategy.*` holds declaration sentinels as strings (`long`/`short`,
//!     `fixed`, `percent_of_equity`, `oca.*`, `direction.*`,
//!     `commission.percent|cash_per_order|cash_per_contract`,
//!     `avg_price_*`). `strategy.cash` is the sentinel string `"cash"` here;
//!     PYNE returns a `_pine_qty_type`-tagged free-cash float, but there is
//!     no strategy runtime in this engine, so a string sentinel is recorded.
//!     PYNE's `strategy.commission.cash` does not exist (only
//!     `cash_per_order`/`cash_per_contract` are defined).
//! - Slice 7d — `syminfo.*` returns PYNE's *headless* defaults. PYNE has two
//!   backends and they disagree on three members; this port follows the
//!   interpreter (the same `ast` evaluator this engine mirrors) wherever it
//!   defines a value, and falls back to the compiler stubs where it does
//!   not: `session` is `"regular"` (the interpreter's `Syminfo` host-class
//!   default; the compiler stub says `"0930-1600"`), and `period` `"1D"`,
//!   `basecurrency` `"USD"` and `volumetype` `"base"` exist only as compiler
//!   stubs (`_syminfo_compile_expr`). Chart-identity members are the
//!   interpreter's default host (`Runtime(symbol="AAPL")`): `ticker`,
//!   `tickerid`, `root` and `name` are `"AAPL"`, `prefix` is `""` (no
//!   exchange prefix). `mintick`/`tick_size` are `0.01`, `pointvalue` `1.0`,
//!   `currency` `"USD"`, `type` `"stock"`, `timezone` `"UTC"`, `description`
//!   `"Apple Inc."`, `strategy_type` `"long"`, `isin` `""`, `current_contract`
//!   `na` (Python `None`), `main_tickerid` `"UNKNOWN"` (flat context key) and
//!   `mincontract` `1`. PYNE's `session.istrading` does not exist in either
//!   backend — it is not exposed here. Members without a headless value in
//!   either backend (`pricescale`, `minmove`, `target_price_*`, …) are not
//!   exposed either; anything outside the supported set is an error listing
//!   the supported members. Nothing here invents market data.
//! - Typed `array.new_<T>` constructors (slice 7f) dispatch to the same
//!   handler as PYNE's `array.new*` family (`_builtin_array_new_empty` in
//!   `pynescript/ast/evaluator/builtins/arrays.py`). All typed fills default
//!   to `na` when `initial` is omitted — the SoT has no per-type defaults:
//!   `initial = args[1] if len(args) > 1 else None` / `return [initial] * size`.
//!   Size parsing is shared with `array.new`: fractional sizes truncate, an
//!   na size yields an empty array (as does an omitted/zero size), and a
//!   negative size is an error (PYNE's evaluator silently returns `[]` for a
//!   bad size — this engine keeps its long-standing strict error for
//!   negative sizes only). When the size is na or zero, `initial` is not
//!   validated. Otherwise `initial` is validated per element type (na
//!   accepted for all kinds; a `Series` initial is stored as-is, like
//!   `array.push`). The CamelCase
//!   spellings (`array.newfloat` …) are accepted like PYNE; drawing-typed
//!   constructors (`array.new_label`, …) stay unknown-member errors because
//!   this engine has no drawing-object model. `int` is never accepted as
//!   `color`, and `int` initial for `new_bool` is rejected; `float`→`int`
//!   initials truncate like `int_arg`.
//! - Slice 24a — global scalar casts `int(x)`/`float(x)`/`bool(x)` (SoT
//!   `numeric.py` `_builtin_int`/`_builtin_float`/`_builtin_bool`): a Series
//!   argument reads the current bar; `int` truncates toward zero (NaN/±inf→na),
//!   bool→0/1, strings go through `float()` with any failure→na (never
//!   errors); `float` raises a spanned `Cannot convert '<s>' to float` on a
//!   bad string (PYNE parity — the only cast that can raise); `bool` never
//!   returns na (na→false, NaN→true, str→true iff lowercased ∈
//!   {true,yes,1}); other values fall back to Python truthiness (arrays by
//!   emptiness, everything else true). Non-finite floats cast to `na` for
//!   `int` (PYNE's `OverflowError` on infinite strings is not representable
//!   here). Arity 1; named args rejected. PYNE `_SITE_B` resolution applies:
//!   a user function wins over these builtins; a non-function binding loses.
//! - Slice 23a — array statistics (`array.covariance`, `array.stdev`,
//!   `array.median`, `array.mode`) mirror SoT `arrays.py`: na elements are
//!   skipped; `biased` defaults to true (population); `covariance` accepts
//!   the legacy non-bool third argument as a trailing-window length.
//!   `mode` counts raw elements (ties → first encountered) and does not
//!   coerce to numbers; `median`/`covariance` use the shared numeric filter
//!   (bools → 0/1, numeric strings parse); `stdev` keeps ints/floats only
//!   (bools excluded), keeping NaN floats like the SoT. Series elements are
//!   snapshotted to their current slot for the numeric filters; `stdev`
//!   excludes them, as the SoT does.
//! - Nothing here mutates state; these are all pure functions.

use super::args::{arity, bind_positional, p, OptKind, ParamSpec};
use super::{Env, EvalError, Value};
use crate::lexer::Span;

/// Coercion for numeric positions. `Ok(None)` = `na` (propagate);
/// `Err(_)` = non-coercible value (divergence from PYNE, see module docs).
fn num_arg(v: &Value, what: &str, span: Span) -> Result<Option<f64>, EvalError> {
    match v {
        Value::Na => Ok(None),
        Value::Series(sr) => Ok(Some(sr.current())),
        Value::Int(i) => Ok(Some(*i as f64)),
        Value::Float(f) => Ok(Some(*f)),
        Value::Bool(b) => Ok(Some(*b as i64 as f64)),
        Value::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) => Ok(Some(f)),
            Err(_) => Err(EvalError::at(
                span,
                format!("{what}: expected a number, got string {s:?}"),
            )),
            // numeric strings coerce; anything else is an error (divergence)
        },
        other => Err(EvalError::at(
            span,
            format!("{what}: expected a number, got {}", super::type_name(other)),
        )),
    }
}

/// Collect all-numeric args; any `na` → `None` (caller returns `na`).
fn all_nums(name: &str, args: &[Value], span: Span) -> Result<Option<Vec<f64>>, EvalError> {
    let mut out = Vec::with_capacity(args.len());
    for v in args {
        match num_arg(v, name, span)? {
            None => return Ok(None),
            Some(n) => out.push(n),
        }
    }
    Ok(Some(out))
}

fn str_arg(v: &Value, what: &str, span: Span) -> Result<Option<String>, EvalError> {
    match v {
        Value::Na => Ok(None),
        Value::Str(s) => Ok(Some(s.to_string())),
        Value::Color(s) => Ok(Some(s.to_string())),
        Value::Int(i) => Ok(Some(i.to_string())),
        Value::Float(f) => Ok(Some(crate::ast::py_repr_float(*f))),
        Value::Bool(b) => Ok(Some(if *b { "true" } else { "false" }.to_string())),
        Value::Series(sr) => Ok(Some(crate::ast::py_repr_float(sr.current()))),
        other => Err(EvalError::at(
            span,
            format!("{what}: expected a string, got {}", super::type_name(other)),
        )),
    }
}

/// SoT `_coerce_str_arg` (strings.py): `na` → `""`, non-strings via Python
/// `str()` (bool → `"True"`/`"False"`, everything else stringified or, for
/// series, the current bar's value). Never errors — the replace family
/// soft-coerces instead of rejecting, like PYNE.
fn replace_str_arg(v: &Value) -> String {
    match v {
        Value::Na => String::new(),
        other => str_of_value(other),
    }
}

fn int_arg(v: &Value, what: &str, span: Span) -> Result<Option<i64>, EvalError> {
    match v {
        Value::Na => Ok(None),
        Value::Series(sr) => Ok(Some(sr.current().trunc() as i64)),
        Value::Int(i) => Ok(Some(*i)),
        Value::Bool(b) => Ok(Some(*b as i64)),
        Value::Float(f) if f.is_nan() => Ok(None), // na propagates (PYNE: int(na) raises → na)
        Value::Float(f) => Ok(Some(f.trunc() as i64)),
        other => Err(EvalError::at(
            span,
            format!(
                "{what}: expected an integer, got {}",
                super::type_name(other)
            ),
        )),
    }
}

// ─────────────────────── global scalar casts (slice 24a) ───────────────
//
// SoT: pynescript `numeric.py` (`_builtin_int` / `_builtin_float` /
// `_builtin_bool`). All three read a Series argument's *current bar* (like
// every scalar builtin here) and take exactly one argument; named args are
// rejected downstream by `call_builtin_named` (neither tag has a spec
// table). Non-finite floats cast to `na` (PYNE raises `OverflowError` on
// `int(float("inf"))`, which is not representable here; `na` is the
// nearest lossless answer and keeps the casts total).

/// Unwrap a Series argument to this bar's scalar (`na` if the bar is `na`).
fn cast_scalar(v: &Value) -> Value {
    match v {
        Value::Series(sr) => sr.current_value(),
        other => other.clone(),
    }
}

/// `int(x)` — na→na; bool→0/1; int→itself; float→truncate toward zero
/// (NaN/inf→na); str→`int(float(s))` with any failure→na (never errors);
/// anything else→na.
fn cast_int(v: &Value) -> Value {
    match cast_scalar(v) {
        Value::Na => Value::Na,
        Value::Int(i) => Value::Int(i),
        Value::Bool(b) => Value::Int(b as i64),
        Value::Float(f) => {
            if f.is_finite() {
                Value::Int(f.trunc() as i64)
            } else {
                Value::Na
            }
        }
        Value::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) if f.is_finite() => Value::Int(f.trunc() as i64),
            _ => Value::Na,
        },
        _ => Value::Na,
    }
}

/// `float(x)` — na→na; float→itself; bool/int→float; str→`float(s)`,
/// failure raises a spanned `Cannot convert '<s>' to float` error;
/// anything else→na.
fn cast_float(v: &Value, span: Span) -> Result<Value, EvalError> {
    match cast_scalar(v) {
        Value::Na => Ok(Value::Na),
        Value::Float(f) => Ok(Value::Float(f)),
        Value::Bool(b) => Ok(Value::Float(if b { 1.0 } else { 0.0 })),
        Value::Int(i) => Ok(Value::Float(i as f64)),
        Value::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) => Ok(Value::Float(f)),
            Err(_) => Err(EvalError::at(
                span,
                format!("Cannot convert '{s}' to float"),
            )),
        },
        _ => Ok(Value::Na),
    }
}

/// `bool(x)` — na→false; bool→itself; int/float→Python truthiness
/// (non-zero/NaN→true); str/color→true iff the lowercase text is
/// `true`/`yes`/`1`; anything else follows Python truthiness (non-empty
/// array → true; everything else → true, matching Python's default).
fn cast_bool(v: &Value) -> Value {
    match cast_scalar(v) {
        Value::Na => Value::Bool(false),
        Value::Bool(b) => Value::Bool(b),
        Value::Int(i) => Value::Bool(i != 0),
        // NaN != 0.0 is true, matching Python `bool(float('nan'))`.
        Value::Float(f) => Value::Bool(f != 0.0),
        Value::Str(s) | Value::Color(s) => {
            Value::Bool(matches!(s.to_lowercase().as_str(), "true" | "yes" | "1"))
        }
        Value::Array(a) => Value::Bool(!a.borrow().is_empty()),
        _ => Value::Bool(true),
    }
}

/// `string(x)` (Pine v6 bare cast). SoT: PYNE `numeric.py`
/// `_builtin_string` and the compiler's `pine_string`:
///
/// - `na` / a NaN float → `"na"` (the compiler's `pine_string`; the
///   interpreter's `str(nan)` would say `"nan"` — we follow the compiler,
///   which is also Pine v6's documented `string(na) == "na"`).
/// - `bool` → lowercase `"true"` / `"false"` (not Python's `True`).
/// - `str` → itself; `color` → its hex text.
/// - `int` → decimal; `float` → Python `repr` (so `1.0` stays `"1.0"`).
///
/// Distinct from `str.tostring`, which keeps Python's `str()` spelling
/// (`"True"`, `"NaN"`).
fn cast_string(v: &Value) -> Value {
    match cast_scalar(v) {
        Value::Na => Value::Str(std::rc::Rc::from("na")),
        Value::Bool(b) => Value::Str(std::rc::Rc::from(if b { "true" } else { "false" })),
        Value::Str(s) | Value::Color(s) => Value::Str(s),
        Value::Int(i) => Value::Str(std::rc::Rc::from(i.to_string())),
        Value::Float(f) => {
            if f.is_nan() {
                Value::Str(std::rc::Rc::from("na"))
            } else {
                Value::Str(std::rc::Rc::from(crate::ast::py_repr_float(f)))
            }
        }
        other => Value::Str(std::rc::Rc::from(str_of_value(&other))),
    }
}

/// Python `round(x, ndigits)` semantics: round-half-to-even applied to the
/// *exact* binary value (implemented via Rust's correctly-rounded `{:.*}`
/// formatter, which rounds half-to-even on the exact value). A multiply-then-
/// round approach is wrong (2.675 * 100 == 267.5 exactly in f64, which would
/// tie-to-even up to 268).
fn round_to(x: f64, digits: i64) -> f64 {
    if digits >= 0 {
        let s = format!("{:.*}", digits as usize, x);
        s.parse().unwrap_or(x)
    } else {
        // rare path: negative precision rounds to tens/hundreds/...
        let p = 10f64.powi((-digits) as i32);
        (x / p).round_ties_even() * p
    }
}

/// `str.tostring` without a format argument: Python `str(value)` semantics.
fn str_of_value(v: &Value) -> String {
    match v {
        Value::Na => "NaN".to_string(), // PYNE parity
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Bool(true) => "True".to_string(), // PYNE parity (not "true")
        Value::Bool(false) => "False".to_string(),
        Value::Str(s) | Value::Color(s) => s.to_string(),
        Value::Function(f) => format!("<function {}>", f.name),
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(str_of_value).collect();
            format!("[{}]", inner.join(", "))
        }
        // PYNE `Matrix.__repr__` / `Map.__repr__`.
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
        Value::Series(sr) => crate::ast::py_repr_float(sr.current()),
        Value::Namespace(ns) => format!("<namespace {ns}>"),
        Value::Builtin(tag) => format!("<builtin {tag}>"),
        Value::BoundBuiltin(def) => format!("<builtin {}>", def.name),
        Value::Type(t) => format!("<type {}>", t.name),
        Value::Object(o) => o.borrow().to_display(),
        Value::BoundMethod(o, m) => format!("<method {}.{}>", crate::eval::type_name(o), m.name),
        Value::Library(m) => format!("<library {m}>"),
        Value::LibraryFn(f) => format!("<function {}>", f.name),
    }
}

/// `str.tonumber(source)` — SoT `_builtin_str_tonumber`
/// (pynescript `builtins/strings.py`): parse the source as a float, or `na`
/// when it is not parseable. Never raises.
///
/// - `na` → `na`. A `Series` argument reads its current bar (the engine's
///   scalar-builtin rule), so `str.tonumber(series_of_str)` works.
/// - `bool` → `1.0`/`0.0` (PYNE `float(int(v))`); `int` → its float value;
///   `float` → itself, except NaN → `na` (PYNE's `value != value` check);
///   `inf` passes through (PYNE `float('inf')` → `inf`, matching here).
/// - Anything else goes through Python `str(value)` first ([`str_of_value`],
///   which cannot fail, so PYNE's `try/except` around `str(value)` collapses
///   to the same parse attempt), then parses.
/// - The string is trimmed (PYNE `str.strip()`); empty → `na`. `float()`
///   formats accepted (see [`py_float_parse`]): signs, fraction, exponent,
///   `inf`/`infinity`/`nan` (case-insensitive), PEP 515 underscores between
///   digits. Unicode Nd digits are NOT supported (documented divergence).
///
/// Return type is always `Float`/`na`; the caller (`call sites`) wraps the
/// result in a `Series` when any argument was a series.
fn str_tonumber(v: &Value) -> Value {
    match cast_scalar(v) {
        Value::Na => Value::Na,
        Value::Bool(b) => Value::Float(if b { 1.0 } else { 0.0 }),
        Value::Int(i) => Value::Float(i as f64),
        Value::Float(f) => {
            if f.is_nan() {
                Value::Na
            } else {
                Value::Float(f)
            }
        }
        Value::Str(s) => tonumber_parse(&s),
        other => tonumber_parse(&str_of_value(&other)),
    }
}

/// Parse an already-trimmed string as a Python `float`. Returns `None` on
/// any format violation (→ `na` for the caller).
fn tonumber_parse(s: &str) -> Value {
    let t = s.trim();
    if t.is_empty() {
        return Value::Na;
    }
    match py_float_parse(t) {
        Some(f) => Value::Float(f),
        None => Value::Na,
    }
}

/// Python `float(s)` on a trimmed, non-empty string.
///
/// Rust's `f64::from_str` already covers signs, fraction, exponent,
/// case-insensitive `inf`/`infinity`/`nan`, and overflow-to-`inf` — all the
/// same as CPython. The one gap closed here, before parsing, is PEP 515
/// underscores (`1_000.5`, `1e1_0`), legal only between two digits.
/// Unicode Nd digits are NOT supported (documented divergence); anything
/// else is rejected, matching CPython's `ValueError`.
fn py_float_parse(s: &str) -> Option<f64> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
            let next_digit = i + 1 < chars.len() && chars[i + 1].is_ascii_digit();
            if !prev_digit || !next_digit {
                return None;
            }
            continue;
        }
        out.push(c);
    }
    out.parse::<f64>().ok()
}

/// `str.tostring(value, format)` — Pine pattern subset: `#` optional digit,
/// `0` required digit, optional `.`, grouping `,`, trailing `%`, and the
/// keywords `percent`/`mintick`/`price`/`volume`. Anything else falls back to
/// the unformatted string (documented).
fn pine_format(value: f64, fmt: &str) -> Option<String> {
    if value.is_nan() {
        return Some("NaN".to_string());
    }
    let mut pat = fmt.trim().to_string();
    let lowered = pat.to_lowercase();
    match lowered.as_str() {
        "percent" => pat = "0.00%".to_string(),
        "mintick" | "price" => pat = "#.##########".to_string(),
        "volume" => pat = "#,###".to_string(),
        "inherit" => return None,
        _ => {}
    }
    let mut suffix = "";
    if let Some(p) = pat.strip_suffix('%') {
        suffix = "%";
        pat = p.to_string();
    }
    if pat.is_empty() || !pat.chars().all(|c| matches!(c, '#' | '0' | '.' | ',')) {
        return None; // not a Pine number pattern
    }
    if pat.matches('.').count() > 1 {
        return None;
    }
    let grouping = pat.contains(',');
    let pat = pat.replace(',', "");
    let (int_pat, frac_pat) = match pat.find('.') {
        Some(i) => (&pat[..i], &pat[i + 1..]),
        None => (pat.as_str(), ""),
    };
    let frac_digits = frac_pat.chars().filter(|c| matches!(c, '#' | '0')).count();
    let frac_required = frac_pat.chars().filter(|c| *c == '0').count();
    let int_required = int_pat.chars().filter(|c| *c == '0').count();

    let neg = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let rounded = round_to(abs, frac_digits as i64);
    let neg = neg && rounded != 0.0; // "-0.00" prints as "0.00" (PYNE)
    let mut body = if frac_digits > 0 {
        format!("{:.*}", frac_digits, rounded)
    } else {
        format!("{}", rounded as i64)
    };
    // trim optional trailing fraction digits (keep >= frac_required)
    if frac_digits > 0 && frac_required < frac_digits {
        if let Some((int_s, frac_s)) = body.split_once('.') {
            let trimmed = frac_s.trim_end_matches('0');
            if trimmed.len() >= frac_required {
                body = if trimmed.is_empty() {
                    int_s.to_string()
                } else {
                    format!("{int_s}.{trimmed}")
                };
            } else {
                body = format!("{int_s}.{:0<width$}", trimmed, width = frac_required);
            }
        }
    }
    // integer part: group and pad required leading zeros
    let (int_s, frac_s) = match body.split_once('.') {
        Some((i, f)) => (i.to_string(), format!(".{f}")),
        None => (body.clone(), String::new()),
    };
    let stripped = int_s.trim_start_matches('0').to_string();
    let stripped = if stripped.is_empty() {
        "0".to_string()
    } else {
        stripped
    };
    let grouped = if grouping {
        group_thousands(&stripped)
    } else {
        stripped
    };
    let pad = int_required.saturating_sub(grouped.replace(',', "").len());
    let body = format!("{}{}{}", "0".repeat(pad), grouped, frac_s);
    Some(format!("{}{}{}", if neg { "-" } else { "" }, body, suffix))
}

fn group_thousands(int_part: &str) -> String {
    let digits: Vec<char> = int_part.chars().collect();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    if out.is_empty() {
        "0".to_string()
    } else {
        out
    }
}

/// Python `str.split()` with no argument splits on runs of whitespace where
/// whitespace is Unicode White_Space plus the four ASCII information
/// separators U+001C..U+001F (which `str.split()` treats as whitespace and
/// Rust's `char::is_whitespace` does not). Leading/trailing runs and empty
/// pieces are dropped via the `filter` at the call site.
fn is_python_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// SoT `_replace_nth` (strings.py):
/// - `occurrence < 0` → `source` unchanged (never an error);
/// - empty `needle` → insert at the `occurrence`-th code-point boundary
///   (`0..=len`); `occurrence > len(source)` (in code points) → `source` unchanged;
/// - otherwise replace the `occurrence`-th (0-based) match; no such match →
///   `source` unchanged.
fn replace_nth(haystack: &str, needle: &str, replacement: &str, occurrence: i64) -> String {
    if occurrence < 0 {
        return haystack.to_string();
    }
    if needle.is_empty() {
        let n_chars = haystack.chars().count();
        if occurrence as usize > n_chars {
            return haystack.to_string();
        }
        let byte_idx = haystack
            .char_indices()
            .nth(occurrence as usize)
            .map(|(i, _)| i)
            .unwrap_or(haystack.len()); // occurrence == len → insert at the end
        let mut out = String::with_capacity(haystack.len() + replacement.len());
        out.push_str(&haystack[..byte_idx]);
        out.push_str(replacement);
        out.push_str(&haystack[byte_idx..]);
        return out;
    }
    let mut count: i64 = 0;
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        if count == occurrence {
            let mut out = String::with_capacity(haystack.len() + replacement.len());
            out.push_str(&haystack[..idx]);
            out.push_str(replacement);
            out.push_str(&haystack[idx + needle.len()..]);
            return out;
        }
        count += 1;
        start = idx + needle.len();
    }
    haystack.to_string()
}

/// The members of `syminfo.*` this engine exposes, with their headless
/// (default-host) values. Anything outside this table is an error — never a
/// silent `na`. Values and their provenance:
///
/// - Interpreter host (`runtime/host.py` `Syminfo` seeded with the default
///   symbol `"AAPL"`): `ticker`/`tickerid`/`root`/`name` = `AAPL`,
///   `prefix` = `""` (no exchange prefix in the default symbol), `timezone`
///   = `"UTC"`, `mintick`/`tick_size` = 0.01, `pointvalue` = 1.0,
///   `currency` = `"USD"`, `type` = `"stock"`, `session` = `"regular"`,
///   `description` = `"Apple Inc."`, `strategy_type` = `"long"`,
///   `mincontract` = 1, `isin` = `""`, `current_contract` = na.
/// - Flat context keys (`ast/evaluator/base.py`): `main_tickerid` =
///   `"UNKNOWN"`.
/// - Compiler stubs only (`compiler.py` `_syminfo_compile_expr`) — the
///   interpreter has no attribute for these: `basecurrency` = `"USD"`,
///   `period` = `"1D"`, `volumetype` = `"base"`.
///
/// Anything else errors with the supported list. PYNE's own headless host
/// soft-returns na for unknown attributes; this engine hard-errors instead,
/// matching its other namespace errors (`barstate`, `timeframe`, `format`,
/// …). `session.istrading` does not exist in PYNE (not in the host class,
/// not in the compiler stubs) and is deliberately not invented.
pub(crate) enum SyminfoDefault {
    Str(&'static str),
    Float(f64),
    Int(i64),
    Na,
}

impl SyminfoDefault {
    fn to_value(&self) -> Value {
        match self {
            SyminfoDefault::Str(s) => Value::Str(std::rc::Rc::from((*s).to_string())),
            SyminfoDefault::Float(f) => Value::Float(*f),
            SyminfoDefault::Int(i) => Value::Int(*i),
            SyminfoDefault::Na => Value::Na,
        }
    }
}

pub(crate) const SYMINFO_MEMBERS: &[(&str, SyminfoDefault)] = &[
    ("ticker", SyminfoDefault::Str("AAPL")),
    ("tickerid", SyminfoDefault::Str("AAPL")),
    ("root", SyminfoDefault::Str("AAPL")),
    ("name", SyminfoDefault::Str("AAPL")),
    ("prefix", SyminfoDefault::Str("")),
    ("timezone", SyminfoDefault::Str("UTC")),
    ("mintick", SyminfoDefault::Float(0.01)),
    ("tick_size", SyminfoDefault::Float(0.01)),
    ("pointvalue", SyminfoDefault::Float(1.0)),
    ("currency", SyminfoDefault::Str("USD")),
    ("type", SyminfoDefault::Str("stock")),
    ("session", SyminfoDefault::Str("regular")),
    ("description", SyminfoDefault::Str("Apple Inc.")),
    ("strategy_type", SyminfoDefault::Str("long")),
    ("mincontract", SyminfoDefault::Int(1)),
    ("isin", SyminfoDefault::Str("")),
    ("current_contract", SyminfoDefault::Na),
    ("main_tickerid", SyminfoDefault::Str("UNKNOWN")),
    ("basecurrency", SyminfoDefault::Str("USD")),
    ("period", SyminfoDefault::Str("1D")),
    ("volumetype", SyminfoDefault::Str("base")),
];

fn syminfo_member(member: &str, span: Span) -> Result<Value, EvalError> {
    if let Some((_, v)) = SYMINFO_MEMBERS.iter().find(|(n, _)| *n == member) {
        return Ok(v.to_value());
    }
    let supported = SYMINFO_MEMBERS
        .iter()
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(", ");
    Err(EvalError::at(
        span,
        format!("unknown member `syminfo.{member}` (supported: {supported})"),
    ))
}

/// Python `str(v)` over the value shapes this engine can hold. Used for
/// `input.timeframe` (PYNE does `str(defval)`); `Na` maps to Python's
/// `str(None)`.
fn python_str(v: &Value) -> String {
    match v {
        Value::Na => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::ast::py_repr_float(*f),
        Value::Str(s) | Value::Color(s) => s.to_string(),
        other => str_of_value(other),
    }
}

/// Pine v6 `ticker.*` constructors (`pynescript/.../builtins/ticker.py`).
/// They are pure symbol-string builders: `HA(sym)`, `KAGI(sym,short)`,
/// `LB(sym,reversal)`, `PF(...)`, `RENKO(sym,boxsize)`.
fn ticker_constructor(tag: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    let name = tag.strip_prefix("ticker.").unwrap_or(tag);
    if args.is_empty() {
        return Err(EvalError::at(
            span,
            format!("ticker.{name} requires a symbol argument"),
        ));
    }
    let sym = str_of_value(&args[0]);
    let out = match name {
        "heikinashi" => {
            arity("ticker.heikinashi", args, 1, 1, span)?;
            format!("HA({sym})")
        }
        "kagi" => {
            arity("ticker.kagi", args, 1, 3, span)?;
            let short = args
                .get(1)
                .map(python_str)
                .unwrap_or_else(|| "3.0".to_string());
            format!("KAGI({sym},{short})")
        }
        "linebreak" => {
            arity("ticker.linebreak", args, 1, 2, span)?;
            let reversal = args
                .get(1)
                .map(python_str)
                .unwrap_or_else(|| "3".to_string());
            format!("LB({sym},{reversal})")
        }
        "renko" => {
            arity("ticker.renko", args, 1, 3, span)?;
            let boxsize = args
                .get(1)
                .map(python_str)
                .unwrap_or_else(|| "1.0".to_string());
            format!("RENKO({sym},{boxsize})")
        }
        "pointfigure" => {
            arity("ticker.pointfigure", args, 1, 5, span)?;
            // Fallback boxsize: the args[1]-derived value in the numeric
            // branch, 1.0 in the source branch (PYNE param default).
            // args[3] overrides it in BOTH branches.
            let mut boxsize = 1.0_f64;
            let mut source: Option<String> = None;
            let mut style: Option<String> = None;
            let mut reversal: Option<i64> = None;
            if let Some(arg1) = args.get(1) {
                let is_source = match arg1 {
                    Value::Str(s) => {
                        const PNF_SOURCES: &[&str] = &[
                            "hl", "close", "open", "high", "low", "hlc3", "ohlc4", "hlcc4", "oc2",
                            "h", "l", "o", "c",
                        ];
                        PNF_SOURCES.contains(&s.to_lowercase().as_str())
                            || s.parse::<f64>().is_err()
                    }
                    _ => false,
                };
                if is_source {
                    source = Some(str_of_value(arg1));
                } else {
                    boxsize = match arg1 {
                        Value::Int(i) => *i as f64,
                        Value::Float(f) => *f,
                        Value::Str(s) => s.parse::<f64>().unwrap_or(1.0),
                        _ => 1.0,
                    };
                }
            }
            // Shared slot mapping (PYNE: `param` overrides boxsize, and
            // reversal is honored, in both branches). `na` in an optional
            // slot means "absent".
            if let Some(s) = args.get(2) {
                if !matches!(s, Value::Na) {
                    style = Some(str_of_value(s));
                }
            }
            if let Some(v) = args.get(3) {
                if !matches!(v, Value::Na) {
                    boxsize = pnf_number_arg(v, "boxsize", span)?;
                }
            }
            if let Some(v) = args.get(4) {
                if !matches!(v, Value::Na) {
                    let f = pnf_number_arg(v, "reversal", span)?;
                    reversal = Some(f as i64); // trunc toward zero
                }
            }
            let mut parts = vec![sym, python_str(&Value::Float(boxsize))];
            if let Some(s) = source {
                parts.push(s);
            }
            if let Some(s) = style {
                parts.push(s);
            }
            if let Some(r) = reversal {
                parts.push(r.to_string());
            }
            format!("PF({})", parts.join(","))
        }
        _ => unreachable!("ticker_constructor called with {tag}"),
    };
    Ok(Value::Str(std::rc::Rc::from(out)))
}

/// Shared coercion for the `pointfigure` numeric slots (`boxsize`,
/// `reversal`): `Int`/`Float`/`Bool` map to `f64`; a `Str` must parse as
/// `f64` (else a spanned error); any other type is a spanned error.
/// Non-finite results are a spanned error too — they would truncate to a
/// meaningless `reversal` and print as `nan`/`inf` in the symbol string.
/// `na` is handled by the caller (it means "absent" there).
fn pnf_number_arg(v: &Value, name: &str, span: Span) -> Result<f64, EvalError> {
    let f = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Str(s) => s.trim().parse::<f64>().map_err(|_| {
            EvalError::at(
                span,
                format!("ticker.pointfigure: `{name}` must be a number, got {s:?}"),
            )
        })?,
        other => {
            return Err(EvalError::at(
                span,
                format!(
                    "ticker.pointfigure: `{name}` must be a number, got {}",
                    crate::eval::type_name(other)
                ),
            ));
        }
    };
    if !f.is_finite() {
        return Err(EvalError::at(
            span,
            format!(
                "ticker.pointfigure: `{name}` must be a finite number, got {}",
                python_str(&Value::Float(f))
            ),
        ));
    }
    Ok(f)
}

/// A `ticker.*` symbol argument. PYNE stores a `TickerInfo` whose `str()` is
/// the symbol; this engine keeps only that string, so session/adjustment
/// metadata collapses away. `na` reads as an omitted (`None`) argument.
fn ticker_symbol_arg(v: &Value) -> String {
    match v {
        Value::Na => String::new(),
        other => str_of_value(other),
    }
}

/// PYNE `ticker.new` / `ticker.modify` / `ticker.inherit` /
/// `ticker.standard`: symbol-string builders. Session and adjustment are
/// accepted (and ignored) because the engine has no metadata carrier.
fn ticker_meta(tag: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    let name = tag.strip_prefix("ticker.").unwrap_or(tag);
    let out = match name {
        // ticker.new(prefix, ticker[, session[, adjustment]])
        // One argument is the full-symbol shorthand.
        "new" => {
            arity("ticker.new", args, 0, 4, span)?;
            let prefix = args
                .first()
                .map(ticker_symbol_arg)
                .unwrap_or_default()
                .trim()
                .to_string();
            let ticker = args
                .get(1)
                .map(ticker_symbol_arg)
                .unwrap_or_default()
                .trim()
                .to_string();
            if !prefix.is_empty() && !ticker.is_empty() {
                format!("{prefix}:{ticker}")
            } else if !ticker.is_empty() {
                ticker
            } else {
                prefix
            }
        }
        // ticker.modify(tickerid, symbol?, session?, adjustment?): a `na`
        // replacement keeps the original symbol.
        "modify" => {
            arity("ticker.modify", args, 1, 4, span)?;
            let base = ticker_symbol_arg(&args[0]);
            match args.get(1) {
                Some(v) if !matches!(v, Value::Na) => ticker_symbol_arg(v),
                _ => base,
            }
        }
        // ticker.inherit(symbol) | ticker.inherit(from, symbol). With two
        // arguments the second wins unless it is `na`/empty.
        "inherit" => {
            arity("ticker.inherit", args, 0, 2, span)?;
            match args.get(1) {
                Some(v) => {
                    let target = ticker_symbol_arg(v);
                    if target.is_empty() {
                        args.first().map(ticker_symbol_arg).unwrap_or_default()
                    } else {
                        target
                    }
                }
                None => args.first().map(ticker_symbol_arg).unwrap_or_default(),
            }
        }
        // ticker.standard(symbol?): zero args means "the chart symbol", which
        // the host fills; the engine's placeholder is the empty string.
        "standard" => {
            arity("ticker.standard", args, 0, 1, span)?;
            args.first().map(ticker_symbol_arg).unwrap_or_default()
        }
        _ => unreachable!("ticker_meta called with {tag}"),
    };
    Ok(Value::Str(std::rc::Rc::from(out)))
}

// ── interned `ns.member` builtin tags ──────────────────────────────────────
// `Value::Builtin` carries a `&'static str`. Build the table once per
// namespace instead of leaking a fresh string per call (this used to be one
// 6-ish byte heap allocation per `ta.*` resolution — once per bar on hot
// paths). Leaks are bounded: one string per listed member, ever.
pub(crate) const TA_FNS: &[&str] = crate::eval::ta::TA_MEMBERS;
pub(crate) const LINE_FNS: &[&str] = &[
    "new",
    "delete",
    "copy",
    "all",
    "fill",
    "set_first_point",
    "set_second_point",
    "set_x1",
    "set_y1",
    "set_x2",
    "set_y2",
    "set_xy1",
    "set_xy2",
    "set_extend",
    "set_xloc",
    "set_color",
    "set_width",
    "set_style",
    "get_x1",
    "get_y1",
    "get_x2",
    "get_y2",
    "get_price",
];
pub(crate) const LABEL_FNS: &[&str] = &[
    "new",
    "delete",
    "copy",
    "all",
    "set_point",
    "set_xy",
    "set_x",
    "set_y",
    "set_text",
    "set_textcolor",
    "set_color",
    "set_style",
    "set_size",
    "set_text_size",
    "set_textalign",
    "set_text_halign",
    "set_text_valign",
    "set_text_font_family",
    "set_text_formatting",
    "set_tooltip",
    "set_xloc",
    "set_yloc",
    "set_border_color",
    "set_border_width",
    "set_border_style",
    "get_x",
    "get_y",
    "get_text",
];
pub(crate) const TABLE_FNS: &[&str] = &[
    "new",
    "delete",
    "all",
    "merge_cells",
    "cell",
    "clear",
    "cell_set_text",
    "cell_set_text_color",
    "cell_set_bgcolor",
    "cell_set_border_color",
    "cell_set_border_width",
    "cell_set_width",
    "cell_set_height",
    "cell_set_text_halign",
    "cell_set_text_valign",
    "cell_set_text_size",
    "cell_set_text_font_family",
    "cell_set_text_formatting",
    "cell_set_tooltip",
    "cell_get_text",
    "set_position",
    "set_bgcolor",
    "set_border_color",
    "set_border_width",
    "set_frame_color",
    "set_frame_width",
];
/// The `box.*` surface implemented by [`super::boxes`] (first batch).
pub(crate) const BOX_FNS: &[&str] = &[
    "new",
    "delete",
    "copy",
    "all",
    "get_left",
    "get_top",
    "get_right",
    "get_bottom",
    "set_left",
    "set_top",
    "set_right",
    "set_bottom",
    "set_bgcolor",
    "set_border_color",
    "set_border_width",
    "set_border_style",
    "set_extend",
    "set_xloc",
    "set_closed",
    "set_lefttop",
    "set_rightbottom",
    "set_top_left_point",
    "set_bottom_right_point",
    "set_text",
    "set_text_color",
    "set_text_font_family",
    "set_text_halign",
    "set_text_valign",
    "set_text_size",
    "set_text_formatting",
    "set_text_wrap",
];
/// The `polyline.*` surface implemented by [`super::polylines`].
pub(crate) const POLYLINE_FNS: &[&str] = &[
    "new",
    "delete",
    "copy",
    "all",
    "get_points",
    "set_points",
    "set_closed",
    "set_curved",
    "set_fill_color",
    "set_force_overlay",
    "set_line_color",
    "set_line_style",
    "set_line_width",
    "set_xloc",
];
/// The `linefill.*` surface implemented by [`super::linefills`].
pub(crate) const LINEFILL_FNS: &[&str] = &[
    "new",
    "delete",
    "set_color",
    "get_line1",
    "get_line2",
    "all",
];
/// The `chart.point.*` surface implemented by [`super::chart_points`].
pub(crate) const CHART_POINT_FNS: &[&str] = &["new", "now", "from_index", "from_time", "copy"];

/// `size.*` members (PYNE `_MATH_CONSTANTS`, v6 text sizes). Used by both the
/// resolver and the membership predicate.
/// `aggressor.*` members (PYNE Nov-2026 aggressor detection). Values:
/// `aggressor.buy` = 1, `aggressor.sell` = 2 (Nov-2026 Pine surface).
pub(crate) const AGGRESSOR_MEMBERS: &[&str] = &["buy", "sell"];
pub(crate) const SIZE_MEMBERS: &[&str] = &["auto", "tiny", "small", "normal", "large", "huge"];
/// `display.*` bitfield members (PYNE `base.py`; none=0 … all=15).
pub(crate) const DISPLAY_MEMBERS: &[&str] = &[
    "none",
    "pane",
    "data_window",
    "price_scale",
    "status_line",
    "all",
];
/// `xloc.*` members (PYNE `base.py`).
pub(crate) const XLOC_MEMBERS: &[&str] = &["bar_index", "bar_time"];
/// `yloc.*` members (PYNE `base.py`).
pub(crate) const YLOC_MEMBERS: &[&str] = &["price", "abovebar", "belowbar"];
/// `extend.*` members (PYNE `base.py`).
pub(crate) const EXTEND_MEMBERS: &[&str] = &["none", "left", "right", "both"];
/// `ticker.*` constructor names (Pine v6).
pub(crate) const TICKER_MEMBERS: &[&str] = &[
    "heikinashi",
    "inherit",
    "kagi",
    "linebreak",
    "modify",
    "new",
    "pointfigure",
    "renko",
    "standard",
];
/// `format.*` members (PYNE `_MATH_CONSTANTS`; `inherit` has no evaluator
/// constant but the corpus uses it).
pub(crate) const FORMAT_MEMBERS: &[&str] = &["mintick", "price", "volume", "percent", "inherit"];
/// `color.*` function-style members (the named colors live in `NAMED_COLORS`).
pub(crate) const COLOR_FNS: &[&str] = &["new", "rgb", "r", "g", "b", "t", "from_gradient"];
/// `alert.freq_*` members.
pub(crate) const ALERT_MEMBERS: &[&str] =
    &["freq_all", "freq_once_per_bar", "freq_once_per_bar_close"];
/// `strategy.<decl>` declaration-kwarg sentinels (PYNE `strategy_constants.py`:
/// name sentinels plus the three nested declaration namespaces).
pub(crate) const STRATEGY_DECL_MEMBERS: &[&str] = &[
    "long",
    "short",
    "cash",
    "fixed",
    "percent_of_equity",
    "avg_price_stock",
    "avg_price_futures",
    "avg_price_inverse",
    "oca",
    "direction",
    "commission",
];
/// `strategy.oca.*` members.
pub(crate) const STRATEGY_OCA_MEMBERS: &[&str] = &["none", "cancel", "reduce"];
/// `strategy.direction.*` members.
pub(crate) const STRATEGY_DIRECTION_MEMBERS: &[&str] = &["long", "short", "all"];
/// `strategy.commission.*` members.
pub(crate) const STRATEGY_COMMISSION_MEMBERS: &[&str] =
    &["percent", "cash_per_order", "cash_per_contract"];
/// The `chart` namespace's only member (`chart.point` namespace).
pub(crate) const CHART_MEMBERS: &[&str] = &["point"];
/// The `runtime` namespace's only member.
pub(crate) const RUNTIME_MEMBERS: &[&str] = &["error"];
/// The members of the nested `array.new_chart` namespace.
pub(crate) const ARRAY_NEW_CHART_MEMBERS: &[&str] = &["point"];

pub(crate) const PLOT_STYLE: &[&str] = &[
    "style_line",
    "style_linebr",
    "style_stepline",
    "style_steplinebr",
    "style_stepline_diamond",
    "style_histogram",
    "style_columns",
    "style_cross",
    "style_area",
    "style_areabr",
    "style_circles",
];

pub(crate) const HLINE_STYLE: &[(&str, &str)] = &[
    ("style_solid", "solid"),
    ("style_dashed", "dashed"),
    ("style_dotted", "dotted"),
];

pub(crate) const SHAPES: &[&str] = &[
    "arrowup",
    "arrowdown",
    "circle",
    "cross",
    "diamond",
    "flag",
    "labelup",
    "labeldown",
    "square",
    "triangleup",
    "triangledown",
    "xcross",
];

pub(crate) const LOCATIONS: &[&str] = &["abovebar", "belowbar", "top", "bottom", "absolute"];

pub(crate) const TEXT_ALIGN: &[&str] = &[
    "align_left",
    "align_center",
    "align_right",
    "align_top",
    "align_bottom",
];

pub(crate) const POSITIONS: &[&str] = &[
    "top_left",
    "top_center",
    "top_right",
    "middle_left",
    "middle_center",
    "middle_right",
    "bottom_left",
    "bottom_center",
    "bottom_right",
];

pub(crate) const LINE_STYLE: &[(&str, &str)] = &[
    ("style_solid", "solid"),
    ("style_dashed", "dashed"),
    ("style_dotted", "dotted"),
    ("style_arrow_left", "arrow_left"),
    ("style_arrow_right", "arrow_right"),
];

pub(crate) const LABEL_STYLE: &[(&str, &str)] = &[
    ("style_label_up", "label_up"),
    ("style_label_down", "label_down"),
    ("style_label_left", "label_left"),
    ("style_label_right", "label_right"),
    ("style_label_center", "label_center"),
    ("style_none", "none"),
    ("style_xcross", "xcross"),
    ("style_cross", "cross"),
    ("style_circle", "circle"),
    ("style_square", "square"),
    ("style_diamond", "diamond"),
    ("style_flag", "flag"),
    ("style_arrowup", "arrowup"),
    ("style_arrowdown", "arrowdown"),
];

pub(crate) const LOG_FNS: &[&str] = &["info", "warning", "error"];

pub(crate) const REQUEST_MEMBERS: &[&str] = &[
    "security",
    "security_lower_tf",
    "dividends",
    "earnings",
    "splits",
    "financial",
    "quandl",
    "economic",
    "currency_rate",
    "seed",
    "footprint",
];

/// Non-allocating membership probe for `namespace_member` — the backing for
/// [`super::namespace_member_known`]. Consults the *same* tables the resolver
/// uses; builds no strings. Every arm mirrors the corresponding arm of
/// [`namespace_member`] exactly (unknown namespaces yield `false`, matching
/// the resolver's fall-through to `Err`).
pub(crate) fn member_known(ns: &str, member: &str) -> bool {
    match ns {
        "math" => MATH_FNS.contains(&member) || MATH_CONSTS.iter().any(|(n, _)| *n == member),
        "str" => STR_FNS.contains(&member),
        "input" => INPUT_FNS.contains(&member),
        "array" => member == "new_chart" || ARRAY_FNS.contains(&member),
        "array.new_chart" => ARRAY_NEW_CHART_MEMBERS.contains(&member),
        "matrix" => super::matrix::MEMBERS.iter().any(|(m, _)| *m == member),
        "map" => super::map::MEMBERS.iter().any(|(m, _)| *m == member),
        "ta" => TA_FNS.contains(&member),
        "ticker" => TICKER_MEMBERS.contains(&member),
        "format" => FORMAT_MEMBERS.contains(&member),
        // PYNE defines no closed currency set (the compiler folds
        // `currency.X` to the string "X"); every member resolves.
        "currency" => true,
        "syminfo" => SYMINFO_MEMBERS.iter().any(|(n, _)| *n == member),
        "color" => COLOR_FNS.contains(&member) || NAMED_COLORS.iter().any(|(n, _)| *n == member),
        "strategy" => STRATEGY_DECL_MEMBERS.contains(&member),
        "strategy.oca" => STRATEGY_OCA_MEMBERS.contains(&member),
        "strategy.direction" => STRATEGY_DIRECTION_MEMBERS.contains(&member),
        "strategy.commission" => STRATEGY_COMMISSION_MEMBERS.contains(&member),
        "strategy.risk" => super::strategy::RISK_MEMBERS.contains(&member),
        "plot" => {
            PLOT_STYLE.contains(&member) || crate::eval::plots::linestyle_constant(member).is_some()
        }
        "hline" => HLINE_STYLE.iter().any(|(n, _)| *n == member),
        "shape" => SHAPES.contains(&member),
        "location" => LOCATIONS.contains(&member),
        "size" => SIZE_MEMBERS.contains(&member),
        "text" => TEXT_ALIGN.contains(&member),
        "display" => DISPLAY_MEMBERS.contains(&member),
        "xloc" => XLOC_MEMBERS.contains(&member),
        "yloc" => YLOC_MEMBERS.contains(&member),
        "position" => POSITIONS.contains(&member),
        "aggressor" => AGGRESSOR_MEMBERS.contains(&member),
        "extend" => EXTEND_MEMBERS.contains(&member),
        "line" => LINE_FNS.contains(&member) || LINE_STYLE.iter().any(|(n, _)| *n == member),
        "label" => LABEL_FNS.contains(&member) || LABEL_STYLE.iter().any(|(n, _)| *n == member),
        "table" => TABLE_FNS.contains(&member),
        "box" => BOX_FNS.contains(&member),
        "polyline" => POLYLINE_FNS.contains(&member),
        "chart" => CHART_MEMBERS.contains(&member),
        "chart.point" => CHART_POINT_FNS.contains(&member),
        "linefill" => LINEFILL_FNS.contains(&member),
        "runtime" => RUNTIME_MEMBERS.contains(&member),
        "alert" => ALERT_MEMBERS.contains(&member),
        "log" => LOG_FNS.contains(&member),
        "footprint" => super::host::FOOTPRINT_MEMBERS.contains(&member),
        "volume_row" => super::host::VOLUME_ROW_MEMBERS.contains(&member),
        "request" => REQUEST_MEMBERS.contains(&member),
        _ => false,
    }
}

pub(crate) const MATH_FNS: &[&str] = &[
    "abs",
    "max",
    "min",
    "avg",
    "sum",
    "round",
    "floor",
    "ceil",
    "sign",
    "sqrt",
    "pow",
    "log",
    "log10",
    "exp",
    "sin",
    "cos",
    "atan",
    "asin",
    "acos",
    "todegrees",
    "toradians",
    "random",
    "tan",
    "isfinite",
    "round_to_mintick",
];
pub(crate) const MATH_CONSTS: &[(&str, f64)] = &[
    ("pi", std::f64::consts::PI),
    ("e", std::f64::consts::E),
    ("phi", std::f64::consts::GOLDEN_RATIO),
    ("rphi", 0.618_033_988_749_894_8),
];
pub(crate) const STR_FNS: &[&str] = &[
    "tostring",
    "length",
    "contains",
    "startswith",
    "endswith",
    "upper",
    "lower",
    "replace",
    "replace_all",
    "substring",
    "format",
    "split",
    "tonumber",
    "trim",
    "repeat",
    "pos",
    "join",
    "format_time",
    "match",
];
pub(crate) const INPUT_FNS: &[&str] = &[
    "int",
    "float",
    "price",
    "bool",
    "string",
    "symbol",
    "session",
    "text_area",
    "enum",
    "color",
    "source",
    "time",
    "timeframe",
];
// Scalar typed constructors (`array.new_float` …), the drawing/object
// typed constructors (`array.new_line` …; 38c) plus the CamelCase
// spellings PYNE accepts (`array.newfloat` …). `array.new<chart.point>`
// is the nested `array.new_chart` namespace, resolved separately below.
pub(crate) const ARRAY_FNS: &[&str] = &[
    "new",
    "from",
    "size",
    "get",
    "set",
    "push",
    "pop",
    "shift",
    "unshift",
    "join",
    "clear",
    "remove",
    "insert",
    "copy",
    "sum",
    "avg",
    "min",
    "max",
    "covariance",
    "stdev",
    "median",
    "mode",
    "sort",
    "sort_indices",
    "indexof",
    "lastindexof",
    "includes",
    "slice",
    "fill",
    "concat",
    "first",
    "last",
    "reverse",
    "percentrank",
    "percentile_linear_interpolation",
    "binary_search",
    "binary_search_leftmost",
    "binary_search_rightmost",
    "percentile_nearest_rank",
    "abs",
    "every",
    "some",
    "standardize",
    "range",
    "variance",
    "new_float",
    "new_int",
    "new_bool",
    "new_string",
    "new_color",
    "new_line",
    "new_box",
    "new_label",
    "new_table",
    "new_linefill",
    "new_polyline",
    "newfloat",
    "newint",
    "newbool",
    "newstring",
    "newcolor",
    "newline",
    "newbox",
    "newlabel",
    "newtable",
    "newlinefill",
    "newpolyline",
];

/// `"{ns}.{member}"` as `&'static str`, interned once per member. `members`
/// is the namespace's member list; returns `None` for unlisted members.
fn interned_tag(
    ns: &str,
    members: &'static [&'static str],
    table: &'static std::sync::OnceLock<Vec<&'static str>>,
    member: &str,
) -> Option<&'static str> {
    let idx = members.iter().position(|m| *m == member)?;
    let tags = table.get_or_init(|| {
        members
            .iter()
            .map(|m| Box::leak(format!("{ns}.{m}").into_boxed_str()) as &'static str)
            .collect()
    });
    Some(tags[idx])
}

/// Interns a compile-time constant string: one `Rc<str>` allocation per
/// distinct literal per thread, ever. Namespace constant members are
/// re-evaluated every bar, so the naive `Rc::from(lit.to_string())` form
/// allocated twice per bar.
pub(crate) fn intern_const(s: &'static str) -> std::rc::Rc<str> {
    thread_local! {
        static POOL: std::cell::RefCell<std::collections::HashMap<&'static str, std::rc::Rc<str>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    POOL.with(|pool| {
        if let Some(rc) = pool.borrow().get(s) {
            return rc.clone();
        }
        let rc: std::rc::Rc<str> = std::rc::Rc::from(s);
        pool.borrow_mut().insert(s, rc.clone());
        rc
    })
}

pub fn namespace_member(ns: &str, member: &str, span: Span) -> Result<Value, EvalError> {
    match ns {
        "math" => {
            if let Some((_, v)) = MATH_CONSTS.iter().find(|(n, _)| *n == member) {
                return Ok(Value::Float(*v));
            }
            if MATH_FNS.contains(&member) {
                return Ok(Value::Builtin(builtin_tag("math", member)));
            }
        }
        "str" if STR_FNS.contains(&member) => {
            return Ok(Value::Builtin(builtin_tag("str", member)));
        }
        "input" if INPUT_FNS.contains(&member) => {
            return Ok(Value::Builtin(builtin_tag("input", member)));
        }
        "array" => {
            // `array.new<chart.point>` surfaces as the nested namespace
            // `array.new_chart`; its only member is `point`.
            if member == "new_chart" {
                return Ok(Value::Namespace("array.new_chart"));
            }
            if ARRAY_FNS.contains(&member) {
                return Ok(Value::Builtin(builtin_tag("array", member)));
            }
        }
        "array.new_chart" if ARRAY_NEW_CHART_MEMBERS.contains(&member) => {
            return Ok(Value::Builtin("array.new_chart.point"));
        }
        "matrix" => {
            if let Some((_, tag)) = super::matrix::MEMBERS.iter().find(|(m, _)| *m == member) {
                return Ok(Value::Builtin(tag));
            }
        }
        "map" => {
            if let Some((_, tag)) = super::map::MEMBERS.iter().find(|(m, _)| *m == member) {
                return Ok(Value::Builtin(tag));
            }
        }
        "ta" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("ta", TA_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
        }
        // PYNE Nov 2026 aggressor constants: `aggressor.buy` = 1,
        // `aggressor.sell` = 2 (plain ints, not builtins).
        "aggressor" => {
            if AGGRESSOR_MEMBERS.contains(&member) {
                return Ok(Value::Int(if member == "buy" { 1 } else { 2 }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `aggressor.{member}` (supported: {})",
                    AGGRESSOR_MEMBERS.join(", ")
                ),
            ));
        }
        // Pine v6 ticker constructors are pure symbol-string builders.
        "ticker" => {
            if TICKER_MEMBERS.contains(&member) {
                return Ok(Value::Builtin(match member {
                    "heikinashi" => "ticker.heikinashi",
                    "inherit" => "ticker.inherit",
                    "kagi" => "ticker.kagi",
                    "linebreak" => "ticker.linebreak",
                    "modify" => "ticker.modify",
                    "new" => "ticker.new",
                    "pointfigure" => "ticker.pointfigure",
                    "renko" => "ticker.renko",
                    "standard" => "ticker.standard",
                    _ => unreachable!("TICKER_MEMBERS and ticker arm are out of sync: {member}"),
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `ticker.{member}` (supported: {})",
                    TICKER_MEMBERS.join(", ")
                ),
            ));
        }
        // ── constant namespaces (slice 7c) ──
        // PYNE `_MATH_CONSTANTS`: format.* map to their member name as a
        // string. `inherit` has no evaluator constant (compiler-only) but the
        // corpus uses it; the compiler folds it to "inherit", so we do too.
        "format" => {
            if !FORMAT_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `format.{member}` (supported: {})",
                        FORMAT_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
        }
        // PYNE defines no closed currency set: the compiler folds
        // `currency.X` to the string "X" (`_STUB_NS` in compiler.py), and the
        // evaluator leaves it na. We follow the compiler arm (values like
        // "USD" survive intact into declaration kwargs). Open set on purpose —
        // no invented list.
        "currency" => return Ok(Value::Str(std::rc::Rc::from(member.to_string()))),
        // syminfo.*: PYNE headless host defaults (see SYMINFO_MEMBERS). The
        // interpreter backends disagree on `session`/`period`; this engine
        // follows the interpreter for `session` and the compiler stubs for
        // the three members it lacks (documented on the table).
        "syminfo" => return syminfo_member(member, span),
        // PYNE `_NAMED_COLORS` (Pine v6 named colors) + color.new/color.rgb.
        "color" => {
            if let Some((_, hex)) = NAMED_COLORS.iter().find(|(n, _)| *n == member) {
                return Ok(Value::Color(std::rc::Rc::from((*hex).to_string())));
            }
            if COLOR_FNS.contains(&member) {
                return Ok(Value::Builtin(match member {
                    "new" => "color.new",
                    "rgb" => "color.rgb",
                    "r" => "color.r",
                    "g" => "color.g",
                    "b" => "color.b",
                    "t" => "color.t",
                    "from_gradient" => "color.from_gradient",
                    _ => unreachable!("COLOR_FNS and color arm are out of sync: {member}"),
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `color.{member}` (supported: {}, {})",
                    NAMED_COLORS
                        .iter()
                        .map(|(n, _)| *n)
                        .collect::<Vec<_>>()
                        .join(", "),
                    COLOR_FNS.join(", ")
                ),
            ));
        }
        // PYNE `strategy_constants.py`: declaration-kwarg sentinels. No
        // strategy order/close/entry API here — constants only.
        "strategy" => {
            // PYNE registers `strategy.cash` as the free-cash series
            // (dual-tagged for default_qty_type matching); with no
            // strategy runtime in this engine we surface the sentinel
            // string the strategy normalizer stores. Documented.
            if STRATEGY_DECL_MEMBERS.contains(&member) {
                return Ok(match member {
                    "oca" => Value::Namespace("strategy.oca"),
                    "direction" => Value::Namespace("strategy.direction"),
                    "commission" => Value::Namespace("strategy.commission"),
                    "avg_price_stock" => Value::Str(crate::eval::builtins::intern_const("stock")),
                    "avg_price_futures" => {
                        Value::Str(crate::eval::builtins::intern_const("futures"))
                    }
                    "avg_price_inverse" => {
                        Value::Str(crate::eval::builtins::intern_const("inverse"))
                    }
                    "long" => Value::Str(crate::eval::builtins::intern_const("long")),
                    "short" => Value::Str(crate::eval::builtins::intern_const("short")),
                    "cash" => Value::Str(crate::eval::builtins::intern_const("cash")),
                    "fixed" => Value::Str(crate::eval::builtins::intern_const("fixed")),
                    "percent_of_equity" => {
                        Value::Str(crate::eval::builtins::intern_const("percent_of_equity"))
                    }
                    _ => unreachable!(
                        "STRATEGY_DECL_MEMBERS and strategy arm are out of sync: {member}"
                    ),
                });
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `strategy.{member}` (supported: long, short, cash, fixed, percent_of_equity, avg_price_stock, avg_price_futures, avg_price_inverse, oca.*, direction.*, commission.*)"
                ),
            ));
        }
        "strategy.oca" => {
            if STRATEGY_OCA_MEMBERS.contains(&member) {
                return Ok(Value::Str(match member {
                    "none" => crate::eval::builtins::intern_const("none"),
                    "cancel" => crate::eval::builtins::intern_const("cancel"),
                    "reduce" => crate::eval::builtins::intern_const("reduce"),
                    _ => unreachable!(
                        "STRATEGY_OCA_MEMBERS and strategy.oca arm are out of sync: {member}"
                    ),
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `strategy.oca.{member}` (supported: {})",
                    STRATEGY_OCA_MEMBERS.join(", ")
                ),
            ));
        }
        "strategy.direction" => {
            if STRATEGY_DIRECTION_MEMBERS.contains(&member) {
                return Ok(Value::Str(match member {
                    "long" => crate::eval::builtins::intern_const("long"),
                    "short" => crate::eval::builtins::intern_const("short"),
                    "all" => crate::eval::builtins::intern_const("all"),
                    _ => unreachable!("STRATEGY_DIRECTION_MEMBERS and strategy.direction arm are out of sync: {member}"),
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `strategy.direction.{member}` (supported: {})",
                    STRATEGY_DIRECTION_MEMBERS.join(", ")
                ),
            ));
        }
        "strategy.commission" => {
            // PYNE has cash_per_order / cash_per_contract (no `.cash`).
            if STRATEGY_COMMISSION_MEMBERS.contains(&member) {
                return Ok(Value::Str(match member {
                    "percent" => crate::eval::builtins::intern_const("percent"),
                    "cash_per_order" => crate::eval::builtins::intern_const("cash_per_order"),
                    "cash_per_contract" => crate::eval::builtins::intern_const("cash_per_contract"),
                    _ => unreachable!("STRATEGY_COMMISSION_MEMBERS and strategy.commission arm are out of sync: {member}"),
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `strategy.commission.{member}` (supported: {})",
                    STRATEGY_COMMISSION_MEMBERS.join(", ")
                ),
            ));
        }
        // PYNE `_plotting_builtin_map` (PlottingFunctionsMixin): the
        // plot.style_* constants resolve to the `style_*` wire tags the
        // compiler's `_coerce_folded_attr` keeps as-is on the wire, and
        // plot.linestyle_* to the `linestyle_*` names (`PlotStyle`).
        "plot" => {
            if PLOT_STYLE.contains(&member) {
                return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
            }
            if let Some(v) = crate::eval::plots::linestyle_constant(member) {
                return Ok(Value::Str(std::rc::Rc::from(v)));
            }
            let mut supported: Vec<&str> = PLOT_STYLE.to_vec();
            supported.extend_from_slice(crate::eval::plots::LINESTYLE_CONSTANTS);
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `plot.{member}` (supported: {})",
                    supported.join(", ")
                ),
            ));
        }
        // PYNE `_MATH_CONSTANTS`: hline.style_* are the plain dash-style
        // names (no prefix). PYNE defines no style_line/style_stepline here.
        "hline" => {
            if let Some((_, v)) = HLINE_STYLE.iter().find(|(n, _)| *n == member) {
                return Ok(Value::Str(std::rc::Rc::from((*v).to_string())));
            }
            let supported = HLINE_STYLE
                .iter()
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `hline.{member}` (supported: {supported})"),
            ));
        }
        // PYNE `_MATH_CONSTANTS`: shape.* values are the member name.
        "shape" => {
            if SHAPES.contains(&member) {
                return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `shape.{member}` (supported: {})",
                    SHAPES.join(", ")
                ),
            ));
        }
        // PYNE `_MATH_CONSTANTS`: location.* values are the member name.
        "location" => {
            if LOCATIONS.contains(&member) {
                return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `location.{member}` (supported: {})",
                    LOCATIONS.join(", ")
                ),
            ));
        }
        // PYNE `_MATH_CONSTANTS`: v6 text sizes. `auto` is the string
        // "auto"; the rest are int point sizes.
        "size" => {
            if !SIZE_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `size.{member}` (supported: {})",
                        SIZE_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(match member {
                "auto" => Value::Str(crate::eval::builtins::intern_const("auto")),
                "tiny" => Value::Int(8),
                "small" => Value::Int(10),
                "normal" => Value::Int(12),
                "large" => Value::Int(16),
                "huge" => Value::Int(20),
                _ => unreachable!("SIZE_MEMBERS and size arm are out of sync: {member}"),
            });
        }
        // PYNE `_MATH_CONSTANTS`: v6 text alignment constants for
        // `textalign`. Values are the member name (suffix after `text.`).
        "text" => {
            if TEXT_ALIGN.contains(&member) {
                return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `text.{member}` (supported: {})",
                    TEXT_ALIGN.join(", ")
                ),
            ));
        }
        // PYNE `base.py` (`_MATH_CONSTANTS`): display.* is a bitfield —
        // none=0 pane=1 data_window=2 price_scale=4 status_line=8 all=15.
        // Integers so `display.pane + display.data_window` adds the bits.
        "display" => {
            if !DISPLAY_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `display.{member}` (supported: {})",
                        DISPLAY_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(match member {
                "none" => Value::Int(0),
                "pane" => Value::Int(1),
                "data_window" => Value::Int(2),
                "price_scale" => Value::Int(4),
                "status_line" => Value::Int(8),
                "all" => Value::Int(15),
                _ => unreachable!("DISPLAY_MEMBERS and display arm are out of sync: {member}"),
            });
        }
        // PYNE `base.py` (`_MATH_CONSTANTS`): drawing x-axis location
        // constants. Values are the suffix after `xloc.`.
        "xloc" => {
            if !XLOC_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `xloc.{member}` (supported: {})",
                        XLOC_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(Value::Str(match member {
                "bar_index" => crate::eval::builtins::intern_const("bar_index"),
                "bar_time" => crate::eval::builtins::intern_const("bar_time"),
                _ => unreachable!("XLOC_MEMBERS and xloc arm are out of sync: {member}"),
            }));
        }
        // PYNE `base.py` (`_MATH_CONSTANTS`): y-axis label placement
        // constants. Values are the suffix after `yloc.`.
        "yloc" => {
            if !YLOC_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `yloc.{member}` (supported: {})",
                        YLOC_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
        }
        // PYNE `base.py` (`_MATH_CONSTANTS`): `position.*` table placement
        // constants. Values are the member name (suffix after `position.`).
        "position" => {
            if POSITIONS.contains(&member) {
                return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `position.{member}` (supported: {})",
                    POSITIONS.join(", ")
                ),
            ));
        }
        // PYNE `base.py` (`_MATH_CONSTANTS`): line extend constants. Values
        // are the suffix after `extend.`.
        "extend" => {
            if !EXTEND_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `extend.{member}` (supported: {})",
                        EXTEND_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(Value::Str(std::rc::Rc::from(member.to_string())));
        }
        // Slice 11a: `line.*` drawing objects. `line.style_*` are the
        // dash-style constants (PYNE has no `line.style_*` entries in
        // `base.py`; Pine v6 / the card define them). Everything else is a
        // builtin tag dispatched to `lines::call`.
        "line" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("line", LINE_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            if let Some((_, v)) = LINE_STYLE.iter().find(|(n, _)| *n == member) {
                return Ok(Value::Str(std::rc::Rc::from((*v).to_string())));
            }
            let supported = LINE_FNS
                .iter()
                .map(|m| format!("line.{m}"))
                .chain(LINE_STYLE.iter().map(|(m, _)| format!("line.{m}")))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `line.{member}` (supported: {supported})"),
            ));
        }
        // Slice 11b: `label.*` drawing objects. `label.style_*` are the
        // Pine v6 style constants (PYNE has the constants only implicitly —
        // values are the suffix after `style_`). Everything else is a
        // builtin tag dispatched to `labels::call`.
        "label" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("label", LABEL_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            if let Some((_, v)) = LABEL_STYLE.iter().find(|(n, _)| *n == member) {
                return Ok(Value::Str(std::rc::Rc::from((*v).to_string())));
            }
            let supported = LABEL_FNS
                .iter()
                .map(|m| format!("label.{m}"))
                .chain(LABEL_STYLE.iter().map(|(m, _)| format!("label.{m}")))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `label.{member}` (supported: {supported})"),
            ));
        }
        // Slice 11c: `table.*` drawing objects. No table-specific constants
        // in Pine v6 (grid geometry is numeric); every member is a builtin
        // tag dispatched to `tables::call`.
        "table" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("table", TABLE_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            let supported = TABLE_FNS
                .iter()
                .map(|m| format!("table.{m}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `table.{member}` (supported: {supported})"),
            ));
        }
        // Slice 35c: `box.*` drawing objects. No box-specific constants in
        // Pine v6; every member is a builtin tag dispatched to `boxes::call`.
        "box" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("box", BOX_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            let supported = BOX_FNS
                .iter()
                .map(|m| format!("box.{m}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `box.{member}` (supported: {supported})"),
            ));
        }
        // Slice 36c: `polyline.*` drawing objects. No polyline-specific
        // constants in Pine v6; every member is a builtin tag dispatched to
        // `polylines::call`.
        "polyline" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("polyline", POLYLINE_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            let supported = POLYLINE_FNS
                .iter()
                .map(|m| format!("polyline.{m}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `polyline.{member}` (supported: {supported})"),
            ));
        }
        // Slice 36b: `chart.point` is a nested namespace. `chart.point`
        // resolves to the namespace value; its five members are builtin tags
        // dispatched to `chart_points::call`.
        "chart" => {
            if CHART_MEMBERS.contains(&member) {
                return Ok(Value::Namespace("chart.point"));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `chart.{member}` (supported: {})",
                    CHART_MEMBERS.join(", ")
                ),
            ));
        }
        "chart.point" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("chart.point", CHART_POINT_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            let supported = CHART_POINT_FNS
                .iter()
                .map(|m| format!("chart.point.{m}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `chart.point.{member}` (supported: {supported})"),
            ));
        }
        // Slice 36c: `linefill.*` drawing objects. No linefill-specific
        // constants in Pine v6; every member is a builtin tag dispatched to
        // `linefills::call`.
        "linefill" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("linefill", LINEFILL_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            let supported = LINEFILL_FNS
                .iter()
                .map(|m| format!("linefill.{m}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("unknown member `linefill.{member}` (supported: {supported})"),
            ));
        }
        // Pine `runtime.error(msg)`: aborts the script with the message.
        // Engine raises `EvalError` (IR: the CallDyn propagates it).
        "runtime" => {
            if RUNTIME_MEMBERS.contains(&member) {
                return Ok(Value::Builtin("runtime.error"));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `runtime.{member}` (supported: {})",
                    RUNTIME_MEMBERS.join(", ")
                ),
            ));
        }
        // Host-provider surface (slice 37c): alert frequency constants, the
        // `log.*` recorders and the static spellings of the footprint /
        // volume-row methods. The receiver-method forms resolve through the
        // value kinds in `eval::mod`.
        "alert" => {
            if !ALERT_MEMBERS.contains(&member) {
                return Err(EvalError::at(
                    span,
                    format!(
                        "unknown member `alert.{member}` (supported: {})",
                        ALERT_MEMBERS.join(", ")
                    ),
                ));
            }
            return Ok(Value::Str(intern_const(match member {
                "freq_all" => super::host::ALERT_FREQ_ALL,
                "freq_once_per_bar" => super::host::ALERT_FREQ_ONCE_PER_BAR,
                "freq_once_per_bar_close" => super::host::ALERT_FREQ_ONCE_PER_BAR_CLOSE,
                _ => unreachable!("ALERT_MEMBERS and alert arm are out of sync: {member}"),
            })));
        }
        "log" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) = interned_tag("log", LOG_FNS, &TAGS, member) {
                return Ok(Value::Builtin(tag));
            }
            return Err(EvalError::at(
                span,
                format!("unknown member `log.{member}` (supported: info, warning, error)"),
            ));
        }
        "footprint" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) =
                interned_tag("footprint", super::host::FOOTPRINT_MEMBERS, &TAGS, member)
            {
                return Ok(Value::Builtin(tag));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `footprint.{member}` (supported: {})",
                    super::host::FOOTPRINT_MEMBERS.join(", ")
                ),
            ));
        }
        "volume_row" => {
            static TAGS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            if let Some(tag) =
                interned_tag("volume_row", super::host::VOLUME_ROW_MEMBERS, &TAGS, member)
            {
                return Ok(Value::Builtin(tag));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `volume_row.{member}` (supported: {})",
                    super::host::VOLUME_ROW_MEMBERS.join(", ")
                ),
            ));
        }
        "request" => {
            if REQUEST_MEMBERS.contains(&member) {
                return Ok(Value::Builtin(match member {
                    "security" => "request.security",
                    "security_lower_tf" => "request.security_lower_tf",
                    "dividends" => "request.dividends",
                    "earnings" => "request.earnings",
                    "splits" => "request.splits",
                    "financial" => "request.financial",
                    "quandl" => "request.quandl",
                    "economic" => "request.economic",
                    "currency_rate" => "request.currency_rate",
                    "seed" => "request.seed",
                    _ => "request.footprint",
                }));
            }
            return Err(EvalError::at(
                span,
                format!(
                    "unknown member `request.{member}` (supported: {})",
                    REQUEST_MEMBERS.join(", ")
                ),
            ));
        }
        _ => {}
    }
    Err(EvalError::at(
        span,
        format!("unknown member `{ns}.{member}`"),
    ))
}

fn builtin_tag(ns: &'static str, member: &str) -> &'static str {
    // tags are constructed at compile time from the table above
    match (ns, member) {
        ("math", "abs") => "math.abs",
        ("math", "max") => "math.max",
        ("math", "min") => "math.min",
        ("math", "avg") => "math.avg",
        ("math", "sum") => "math.sum",
        ("math", "round") => "math.round",
        ("math", "floor") => "math.floor",
        ("math", "ceil") => "math.ceil",
        ("math", "sign") => "math.sign",
        ("math", "sqrt") => "math.sqrt",
        ("math", "pow") => "math.pow",
        ("math", "log") => "math.log",
        ("math", "log10") => "math.log10",
        ("math", "exp") => "math.exp",
        ("math", "sin") => "math.sin",
        ("math", "cos") => "math.cos",
        ("math", "atan") => "math.atan",
        ("math", "asin") => "math.asin",
        ("math", "acos") => "math.acos",
        ("math", "todegrees") => "math.todegrees",
        ("math", "toradians") => "math.toradians",
        ("math", "random") => "math.random",
        ("math", "tan") => "math.tan",
        ("math", "isfinite") => "math.isfinite",
        ("math", "round_to_mintick") => "math.round_to_mintick",
        ("str", "tostring") => "str.tostring",
        ("str", "length") => "str.length",
        ("str", "contains") => "str.contains",
        ("str", "startswith") => "str.startswith",
        ("str", "endswith") => "str.endswith",
        ("str", "upper") => "str.upper",
        ("str", "lower") => "str.lower",
        ("str", "replace") => "str.replace",
        ("str", "replace_all") => "str.replace_all",
        ("str", "substring") => "str.substring",
        ("str", "format") => "str.format",
        ("str", "split") => "str.split",
        ("str", "tonumber") => "str.tonumber",
        ("str", "trim") => "str.trim",
        ("str", "repeat") => "str.repeat",
        ("str", "pos") => "str.pos",
        ("str", "join") => "str.join",
        ("str", "format_time") => "str.format_time",
        ("str", "match") => "str.match",
        ("input", "int") => "input.int",
        ("input", "float") => "input.float",
        ("input", "price") => "input.price",
        ("input", "bool") => "input.bool",
        ("input", "string") => "input.string",
        ("input", "symbol") => "input.symbol",
        ("input", "session") => "input.session",
        ("input", "text_area") => "input.text_area",
        ("input", "enum") => "input.enum",
        ("input", "color") => "input.color",
        ("input", "source") => "input.source",
        ("input", "time") => "input.time",
        ("input", "timeframe") => "input.timeframe",
        ("array", "new") => "array.new",
        ("array", "new_float") | ("array", "newfloat") => "array.new_float",
        ("array", "new_int") | ("array", "newint") => "array.new_int",
        ("array", "new_bool") | ("array", "newbool") => "array.new_bool",
        ("array", "new_string") | ("array", "newstring") => "array.new_string",
        ("array", "new_color") | ("array", "newcolor") => "array.new_color",
        ("array", "new_line") | ("array", "newline") => "array.new_line",
        ("array", "new_box") | ("array", "newbox") => "array.new_box",
        ("array", "new_label") | ("array", "newlabel") => "array.new_label",
        ("array", "new_table") | ("array", "newtable") => "array.new_table",
        ("array", "new_linefill") | ("array", "newlinefill") => "array.new_linefill",
        ("array", "new_polyline") | ("array", "newpolyline") => "array.new_polyline",
        ("array", "from") => "array.from",
        ("array", "size") => "array.size",
        ("array", "get") => "array.get",
        ("array", "set") => "array.set",
        ("array", "push") => "array.push",
        ("array", "pop") => "array.pop",
        ("array", "shift") => "array.shift",
        ("array", "unshift") => "array.unshift",
        ("array", "join") => "array.join",
        ("array", "clear") => "array.clear",
        ("array", "remove") => "array.remove",
        ("array", "insert") => "array.insert",
        ("array", "copy") => "array.copy",
        ("array", "sum") => "array.sum",
        ("array", "avg") => "array.avg",
        ("array", "min") => "array.min",
        ("array", "max") => "array.max",
        ("array", "covariance") => "array.covariance",
        ("array", "stdev") => "array.stdev",
        ("array", "median") => "array.median",
        ("array", "mode") => "array.mode",
        ("array", "sort") => "array.sort",
        ("array", "sort_indices") => "array.sort_indices",
        ("array", "indexof") => "array.indexof",
        ("array", "lastindexof") => "array.lastindexof",
        ("array", "includes") => "array.includes",
        ("array", "slice") => "array.slice",
        ("array", "fill") => "array.fill",
        ("array", "concat") => "array.concat",
        ("array", "first") => "array.first",
        ("array", "last") => "array.last",
        ("array", "reverse") => "array.reverse",
        ("array", "percentrank") => "array.percentrank",
        ("array", "percentile_linear_interpolation") => "array.percentile_linear_interpolation",
        ("array", "binary_search") => "array.binary_search",
        ("array", "binary_search_leftmost") => "array.binary_search_leftmost",
        ("array", "binary_search_rightmost") => "array.binary_search_rightmost",
        ("array", "percentile_nearest_rank") => "array.percentile_nearest_rank",
        ("array", "abs") => "array.abs",
        ("array", "every") => "array.every",
        ("array", "some") => "array.some",
        ("array", "standardize") => "array.standardize",
        ("array", "range") => "array.range",
        ("array", "variance") => "array.variance",
        ("color", "new") => "color.new",
        ("color", "rgb") => "color.rgb",
        ("color", "r") => "color.r",
        ("color", "g") => "color.g",
        ("color", "b") => "color.b",
        ("color", "t") => "color.t",
        ("color", "from_gradient") => "color.from_gradient",
        ("runtime", "error") => "runtime.error",
        ("udt", "copy") => "udt.copy",
        ("ta", _) => unreachable!("ta tags are formed by format!() below"),
        _ => unreachable!("builtin_tag called with unknown member"),
    }
}

/// Bare v3/v4 spellings whose Pine v6 target already exists in this engine.
///
/// Source: `parity/bare-aliases.tsv` (`bucket == alias`); all 100 alias rows
/// now resolve. The last 33 landed with the `ta.*` / `ticker.*` targets in
/// slice 31c (`ta.wpr` is canonical, `ta.willr` stays as a compatibility
/// spelling; `vpt`/`ad` share `ta.pvt`/`ta.accdist`).
///
/// Resolution order (both engines): a user-defined function binding wins over
/// this table; a non-function binding loses to it. Namespaced calls are
/// unaffected — this only maps a bare callee to its `ns.member` tag.
pub fn bare_alias(name: &str) -> Option<&'static str> {
    match name {
        // math.* (22)
        "abs" => Some("math.abs"),
        "acos" => Some("math.acos"),
        "asin" => Some("math.asin"),
        "atan" => Some("math.atan"),
        "avg" => Some("math.avg"),
        "ceil" => Some("math.ceil"),
        "cos" => Some("math.cos"),
        "exp" => Some("math.exp"),
        "floor" => Some("math.floor"),
        "log" => Some("math.log"),
        "log10" => Some("math.log10"),
        "max" => Some("math.max"),
        "min" => Some("math.min"),
        "pow" => Some("math.pow"),
        "random" => Some("math.random"),
        "round" => Some("math.round"),
        "round_to_mintick" => Some("math.round_to_mintick"),
        "sign" => Some("math.sign"),
        "sin" => Some("math.sin"),
        "sqrt" => Some("math.sqrt"),
        "sum" => Some("math.sum"),
        "tan" => Some("math.tan"),
        // str.* (2)
        "tonumber" => Some("str.tonumber"),
        "tostring" => Some("str.tostring"),
        // request.* (2)
        "security" => Some("request.security"),
        "security_lower_tf" => Some("request.security_lower_tf"),
        // ta.* (41)
        "alma" => Some("ta.alma"),
        "atr" => Some("ta.atr"),
        "barssince" => Some("ta.barssince"),
        "bb" => Some("ta.bb"),
        "bbw" => Some("ta.bbw"),
        "cci" => Some("ta.cci"),
        "change" => Some("ta.change"),
        "cross" => Some("ta.cross"),
        "crossover" => Some("ta.crossover"),
        "crossunder" => Some("ta.crossunder"),
        "cum" => Some("ta.cum"),
        "dema" => Some("ta.dema"),
        "dmi" => Some("ta.dmi"),
        "ema" => Some("ta.ema"),
        "falling" => Some("ta.falling"),
        "highest" => Some("ta.highest"),
        "highestbars" => Some("ta.highestbars"),
        "hma" => Some("ta.hma"),
        "kc" => Some("ta.kc"),
        "kcw" => Some("ta.kcw"),
        "linreg" => Some("ta.linreg"),
        "lowest" => Some("ta.lowest"),
        "lowestbars" => Some("ta.lowestbars"),
        "macd" => Some("ta.macd"),
        "mom" => Some("ta.mom"),
        "pivothigh" => Some("ta.pivothigh"),
        "pivotlow" => Some("ta.pivotlow"),
        "rising" => Some("ta.rising"),
        "rma" => Some("ta.rma"),
        "roc" => Some("ta.roc"),
        "rsi" => Some("ta.rsi"),
        "sar" => Some("ta.sar"),
        "sma" => Some("ta.sma"),
        "stdev" => Some("ta.stdev"),
        "stoch" => Some("ta.stoch"),
        "supertrend" => Some("ta.supertrend"),
        "swma" => Some("ta.swma"),
        "tema" => Some("ta.tema"),
        "valuewhen" => Some("ta.valuewhen"),
        "vwma" => Some("ta.vwma"),
        "wma" => Some("ta.wma"),
        // ta.* / ticker.* — slice 31c (33 rows)
        "accdist" => Some("ta.accdist"),
        "ad" => Some("ta.accdist"),
        "cmo" => Some("ta.cmo"),
        "cog" => Some("ta.cog"),
        "correlation" => Some("ta.correlation"),
        "dev" => Some("ta.dev"),
        "iii" => Some("ta.iii"),
        "kama" => Some("ta.kama"),
        "median" => Some("ta.median"),
        "mfi" => Some("ta.mfi"),
        "mode" => Some("ta.mode"),
        "nvi" => Some("ta.nvi"),
        "obv" => Some("ta.obv"),
        "percentile_linear_interpolation" => Some("ta.percentile_linear_interpolation"),
        "percentile_nearest_rank" => Some("ta.percentile_nearest_rank"),
        "percentrank" => Some("ta.percentrank"),
        "pivot_point_levels" => Some("ta.pivot_point_levels"),
        "pvi" => Some("ta.pvi"),
        "pvt" => Some("ta.pvt"),
        "rci" => Some("ta.rci"),
        "tsi" => Some("ta.tsi"),
        "variance" => Some("ta.variance"),
        "vpt" => Some("ta.pvt"),
        "vwap" => Some("ta.vwap"),
        "wad" => Some("ta.wad"),
        "willr" => Some("ta.wpr"),
        "wpr" => Some("ta.wpr"),
        "wvad" => Some("ta.wvad"),
        "heikinashi" => Some("ticker.heikinashi"),
        "kagi" => Some("ticker.kagi"),
        "linebreak" => Some("ticker.linebreak"),
        "pointfigure" => Some("ticker.pointfigure"),
        "renko" => Some("ticker.renko"),
        _ => None,
    }
}

/// Bare-name builtins callable without a namespace qualifier.
pub fn global_builtin(name: &str) -> Option<&'static str> {
    match name {
        "time" => Some("time"),
        "time_close" => Some("time_close"),
        "na" => Some("na"),
        "nz" => Some("nz"),
        "int" => Some("int"),
        "float" => Some("float"),
        "bool" => Some("bool"),
        "string" => Some("string"),
        "iff" => Some("iff"),
        "alertcondition" => Some("alertcondition"),
        "alert" => Some("alert"),
        "timestamp" => Some("timestamp"),
        "offset" => Some("offset"),
        "max_bars_back" => Some("max_bars_back"),
        _ => bare_alias(name),
    }
}

/// Named-argument specs for the `array.*` family, from the SoT
/// (pynescript `arrays.py`: `_KWARG_ORDER` where present, otherwise the
/// parameter names in the handler docs/Pine reference; `array.median`/
/// `array.mode` have no SoT `_KWARG_ORDER` — `id` is the Pine reference
/// parameter name). `id` is the array instance; `array.from` stays
/// named-arg-free (variadic) — passing an unknown name is an error,
/// matching the rest of this table.
///
/// All kinds are `OptKind::Any`: the runtime coercers (`with_array`,
/// `index_arg`, `int_arg`, `array_new_size`, `coerce_array_initial`) own the
/// value-level validation, exactly as for positional calls, and error with a
/// span either way. Tightening a slot here would change positional behavior.
/// `array.min`/`array.max` deliberately expose no `nth` — this engine does
/// not implement nth-order statistics yet (unknown name → span error).
const ARRAY_SPECS: &[(&str, &[ParamSpec])] = &[
    (
        "array.new",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_float",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_int",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_bool",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_string",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_color",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_line",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_box",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_label",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_table",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_linefill",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_polyline",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    (
        "array.new_chart.point",
        &[
            p("size", OptKind::Any, false),
            p("initial_value", OptKind::Any, false),
        ],
    ),
    ("array.size", &[p("id", OptKind::Any, true)]),
    (
        "array.get",
        &[p("id", OptKind::Any, true), p("index", OptKind::Any, true)],
    ),
    (
        "array.set",
        &[
            p("id", OptKind::Any, true),
            p("index", OptKind::Any, true),
            p("value", OptKind::Any, true),
        ],
    ),
    (
        "array.push",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    ("array.pop", &[p("id", OptKind::Any, true)]),
    ("array.clear", &[p("id", OptKind::Any, true)]),
    (
        "array.remove",
        &[p("id", OptKind::Any, true), p("index", OptKind::Any, true)],
    ),
    (
        "array.insert",
        &[
            p("id", OptKind::Any, true),
            p("index", OptKind::Any, true),
            p("value", OptKind::Any, true),
        ],
    ),
    ("array.shift", &[p("id", OptKind::Any, true)]),
    (
        "array.unshift",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    // Pine v6 names the separator parameter `separator`.
    (
        "array.join",
        &[
            p("id", OptKind::Any, true),
            p("separator", OptKind::Any, false),
        ],
    ),
    ("array.copy", &[p("id", OptKind::Any, true)]),
    ("array.sum", &[p("id", OptKind::Any, true)]),
    ("array.avg", &[p("id", OptKind::Any, true)]),
    ("array.min", &[p("id", OptKind::Any, true)]),
    ("array.max", &[p("id", OptKind::Any, true)]),
    (
        "array.covariance",
        &[
            p("id1", OptKind::Any, true),
            p("id2", OptKind::Any, true),
            p("biased", OptKind::Any, false),
        ],
    ),
    (
        "array.stdev",
        &[
            p("id", OptKind::Any, true),
            p("biased", OptKind::Any, false),
        ],
    ),
    ("array.median", &[p("id", OptKind::Any, true)]),
    ("array.mode", &[p("id", OptKind::Any, true)]),
    // Slice 33b — ordering / selection / search family. Parameter names are
    // the SoT `_KWARG_ORDER` where declared, otherwise the Pine reference
    // signature (`array.concat` id1/id2; percentrank/percentile take
    // `value`/`percentile`). All slots `OptKind::Any`: the handlers own
    // value validation, so named and positional calls behave identically.
    (
        "array.sort",
        &[
            p("id", OptKind::Any, true),
            p("order", OptKind::Any, false),
            p("sort_field", OptKind::Any, false),
        ],
    ),
    (
        "array.sort_indices",
        &[
            p("id", OptKind::Any, true),
            p("order", OptKind::Any, false),
            p("sort_field", OptKind::Any, false),
        ],
    ),
    (
        "array.indexof",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    (
        "array.lastindexof",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    (
        "array.includes",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    (
        "array.slice",
        &[
            p("id", OptKind::Any, true),
            p("index_from", OptKind::Any, true),
            p("index_to", OptKind::Any, true),
        ],
    ),
    (
        "array.fill",
        &[
            p("id", OptKind::Any, true),
            p("value", OptKind::Any, true),
            p("index_from", OptKind::Any, false),
            p("index_to", OptKind::Any, false),
        ],
    ),
    (
        "array.concat",
        &[p("id1", OptKind::Any, true), p("id2", OptKind::Any, true)],
    ),
    ("array.first", &[p("id", OptKind::Any, true)]),
    ("array.last", &[p("id", OptKind::Any, true)]),
    ("array.reverse", &[p("id", OptKind::Any, true)]),
    (
        "array.percentrank",
        &[p("id", OptKind::Any, true), p("value", OptKind::Any, true)],
    ),
    (
        "array.percentile_linear_interpolation",
        &[
            p("id", OptKind::Any, true),
            p("percentile", OptKind::Any, true),
        ],
    ),
    (
        "array.percentile_nearest_rank",
        &[
            p("id", OptKind::Any, true),
            p("percentile", OptKind::Any, true),
        ],
    ),
    ("array.abs", &[p("id", OptKind::Any, true)]),
    (
        "array.every",
        &[
            p("id", OptKind::Any, true),
            p("predicate", OptKind::Any, false),
        ],
    ),
    (
        "array.some",
        &[
            p("id", OptKind::Any, true),
            p("predicate", OptKind::Any, false),
        ],
    ),
    ("array.standardize", &[p("id", OptKind::Any, true)]),
    (
        "array.binary_search",
        &[
            p("id", OptKind::Any, true),
            p("value", OptKind::Any, true),
            p("sort_field", OptKind::Any, false),
        ],
    ),
    (
        "array.binary_search_leftmost",
        &[
            p("id", OptKind::Any, true),
            p("value", OptKind::Any, true),
            p("sort_field", OptKind::Any, false),
        ],
    ),
    (
        "array.binary_search_rightmost",
        &[
            p("id", OptKind::Any, true),
            p("value", OptKind::Any, true),
            p("sort_field", OptKind::Any, false),
        ],
    ),
    ("array.range", &[p("id", OptKind::Any, true)]),
    (
        "array.variance",
        &[
            p("id", OptKind::Any, true),
            p("biased", OptKind::Any, false),
        ],
    ),
];

fn array_named_spec(tag: &str) -> Option<&'static [ParamSpec]> {
    ARRAY_SPECS.iter().find(|(t, _)| *t == tag).map(|(_, s)| *s)
}

/// Named-argument specs for the `str.*` family that carry SoT parameter
/// names (`_KWARG_ORDER` in PYNE's `builtins/strings.py` where declared;
/// otherwise the handler-signature names, which is what PYNE's kwargs merge
/// falls back to — `str.split` and `str.tonumber` declare no
/// `_KWARG_ORDER`). `OptKind::Any` for every slot: the callee owns value
/// checks (matching the array table), so named and positional calls behave
/// identically.
const STR_SPECS: &[(&str, &[ParamSpec])] = &[
    (
        "str.replace",
        &[
            p("source", OptKind::Any, true),
            p("target", OptKind::Any, true),
            p("replacement", OptKind::Any, true),
            p("occurrence", OptKind::Any, false),
        ],
    ),
    (
        "str.replace_all",
        &[
            p("source", OptKind::Any, true),
            p("target", OptKind::Any, true),
            p("replacement", OptKind::Any, true),
        ],
    ),
    (
        "str.split",
        &[
            p("source", OptKind::Any, true),
            p("separator", OptKind::Any, false),
        ],
    ),
    // No `_KWARG_ORDER` in PYNE either; the name comes from the Pine
    // reference (`str.tonumber(source)`), like `str.split`.
    ("str.tonumber", &[p("source", OptKind::Any, true)]),
    ("str.trim", &[p("source", OptKind::Any, true)]),
    (
        "str.repeat",
        &[
            p("source", OptKind::Any, true),
            p("num", OptKind::Any, true),
        ],
    ),
    (
        "str.pos",
        &[
            p("source", OptKind::Any, true),
            p("str", OptKind::Any, true),
        ],
    ),
    (
        "str.join",
        &[
            p("id", OptKind::Any, true),
            p("separator", OptKind::Any, true),
        ],
    ),
    (
        "str.format_time",
        &[
            p("time", OptKind::Any, true),
            p("format", OptKind::Any, false),
            p("timezone", OptKind::Any, false),
        ],
    ),
    (
        "str.match",
        &[
            p("source", OptKind::Any, true),
            p("regex", OptKind::Any, true),
        ],
    ),
];

fn str_named_spec(tag: &str) -> Option<&'static [ParamSpec]> {
    STR_SPECS.iter().find(|(t, _)| *t == tag).map(|(_, s)| *s)
}

/// Named-argument specs for the two bare utility builtins that PYNE reads
/// through kwargs: `offset(source, length)` (with `offset` accepted as the
/// alias PYNE also reads) and `max_bars_back(var, num)`.
const UTIL_SPECS: &[(&str, &[ParamSpec])] = &[
    (
        "offset",
        &[
            p("source", OptKind::Any, true),
            p("length", OptKind::Any, false),
        ],
    ),
    (
        "max_bars_back",
        &[p("var", OptKind::Any, true), p("num", OptKind::Any, false)],
    ),
];

fn util_named_spec(tag: &str) -> Option<&'static [ParamSpec]> {
    UTIL_SPECS.iter().find(|(t, _)| *t == tag).map(|(_, s)| *s)
}

/// `offset`'s length argument: `int(float(x))`, clamped to `>= 0`; a missing,
/// `na` or non-numeric value is `0` (PYNE's `try/except` fallback).
fn offset_length(v: &Value) -> usize {
    let f = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => i64::from(*b) as f64,
        Value::Series(s) => s.current(),
        _ => 0.0,
    };
    if f.is_finite() && f > 0.0 {
        f as usize
    } else {
        0
    }
}

/// `offset(source, length)` body: `source[length]` for a series/array, a
/// scalar for `length == 0`, else `na`.
fn offset_value(source: &Value, length: usize) -> Value {
    match source {
        Value::Series(s) => s.value_at(length),
        Value::Array(items) => {
            let items = items.borrow();
            if items.is_empty() {
                return Value::Na;
            }
            if length == 0 {
                return items[items.len() - 1].clone();
            }
            let idx = items.len() as isize - 1 - length as isize;
            if idx >= 0 {
                items[idx as usize].clone()
            } else {
                Value::Na
            }
        }
        Value::Na => Value::Na,
        other => {
            if length == 0 {
                other.clone()
            } else {
                Value::Na
            }
        }
    }
}

/// Entry point for builtins that may carry named arguments: binds them to
/// positional slots for the builtins with a spec table (`array.*` and the
/// `str.replace`/`str.replace_all`/`str.split`/`str.tonumber` set) and
/// forwards to [`call_builtin`].
/// Everything else keeps the historical rejection. With an empty `named`
/// this is exactly `call_builtin`.
pub(crate) fn call_builtin_named(
    tag: &str,
    args: &[Value],
    named: Vec<(String, Value)>,
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    if tag == "time" || tag == "time_close" {
        // PYNE `_eval_time_builtin`: positional slots are
        // (timeframe, session, timezone, bars_back, timeframe_bars_back);
        // named args fill an unset slot, unknown names raise, and more than
        // five positional arguments raise — handled inside (SoT error text).
        return super::timeframe::time_call(tag == "time_close", args, named, span, env);
    }
    if named.is_empty() {
        return call_builtin(tag, args, span, env);
    }
    match array_named_spec(tag)
        .or_else(|| str_named_spec(tag))
        .or_else(|| util_named_spec(tag))
    {
        Some(specs) => {
            let merged = bind_positional(tag, specs, args.to_vec(), named, span)?;
            call_builtin(tag, &merged, span, env)
        }
        None => Err(EvalError::at(
            span,
            format!("builtin `{tag}` does not accept named arguments"),
        )),
    }
}

/// Call a builtin by tag. Builtins are pure except `math.random`, which draws
/// from the run's PRNG (slice 19a; `env` carries the stream); `na` in →
/// `na` out (unless the doc says otherwise); arity violations are `EvalError`.
pub fn call_builtin(
    tag: &str,
    args: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Value, EvalError> {
    // Host-provider surface (`alert`, `log.*`, `footprint.*`,
    // `volume_row.*`) lives in its own module. Receiver methods arrive here
    // through `BoundBuiltin` with the receiver prepended.
    if super::host::is_host_tag(tag) {
        return super::host::call(tag, args, span, env);
    }
    // `matrix.*` lives in its own module; the namespace/receiver tables above
    // hand out the `matrix.<member>` tags and the kernels are pure.
    if let Some(member) = tag.strip_prefix("matrix.") {
        return super::matrix::call(member, args, span);
    }
    // `map.*` likewise lives in its own module (same namespace/receiver
    // tables hand out the tags; the kernels are pure).
    if let Some(member) = tag.strip_prefix("map.") {
        return super::map::call(member, args, span);
    }
    match tag {
        "na" => {
            arity("na", args, 1, 1, span)?;
            Ok(Value::Bool(is_na_value(&args[0])))
        }
        "nz" => {
            arity("nz", args, 1, 2, span)?;
            let x = args[0].clone();
            if !is_na_value(&x) {
                return Ok(x);
            }
            let rep = args.get(1).cloned().unwrap_or(Value::Int(0));
            // PYNE/Pine widen an int replacement to float when the source is a
            // float (or as-yet-untyped/na) series, so `nz(float_series, 0)`
            // stays a float series. Int/bool-typed sources keep their type.
            let src_is_float = matches!(
                &x,
                Value::Series(s)
                    if matches!(s.current_slot(), super::Slot::Na | super::Slot::Float(_))
            );
            if src_is_float {
                if let Value::Int(i) = &rep {
                    return Ok(Value::Float(*i as f64));
                }
            }
            Ok(rep)
        }
        // `offset(source, length)` — the documented series lookback
        // (`source[length]`). PYNE `_builtin_offset` (`utility.py`): a
        // PineSeries/array returns the value `length` bars ago (`na` when out
        // of range); a scalar returns itself for `length == 0`, else `na`.
        // `length` is `int(float(x))`, clamped to `>= 0`; a missing or
        // non-numeric length is `0`.
        "offset" => {
            arity("offset", args, 1, 2, span)?;
            let length = args.get(1).map(offset_length).unwrap_or(0);
            Ok(offset_value(&args[0], length))
        }
        // `max_bars_back(var, num)` — Pine's history-depth hint. PYNE records
        // the declaration for hosts and leaves evaluation unbounded; there is
        // no runtime history limit here either, so this is a no-op that
        // returns the documented `void` (`na`) and changes no state.
        "max_bars_back" => {
            arity("max_bars_back", args, 1, 2, span)?;
            Ok(Value::Na)
        }
        // ──────────────── global scalar casts (slice 24a)
        "int" => {
            arity("int", args, 1, 1, span)?;
            Ok(cast_int(&args[0]))
        }
        "float" => {
            arity("float", args, 1, 1, span)?;
            cast_float(&args[0], span)
        }
        "bool" => {
            arity("bool", args, 1, 1, span)?;
            Ok(cast_bool(&args[0]))
        }
        // Pine v6 bare casts (slice 29c/29g). `string(x)` is the v6 spelling
        // of `str.tostring` with Pine's own na/bool spellings (see
        // [`cast_string`]).
        "string" => {
            arity("string", args, 1, 1, span)?;
            Ok(cast_string(&args[0]))
        }
        // Pine v4 `iff(condition, then, else)` (PYNE `numeric.py`
        // `_builtin_iff` + compiler `pine_iff`). Both branches are evaluated
        // by the caller before dispatch, exactly like PYNE. A `na` condition
        // (including a series whose current slot is `na`/NaN) yields `na` —
        // the compiler's `pine_iff` and the interpreter's explicit-None arm;
        // the interpreter's truthiness on a na *series* differs, documented.
        "iff" => {
            arity("iff", args, 3, 3, span)?;
            let cond = cast_scalar(&args[0]);
            let cond_is_na = match &cond {
                Value::Na => true,
                Value::Float(f) => f.is_nan(),
                _ => false,
            };
            if cond_is_na {
                Ok(Value::Na)
            } else if cond.truthy() {
                Ok(args[1].clone())
            } else {
                Ok(args[2].clone())
            }
        }
        // ──────────────── timestamp (slice 10a; module `timestamp.rs`)
        "timestamp" => super::timestamp::call(args, span),
        // ---------------- math
        "math.abs" => one_num("math.abs", args, span, |x| x.abs()),
        "math.max" => variadic_minmax("math.max", args, span, true),
        "math.min" => variadic_minmax("math.min", args, span, false),
        "math.avg" => {
            if args.is_empty() {
                return Err(EvalError::at(span, "math.avg takes at least one argument"));
            }
            match all_nums("math.avg", args, span)? {
                None => Ok(Value::Na),
                Some(ns) => Ok(Value::Float(ns.iter().sum::<f64>() / ns.len() as f64)),
            }
        }
        "math.sum" => {
            if args.is_empty() {
                return Err(EvalError::at(span, "math.sum takes at least one argument"));
            }
            match all_nums("math.sum", args, span)? {
                None => Ok(Value::Na),
                Some(ns) => {
                    let ints_only = args
                        .iter()
                        .all(|a| matches!(a, Value::Int(_) | Value::Bool(_)));
                    if ints_only {
                        Ok(Value::Int(ns.iter().map(|x| *x as i64).sum::<i64>()))
                    } else {
                        Ok(Value::Float(ns.iter().sum()))
                    }
                }
            }
        }
        "math.round" => {
            arity("math.round", args, 1, 2, span)?;
            let x = match num_arg(&args[0], "math.round", span)? {
                None => return Ok(Value::Na),
                Some(x) => x,
            };
            match args.get(1) {
                None => Ok(Value::Int(round_to(x, 0) as i64)),
                Some(d) => {
                    let d = int_arg(d, "math.round precision", span)?;
                    match d {
                        None => Ok(Value::Na),
                        Some(d) => Ok(Value::Float(round_to(x, d.clamp(-15, 15)))),
                    }
                }
            }
        }
        "math.floor" => one_num("math.floor", args, span, |x| x.floor()).map(|v| match v {
            Value::Float(f) => Value::Int(f as i64),
            other => other,
        }),
        "math.ceil" => one_num("math.ceil", args, span, |x| x.ceil()).map(|v| match v {
            Value::Float(f) => Value::Int(f as i64),
            other => other,
        }),
        "math.sign" => {
            arity("math.sign", args, 1, 1, span)?;
            match num_arg(&args[0], "math.sign", span)? {
                None => Ok(Value::Na),
                Some(x) => Ok(Value::Int(if x > 0.0 {
                    1
                } else if x < 0.0 {
                    -1
                } else {
                    0
                })),
            }
        }
        "math.sqrt" => one_num("math.sqrt", args, span, |x| {
            if x < 0.0 {
                f64::NAN
            } else {
                x.sqrt()
            }
        }),
        "math.pow" => {
            arity("math.pow", args, 2, 2, span)?;
            let b = match num_arg(&args[0], "math.pow", span)? {
                None => return Ok(Value::Na),
                Some(b) => b,
            };
            let e = match num_arg(&args[1], "math.pow", span)? {
                None => return Ok(Value::Na),
                Some(e) => e,
            };
            let r = b.powf(e);
            Ok(if r.is_finite() {
                Value::Float(r)
            } else {
                Value::Na
            })
        }
        "math.log" => {
            arity("math.log", args, 1, 2, span)?;
            let n = match num_arg(&args[0], "math.log", span)? {
                None => return Ok(Value::Na),
                Some(n) => n,
            };
            if n <= 0.0 {
                return Ok(Value::Na);
            }
            match args.get(1) {
                None => Ok(Value::Float(n.ln())),
                Some(b) => {
                    let b = match num_arg(b, "math.log", span)? {
                        None => return Ok(Value::Na),
                        Some(b) => b,
                    };
                    if b <= 0.0 || b == 1.0 {
                        return Ok(Value::Na);
                    }
                    Ok(Value::Float(n.ln() / b.ln()))
                }
            }
        }
        "math.log10" => {
            arity("math.log10", args, 1, 1, span)?;
            match num_arg(&args[0], "math.log10", span)? {
                None => Ok(Value::Na),
                Some(n) => Ok(if n <= 0.0 {
                    Value::Na
                } else {
                    Value::Float(n.log10())
                }),
            }
        }
        "math.exp" => one_num("math.exp", args, span, |x| x.exp()).map(|v| match v {
            Value::Float(f) if !f.is_finite() => Value::Na,
            other => other,
        }),
        // Slice 28a — trig + inverse trig (SoT `_math_unary` entries).
        // `asin`/`acos` outside [-1, 1] yield NaN in Rust → `na` via
        // `one_num` (PYNE's `math.asin`/`math.acos` raise ValueError → None →
        // na). `atan` is total; ±inf → ±π/2, matching Python. `sin`/`cos` are
        // total except NaN propagation.
        "math.sin" => one_num("math.sin", args, span, f64::sin),
        "math.cos" => one_num("math.cos", args, span, f64::cos),
        "math.atan" => one_num("math.atan", args, span, f64::atan),
        "math.asin" => one_num("math.asin", args, span, f64::asin),
        "math.acos" => one_num("math.acos", args, span, f64::acos),
        "math.todegrees" => one_num("math.todegrees", args, span, f64::to_degrees),
        "math.toradians" => one_num("math.toradians", args, span, f64::to_radians),
        "math.tan" => one_num("math.tan", args, span, f64::tan),
        // SoT: `math.isfinite(x)` — true iff `x` is finite; `na` -> `na`.
        "math.isfinite" => {
            arity("math.isfinite", args, 1, 1, span)?;
            match num_arg(&args[0], "math.isfinite", span)? {
                None => Ok(Value::Na),
                Some(x) => Ok(Value::Bool(x.is_finite())),
            }
        }
        // SoT: `math.round_to_mintick(x)` — round to the tick. PYNE does
        // `round(value, 8)` (Python, banker's rounding); `round_to(x, 8)`
        // matches that. Result is a float.
        "math.round_to_mintick" => {
            arity("math.round_to_mintick", args, 1, 1, span)?;
            match num_arg(&args[0], "math.round_to_mintick", span)? {
                None => Ok(Value::Na),
                Some(x) => Ok(Value::Float(round_to(x, 8))),
            }
        }
        // Deterministic per-run PRNG (slice 19a). PYNE's `math.random` delegates
        // to Python's unseeded `random` module; this engine seeds one SplitMix64
        // stream per run (`EvalOptions::random_seed`, default
        // `DEFAULT_RANDOM_SEED`), shared by the interpreter and the IR.
        // `math.random()` → [0, 1); `math.random(max)` → [0, max);
        // `math.random(min, max)` → [min, max). No args draw from the same
        // stream. `na` arguments propagate without consuming the stream;
        // extra args error. `min > max` is not an error (result walks from
        // min down towards max), matching `random.uniform`'s tolerance.
        "math.random" => {
            arity("math.random", args, 0, 2, span)?;
            let mut nums = Vec::with_capacity(args.len());
            for (i, arg) in args.iter().enumerate() {
                let what = if args.len() == 2 && i == 0 {
                    "math.random min"
                } else {
                    "math.random max"
                };
                match num_arg(arg, what, span)? {
                    Some(v) => nums.push(v),
                    None => return Ok(Value::Na),
                }
            }
            let u = env.next_random_open01();
            Ok(Value::Float(match nums.as_slice() {
                [] => u,
                [max] => max * u,
                [min, max] => min + (max - min) * u,
                _ => unreachable!("arity checked above"),
            }))
        }
        // ---------------- str
        "str.tostring" => {
            arity("str.tostring", args, 1, 2, span)?;
            let s = match args.get(1) {
                None => str_of_value(&args[0]),
                Some(fmt_v) => {
                    if matches!(args[0], Value::Na) {
                        "NaN".to_string()
                    } else {
                        let fmt = str_arg(fmt_v, "str.tostring format", span)?
                            .expect("na format falls through to NaN branch");
                        match &args[0] {
                            Value::Int(i) => match pine_format(*i as f64, &fmt) {
                                Some(s) => s,
                                None => {
                                    return Err(EvalError::at(
                                        span,
                                        format!("unsupported str.tostring format {fmt:?}"),
                                    ))
                                }
                            },
                            Value::Float(f) => match pine_format(*f, &fmt) {
                                Some(s) => s,
                                None => {
                                    return Err(EvalError::at(
                                        span,
                                        format!("unsupported str.tostring format {fmt:?}"),
                                    ))
                                }
                            },
                            Value::Bool(b) => {
                                if *b {
                                    "True".into()
                                } else {
                                    "False".into()
                                }
                            }
                            other => str_of_value(other),
                        }
                    }
                }
            };
            Ok(Value::Str(s.into()))
        }
        "str.length" => {
            arity("str.length", args, 1, 1, span)?;
            match &args[0] {
                Value::Na => Ok(Value::Na),
                Value::Str(s) | Value::Color(s) => Ok(Value::Int(s.chars().count() as i64)),
                other => Ok(Value::Int(str_of_value(other).chars().count() as i64)),
            }
        }
        "str.contains" => str_pred2("str.contains", args, span, |s, sub| s.contains(sub)),
        "str.startswith" => str_pred2("str.startswith", args, span, |s, p| s.starts_with(p)),
        "str.endswith" => str_pred2("str.endswith", args, span, |s, p| s.ends_with(p)),
        "str.upper" => map_str1("str.upper", args, span, |s| s.to_uppercase()),
        "str.lower" => map_str1("str.lower", args, span, |s| s.to_lowercase()),
        // SoT: `str.replace(source, target, replacement, occurrence=0)`.
        // `na` propagates only when source, target *and* replacement are all
        // na; otherwise na coerces to "" (`_coerce_str_arg`). Occurrence na →
        // default 0; a negative occurrence returns the source unchanged.
        "str.replace" => {
            arity("str.replace", args, 3, 4, span)?;
            if args[..3].iter().all(|a| matches!(a, Value::Na)) {
                return Ok(Value::Na);
            }
            let source = replace_str_arg(&args[0]);
            let target = replace_str_arg(&args[1]);
            let replacement = replace_str_arg(&args[2]);
            let occurrence = match args.get(3) {
                None => 0,
                // na occurrence → default 0 (documented)
                Some(v) => int_arg(v, "str.replace occurrence", span)?.unwrap_or_default(),
            };
            Ok(Value::Str(std::rc::Rc::from(replace_nth(
                &source,
                &target,
                &replacement,
                occurrence,
            ))))
        }
        // SoT: `str.replace_all(source, target, replacement)` — replaces all
        // (non-overlapping) occurrences; empty `target` inserts at every
        // boundary, matching Python's `str.replace`. Same na rule as above.
        "str.replace_all" => {
            arity("str.replace_all", args, 3, 3, span)?;
            if args.iter().all(|a| matches!(a, Value::Na)) {
                return Ok(Value::Na);
            }
            let source = replace_str_arg(&args[0]);
            let target = replace_str_arg(&args[1]);
            let replacement = replace_str_arg(&args[2]);
            Ok(Value::Str(std::rc::Rc::from(
                source.replace(&target, &replacement),
            )))
        }
        "str.substring" => {
            arity("str.substring", args, 2, 3, span)?;
            let source = match str_arg(&args[0], "str.substring", span)? {
                None => return Ok(Value::Na),
                Some(s) => s,
            };
            let chars: Vec<char> = source.chars().collect();
            let n = chars.len() as i64;
            let clamp = |i: i64| -> i64 { i.clamp(-n, n) };
            let begin_raw = match int_arg(&args[1], "str.substring begin", span)? {
                None => return Ok(Value::Na),
                Some(i) => clamp(i),
            };
            let slice = |b: i64, e: i64| -> String {
                let b = b.max(0) as usize;
                let e = e.max(0) as usize;
                if b >= e {
                    String::new()
                } else {
                    chars[b..e.min(n as usize)].iter().collect()
                }
            };
            // Python-style negative indices wrap from the end
            let resolve = |i: i64| -> i64 {
                if i < 0 {
                    i + n
                } else {
                    i
                }
            };
            let b = resolve(begin_raw);
            match args.get(2) {
                None => Ok(Value::Str(std::rc::Rc::from(slice(b, n)))),
                Some(end_v) => {
                    let e = match int_arg(end_v, "str.substring end", span)? {
                        None => return Ok(Value::Na),
                        Some(e) => resolve(clamp(e)),
                    };
                    Ok(Value::Str(std::rc::Rc::from(slice(b, e))))
                }
            }
        }
        "str.format" => {
            arity("str.format", args, 1, 64, span)?;
            let fmt = str_arg(&args[0], "str.format", span)?.unwrap_or_default();
            let rest = &args[1..];
            let mut out = String::with_capacity(fmt.len() + 16);
            let bytes = fmt.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'{' {
                    if let Some(close) = fmt[i..].find('}') {
                        let inner = &fmt[i + 1..i + close];
                        let idx_str = inner.split(',').next().unwrap_or("").trim();
                        if let Ok(idx) = idx_str.parse::<usize>() {
                            // out-of-range placeholder renders empty (PYNE)
                            if let Some(v) = rest.get(idx) {
                                out.push_str(&str_of_value(v));
                            }
                        } else if !inner.chars().any(|c| c.is_ascii_digit()) {
                            out.push_str(&fmt[i..i + close + 1]); // not a placeholder: literal
                        }
                        i += close + 1;
                        continue;
                    }
                }
                out.push(bytes[i] as char);
                i += 1;
            }
            Ok(Value::Str(out.into()))
        }
        // SoT: `str.split(source, separator?)` → array of strings
        // (pynescript `builtins/strings.py` `_builtin_str_split`):
        // - na source → `""` (soft path): `str.split(na)` → `[]`,
        //   `str.split(na, ',')` → `[""]`, `str.split(na, '')` → `[]`;
        // - no separator (or na separator) → split on runs of whitespace
        //   (leading/trailing stripped), like Python `str.split()`;
        // - empty separator → split into code points (Python forbids
        //   `"".split("")`; Pine splits into characters);
        // - otherwise Python `str.split(sep)` semantics: consecutive and
        //   leading/trailing separators yield empty strings.
        // Non-string arguments are `str()`-coerced (never an error); the
        // result is always `array<string>`.
        "str.split" => {
            arity("str.split", args, 1, 2, span)?;
            let source = match &args[0] {
                Value::Na => String::new(),
                other => str_of_value(other),
            };
            let sep = match args.get(1) {
                None | Some(Value::Na) => None,
                Some(v) => Some(match v {
                    Value::Str(s) => s.to_string(),
                    other => str_of_value(other),
                }),
            };
            let parts: Vec<Value> = match sep.as_deref() {
                None => source
                    .split(is_python_space)
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::Str(std::rc::Rc::from(s.to_string())))
                    .collect(),
                Some("") => source
                    .chars()
                    .map(|c| Value::Str(std::rc::Rc::from(c.to_string())))
                    .collect(),
                Some(s) => source
                    .split(s)
                    .map(|s| Value::Str(std::rc::Rc::from(s.to_string())))
                    .collect(),
            };
            Ok(make_array(parts))
        }
        // SoT: `str.tonumber(source)` → float, or `na` when not parseable
        // (pynescript `_builtin_str_tonumber`). Never raises; non-string
        // sources coerce (see `str_tonumber`). Pine types the result
        // `series float` — the call sites wrap it when an arg was a series.
        "str.tonumber" => {
            arity("str.tonumber", args, 1, 1, span)?;
            Ok(str_tonumber(&args[0]))
        }
        // SoT `_builtin_str_trim`: strip leading/trailing whitespace
        // (Python `str.strip`, incl. \x1c-\x1f — see `is_python_space`).
        // `na` -> `na`; non-strings stringify (`str_of_value`).
        "str.trim" => map_str1("str.trim", args, span, |s| {
            s.trim_matches(is_python_space).to_string()
        }),
        // SoT `_builtin_str_repeat`: `na` source or count -> `na`;
        // count < 0 clamps to 0 (PYNE `max(n, 0)`); non-string source is
        // `str()`-coerced. Capped at 1_000_000 chars (PYNE would happily
        // OOM the host; documented divergence).
        "str.repeat" => {
            arity("str.repeat", args, 2, 2, span)?;
            if matches!(&args[0], Value::Na) {
                return Ok(Value::Na);
            }
            let count = match int_arg(&args[1], "str.repeat count", span)? {
                None => return Ok(Value::Na),
                Some(n) => n.clamp(0, 1_000_000),
            };
            let src = match &args[0] {
                Value::Str(s) => s.to_string(),
                other => str_of_value(other),
            };
            Ok(Value::Str(std::rc::Rc::from(src.repeat(count as usize))))
        }
        // SoT `_builtin_str_pos`: character index of the first occurrence
        // of `str` in `source`, or -1; `na` when either arg is `na`.
        "str.pos" => {
            arity("str.pos", args, 2, 2, span)?;
            let source = match str_arg(&args[0], "str.pos", span)? {
                None => return Ok(Value::Na),
                Some(s) => s,
            };
            let needle = match str_arg(&args[1], "str.pos", span)? {
                None => return Ok(Value::Na),
                Some(s) => s,
            };
            Ok(match source.find(&needle) {
                Some(byte_idx) => Value::Int(source[..byte_idx].chars().count() as i64),
                None => Value::Int(-1),
            })
        }
        // SoT `_builtin_str_join`: array -> joined string. `na` array ->
        // `na`; `na` separator -> ""; `na` elements join as ""; other
        // elements stringify via `str_of_value` (PYNE `str()`).
        "str.join" => {
            arity("str.join", args, 2, 2, span)?;
            let sep = match &args[1] {
                Value::Na => String::new(),
                Value::Str(s) => s.to_string(),
                other => str_of_value(other),
            };
            let items: Vec<String> = match &args[0] {
                Value::Na => return Ok(Value::Na),
                Value::Array(a) => a
                    .borrow()
                    .iter()
                    .map(|v| match v {
                        Value::Na => String::new(),
                        other => str_of_value(other),
                    })
                    .collect(),
                other => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "str.join: first argument must be an array, got {}",
                            super::type_name(other)
                        ),
                    ))
                }
            };
            Ok(Value::Str(std::rc::Rc::from(items.join(&sep))))
        }
        // SoT `_builtin_str_match`: first regex match in `source`, or `na`.
        // This engine ships no regex crate, so the pattern is matched as a
        // *literal* substring; any regex metacharacter is a spanned error
        // instead of a silent wrong answer (documented divergence).
        "str.match" => {
            arity("str.match", args, 2, 2, span)?;
            let source = match str_arg(&args[0], "str.match", span)? {
                None => return Ok(Value::Na),
                Some(s) => s,
            };
            let pattern = match str_arg(&args[1], "str.match", span)? {
                None => return Ok(Value::Na),
                Some(s) => s,
            };
            const META: &[char] = &[
                '\\', '^', '$', '.', '|', '?', '*', '+', '(', ')', '[', ']', '{', '}',
            ];
            if pattern.chars().any(|c| META.contains(&c)) {
                return Err(EvalError::at(
                    span,
                    "str.match: regex metacharacters are not supported (literal patterns only)",
                ));
            }
            Ok(match source.find(&pattern) {
                Some(i) => Value::Str(std::rc::Rc::from(&source[i..i + pattern.len()])),
                None => Value::Na,
            })
        }
        // SoT `_builtin_str_format_time`: `time` is epoch ms (values < 1e10
        // are treated as seconds, PYNE heuristic — this engine's `time` is
        // seconds). Default format `yyyy-MM-dd'T'HH:mm:ssZ`. Na/NaN -> "NaN"
        // (PYNE parity). Timezone: UTC default; `UTC`, `Etc/UTC`, `GMT` and
        // `UTC±H[:MM]` / `GMT±H[:MM]` resolve to a fixed offset; IANA names
        // fall back to UTC (no tz database linked — same as PYNE without
        // zoneinfo). Single-pass tokenizer: PYNE's naive sequential
        // `str.replace` corrupts text when a replacement contains a later
        // trigger letter (e.g. "April" contains `a`); documented divergence.
        "str.format_time" => {
            arity("str.format_time", args, 1, 3, span)?;
            let ts_f = match &args[0] {
                Value::Na => return Ok(Value::Str(std::rc::Rc::from("NaN"))),
                Value::Int(i) => *i as f64,
                Value::Float(f) => *f,
                Value::Bool(b) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                Value::Series(s) => s.current(),
                other => {
                    return Err(EvalError::at(
                        span,
                        format!(
                            "str.format_time: timestamp must be a number, got {}",
                            super::type_name(other)
                        ),
                    ))
                }
            };
            if ts_f.is_nan() {
                return Ok(Value::Str(std::rc::Rc::from("NaN")));
            }
            let ms = if ts_f > 0.0 && ts_f < 1e10 {
                ts_f * 1000.0
            } else {
                ts_f
            };
            let fmt = match args.get(1) {
                None | Some(Value::Na) => "yyyy-MM-dd'T'HH:mm:ssZ".to_string(),
                Some(v) => match str_arg(v, "str.format_time format", span)? {
                    Some(f) => f,
                    None => "yyyy-MM-dd'T'HH:mm:ssZ".to_string(),
                },
            };
            let tz_off = match args.get(2) {
                None | Some(Value::Na) => 0,
                Some(v) => match str_arg(v, "str.format_time timezone", span)? {
                    Some(tz) => super::timestamp::resolve_timezone_offset(&tz),
                    None => 0,
                },
            };
            Ok(Value::Str(std::rc::Rc::from(py_format_time(
                ms, &fmt, tz_off,
            ))))
        }

        // ---------------- array.*
        "array.new" => {
            let size = array_new_size(args, "array.new", span)?;
            let init = args.get(1).cloned().unwrap_or(Value::Na);
            Ok(make_array(vec![init; size]))
        }
        // Typed constructors (PYNE `_builtin_array_new_empty` path). The size
        // rules are shared with `array.new` (integral, fractional truncates,
        // na → empty, negative errors); `initial` is validated/normalized per
        // element type and ignored when the size is na/0.
        // Default `initial` when omitted is na for every type — mirroring the
        // SoT (`initial = args[1] if len(args) > 1 else None`). See module docs.
        "array.new_float" | "array.new_int" | "array.new_bool" | "array.new_string"
        | "array.new_color" => {
            let kind = match tag {
                "array.new_float" => ArrayScalar::Float,
                "array.new_int" => ArrayScalar::Int,
                "array.new_bool" => ArrayScalar::Bool,
                "array.new_string" => ArrayScalar::Str,
                _ => ArrayScalar::Color,
            };
            let size = array_new_size(args, tag, span)?;
            // An na/0 size yields an empty array; `initial` is ignored then
            // (PYNE `[initial] * 0 == []`).
            let init = if size == 0 {
                Value::Na
            } else {
                match args.get(1) {
                    Some(v) => coerce_array_initial(v, kind, tag, span)?,
                    None => Value::Na, // SoT: `initial = args[1] if len(args) > 1 else None`
                }
            };
            Ok(make_array(vec![init; size]))
        }
        // Drawing/object-typed constructors (38c): an array of `size` copies
        // of `initial_value` (default `na`). `line`/`label`/`table` handles
        // are plain `Int`s in this engine, so those three accept any `Int`
        // (the handle discipline is enforced by the setters, not here);
        // `box`/`linefill`/`polyline`/`chart.point` carry distinct value
        // kinds and are validated. `na`/0 size yields an empty array and
        // ignores `initial` (PYNE `[initial] * 0 == []`).
        "array.new_line"
        | "array.new_box"
        | "array.new_label"
        | "array.new_table"
        | "array.new_linefill"
        | "array.new_polyline"
        | "array.new_chart.point" => {
            let size = array_new_size(args, tag, span)?;
            let init = if size == 0 {
                Value::Na
            } else {
                match args.get(1) {
                    Some(v) => coerce_drawing_initial(v, tag, span)?,
                    None => Value::Na,
                }
            };
            Ok(make_array(vec![init; size]))
        }
        "array.from" => Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
            args.to_vec(),
        )))),
        "array.size" => {
            arity("array.size", args, 1, 1, span)?;
            with_array(&args[0], "array.size", span, |a| {
                Ok(Value::Int(a.borrow().len() as i64))
            })
        }
        "array.get" => {
            arity("array.get", args, 2, 2, span)?;
            with_array(&args[0], "array.get", span, |a| {
                let idx = index_arg(&args[1], "array.get", span)?;
                let elems = a.borrow();
                Ok(match idx.and_then(|i| super::wrap_index(i, elems.len())) {
                    Some(i) => elems[i].clone(),
                    None => Value::Na,
                })
            })
        }
        "array.set" => {
            arity("array.set", args, 3, 3, span)?;
            with_array(&args[0], "array.set", span, |a| {
                let idx = index_arg(&args[1], "array.set", span)?;
                let mut elems = a.borrow_mut();
                if let Some(i) = idx {
                    let len = elems.len() as i64;
                    let j = if i < 0 { i + len } else { i };
                    if j < 0 {
                        return Ok(Value::Na); // negative beyond start: ignored (PYNE)
                    }
                    if j >= 100_000 {
                        return Err(EvalError::at(span, "array index out of range (max 100000)"));
                    }
                    let j = j as usize;
                    if j >= elems.len() {
                        elems.resize(j + 1, Value::Na);
                    }
                    elems[j] = args[2].clone();
                }
                Ok(Value::Na)
            })
        }
        "array.push" => {
            arity("array.push", args, 2, 2, span)?;
            with_array(&args[0], "array.push", span, |a| {
                a.borrow_mut().push(args[1].clone());
                Ok(args[0].clone()) // returns the array (PYNE)
            })
        }
        "array.pop" => {
            arity("array.pop", args, 1, 1, span)?;
            with_array(&args[0], "array.pop", span, |a| {
                Ok(a.borrow_mut().pop().unwrap_or(Value::Na))
            })
        }
        "array.clear" => {
            arity("array.clear", args, 1, 1, span)?;
            with_array(&args[0], "array.clear", span, |a| {
                a.borrow_mut().clear();
                Ok(Value::Na)
            })
        }
        "array.remove" => {
            arity("array.remove", args, 2, 2, span)?;
            with_array(&args[0], "array.remove", span, |a| {
                let idx = match index_arg(&args[1], "array.remove", span)? {
                    Some(i) => i,
                    None => {
                        return Err(EvalError::at(
                            span,
                            "array.remove: index must be a number, not na",
                        ))
                    }
                };
                let mut elems = a.borrow_mut();
                let len = elems.len() as i64;
                let j = if idx < 0 { idx + len } else { idx };
                if j < 0 || j >= len {
                    return Err(EvalError::at(
                        span,
                        format!("array.remove: index {idx} out of bounds (len {len})"),
                    ));
                }
                Ok(elems.remove(j as usize))
            })
        }
        "array.insert" => {
            arity("array.insert", args, 3, 3, span)?;
            with_array(&args[0], "array.insert", span, |a| {
                let idx = match index_arg(&args[1], "array.insert", span)? {
                    Some(i) => i,
                    None => {
                        return Err(EvalError::at(
                            span,
                            "array.insert: index must be a number, not na",
                        ))
                    }
                };
                let mut elems = a.borrow_mut();
                let len = elems.len() as i64;
                let j = if idx < 0 { idx + len } else { idx };
                let at = j.clamp(0, len) as usize; // PYNE: clamp, not pad
                elems.insert(at, args[2].clone());
                Ok(args[0].clone()) // returns the array (PYNE)
            })
        }
        "array.shift" => {
            arity("array.shift", args, 1, 1, span)?;
            with_array(&args[0], "array.shift", span, |a| {
                let mut elems = a.borrow_mut();
                if elems.is_empty() {
                    // PYNE: remove first; na id / empty -> na
                    return Ok(Value::Na);
                }
                Ok(elems.remove(0))
            })
        }
        "array.unshift" => {
            arity("array.unshift", args, 2, 2, span)?;
            with_array(&args[0], "array.unshift", span, |a| {
                a.borrow_mut().insert(0, args[1].clone());
                Ok(args[0].clone()) // returns the array (PYNE)
            })
        }
        "array.join" => {
            arity("array.join", args, 1, 2, span)?;
            with_array(&args[0], "array.join", span, |a| {
                let separator = match args.get(1) {
                    None => String::new(),            // PYNE: separator defaults to ""
                    Some(Value::Na) => String::new(), // PYNE: na separator -> ""
                    Some(Value::Str(s)) => s.to_string(),
                    // PYNE: non-string separator is str()-coerced
                    Some(other) => str_of_value(other),
                };
                let elems = a.borrow();
                // PYNE: na elements join as ""
                let body: Vec<String> = elems
                    .iter()
                    .map(|v| {
                        if is_na_value(v) {
                            String::new()
                        } else {
                            str_of_value(v)
                        }
                    })
                    .collect();
                Ok(Value::Str(std::rc::Rc::from(body.join(&separator))))
            })
        }
        "array.copy" => {
            arity("array.copy", args, 1, 1, span)?;
            with_array(&args[0], "array.copy", span, |a| {
                Ok(Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
                    a.borrow().clone(), // shallow copy: elements shared
                ))))
            })
        }
        "array.sum" | "array.avg" | "array.min" | "array.max" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let nums: Vec<f64> = a.borrow().iter().filter_map(coerce_num).collect();
                // PYNE: na elements are skipped; empty (or all-na) → na
                if nums.is_empty() {
                    return Ok(Value::Na);
                }
                match tag {
                    "array.sum" => Ok(Value::Float(nums.iter().sum())),
                    "array.avg" => Ok(Value::Float(nums.iter().sum::<f64>() / nums.len() as f64)),
                    "array.min" => Ok(Value::Float(
                        nums.iter().copied().fold(f64::INFINITY, f64::min),
                    )),
                    _ => Ok(Value::Float(
                        nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    )),
                }
            })
        }
        // Slice 23a — statistical family. SoT: pynescript `builtins/arrays.py`
        // (`array.covariance`, `array.stdev`, `array.median`, `array.mode`).
        // All four skip na elements; population (biased, default) vs sample
        // (unbiased) denominators mirror PYNE's `biased` flag.
        "array.covariance" => {
            arity(tag, args, 2, 3, span)?;
            with_array(&args[0], tag, span, |a| {
                with_array(&args[1], tag, span, |b| {
                    // PYNE `_as_scalar(args[2])`: unwrap a series to its
                    // current slot / a list to its last element, else identity.
                    let biased;
                    let mut length: Option<i64> = None;
                    match args.get(2) {
                        None => biased = true,
                        Some(third) => match as_scalar(third) {
                            // isinstance(bool) comes first in PYNE (bool is an int subclass)
                            Value::Bool(b) => biased = b,
                            // Non-bool int/float → legacy trailing-`length`
                            // window (pre-`biased` signature); NaN → na.
                            Value::Int(i) => {
                                length = Some(i);
                                biased = true;
                            }
                            Value::Float(f) => {
                                if f.is_nan() {
                                    return Ok(Value::Na);
                                }
                                // Python int() truncates toward zero
                                length = Some(f.trunc() as i64);
                                biased = true;
                            }
                            // bool(third) — na → false (bool(None))
                            other => biased = other.truthy(),
                        },
                    }
                    let mut nums1 = numeric_values(&a.borrow());
                    let mut nums2 = numeric_values(&b.borrow());
                    if let Some(len) = length {
                        if len < 2 {
                            return Ok(Value::Na);
                        }
                        let len = len as usize;
                        if nums1.len() < len || nums2.len() < len {
                            return Ok(Value::Na);
                        }
                        nums1 = nums1.split_off(nums1.len() - len);
                        nums2 = nums2.split_off(nums2.len() - len);
                    }
                    let n = nums1.len().min(nums2.len());
                    if n < 2 {
                        return Ok(Value::Na);
                    }
                    nums1.truncate(n);
                    nums2.truncate(n);
                    let mean1 = nums1.iter().sum::<f64>() / n as f64;
                    let mean2 = nums2.iter().sum::<f64>() / n as f64;
                    let numerator: f64 = nums1
                        .iter()
                        .zip(nums2.iter())
                        .map(|(x, y)| (x - mean1) * (y - mean2))
                        .sum();
                    let denom = if biased { n as f64 } else { (n - 1) as f64 };
                    // n >= 2 here, so denom >= 1 (kept for SoT parity)
                    if denom <= 0.0 {
                        return Ok(Value::Na);
                    }
                    Ok(Value::Float(numerator / denom))
                })
            })
        }
        "array.stdev" => {
            arity(tag, args, 1, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                // PYNE: `biased = True if len(args) < 2 else bool(args[1])`
                let biased = match args.get(1) {
                    None => true,
                    Some(v) => as_scalar(v).truthy(),
                };
                // PYNE stdev keeps int/float elements (bools excluded, NaN
                // floats kept); series elements are not unwrapped.
                let nums: Vec<f64> = a
                    .borrow()
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i as f64),
                        Value::Float(f) => Some(*f),
                        _ => None,
                    })
                    .collect();
                if nums.len() < 2 {
                    return Ok(Value::Na);
                }
                let n = nums.len() as f64;
                let mean = nums.iter().sum::<f64>() / n;
                let variance = nums.iter().map(|x| (x - mean).powi(2)).sum::<f64>()
                    / if biased { n } else { n - 1.0 };
                Ok(Value::Float(variance.sqrt()))
            })
        }
        "array.median" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let mut nums = numeric_values(&a.borrow());
                if nums.is_empty() {
                    return Ok(Value::Na);
                }
                nums.sort_by(f64::total_cmp);
                let n = nums.len();
                let med = if n % 2 == 1 {
                    nums[n / 2]
                } else {
                    (nums[n / 2 - 1] + nums[n / 2]) / 2.0
                };
                Ok(Value::Float(med))
            })
        }
        "array.mode" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let borrowed = a.borrow();
                if borrowed.is_empty() {
                    return Ok(Value::Na);
                }
                // Group by canonical key; ties go to the element encountered
                // first (statistics.mode on Python ≥ 3.8).
                let keys: Vec<ModeKey> = borrowed.iter().map(mode_key).collect();
                let mut order: Vec<usize> = (0..keys.len()).collect();
                order.sort_by(|&i, &j| keys[i].cmp(&keys[j]).then(i.cmp(&j)));
                let mut best_count = 0usize;
                let mut best_first = usize::MAX;
                let mut best_idx = 0usize;
                let mut i = 0;
                while i < order.len() {
                    let mut j = i + 1;
                    while j < order.len() && keys[order[j]] == keys[order[i]] {
                        j += 1;
                    }
                    let count = j - i;
                    let first = order[i]; // sorted by index inside a run
                    if count > best_count || (count == best_count && first < best_first) {
                        best_count = count;
                        best_first = first;
                        best_idx = first;
                    }
                    i = j;
                }
                Ok(borrowed[best_idx].clone())
            })
        }
        // ───── Slice 33b: ordering / selection / search family ─────
        // SoT: pynescript `builtins/arrays.py` (`_builtin_array_sort`,
        // `_sort_with_na_last`, `_parse_sort_args`, `_binary_search_by_field`,
        // `_builtin_array_*`). Engine convention: a non-array receiver is a
        // hard error with a span (PYNE soft-returns na); empty
        // `array.first`/`array.last` keep PYNE's hard error.
        "array.sort" => {
            arity(tag, args, 1, 3, span)?;
            with_array(&args[0], tag, span, |a| {
                let (reverse, field) = array_sort_args(args);
                array_sort_in_place(&mut a.borrow_mut(), reverse, field.as_ref());
                Ok(args[0].clone())
            })
        }
        "array.sort_indices" => {
            arity(tag, args, 1, 3, span)?;
            with_array(&args[0], tag, span, |a| {
                let (reverse, field) = array_sort_args(args);
                let elems = a.borrow();
                let mut order: Vec<usize> = (0..elems.len()).collect();
                order.sort_by(|&i, &j| {
                    array_sort_cmp(&elems[i], &elems[j], field.as_ref(), reverse)
                });
                Ok(make_array(
                    order.into_iter().map(|i| Value::Int(i as i64)).collect(),
                ))
            })
        }
        "array.indexof" | "array.lastindexof" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                let elems = a.borrow();
                let found = if tag == "array.indexof" {
                    elems.iter().position(|x| array_values_eq(x, &args[1]))
                } else {
                    elems.iter().rposition(|x| array_values_eq(x, &args[1]))
                };
                Ok(Value::Int(found.map(|i| i as i64).unwrap_or(-1)))
            })
        }
        "array.includes" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                Ok(Value::Bool(
                    a.borrow().iter().any(|x| array_values_eq(x, &args[1])),
                ))
            })
        }
        "array.slice" => {
            arity(tag, args, 3, 3, span)?;
            with_array(&args[0], tag, span, |a| {
                let start = index_arg(&args[1], tag, span)?;
                let end = index_arg(&args[2], tag, span)?;
                let (Some(start), Some(end)) = (start, end) else {
                    return Ok(make_array(Vec::new())); // PYNE: na bounds → empty
                };
                let elems = a.borrow();
                let len = elems.len() as i64;
                let start = start.max(0);
                if end < start {
                    return Ok(make_array(Vec::new()));
                }
                let from = start.min(len) as usize;
                let to = end.clamp(0, len) as usize;
                Ok(make_array(elems[from..to].to_vec()))
            })
        }
        "array.fill" => {
            arity(tag, args, 2, 4, span)?;
            with_array(&args[0], tag, span, |a| {
                let mut elems = a.borrow_mut();
                let n = elems.len();
                let start = match args.get(2) {
                    None | Some(Value::Na) => 0,
                    Some(v) => index_arg(v, tag, span)?.unwrap_or(0),
                };
                let end = match args.get(3) {
                    None | Some(Value::Na) => n as i64,
                    Some(v) => index_arg(v, tag, span)?.unwrap_or(n as i64),
                };
                let start = start.clamp(0, n as i64) as usize;
                let end = end.clamp(0, n as i64) as usize;
                if end >= start {
                    for slot in &mut elems[start..end] {
                        *slot = args[1].clone();
                    }
                }
                Ok(args[0].clone())
            })
        }
        "array.concat" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |left| {
                with_array(&args[1], tag, span, |right| {
                    let mut out = left.borrow().clone();
                    out.extend(right.borrow().iter().cloned());
                    Ok(make_array(out))
                })
            })
        }
        "array.first" | "array.last" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let elems = a.borrow();
                let v = if tag == "array.first" {
                    elems.first()
                } else {
                    elems.last()
                };
                match v {
                    Some(v) => Ok(v.clone()),
                    None => Err(EvalError::at(span, format!("{tag} takes non-empty array"))),
                }
            })
        }
        "array.reverse" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                a.borrow_mut().reverse();
                Ok(args[0].clone())
            })
        }
        "array.percentrank" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                if a.borrow().is_empty() {
                    return Err(EvalError::at(
                        span,
                        "array.percentrank requires non-empty array",
                    ));
                }
                if is_na_value(&args[1]) {
                    return Ok(Value::Na);
                }
                let mut count = 0usize;
                let mut n = 0usize;
                for raw in a.borrow().iter() {
                    let item = array_order_value(raw);
                    if is_na_value(&item) {
                        continue;
                    }
                    n += 1;
                    match array_partial_cmp(&item, &args[1]) {
                        Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal) => count += 1,
                        Some(_) => {}
                        None => return Ok(Value::Na), // PYNE TypeError → na
                    }
                }
                if n == 0 {
                    return Ok(Value::Na);
                }
                if n == 1 {
                    return Ok(Value::Float(0.0));
                }
                Ok(Value::Float(
                    ((count as f64) - 1.0) / ((n as f64) - 1.0) * 100.0,
                ))
            })
        }
        "array.percentile_linear_interpolation" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                let percentile = percentile_arg(&args[1], span)?;
                let elems = a.borrow();
                if elems.is_empty() {
                    return Err(EvalError::at(
                        span,
                        "array.percentile_linear_interpolation requires non-empty array",
                    ));
                }
                let mut nums: Vec<Value> = elems
                    .iter()
                    .map(array_order_value)
                    .filter(|v| !is_na_value(v))
                    .collect();
                if nums.is_empty() {
                    return Ok(Value::Na);
                }
                nums.sort_by(array_order_cmp);
                let n = nums.len();
                let h = (percentile / 100.0) * ((n - 1) as f64);
                let floor = h.floor() as i64;
                let at = |i: usize| -> Option<f64> { value_as_f64(&nums[i]) };
                if floor >= (n as i64) - 1 {
                    return Ok(match at(n - 1) {
                        Some(v) => Value::Float(v),
                        None => Value::Na,
                    });
                }
                if floor < 0 {
                    return Ok(match at(0) {
                        Some(v) => Value::Float(v),
                        None => Value::Na,
                    });
                }
                let frac = h - floor as f64;
                let (Some(lo), Some(hi)) = (at(floor as usize), at(floor as usize + 1)) else {
                    return Ok(Value::Na);
                };
                Ok(Value::Float(lo * (1.0 - frac) + hi * frac))
            })
        }
        "array.percentile_nearest_rank" => {
            arity(tag, args, 2, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                let percentile = percentile_arg(&args[1], span)?;
                let elems = a.borrow();
                if elems.is_empty() {
                    return Err(EvalError::at(
                        span,
                        "array.percentile_nearest_rank requires non-empty array",
                    ));
                }
                let mut vals: Vec<Value> = elems
                    .iter()
                    .map(array_order_value)
                    .filter(|v| !is_na_value(v))
                    .collect();
                if vals.is_empty() {
                    return Ok(Value::Na);
                }
                vals.sort_by(array_order_cmp);
                // PYNE: rank = max(1, int((p/100)*n + 0.5)); 1-based.
                let n = vals.len() as f64;
                let rank = ((percentile / 100.0) * n + 0.5).trunc() as i64;
                let rank = rank.max(1).min(vals.len() as i64);
                Ok(vals[(rank - 1) as usize].clone())
            })
        }
        "array.abs" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let mut out = Vec::with_capacity(a.borrow().len());
                for raw in a.borrow().iter() {
                    // Snapshot series elements to their current bar value.
                    let item = match raw {
                        Value::Series(s) => s.current_slot().to_value(),
                        other => other.clone(),
                    };
                    match item {
                        Value::Na => out.push(Value::Na),
                        Value::Int(i) => out.push(Value::Int(i.checked_abs().unwrap_or(i64::MAX))),
                        Value::Float(f) if f.is_nan() => out.push(Value::Na),
                        Value::Float(f) => out.push(Value::Float(f.abs())),
                        // Python `abs(bool)` is the int 0/1 (PYNE SoT).
                        Value::Bool(b) => out.push(Value::Int(b as i64)),
                        other => {
                            return Err(EvalError::at(
                                span,
                                format!(
                                    "array.abs requires numeric elements (got {})",
                                    super::type_name(&other)
                                ),
                            ))
                        }
                    }
                }
                Ok(make_array(out))
            })
        }
        "array.every" | "array.some" => {
            arity(tag, args, 1, 2, span)?;
            let is_every = tag == "array.every";
            with_array(&args[0], tag, span, |a| {
                // Snapshot so a predicate that mutates the array cannot
                // invalidate the `RefCell` borrow mid-iteration.
                let elems: Vec<Value> = a.borrow().clone();
                let predicate = args.get(1);
                if let Some(pred) = predicate {
                    if let Some(result) = apply_array_predicate(pred, &elems, span, env)? {
                        let result = if is_every {
                            result.iter().all(|b| *b)
                        } else {
                            result.iter().any(|b| *b)
                        };
                        return Ok(Value::Bool(result));
                    }
                    // PYNE: `every` with a non-callable predicate falls back
                    // to the unary truthiness form; `some` is a hard error.
                    if !is_every {
                        return Err(EvalError::at(span, "array.some takes array and predicate"));
                    }
                }
                let result = if is_every {
                    elems.iter().all(|v| v.truthy())
                } else {
                    elems.iter().any(|v| v.truthy())
                };
                Ok(Value::Bool(result))
            })
        }
        "array.standardize" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let elems = a.borrow();
                // PYNE: keep int/float (bool and non-numerics are skipped);
                // NaN slots are excluded from the statistics.
                let nums: Vec<f64> = elems
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i as f64),
                        Value::Float(f) if !f.is_nan() => Some(*f),
                        _ => None,
                    })
                    .collect();
                if nums.len() < 2 {
                    return Ok(Value::Na);
                }
                let n = nums.len() as f64;
                let mean = nums.iter().sum::<f64>() / n;
                let ss: f64 = nums.iter().map(|x| (x - mean).powi(2)).sum();
                // PYNE `statistics.stdev` = sample standard deviation.
                let stdev = (ss / (n - 1.0)).sqrt();
                if stdev == 0.0 {
                    return Ok(Value::Na);
                }
                let out: Vec<Value> = elems
                    .iter()
                    .map(|v| match v {
                        Value::Int(i) => Value::Float((*i as f64 - mean) / stdev),
                        Value::Float(f) if !f.is_nan() => Value::Float((*f - mean) / stdev),
                        _ => Value::Na,
                    })
                    .collect();
                Ok(make_array(out))
            })
        }
        "array.binary_search"
        | "array.binary_search_leftmost"
        | "array.binary_search_rightmost" => {
            arity(tag, args, 2, 3, span)?;
            with_array(&args[0], tag, span, |a| {
                let elems = a.borrow();
                let field = binary_search_field(&elems, args.get(2));
                let target = array_field_key(&args[1], field.as_ref());
                let idx = match tag {
                    "array.binary_search" => binary_search_any(&elems, &target, field.as_ref()),
                    "array.binary_search_leftmost" => {
                        binary_search_leftmost(&elems, &target, field.as_ref())
                    }
                    _ => binary_search_rightmost(&elems, &target, field.as_ref()),
                };
                Ok(Value::Int(idx))
            })
        }
        "array.range" => {
            arity(tag, args, 1, 1, span)?;
            with_array(&args[0], tag, span, |a| {
                let nums = numeric_values(&a.borrow());
                match (
                    nums.iter().copied().reduce(f64::min),
                    nums.iter().copied().reduce(f64::max),
                ) {
                    (Some(lo), Some(hi)) => Ok(Value::Float(hi - lo)),
                    _ => Ok(Value::Na),
                }
            })
        }
        "array.variance" => {
            arity(tag, args, 1, 2, span)?;
            with_array(&args[0], tag, span, |a| {
                let biased = match args.get(1) {
                    None => true,
                    Some(v) => as_scalar(v).truthy(),
                };
                // SoT variance filter: int/float only (bool excluded), NaN kept.
                let nums: Vec<f64> = a
                    .borrow()
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i as f64),
                        Value::Float(f) => Some(*f),
                        _ => None,
                    })
                    .collect();
                if nums.len() < 2 {
                    return Ok(Value::Na);
                }
                let n = nums.len() as f64;
                let mean = nums.iter().sum::<f64>() / n;
                let ss: f64 = nums.iter().map(|x| (x - mean).powi(2)).sum();
                Ok(Value::Float(ss / if biased { n } else { n - 1.0 }))
            })
        }
        // Shallow-copies a UDT instance (fields cloned; nested values shared).
        "udt.copy" => {
            arity("copy", args, 1, 1, span)?;
            match &args[0] {
                Value::Object(o) => {
                    let src = o.borrow();
                    Ok(Value::Object(std::rc::Rc::new(std::cell::RefCell::new(
                        super::UdtInstance {
                            type_name: src.type_name.clone(),
                            fields: src.fields.clone(),
                        },
                    ))))
                }
                other => Err(EvalError::at(
                    span,
                    format!(
                        "copy expects a UDT instance, got {}",
                        super::type_name(other)
                    ),
                )),
            }
        }

        // Pine v6 ticker constructors: pure symbol-string builders.
        "ticker.heikinashi" | "ticker.kagi" | "ticker.linebreak" | "ticker.pointfigure"
        | "ticker.renko" => ticker_constructor(tag, args, span),
        // `ticker.new`/`modify`/`inherit`/`standard`: symbol builders with
        // optional metadata (the engine keeps only the symbol string).
        "ticker.new" | "ticker.modify" | "ticker.inherit" | "ticker.standard" => {
            ticker_meta(tag, args, span)
        }
        // Named args for input.* are merged by `call_input`; a bare
        // positional-only call reaches here with args == positional.
        _ if tag.starts_with("input.") => input_typed(tag, args, span),
        "color.new" => color_new(args, span),
        "color.rgb" => color_rgb(args, span),
        // SoT `color_r/g/b/t`: channel ints; na / unparseable -> 0 (alpha
        // 0), `t` (transparency 0..=100) -> 100 — PYNE `_as_color(None)`
        // is `Color(0, 0, 0, 0)`.
        "color.r" => {
            arity("color.r", args, 1, 1, span)?;
            Ok(Value::Int(color_channels_loose(&args[0]).0))
        }
        "color.g" => {
            arity("color.g", args, 1, 1, span)?;
            Ok(Value::Int(color_channels_loose(&args[0]).1))
        }
        "color.b" => {
            arity("color.b", args, 1, 1, span)?;
            Ok(Value::Int(color_channels_loose(&args[0]).2))
        }
        "color.t" => {
            arity("color.t", args, 1, 1, span)?;
            let a = color_channels_loose(&args[0]).3;
            Ok(Value::Int(transp_of(a)))
        }
        // SoT `color_from_gradient`: linear interpolation between two
        // colors over [minval, maxval]. `na` value/min/max or unparseable
        // numbers -> color1 (PYNE). Ratio clamped to [0, 1]; a NaN ratio ->
        // 0 (PYNE's `min(1.0, nan)` accidentally selects 1.0; documented
        // divergence). Channels truncated like PYNE's `int()`.
        "color.from_gradient" => {
            arity("color.from_gradient", args, 5, 5, span)?;
            let num = |v: &Value| -> Option<f64> {
                match v {
                    Value::Na => None,
                    Value::Int(i) => Some(*i as f64),
                    Value::Float(f) => Some(*f),
                    Value::Bool(b) => Some(*b as i64 as f64),
                    Value::Str(s) => s.trim().parse::<f64>().ok(),
                    Value::Series(sr) => Some(sr.current()),
                    _ => None,
                }
            };
            let c1 = color_channels_loose(&args[3]);
            let c2 = color_channels_loose(&args[4]);
            let out = match (num(&args[0]), num(&args[1]), num(&args[2])) {
                (Some(v), Some(lo), Some(hi)) => {
                    let ratio = if hi == lo {
                        0.0
                    } else {
                        let r = (v - lo) / (hi - lo);
                        if r.is_nan() {
                            0.0
                        } else {
                            r.clamp(0.0, 1.0)
                        }
                    };
                    let lerp = |a: i64, b: i64| -> i64 {
                        (a as f64 + (b - a) as f64 * ratio).trunc() as i64
                    };
                    (
                        lerp(c1.0, c2.0).clamp(0, 255),
                        lerp(c1.1, c2.1).clamp(0, 255),
                        lerp(c1.2, c2.2).clamp(0, 255),
                        lerp(c1.3, c2.3).clamp(0, 255),
                    )
                }
                _ => c1,
            };
            Ok(Value::Color(std::rc::Rc::from(fmt_color(
                out.0, out.1, out.2, out.3,
            ))))
        }
        // Pine `runtime.error([args...])`: abort the script. The error
        // message is the space-joined stringify of the arguments.
        "runtime.error" => {
            let msg = args.iter().map(str_of_value).collect::<Vec<_>>().join(" ");
            Err(EvalError::at(
                span,
                if msg.is_empty() {
                    "runtime.error".to_string()
                } else {
                    msg
                },
            ))
        }
        _ => Err(EvalError::at(span, format!("unknown builtin `{tag}`"))),
    }
}

/// Per-kind handlers for `input.*`. `args[0]` is the effective `defval`
/// (or absent → built-in per-kind default); later slots are UI metadata in
/// canonical order and are ignored headless.
fn input_typed(tag: &str, args: &[Value], span: Span) -> Result<Value, EvalError> {
    match tag {
        "input.int" => input_default(
            args,
            span,
            || Value::Int(0),
            |v, _| match v {
                // PYNE: integral float defaults become int; everything else passes through
                Value::Float(f) if f.fract() == 0.0 && f.abs() < 9.22e18 => {
                    Ok(Value::Int(*f as i64))
                }
                other => Ok(other.clone()),
            },
        ),
        // `input.price` is `input.float` with a `"price"` UI type: PYNE's
        // `_handle_input_price` is `float(defval)` with default `0.0`, and
        // `minval`/`maxval`/`step` are metadata it never clamps against.
        // Value semantics are therefore identical to `input.float`; only the
        // recorded metadata type differs (not modelled headless).
        "input.float" | "input.price" => input_default(
            args,
            span,
            || Value::Float(0.0),
            |v, span| match v {
                Value::Na => Err(EvalError::at(span, format!("{tag} default must not be na"))),
                Value::Int(i) => Ok(Value::Float(*i as f64)),
                Value::Float(_) => Ok(v.clone()),
                Value::Bool(b) => Ok(Value::Float(if *b { 1.0 } else { 0.0 })),
                Value::Str(s) => s.trim().parse::<f64>().map(Value::Float).map_err(|_| {
                    EvalError::at(span, format!("{tag}: default {s:?} is not a float"))
                }),
                other => Err(EvalError::at(
                    span,
                    format!("{tag}: unsupported default {}", super::type_name(other)),
                )),
            },
        ),
        "input.bool" => input_default(
            args,
            span,
            || Value::Bool(false),
            |v, _| Ok(Value::Bool(v.truthy())),
        ),
        // `input.string` / `input.symbol` / `input.session` / `input.text_area`
        // all return `str(defval)` (PYNE: default `""`, `None` → `"None"`).
        "input.string" | "input.symbol" | "input.session" | "input.text_area" => input_default(
            args,
            span,
            || Value::Str(std::rc::Rc::from(String::new())),
            |v, _| {
                Ok(Value::Str(std::rc::Rc::from(match v {
                    Value::Na => "None".to_string(), // PYNE: str(None)
                    other => str_of_value(other),
                })))
            },
        ),
        // `input.enum` returns the `defval` unchanged (PYNE
        // `_handle_input_enum`); `options` is UI metadata. Default `""`.
        // Enum-member defvals still need enum declarations (out of scope,
        // Phase 7) — the builtin itself matches PYNE.
        "input.enum" => input_default(
            args,
            span,
            || Value::Str(std::rc::Rc::from(String::new())),
            |v, _| Ok(v.clone()),
        ),
        "input.color" => input_default(
            args,
            span,
            || Value::Str(crate::eval::builtins::intern_const("#000000")),
            |v, _| Ok(v.clone()),
        ),
        // PYNE `_handle_input_time`: the defval unchanged, except an integral
        // float is tightened to int. Default 0. A NaN float would make PYNE's
        // `int(nan)` raise; we pass it through instead (na-ish, no panic).
        "input.time" => input_default(
            args,
            span,
            || Value::Int(0),
            |v, _| match v {
                Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Ok(Value::Int(*f as i64)),
                other => Ok(other.clone()),
            },
        ),
        // PYNE `_handle_input_timeframe`: always a string (`str(defval)`).
        // Default is the empty string. `na` maps to Python's `str(None)`.
        "input.timeframe" => input_default(
            args,
            span,
            || Value::Str(std::rc::Rc::from(String::new())),
            |v, _| Ok(Value::Str(std::rc::Rc::from(python_str(v)))),
        ),
        _ => Err(EvalError::at(span, format!("unknown builtin `{tag}`"))),
    }
}

/// PYNE `_KWARG_ORDER` tables for the `input.*` family. `step`/`options`
/// slots are metadata we accept and drop (PYNE does not clamp or read them at
/// runtime either). Unknown named args are dropped silently, mirroring
/// PYNE's `_merge_via_kwarg_order`.
fn input_kwarg_order(tag: &str) -> Option<&'static [&'static str]> {
    match tag {
        "input" | "input.bool" | "input.string" | "input.symbol" | "input.session"
        | "input.text_area" | "input.color" | "input.source" => Some(&[
            "defval", "title", "tooltip", "inline", "group", "confirm", "active",
        ]),
        "input.int" | "input.float" | "input.price" => Some(&[
            "defval", "title", "minval", "maxval", "step", "tooltip", "inline", "group", "confirm",
            "active",
        ]),
        "input.time" | "input.timeframe" => Some(&[
            "defval", "title", "tooltip", "inline", "group", "confirm", "active",
        ]),
        // PYNE `_handle_input_enum._KWARG_ORDER` (`options` sits at slot 2).
        "input.enum" => Some(&[
            "defval", "title", "options", "tooltip", "inline", "group", "confirm", "active",
        ]),
        _ => None,
    }
}

/// PYNE `_merge_via_kwarg_order`: slot named args into their canonical
/// positions. Positional arguments win over the same kwarg; named args whose
/// slot is not yet filled are placed there; unknown kwargs are dropped.
/// Gaps before a provided slot are padded with `Value::Na`.
fn merge_input_args(
    positional: Vec<Value>,
    named: &[(String, Value)],
    order: &[&str],
) -> Vec<Value> {
    let arity = positional.len();
    let mut merged = positional;
    for (name, value) in named {
        let Some(idx) = order.iter().position(|slot| *slot == name) else {
            continue; // unknown kwarg: dropped (PYNE parity)
        };
        if idx < arity {
            continue; // provided positionally; positional wins (PYNE parity)
        }
        if merged.len() <= idx {
            merged.resize(idx + 1, Value::Na);
        }
        merged[idx] = value.clone();
    }
    merged
}

/// Evaluate an `input.*` builtin (or bare `input`) with named arguments.
/// `source_default` supplies the fallback for `input.source()` when no
/// `defval` is given (hosts pass their `close` series). Only slot 0
/// (`defval`) feeds the returned value; the remaining slots are UI metadata
/// and are dropped headless. When no `defval` is provided anywhere, the
/// per-kind built-in default applies.
///
/// Phase 5b: `overrides` (keyed by the input's `title` — slot 1 after the
/// kwarg merge, i.e. the positional title or the `title=` kwarg) replaces
/// the defval before coercion, so an override flows through the exact same
/// [`input_typed`] path a literal defval would. Inputs without a `title`
/// are never overridden. `None`/empty map = byte-identical to the
/// no-override path.
pub(crate) fn call_input(
    tag: &str,
    positional: &[Value],
    named: Vec<(String, Value)>,
    span: Span,
    source_default: Value,
    overrides: Option<&std::collections::HashMap<String, crate::sweep::InputScalar>>,
) -> Result<Value, EvalError> {
    let Some(order) = input_kwarg_order(tag) else {
        return Err(EvalError::at(span, format!("unknown builtin `{tag}`")));
    };
    let mut defval_provided = !positional.is_empty() || named.iter().any(|(n, _)| n == "defval");
    let mut merged = merge_input_args(positional.to_vec(), &named, order);
    if let Some(map) = overrides {
        // order[1] is always "title" for every input tag.
        let title = merged.get(1).and_then(|v| match v {
            Value::Str(s) => Some(s.as_ref().to_string()),
            _ => None,
        });
        if let Some(title) = title {
            if let Some(ov) = map.get(&title) {
                let v = ov.to_value();
                if merged.is_empty() {
                    merged.push(v);
                } else {
                    merged[0] = v;
                }
                defval_provided = true;
            }
        }
    }
    match tag {
        // PYNE `_handle_input`: the value *is* the defval, unchanged — its
        // type follows the defval's type; nothing is coerced.
        // PYNE `_handle_input_source`: likewise, defaulting to the host's
        // source when omitted (`close` for this engine).
        "input" | "input.source" => {
            if defval_provided {
                Ok(merged.into_iter().next().unwrap_or(Value::Na))
            } else if tag == "input.source" {
                Ok(source_default)
            } else {
                Ok(Value::Na) // PYNE `_handle_input` with no args returns None
            }
        }
        _ => {
            let args: &[Value] = if defval_provided { &merged } else { &[] };
            input_typed(tag, args, span)
        }
    }
}

// ───────────────────────────── color constants (PYNE _NAMED_COLORS) ─────────────────────────────
// Lowercase hex: this engine compares `Value::Color` strings byte-wise, so all
// colors produced here are lowercase (PYNE compares colors byte-wise too, after
// normalizing through `Color`). `grey` is PYNE's alias of `gray`.
pub(crate) const NAMED_COLORS: &[(&str, &str)] = &[
    ("red", "#f23645"),
    ("green", "#22ab94"),
    ("blue", "#2962ff"),
    ("black", "#000000"),
    ("white", "#ffffff"),
    ("gray", "#787b86"),
    ("grey", "#787b86"),
    ("orange", "#ff6d00"),
    ("purple", "#7b1fa2"),
    ("yellow", "#fdd835"),
    ("aqua", "#00bcd4"),
    ("fuchsia", "#e040fb"),
    ("lime", "#00e676"),
    ("maroon", "#880e4f"),
    ("navy", "#311b92"),
    ("olive", "#808000"),
    ("silver", "#b2b5be"),
    ("teal", "#089981"),
];

fn hex_byte(s: &str) -> Option<i64> {
    i64::from_str_radix(s, 16).ok()
}

fn parse_hex_color(hex: &str) -> Option<(i64, i64, i64, i64)> {
    match hex.len() {
        6 => Some((
            hex_byte(hex.get(0..2)?)?,
            hex_byte(hex.get(2..4)?)?,
            hex_byte(hex.get(4..6)?)?,
            255,
        )),
        8 => Some((
            hex_byte(hex.get(0..2)?)?,
            hex_byte(hex.get(2..4)?)?,
            hex_byte(hex.get(4..6)?)?,
            hex_byte(hex.get(6..8)?)?,
        )),
        _ => None,
    }
}

/// PYNE `_parse_color_string`: `rgb()`/`rgba()` strings, named colors
/// (optionally `color.`-prefixed), or hex with optional leading `#`.
/// Case-insensitive. Alpha in `rgba()` may be 0–1 (fraction of 255, rounded)
/// or 0–255.
fn parse_color_str(s: &str) -> Option<(i64, i64, i64, i64)> {
    let raw = s.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let channel = |i: usize| -> Option<i64> {
            let v: f64 = parts[i].parse().ok()?;
            if !v.is_finite() {
                return None;
            }
            Some(v.trunc().clamp(0.0, 255.0) as i64)
        };
        let (r, g, b) = (channel(0)?, channel(1)?, channel(2)?);
        let a = match parts.get(3) {
            None => 255,
            Some(p) => {
                let v: f64 = p.parse().ok()?;
                if !v.is_finite() {
                    return None;
                }
                if (0.0..=1.0).contains(&v) {
                    (v * 255.0).round() as i64
                } else {
                    v.round().clamp(0.0, 255.0) as i64
                }
            }
        };
        return Some((r, g, b, a));
    }
    let name = lower
        .strip_prefix("color.")
        .unwrap_or(lower.as_str())
        .trim();
    if let Some((_, hex)) = NAMED_COLORS.iter().find(|(n, _)| *n == name) {
        return parse_hex_color(hex.trim_start_matches('#'));
    }
    let hex = lower.strip_prefix('#').unwrap_or(lower.as_str());
    parse_hex_color(hex)
}

/// PYNE renders 8-digit hex always; this engine renders 6-digit when opaque
/// (`#rrggbb`) and 8-digit (`#rrggbbaa`) otherwise — matching the golden
/// `color:#rrggbb` convention.
fn fmt_color(r: i64, g: i64, b: i64, a: i64) -> String {
    if a >= 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn packed_rgba(v: f64) -> (i64, i64, i64, i64) {
    let v = v as i128;
    (
        ((v >> 24) & 0xff) as i64,
        ((v >> 16) & 0xff) as i64,
        ((v >> 8) & 0xff) as i64,
        (v & 0xff) as i64,
    )
}

/// Alpha from a Pine transparency percentage (0 = opaque … 100 = invisible).
/// `round` matches PYNE `color.rgb`; `apply_transp_new` truncates like
/// PYNE `color.new` does (`int(255 * (1 - t / 100))`).
fn alpha_from_transp(t: f64, round_instead_of_trunc: bool) -> i64 {
    let t = t.trunc().clamp(0.0, 100.0);
    let a = 255.0 * (1.0 - t / 100.0);
    let a = if round_instead_of_trunc {
        a.round()
    } else {
        a.trunc()
    };
    (a as i64).clamp(0, 255)
}

/// `color.new(color, transp?)` — PYNE `color_new`: na color → na; transp na →
/// left unchanged; other non-numeric transp is ignored (PYNE swallows it).
fn color_new(args: &[Value], span: Span) -> Result<Value, EvalError> {
    arity("color.new", args, 1, 2, span)?;
    let (r, g, b, a0) = match &args[0] {
        Value::Na => return Ok(Value::Na),
        Value::Str(s) | Value::Color(s) => parse_color_str(s)
            .ok_or_else(|| EvalError::at(span, format!("color.new: invalid color {s:?}")))?,
        other => match coerce_num(other) {
            Some(v) => packed_rgba(v),
            None => {
                return Err(EvalError::at(
                    span,
                    format!("color.new: unsupported color {}", super::type_name(other)),
                ))
            }
        },
    };
    let a = match args.get(1) {
        None | Some(Value::Na) => a0,
        Some(t) => match coerce_num(t) {
            Some(tv) if tv.is_finite() => alpha_from_transp(tv, false),
            _ => a0, // PYNE ignores a non-numeric transp
        },
    };
    Ok(Value::Color(std::rc::Rc::from(fmt_color(r, g, b, a))))
}

/// `color.rgb(r, g, b, transp?, a?)` — PYNE `color_rgb`: `transp` is 0–100
/// (rounded), `a` (0–255, truncated) wins over `transp` when both are given.
/// na in r/g/b propagates na; na transp leaves alpha at 255.
fn color_rgb(args: &[Value], span: Span) -> Result<Value, EvalError> {
    arity("color.rgb", args, 3, 5, span)?;
    let mut chans = [0i64; 3];
    for (i, slot) in chans.iter_mut().enumerate() {
        match num_arg(&args[i], "color.rgb", span)? {
            None => return Ok(Value::Na),
            Some(v) => *slot = v.trunc().clamp(0.0, 255.0) as i64,
        }
    }
    let mut a: i64 = match args.get(3) {
        None | Some(Value::Na) => 255,
        Some(t) => match coerce_num(t) {
            Some(tv) if tv.is_finite() => alpha_from_transp(tv, true),
            _ => 255,
        },
    };
    if let Some(av) = args.get(4) {
        match av {
            Value::Na => {}
            _ => {
                if let Some(v) = coerce_num(av) {
                    if v.is_finite() {
                        a = v.trunc().clamp(0.0, 255.0) as i64;
                    }
                }
            }
        }
    }
    Ok(Value::Color(std::rc::Rc::from(fmt_color(
        chans[0], chans[1], chans[2], a,
    ))))
}

fn one_num(
    name: &str,
    args: &[Value],
    span: Span,
    f: impl FnOnce(f64) -> f64,
) -> Result<Value, EvalError> {
    arity(name, args, 1, 1, span)?;
    match num_arg(&args[0], name, span)? {
        None => Ok(Value::Na),
        Some(x) => {
            let r = f(x);
            Ok(if r.is_nan() {
                Value::Na
            } else {
                Value::Float(r)
            })
        }
    }
}

fn variadic_minmax(name: &str, args: &[Value], span: Span, max: bool) -> Result<Value, EvalError> {
    if args.is_empty() {
        return Ok(Value::Na); // PYNE: math.max()/math.min() → na
    }
    match all_nums(name, args, span)? {
        None => Ok(Value::Na),
        Some(ns) => {
            let mut acc = ns[0];
            for x in &ns[1..] {
                acc = if max { acc.max(*x) } else { acc.min(*x) };
            }
            Ok(Value::Float(acc))
        }
    }
}

fn str_pred2(
    name: &str,
    args: &[Value],
    span: Span,
    pred: impl FnOnce(&str, &str) -> bool,
) -> Result<Value, EvalError> {
    arity(name, args, 2, 2, span)?;
    let a = match str_arg(&args[0], name, span)? {
        None => return Ok(Value::Na),
        Some(s) => s,
    };
    let b = match str_arg(&args[1], name, span)? {
        None => return Ok(Value::Na),
        Some(s) => s,
    };
    Ok(Value::Bool(pred(&a, &b)))
}

fn map_str1(
    name: &str,
    args: &[Value],
    span: Span,
    f: impl FnOnce(&str) -> String,
) -> Result<Value, EvalError> {
    arity(name, args, 1, 1, span)?;
    match str_arg(&args[0], name, span)? {
        None => Ok(Value::Na),
        Some(s) => Ok(Value::Str(std::rc::Rc::from(f(&s)))),
    }
}

/// PYNE: input.* returns the default (converted), with a per-kind built-in
/// default when no argument is passed (int→0, float→0.0, bool→false,
/// string→"", color→"#000000"). Slots beyond `defval` (title, minval, …)
/// are accepted and ignored; named args are merged upstream by [`call_input`].
fn input_default(
    args: &[Value],
    span: Span,
    zero: impl FnOnce() -> Value,
    convert: impl FnOnce(&Value, Span) -> Result<Value, EvalError>,
) -> Result<Value, EvalError> {
    match args.first() {
        None => Ok(zero()),
        Some(v) => convert(v, span),
    }
}

/// Fresh array value.
fn make_array(items: Vec<Value>) -> Value {
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(items)))
}

/// Element kind of the typed `array.new_*` constructors (scalar types only;
/// drawing/UDT element types have no representation here and stay unknown
/// members).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrayScalar {
    Float,
    Int,
    Bool,
    Str,
    Color,
}

impl ArrayScalar {
    fn expect_label(self) -> &'static str {
        match self {
            ArrayScalar::Float => "a float (or na)",
            ArrayScalar::Int => "an int (or na)",
            ArrayScalar::Bool => "a bool (or na)",
            ArrayScalar::Str => "a string (or na)",
            ArrayScalar::Color => "a color (or na)",
        }
    }
}

/// Shared size parsing for `array.new*`: at most 2 arguments, series-aware
/// integral coercion (fractional truncates, bool → 0/1), an na size yields
/// an empty array (like PYNE's `_builtin_array_new_empty`, which returns
/// `[]` for a non-int size), and negative sizes error. PYNE's evaluator
/// silently returns `[]` for a bad size; this engine keeps its long-standing
/// strict error for negative sizes only (documented in the card). A zero
/// result means the caller returns an empty array and must not validate
/// `initial`.
fn array_new_size(args: &[Value], what: &str, span: Span) -> Result<usize, EvalError> {
    if args.len() > 2 {
        return Err(EvalError::at(
            span,
            format!("{what} takes at most 2 arguments, got {}", args.len()),
        ));
    }
    match args.first() {
        None => Ok(0),
        Some(v) => match int_arg(v, &format!("{what} size"), span)? {
            // na size: empty array (PYNE `_builtin_array_new_empty`).
            None => Ok(0),
            Some(i) if i < 0 => Err(EvalError::at(
                span,
                format!("{what} size must not be negative"),
            )),
            Some(i) => Ok(i as usize),
        },
    }
}

/// Validate/normalize the typed-constructor `initial` argument.
///
/// `na` is accepted for every kind. A `Series` initial is stored as-is
/// (consistent with `array.push(arr, series)`). Integral floats truncate for
/// `new_int` (same rule as `int_arg`). Everything else must match the kind.
fn coerce_array_initial(
    v: &Value,
    kind: ArrayScalar,
    tag: &str,
    span: Span,
) -> Result<Value, EvalError> {
    if matches!(v, Value::Series(_)) {
        return Ok(v.clone());
    }
    if is_na_value(v) {
        return Ok(Value::Na);
    }
    match (kind, v) {
        (ArrayScalar::Float, Value::Int(i)) => Ok(Value::Float(*i as f64)),
        (ArrayScalar::Float, Value::Float(f)) => Ok(Value::Float(*f)),
        (ArrayScalar::Float, Value::Bool(b)) => Ok(Value::Float(if *b { 1.0 } else { 0.0 })),
        (ArrayScalar::Int, Value::Int(i)) => Ok(Value::Int(*i)),
        (ArrayScalar::Int, Value::Bool(b)) => Ok(Value::Int(*b as i64)),
        (ArrayScalar::Int, Value::Float(f)) => Ok(Value::Int(f.trunc() as i64)),
        (ArrayScalar::Bool, Value::Bool(b)) => Ok(Value::Bool(*b)),
        (ArrayScalar::Str, Value::Str(s)) => Ok(Value::Str(s.clone())),
        (ArrayScalar::Color, Value::Color(c)) => Ok(Value::Color(c.clone())),
        _ => Err(EvalError::at(
            span,
            format!(
                "{tag} initial: expected {}, got {}",
                kind.expect_label(),
                super::type_name(v)
            ),
        )),
    }
}

/// Validate the drawing-typed constructor `initial` argument (38c).
///
/// `na` is accepted for every kind and a `Series` initial is stored as-is
/// (consistent with the scalar constructors). `line`/`label`/`table`
/// handles are plain `Int`s in this engine, so those accept any `Int`;
/// `box`/`linefill`/`polyline`/`chart.point` carry distinct value kinds and
/// must match.
fn coerce_drawing_initial(v: &Value, tag: &str, span: Span) -> Result<Value, EvalError> {
    if matches!(v, Value::Series(_)) {
        return Ok(v.clone());
    }
    if is_na_value(v) {
        return Ok(Value::Na);
    }
    let (ok, expected) = match tag {
        "array.new_box" => (matches!(v, Value::Box(_)), "a box (or na)"),
        "array.new_linefill" => (matches!(v, Value::Linefill(_)), "a linefill (or na)"),
        "array.new_polyline" => (matches!(v, Value::Polyline(_)), "a polyline (or na)"),
        "array.new_chart.point" => (matches!(v, Value::ChartPoint(_)), "a chart.point (or na)"),
        // line/label/table handles are `Int`s; no distinct value kind.
        _ => (matches!(v, Value::Int(_)), "an int handle (or na)"),
    };
    if ok {
        Ok(v.clone())
    } else {
        Err(EvalError::at(
            span,
            format!(
                "{tag} initial_value: expected {}, got {}",
                expected,
                super::type_name(v)
            ),
        ))
    }
}

/// Shared array argument check + access.
fn with_array(
    v: &Value,
    what: &str,
    span: Span,
    f: impl FnOnce(&std::rc::Rc<std::cell::RefCell<Vec<Value>>>) -> Result<Value, EvalError>,
) -> Result<Value, EvalError> {
    match v {
        Value::Array(a) => f(a),
        other => Err(EvalError::at(
            span,
            format!("{what} expects an array, got {}", super::type_name(other)),
        )),
    }
}

/// Numeric coercion that never fails (PYNE `_as_num`): na → None (skip), numeric strings parse.
fn coerce_num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Str(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// PYNE `_as_scalar`: unwrap a series to its current slot value, take the
/// last element of an array, pass anything else through unchanged.
fn as_scalar(v: &Value) -> Value {
    match v {
        Value::Series(s) => s.current_slot().to_value(),
        Value::Array(a) => a.borrow().last().cloned().unwrap_or(Value::Na),
        other => other.clone(),
    }
}

/// PYNE `_numeric_values` (covariance/median/avg/sum/min/max family):
/// snapshot each element (series → current slot), then keep numeric ones —
/// bools coerce to 0/1, numeric strings parse, na/NaN/non-numeric drop out.
fn numeric_values(items: &[Value]) -> Vec<f64> {
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let item = match raw {
            Value::Series(s) => s.current_slot().to_value(),
            other => other.clone(),
        };
        match item {
            Value::Na => {}
            Value::Bool(b) => out.push(if b { 1.0 } else { 0.0 }),
            Value::Int(i) => out.push(i as f64),
            Value::Float(f) if !f.is_nan() => out.push(f),
            Value::Str(s) => {
                if let Ok(f) = s.trim().parse::<f64>() {
                    if !f.is_nan() {
                        out.push(f);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Snapshot a possibly-Series element for ordering. Unlike `as_scalar`, an
/// Array element stays an Array (PYNE compares lists lexicographically).
fn array_order_value(v: &Value) -> Value {
    match v {
        Value::Series(s) => s.current_value(),
        other => other.clone(),
    }
}

/// Numeric view used by array ordering: bool is numeric in Python, numeric
/// strings are not (Python raises TypeError on `"2" < 1`).
fn order_number(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if !f.is_nan() => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if !f.is_nan() => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => s.trim().parse::<f64>().ok().filter(|f| !f.is_nan()),
        _ => None,
    }
}

fn order_type_rank(v: &Value) -> u8 {
    match v {
        Value::Bool(_) => 0,
        Value::Float(_) => 1,
        Value::Int(_) => 2,
        Value::Str(_) | Value::Color(_) => 3,
        Value::Na => 5,
        _ => 4,
    }
}

/// Total order for `array.sort`/`array.sort_indices`/percentiles: numbers
/// numerically, strings/colors lexicographically, `na`/NaN last. Mixed
/// incomparable values fall back to `(type rank, debug repr)` so a sort
/// never panics (PYNE falls back to `(str(type), str(value))`).
fn array_order_cmp(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a = array_order_value(a);
    let b = array_order_value(b);
    let (an, bn) = (is_na_value(&a), is_na_value(&b));
    match (an, bn) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    if let (Some(x), Some(y)) = (order_number(&a), order_number(&b)) {
        return x.partial_cmp(&y).unwrap_or(Ordering::Equal);
    }
    match (&a, &b) {
        (Value::Str(x), Value::Str(y))
        | (Value::Color(x), Value::Color(y))
        | (Value::Str(x), Value::Color(y))
        | (Value::Color(x), Value::Str(y)) => x.cmp(y),
        _ => order_type_rank(&a)
            .cmp(&order_type_rank(&b))
            .then_with(|| format!("{a:?}").cmp(&format!("{b:?}"))),
    }
}

/// PYNE `_key_lt` comparison used by `array.percentrank`: `None` means the
/// two values are not comparable (Python TypeError → na).
fn array_partial_cmp(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    let a = array_order_value(a);
    let b = array_order_value(b);
    if is_na_value(&a) || is_na_value(&b) {
        return None;
    }
    if let (Some(x), Some(y)) = (order_number(&a), order_number(&b)) {
        return x.partial_cmp(&y);
    }
    match (&a, &b) {
        (Value::Str(x), Value::Str(y))
        | (Value::Color(x), Value::Color(y))
        | (Value::Str(x), Value::Color(y))
        | (Value::Color(x), Value::Str(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

/// PYNE equality for array membership/search: two `na`/NaN payloads match
/// (`None in [None]` is true), unlike the engine's general `Value::eq`.
fn array_values_eq(a: &Value, b: &Value) -> bool {
    (is_na_value(a) && is_na_value(b)) || a == b
}

/// PYNE `_udt_field_key`: extract a UDT field by const name or field index;
/// non-objects and missing fields pass through unchanged.
fn array_field_key(item: &Value, field: Option<&Value>) -> Value {
    let Some(field) = field else {
        return item.clone();
    };
    let Value::Object(obj) = item else {
        return item.clone();
    };
    let obj = obj.borrow();
    match field {
        Value::Str(name) => obj
            .fields
            .iter()
            .find(|(n, _)| n.as_str() == name.as_ref())
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| item.clone()),
        other => match order_number(other) {
            Some(f) if f.is_finite() && f >= 0.0 => obj
                .fields
                .get(f as usize)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| item.clone()),
            _ => item.clone(),
        },
    }
}

/// PYNE `_is_descending_order`: bool → itself; negative number → descending;
/// text containing "desc" → descending.
pub(crate) fn array_is_descending(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Int(i) => *i < 0,
        Value::Float(f) => *f < 0.0,
        Value::Str(s) => s.to_lowercase().contains("desc"),
        Value::Series(s) => array_is_descending(&s.current_value()),
        _ => false,
    }
}

/// PYNE `_parse_sort_args`: `(reverse, sort_field)`. A two-argument second
/// value is `order` when it is bool/±1/"asc…"/"desc…", otherwise the UDT
/// `sort_field` (name or field index).
fn array_sort_args(args: &[Value]) -> (bool, Option<Value>) {
    let mut reverse = false;
    let mut field = None;
    if args.len() <= 1 {
        return (reverse, field);
    }
    if args.len() >= 3 {
        reverse = array_is_descending(&args[1]);
        field = Some(args[2].clone());
        return (reverse, field);
    }
    match &args[1] {
        Value::Na => {}
        Value::Str(s) => {
            let low = s.to_lowercase();
            if matches!(low.as_str(), "ascending" | "descending" | "asc" | "desc") {
                reverse = array_is_descending(&args[1]);
            } else {
                field = Some(args[1].clone());
            }
        }
        Value::Int(_) | Value::Float(_) => {
            let f = order_number(&args[1]).unwrap_or(0.0);
            if f == 1.0 || f == -1.0 {
                reverse = array_is_descending(&args[1]);
            } else {
                field = Some(args[1].clone());
            }
        }
        other => reverse = array_is_descending(other),
    }
    (reverse, field)
}

/// Comparator behind `array.sort`/`array.sort_indices`: `na` (and NaN) are
/// always last, regardless of direction (PYNE `_sort_with_na_last`).
pub(crate) fn array_sort_cmp(
    a: &Value,
    b: &Value,
    field: Option<&Value>,
    reverse: bool,
) -> std::cmp::Ordering {
    let ka = array_field_key(a, field);
    let kb = array_field_key(b, field);
    let (an, bn) = (is_na_value(&ka), is_na_value(&kb));
    if an || bn {
        return an.cmp(&bn);
    }
    let ord = array_order_cmp(&ka, &kb);
    if reverse {
        ord.reverse()
    } else {
        ord
    }
}

fn array_sort_in_place(elems: &mut [Value], reverse: bool, field: Option<&Value>) {
    elems.sort_by(|a, b| array_sort_cmp(a, b, field, reverse));
}

/// PYNE `_resolve_search_field`: an omitted `sort_field` defaults to field 0
/// when the array holds UDT objects.
fn binary_search_field(elems: &[Value], explicit: Option<&Value>) -> Option<Value> {
    if let Some(v) = explicit {
        return Some(v.clone());
    }
    if elems.iter().any(|v| matches!(v, Value::Object(_))) {
        return Some(Value::Int(0));
    }
    None
}

fn binary_search_any(elems: &[Value], target: &Value, field: Option<&Value>) -> i64 {
    let mut lo: i64 = 0;
    let mut hi = elems.len() as i64 - 1;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let key = array_field_key(&elems[mid as usize], field);
        if array_values_eq(&key, target) {
            return mid;
        }
        if array_order_cmp(&key, target) == std::cmp::Ordering::Less {
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    -1
}

fn binary_search_leftmost(elems: &[Value], target: &Value, field: Option<&Value>) -> i64 {
    let mut lo = 0usize;
    let mut hi = elems.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        let key = array_field_key(&elems[mid], field);
        if array_order_cmp(&key, target) == std::cmp::Ordering::Less {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo < elems.len() && array_values_eq(&array_field_key(&elems[lo], field), target) {
        lo as i64
    } else {
        -1
    }
}

/// PYNE `_builtin_array_binary_search_rightmost`: last match, or `-1`.
///
/// Primitive arrays with an `na` target or any `na` element fall back to a
/// linear last-occurrence scan (PYNE's reference soft-fail for unsorted/`na`
/// input); everything else uses the rightmost binary search.
fn binary_search_rightmost(elems: &[Value], target: &Value, field: Option<&Value>) -> i64 {
    if field.is_none()
        && (is_na_value(target) || elems.iter().any(|v| is_na_value(&array_order_value(v))))
    {
        let mut last = -1;
        for (i, raw) in elems.iter().enumerate() {
            if array_values_eq(&array_order_value(raw), target) {
                last = i as i64;
            }
        }
        return last;
    }
    let mut lo = 0usize;
    let mut hi = elems.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        let key = array_field_key(&elems[mid], field);
        // `target < key(mid)` → the last match is left of `mid`.
        if array_order_cmp(target, &key) == std::cmp::Ordering::Less {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    if lo > 0 && array_values_eq(&array_field_key(&elems[lo - 1], field), target) {
        (lo - 1) as i64
    } else {
        -1
    }
}

/// Apply an optional `array.every`/`array.some` predicate.
///
/// PYNE's documented Pine form is the unary bool-array read; its optional
/// callable second argument is an extension. `Ok(None)` means "not callable"
/// so the caller applies PYNE's fallback (`every` → truthiness, `some` →
/// error). User functions and builtins are both callable here.
fn apply_array_predicate(
    pred: &Value,
    elems: &[Value],
    span: Span,
    env: &mut Env,
) -> Result<Option<Vec<bool>>, EvalError> {
    let mut out = Vec::with_capacity(elems.len());
    match pred {
        Value::Function(f) => {
            for item in elems {
                let v = super::eval_call(f, span, std::slice::from_ref(item), &[], env, 0)?;
                out.push(v.truthy());
            }
            Ok(Some(out))
        }
        Value::Builtin(tag) => {
            for item in elems {
                let v = call_builtin(tag, std::slice::from_ref(item), span, env)?;
                out.push(v.truthy());
            }
            Ok(Some(out))
        }
        _ => Ok(None),
    }
}

/// Percentile argument: numeric scalar in `[0, 100]`; `na`, non-numeric and
/// out-of-range values keep PYNE's spanned error.
fn percentile_arg(v: &Value, span: Span) -> Result<f64, EvalError> {
    let scalar = match v {
        Value::Series(s) => s.current_value(),
        other => other.clone(),
    };
    let p = match scalar {
        Value::Int(i) => i as f64,
        Value::Float(f) if f.is_finite() => f,
        Value::Bool(b) => {
            if b {
                1.0
            } else {
                0.0
            }
        }
        _ => return Err(EvalError::at(span, "Percentile must be between 0 and 100")),
    };
    if (0.0..=100.0).contains(&p) {
        Ok(p)
    } else {
        Err(EvalError::at(span, "Percentile must be between 0 and 100"))
    }
}

/// Total-order key for `array.mode` grouping. Numbers (int/float/bool) share
/// one bucket keyed by the order-isomorphic image of the f64 bits (`-0.0`
/// unified with `+0.0`, NaN canonicalized); ints beyond 2^53 lose exactness,
/// an accepted edge. Strings/colors group by text, na in its own group,
/// everything else (series/objects/…) by identity of the `Rc` pointer.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum ModeKey {
    Num(u64),
    Text(String),
    Na,
    Other(String),
}

fn orderable_f64(f: f64) -> u64 {
    let f = if f == 0.0 { 0.0 } else { f }; // unify -0.0 / +0.0
    let f = if f.is_nan() { f64::NAN } else { f }; // canonical NaN
    let b = f.to_bits();
    if b & 0x8000_0000_0000_0000 == 0 {
        b | 0x8000_0000_0000_0000
    } else {
        !b
    }
}

fn mode_key(v: &Value) -> ModeKey {
    match v {
        Value::Int(i) => ModeKey::Num(orderable_f64(*i as f64)),
        Value::Bool(b) => ModeKey::Num(orderable_f64(if *b { 1.0 } else { 0.0 })),
        Value::Float(f) => ModeKey::Num(orderable_f64(*f)),
        Value::Str(s) | Value::Color(s) => ModeKey::Text(s.to_string()),
        Value::Na => ModeKey::Na,
        Value::Series(s) => ModeKey::Other(format!("series:{:p}", std::rc::Rc::as_ptr(s))),
        Value::Array(a) => ModeKey::Other(format!("array:{:p}", std::rc::Rc::as_ptr(a))),
        Value::Object(o) => ModeKey::Other(format!("object:{:p}", std::rc::Rc::as_ptr(o))),
        other => ModeKey::Other(format!("{other:?}")),
    }
}

/// Index coercion for array builtins.
fn index_arg(v: &Value, what: &str, span: Span) -> Result<Option<i64>, EvalError> {
    super::index_value(v, what, span)
}

/// Structural `na` check including `na`-valued series/floats.
pub(crate) fn is_na_value(v: &Value) -> bool {
    match v {
        Value::Na => true,
        Value::Float(f) => f.is_nan(),
        Value::Series(s) => s.current().is_nan(),
        _ => false,
    }
}

/// Channel read for `color.r/g/b/t` and `color.from_gradient`, mirroring
/// PYNE's `_as_color`: na/unparseable -> (0,0,0,0); bool/other objects ->
/// (0,0,0,255); packed ints decode RGBA; strings parse via `parse_color_str`.
fn color_channels_loose(v: &Value) -> (i64, i64, i64, i64) {
    match v {
        Value::Na => (0, 0, 0, 0),
        Value::Str(s) | Value::Color(s) => parse_color_str(s).unwrap_or((0, 0, 0, 0)),
        Value::Int(_) | Value::Float(_) => packed_rgba(match v {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            _ => 0.0,
        }),
        Value::Bool(_) => (0, 0, 0, 255),
        Value::Series(sr) => {
            let cur = sr.current();
            if cur.is_nan() {
                (0, 0, 0, 0)
            } else {
                packed_rgba(cur)
            }
        }
        _ => (0, 0, 0, 255),
    }
}

/// 0–100 transparency from an alpha byte (PYNE `color.t`).
fn transp_of(a: i64) -> i64 {
    (((1.0 - a as f64 / 255.0) * 100.0).trunc() as i64).clamp(0, 100)
}

/// Single-pass `str.format_time`. `ms` is epoch milliseconds (already
/// seconds-adjusted by the caller); `tz_offset_secs` is east-of-UTC.
/// Tokens (longest match wins): yyyy yy | MMMM MMM MM M | dd d | HH H hh h |
/// mm m | ss s | a | zzz z. Unknown text passes through; single quotes are
/// dropped after substitution (PYNE parity).
fn py_format_time(ms: f64, fmt: &str, tz_offset_secs: i64) -> String {
    let total = (ms / 1000.0).floor() as i64 + tz_offset_secs;
    let days = total.div_euclid(86_400);
    let rem = total.rem_euclid(86_400);
    let (y, mo, d) = super::timeframe::civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const MONTHS_ABBR: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month_idx = (mo as usize).saturating_sub(1).min(11);
    let hour12 = {
        let h = hour % 12;
        if h == 0 {
            12
        } else {
            h
        }
    };
    let ampm = if hour < 12 { "AM" } else { "PM" };
    let off_abs = tz_offset_secs.unsigned_abs();
    let off_sign = if tz_offset_secs < 0 { "-" } else { "+" };
    let z_long = if tz_offset_secs == 0 {
        "UTC".to_string()
    } else {
        format!(
            "{off_sign}{:02}:{:02}",
            off_abs / 3600,
            (off_abs % 3600) / 60
        )
    };
    let z_short = format!(
        "{off_sign}{:02}{:02}",
        off_abs / 3600,
        (off_abs % 3600) / 60
    );
    let tokens: &[(&str, String)] = &[
        ("yyyy", format!("{y:04}")),
        ("MMMM", MONTHS[month_idx].to_string()),
        ("MMM", MONTHS_ABBR[month_idx].to_string()),
        ("yy", format!("{:02}", y.rem_euclid(100))),
        ("MM", format!("{mo:02}")),
        ("dd", format!("{d:02}")),
        ("HH", format!("{hour:02}")),
        ("hh", format!("{hour12:02}")),
        ("mm", format!("{minute:02}")),
        ("ss", format!("{second:02}")),
        ("zzz", z_long),
        ("M", format!("{mo}")),
        ("d", format!("{d}")),
        ("H", format!("{hour}")),
        ("h", format!("{hour12}")),
        ("m", format!("{minute}")),
        ("s", format!("{second}")),
        ("a", ampm.to_string()),
        ("z", z_short),
    ];
    let mut out = String::with_capacity(fmt.len() + 16);
    let bytes = fmt.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &fmt[i..];
        // longest-match wins; tokens are ASCII
        let mut matched = false;
        for tok in [
            "yyyy", "MMMM", "MMM", "yy", "MM", "dd", "HH", "hh", "mm", "ss", "zzz",
        ] {
            if rest.starts_with(tok) {
                let val = tokens.iter().find(|(t, _)| *t == tok).unwrap().1.clone();
                out.push_str(&val);
                i += tok.len();
                matched = true;
                break;
            }
        }
        if !matched {
            for tok in ["M", "d", "H", "h", "m", "s", "a", "z"] {
                if rest.starts_with(tok) {
                    let val = tokens.iter().find(|(t, _)| *t == tok).unwrap().1.clone();
                    out.push_str(&val);
                    i += tok.len();
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            // copy one UTF-8 char verbatim
            let ch_len = utf8_len(bytes[i]);
            out.push_str(&fmt[i..i + ch_len]);
            i += ch_len;
        }
    }
    out.chars().filter(|c| *c != '\'').collect()
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first < 0xE0 {
        2
    } else if first < 0xF0 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod bare_alias_tests {
    use super::{bare_alias, global_builtin};

    /// The 67 `alias` rows from `parity/bare-aliases.tsv` whose target exists.
    const SUPPORTED: &[(&str, &str)] = &[
        ("abs", "math.abs"),
        ("acos", "math.acos"),
        ("alma", "ta.alma"),
        ("asin", "math.asin"),
        ("atan", "math.atan"),
        ("atr", "ta.atr"),
        ("avg", "math.avg"),
        ("barssince", "ta.barssince"),
        ("bb", "ta.bb"),
        ("bbw", "ta.bbw"),
        ("cci", "ta.cci"),
        ("ceil", "math.ceil"),
        ("change", "ta.change"),
        ("cos", "math.cos"),
        ("cross", "ta.cross"),
        ("crossover", "ta.crossover"),
        ("crossunder", "ta.crossunder"),
        ("cum", "ta.cum"),
        ("dema", "ta.dema"),
        ("dmi", "ta.dmi"),
        ("ema", "ta.ema"),
        ("exp", "math.exp"),
        ("falling", "ta.falling"),
        ("floor", "math.floor"),
        ("highest", "ta.highest"),
        ("highestbars", "ta.highestbars"),
        ("hma", "ta.hma"),
        ("kc", "ta.kc"),
        ("kcw", "ta.kcw"),
        ("linreg", "ta.linreg"),
        ("log", "math.log"),
        ("log10", "math.log10"),
        ("lowest", "ta.lowest"),
        ("lowestbars", "ta.lowestbars"),
        ("macd", "ta.macd"),
        ("max", "math.max"),
        ("min", "math.min"),
        ("mom", "ta.mom"),
        ("pivothigh", "ta.pivothigh"),
        ("pivotlow", "ta.pivotlow"),
        ("pow", "math.pow"),
        ("random", "math.random"),
        ("rising", "ta.rising"),
        ("rma", "ta.rma"),
        ("roc", "ta.roc"),
        ("round", "math.round"),
        ("round_to_mintick", "math.round_to_mintick"),
        ("rsi", "ta.rsi"),
        ("sar", "ta.sar"),
        ("security", "request.security"),
        ("security_lower_tf", "request.security_lower_tf"),
        ("sign", "math.sign"),
        ("sin", "math.sin"),
        ("sma", "ta.sma"),
        ("sqrt", "math.sqrt"),
        ("stdev", "ta.stdev"),
        ("stoch", "ta.stoch"),
        ("sum", "math.sum"),
        ("supertrend", "ta.supertrend"),
        ("swma", "ta.swma"),
        ("tan", "math.tan"),
        ("tema", "ta.tema"),
        ("tonumber", "str.tonumber"),
        ("tostring", "str.tostring"),
        ("valuewhen", "ta.valuewhen"),
        ("vwma", "ta.vwma"),
        ("wma", "ta.wma"),
        // slice 31c: the last 33 rows
        ("accdist", "ta.accdist"),
        ("ad", "ta.accdist"),
        ("cmo", "ta.cmo"),
        ("cog", "ta.cog"),
        ("correlation", "ta.correlation"),
        ("dev", "ta.dev"),
        ("heikinashi", "ticker.heikinashi"),
        ("iii", "ta.iii"),
        ("kagi", "ticker.kagi"),
        ("kama", "ta.kama"),
        ("linebreak", "ticker.linebreak"),
        ("median", "ta.median"),
        ("mfi", "ta.mfi"),
        ("mode", "ta.mode"),
        ("nvi", "ta.nvi"),
        ("obv", "ta.obv"),
        (
            "percentile_linear_interpolation",
            "ta.percentile_linear_interpolation",
        ),
        ("percentile_nearest_rank", "ta.percentile_nearest_rank"),
        ("percentrank", "ta.percentrank"),
        ("pivot_point_levels", "ta.pivot_point_levels"),
        ("pointfigure", "ticker.pointfigure"),
        ("pvi", "ta.pvi"),
        ("pvt", "ta.pvt"),
        ("rci", "ta.rci"),
        ("renko", "ticker.renko"),
        ("tsi", "ta.tsi"),
        ("variance", "ta.variance"),
        ("vpt", "ta.pvt"),
        ("vwap", "ta.vwap"),
        ("wad", "ta.wad"),
        ("willr", "ta.wpr"),
        ("wpr", "ta.wpr"),
        ("wvad", "ta.wvad"),
    ];

    #[test]
    fn table_is_exactly_the_100_alias_rows() {
        assert_eq!(SUPPORTED.len(), 100);
        for (bare, target) in SUPPORTED {
            assert_eq!(
                bare_alias(bare),
                Some(*target),
                "alias {bare} should map to {target}"
            );
        }
    }

    #[test]
    fn every_alias_row_resolves() {
        // All 100 `alias` rows in `parity/bare-aliases.tsv` now resolve; the
        // last 33 landed with the slice-31c `ta.*` / `ticker.*` targets.
        assert_eq!(
            SUPPORTED
                .iter()
                .filter(|(b, _)| bare_alias(b).is_some())
                .count(),
            100
        );
    }

    #[test]
    fn global_builtin_keeps_its_own_names_first() {
        assert_eq!(global_builtin("na"), Some("na"));
        assert_eq!(global_builtin("nz"), Some("nz"));
        assert_eq!(global_builtin("sma"), Some("ta.sma"));
        assert_eq!(global_builtin("abs"), Some("math.abs"));
        assert_eq!(global_builtin("nope"), None);
    }
}
