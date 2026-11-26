// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Slice 7j-b: dynamic series index (`series[series]`).
//!
//! `x[idx]` where `idx` is a *series* rather than a scalar: Pine evaluates
//! the index at the current bar only. The rules exercised here (matching
//! PYNE, `ast/evaluator/names.py::visit_Subscript` / `_coerce_pine_offset`):
//!
//! - the offset is read at the current bar (never a lookback into the index
//!   series itself): `close[n]` uses today's `n`;
//! - float offsets truncate toward zero (`1.9 -> 1`, `-1.9 -> -1`,
//!   `-0.5 -> 0`); non-finite offsets (NaN / ±inf) are `na` — never a
//!   saturated integer, never an error;
//! - `na` index → `na` (both for a literal `Value::Na` offset and for a
//!   series whose current slot is `na`, e.g. the NaN slot `ta.highestbars`
//!   produces before its window fills);
//! - negative offsets on series history → `na`; out-of-range → `na`;
//! - arrays keep Python-style negative wrap (`arr[-1]` is the last element;
//!   out-of-range reads yield `na`) — pinned by tests/eval_arrays.rs;
//! - writes through a series/tracked index (`arr[i] = v`) use the same rules;
//! - interpreter and IR agree (parity over both backends).
//!
//! Fixture bars (mirrors tests/eval_series_history.rs):
//!   (10, 12, 9, 11, 1000, 1000)
//!   (12, 15, 11, 14, 2000, 2000)
//!   (14, 16, 13, 13, 3000, 3000)

use pyne::eval::{eval_bars, eval_bars_full, Bar, EvalOutput, Value};
use pyne::ir::eval_bars_ir;
use pyne::parser::parse;

fn bars() -> Vec<Bar> {
    vec![
        Bar::new(10.0, 12.0, 9.0, 11.0, 1000.0, 1000),
        Bar::new(12.0, 15.0, 11.0, 14.0, 2000.0, 2000),
        Bar::new(14.0, 16.0, 13.0, 13.0, 3000.0, 3000),
    ]
}

fn run(src: &str) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}"));
    eval_bars(&script, &bars()).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}"))
}

fn run_err(src: &str) -> pyne::eval::EvalError {
    let script = parse(src).unwrap();
    eval_bars(&script, &bars()).unwrap_err()
}

fn s(v: &Value) -> String {
    match v {
        Value::Na => "na".to_string(),
        Value::Int(i) => format!("int:{i}"),
        Value::Float(f) => {
            let s = format!("{f}");
            if s.chars().any(|c| c == '.' || c == 'e' || c == 'E') {
                format!("float:{s}")
            } else {
                format!("float:{s}.0")
            }
        }
        Value::Bool(b) => format!("bool:{b}"),
        Value::Str(s) => format!("str:{s}"),
        Value::Series(sr) => format!("series({})", sr.current()),
        other => format!("{other:?}"),
    }
}

fn check(src: &str, expected: &[&str]) {
    let got: Vec<String> = run(src).iter().map(s).collect();
    let want: Vec<String> = expected.iter().map(|e| e.to_string()).collect();
    assert_eq!(got, want, "for {src:?}");
}

// ─────────────── per-bar varying index (series-typed offset)

#[test]
fn series_offset_varies_per_bar() {
    // bar_index % 2 is a tracked Int binding: 0, 1, 0.
    check(
        "n = bar_index % 2\nclose[n]\n",
        &["float:11.0", "float:11.0", "float:13.0"],
    );
    check(
        "n = bar_index % 2\nhigh[n]\n",
        &["float:12.0", "float:12.0", "float:16.0"],
    );
}

#[test]
fn series_offset_from_ta_call() {
    // ta.highestbars(close, 2): NaN until the window fills, then 0 or -1.
    // bar0: window not full -> na; bar1: max is current bar -> 0;
    // bar2: window [14, 13], max one bar back -> -1 (negative -> na).
    check(
        "h = ta.highestbars(close, 2)\nclose[h]\n",
        &["na", "float:14.0", "na"],
    );
}

#[test]
fn index_from_input_int() {
    // lb is a tracked binding (input.int binds an Int); read at the current bar.
    check(
        "lb = input.int(1, title = 'lb')\nclose[lb]\n",
        &["na", "float:11.0", "float:14.0"],
    );
    check(
        "lb = input.int(0, title = 'lb')\nclose[lb]\n",
        &["float:11.0", "float:14.0", "float:13.0"],
    );
}

#[test]
fn bool_series_offset_reads_as_zero_or_one() {
    // false -> 0 (current bar), true -> 1 (one bar back), like scalar bool.
    check(
        "b = bar_index > 0\nclose[b]\n",
        &["float:11.0", "float:11.0", "float:14.0"],
    );
}

// ─────────────── float offsets: truncate toward zero

#[test]
fn float_series_offset_truncates_toward_zero() {
    // bar_index / 2.0 -> 0.0, 0.5, 1.0 → truncated offsets 0, 0, 1
    check(
        "f = bar_index / 2.0\nclose[f]\n",
        &["float:11.0", "float:14.0", "float:14.0"],
    );
}

#[test]
fn float_literal_offset_truncates_toward_zero() {
    check("close[1.9]\n", &["na", "float:11.0", "float:14.0"]);
    check("close[2.5]\n", &["na", "na", "float:11.0"]);
    // trunc toward zero: -1.9 -> -1 (na on history), -0.5 -> 0 (current bar)
    check("close[-1.9]\n", &["na", "na", "na"]);
    check("close[-0.5]\n", &["float:11.0", "float:14.0", "float:13.0"]);
}

// ─────────────── na / non-finite offsets

#[test]
fn na_offset_yields_na() {
    // bare na scalar offset (never tracked)
    check("m = na\nclose[m]\n", &["na", "na", "na"]);
    // literal na expression
    check("close[na]\n", &["na", "na", "na"]);
}

#[test]
fn nonfinite_series_slot_yields_na_not_error() {
    // ta.highestbars stores NaN into its float series before the window
    // fills; using that series directly as an offset must yield na, not
    // abort the bar loop (PYNE soft-fail).
    check(
        "h = ta.highestbars(close, 2)\nclose[h]\n",
        &["na", "float:14.0", "na"],
    );
    // non-finite *scalar* offsets are na too (1e999 parses to inf)
    check("close[1e999]\n", &["na", "na", "na"]);
    check("close[-1e999]\n", &["na", "na", "na"]);
}

// ─────────────── negative / out-of-range offsets

#[test]
fn negative_series_offset_is_na() {
    check("n = bar_index - 10\nclose[n]\n", &["na", "na", "na"]);
    check("n = -1\nclose[n]\n", &["na", "na", "na"]);
}

#[test]
fn out_of_range_series_offset_is_na() {
    check("n = bar_index + 100\nclose[n]\n", &["na", "na", "na"]);
    check("close[100]\n", &["na", "na", "na"]);
    check("n = bar_index + 1\nclose[n]\n", &["na", "na", "na"]);
}

// ─────────────── arrays with a series index

#[test]
fn array_subscript_with_series_index() {
    check(
        "a = array.from(10, 20, 30)\ni = bar_index % 3\na[i]\n",
        &["int:10", "int:20", "int:30"],
    );
    // float series offset truncates toward zero before subscripting
    check(
        "a = array.from(10, 20, 30)\nf = bar_index + 0.5\na[f]\n",
        &["int:10", "int:20", "int:30"],
    );
    // out-of-range reads yield na
    check(
        "a = array.from(10, 20, 30)\ni = bar_index + 3\na[i]\n",
        &["na", "na", "na"],
    );
    // huge offsets saturate to i64::MAX, then fail wrap_index -> na (no panic)
    check(
        "a = array.from(10, 20, 30)\na[1e999]\n",
        &["na", "na", "na"],
    );
}

#[test]
fn array_subscript_negative_serial_index_wraps() {
    // Arrays keep Python-style negative wrap (pinned by tests/eval_arrays.rs);
    // series history does NOT wrap (see negative_series_offset_is_na).
    check(
        "a = array.from(10, 20, 30)\ni = bar_index - 2\na[i]\n",
        &["int:20", "int:30", "int:10"],
    );
}

#[test]
fn array_subscript_assignment_with_series_index() {
    check(
        "a = array.from(10, 20, 30)\ni = bar_index % 3\na[i] := i * 100\na[i]\n",
        &["int:0", "int:100", "int:200"],
    );
}

// ─────────────── 106_ind_halftrend shape: everything up to the var boundary

#[test]
fn halftrend_dynamic_lookback_lines_up_to_var_boundary() {
    // Lines 37-38 of 106_ind_halftrend.pine: `high[math.abs(ta.highestbars(amplitude))]`.
    // This is the dynamic-index path; it works. Float offsets truncate,
    // na propagates, nothing panics.
    check(
        "amplitude = input.int(2, title = 'Amplitude')\n\
         highPrice = high[math.abs(ta.highestbars(amplitude))]\n\
         highPrice\n",
        &["na", "float:15.0", "float:16.0"],
    );
    check(
        "amplitude = input.int(2, title = 'Amplitude')\n\
         lowPrice = low[math.abs(ta.lowestbars(amplitude))]\n\
         lowPrice\n",
        &["na", "float:9.0", "float:11.0"],
    );
}

#[test]
fn halftrend_var_int_boundary_still_errors() {
    // 106_ind_halftrend.pine line 60 col 14 is `trend[1]` with
    //   var int trend = 0
    // `var` bindings stay scalar snapshots (Pine var semantics); subscripting
    // one is still the documented "subscripting int" error. This is the
    // boundary this slice does NOT cross (see card 7j-b; 106 stays at 60:14).
    let err = run_err(
        "var int trend = 0\n\
         trend := trend + 1\n\
         trend[1]\n",
    );
    assert!(
        err.message.contains("subscripting int"),
        "unexpected error: {}",
        err.message
    );
}

// ─────────────── interpreter / IR parity

fn norm_val(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let inner: Vec<String> = items.borrow().iter().map(norm_val).collect();
            format!("[{}]", inner.join(","))
        }
        other => format!("{other}"),
    }
}

fn norm_out(o: &EvalOutput) -> String {
    let vals: Vec<String> = o.values.iter().map(norm_val).collect();
    format!(
        "values={:?} plots={:?} library={:?} exports={:?}",
        vals, o.plots, o.library, o.exports
    )
}

fn assert_parity(src: &str) {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let interp = eval_bars_full(&script, &bars());
    let ir = eval_bars_ir(&script, &bars());
    match (&interp, &ir) {
        (Ok(a), Ok(b)) => assert_eq!(norm_out(a), norm_out(b), "{src:?}"),
        (Err(a), Err(b)) => {
            assert_eq!(a.message, b.message, "error message diverges for {src:?}");
            assert_eq!(a.span, b.span, "error span diverges for {src:?}");
        }
        _ => panic!("divergence for {src:?}\ninterp: {interp:?}\nir: {ir:?}"),
    }
}

#[test]
fn ir_parity_dynamic_series_index() {
    for src in [
        "n = bar_index % 2\nclose[n]\n",
        "h = ta.highestbars(close, 2)\nclose[h]\n",
        "lb = input.int(1, title = 'lb')\nclose[lb]\n",
        "b = bar_index > 0\nclose[b]\n",
        "f = bar_index / 2.0\nclose[f]\n",
        "close[1.9]\n",
        "close[-1.9]\n",
        "close[na]\n",
        "m = na\nclose[m]\n",
        "close[1e999]\n",
        "n = bar_index - 10\nclose[n]\n",
        "n = bar_index + 100\nclose[n]\n",
        "a = array.from(10, 20, 30)\ni = bar_index % 3\na[i]\n",
        "a = array.from(10, 20, 30)\nf = bar_index + 0.5\na[f]\n",
        "a = array.from(10, 20, 30)\ni = bar_index + 3\na[i]\n",
        "a = array.from(10, 20, 30)\ni = bar_index - 2\na[i]\n",
        "a = array.from(10, 20, 30)\ni = bar_index % 3\na[i] := i * 100\na[i]\n",
        "amplitude = input.int(2, title = 'Amplitude')\nhighPrice = high[math.abs(ta.highestbars(amplitude))]\nhighPrice\n",
    ] {
        assert_parity(src);
    }
}

#[test]
fn ir_parity_halftrend_var_boundary() {
    // Same error class on both backends at the var boundary.
    assert_parity("var int trend = 0\ntrend := trend + 1\ntrend[1]\n");
}
