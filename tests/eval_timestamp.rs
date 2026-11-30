// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! `timestamp` builtin — component form, string form, leading-timezone form,
//! error cases, and interpreter/IR parity. Epoch **seconds** (the engine's
//! unit, same as `Bar::time`); PYNE returns milliseconds — documented
//! divergence, see `src/eval/timestamp.rs`.

use pyne::eval::{eval_bars, eval_bars_full, eval_script, Bar, EvalError, Value};
use pyne::parser::parse;

// 2021-12-01T00:00:00Z
const T_2021_12_01: i64 = 1_638_316_800;
// 2021-12-01T23:59:59Z
const T_2021_12_01_LATE: i64 = 1_638_403_199;

fn run(src: &str) -> Result<Value, EvalError> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_script(&script)
}

fn int_of(src: &str) -> i64 {
    match run(src).unwrap_or_else(|e| panic!("eval failed for {src:?}: {e}")) {
        Value::Int(i) => i,
        other => panic!("expected int for {src:?}, got {other:?}"),
    }
}

fn err_of(src: &str) -> EvalError {
    run(src)
        .err()
        .unwrap_or_else(|| panic!("expected error for {src:?}"))
}

// ---------------------------------------------------------------- components

#[test]
fn component_form() {
    assert_eq!(int_of("timestamp(2021, 12, 1)"), T_2021_12_01);
    assert_eq!(
        int_of("timestamp(2021, 12, 1, 23, 59, 59)"),
        T_2021_12_01_LATE
    );
    assert_eq!(int_of("timestamp(2021, 12, 1, 0, 0, 0)"), T_2021_12_01);
    assert_eq!(int_of("timestamp(1970, 1, 1)"), 0);
    assert_eq!(int_of("timestamp(2000, 1, 1)"), 946_684_800);
}

#[test]
fn component_overflow_rolls_like_pyne() {
    // month > 12 rolls into the next year
    assert_eq!(int_of("timestamp(2023, 13, 1)"), 1_704_067_200); // 2024-01-01
                                                                 // month 0 → January (PYNE rule)
    assert_eq!(int_of("timestamp(2021, 0, 15)"), 1_610_668_800); // 2021-01-15
                                                                 // negative month: m0=-2, y += floor(-2/12) = -1, m = (-2 mod 12)+1 = 11
    assert_eq!(int_of("timestamp(2021, -1, 1)"), 1_604_188_800); // 2020-11-01
                                                                 // day overflow rolls (2021-02-29 → 2021-03-01)
    assert_eq!(int_of("timestamp(2021, 2, 29)"), 1_614_556_800);
    // hour overflow rolls into the next day
    assert_eq!(int_of("timestamp(2021, 1, 1, 24, 0, 0)"), 1_609_545_600); // 2021-01-02
                                                                          // minute overflow rolls into the hour
    assert_eq!(int_of("timestamp(2021, 1, 1, 0, 60, 0)"), 1_609_462_800); // 2021-01-01 01:00
}

#[test]
fn component_leap_day() {
    assert_eq!(int_of("timestamp(2024, 2, 29)"), 1_709_164_800);
}

#[test]
fn component_year_is_clamped() {
    assert_eq!(
        int_of("timestamp(999999, 1, 1)"),
        int_of("timestamp(9999, 1, 1)")
    );
    assert_eq!(int_of("timestamp(0, 1, 1)"), int_of("timestamp(1, 1, 1)"));
    assert_eq!(int_of("timestamp(1, 1, 1)"), -62_135_596_800);
}

#[test]
fn component_float_and_bool_inputs() {
    assert_eq!(int_of("timestamp(2021.9, 12.9, 1.9)"), T_2021_12_01);
    assert_eq!(
        int_of("timestamp(true, 1, 1)"),
        int_of("timestamp(1, 1, 1)")
    );
}

#[test]
fn na_components() {
    let script = parse("timestamp(2021, na, 1)\n").unwrap();
    let out = eval_script(&script).unwrap();
    assert!(matches!(out, Value::Na));
    // na hour/minute/second → 0
    assert_eq!(int_of("timestamp(2021, 12, 1, na, na, na)"), T_2021_12_01);
    // na year → na
    let script = parse("timestamp(na, 12, 1)\n").unwrap();
    assert!(matches!(eval_script(&script).unwrap(), Value::Na));
}

#[test]
fn single_number_passthrough() {
    assert_eq!(int_of("timestamp(12345)"), 12345);
    assert_eq!(int_of("timestamp(1638403199)"), T_2021_12_01_LATE);
}

// --------------------------------------------------------------------- strings

#[test]
fn string_iso_forms() {
    assert_eq!(int_of(r#"timestamp("2021-12-01")"#), T_2021_12_01);
    assert_eq!(
        int_of(r#"timestamp("2021-12-01 23:59:59")"#),
        T_2021_12_01_LATE
    );
    assert_eq!(
        int_of(r#"timestamp("2021-12-01T23:59:59")"#),
        T_2021_12_01_LATE
    );
    assert_eq!(int_of(r#"timestamp("2021 12 01")"#), T_2021_12_01);
    assert_eq!(
        int_of(r#"timestamp("2021 12 01 23:59:59")"#),
        T_2021_12_01_LATE
    );
}

#[test]
fn string_month_name_forms() {
    assert_eq!(
        int_of(r#"timestamp("Dec 01 2021 23:59:59")"#),
        T_2021_12_01_LATE
    );
    assert_eq!(int_of(r#"timestamp("Dec 01 2021")"#), T_2021_12_01);
    assert_eq!(
        int_of(r#"timestamp("01 Dec 2021 23:59:59")"#),
        T_2021_12_01_LATE
    );
    assert_eq!(int_of(r#"timestamp("01 Dec 2021")"#), T_2021_12_01);
    assert_eq!(int_of(r#"timestamp("December 1, 2021")"#), T_2021_12_01);
    assert_eq!(
        int_of(r#"timestamp("Dec 1, 2021 23:59:59")"#),
        T_2021_12_01_LATE
    );
    assert_eq!(int_of(r#"timestamp("1 December 2021")"#), T_2021_12_01);
    // "Sept" alias normalises to Sep (PYNE `_normalize`)
    assert_eq!(int_of(r#"timestamp("Sept 01 2021")"#), 1_630_454_400);
    // missing space between day and month name
    assert_eq!(
        int_of(r#"timestamp("15Aug 2022 14:00")"#),
        int_of(r#"timestamp("15 Aug 2022 14:00")"#)
    );
}

#[test]
fn string_with_timezone_suffix() {
    // Z suffix
    assert_eq!(int_of(r#"timestamp("2021-12-01T00:00:00Z")"#), T_2021_12_01);
    // ISO-attached offsets (local 16:00 at +08:00 == 08:00Z)
    assert_eq!(
        int_of(r#"timestamp("2020-12-31T16:00:00+08:00")"#),
        1_609_401_600
    );
    assert_eq!(
        int_of(r#"timestamp("2021-12-30T00:00:00+0530")"#),
        1_640_802_600
    );
    assert_eq!(
        int_of(r#"timestamp("2021-12-01T00:00:00+0000")"#),
        T_2021_12_01
    );
    // spaced offset
    assert_eq!(
        int_of(r#"timestamp("2021-11-30 00:00:00 +0530")"#),
        1_638_210_600
    );
    // trailing GMT/UTC designators with offset
    assert_eq!(
        int_of(r#"timestamp("01 Jan 2000 00:00:00 GMT+10")"#),
        946_684_800 - 36_000
    );
    assert_eq!(
        int_of(r#"timestamp("Dec 01 2021 23:59:59 GMT-5")"#),
        1_638_421_199
    );
    assert_eq!(
        int_of(r#"timestamp("Dec 01 2021 23:59:59 UTC")"#),
        T_2021_12_01_LATE
    );
    // leading UTC designator
    assert_eq!(
        int_of(r#"timestamp("UTC Dec 01 2021 23:59:59")"#),
        T_2021_12_01_LATE
    );
}

#[test]
fn string_leap_day() {
    assert_eq!(int_of(r#"timestamp("2024-02-29")"#), 1_709_164_800);
    assert_eq!(
        int_of(r#"timestamp("Feb 29 2024 00:00:00")"#),
        1_709_164_800
    );
}

#[test]
fn string_invalid_is_error_not_panic() {
    for src in [
        r#"timestamp("")"#,
        r#"timestamp("garbage")"#,
        r#"timestamp("2021-13-01")"#,
        r#"timestamp("2021-02-29")"#, // string path is strict (no rollover)
        r#"timestamp("Dec 45 2021")"#,
        r#"timestamp("2021-12-01T25:00:00")"#,
    ] {
        let e = err_of(src);
        assert!(
            e.message.contains("could not parse date string"),
            "{src}: unexpected message {:?}",
            e.message
        );
        assert!(e.span.is_some(), "{src}: error must carry a span");
    }
}

// ----------------------------------------------------------- timezone form

#[test]
fn timezone_form_fixed_offsets() {
    // components are interpreted in the named zone; the result is UTC epoch seconds
    assert_eq!(
        int_of(r#"timestamp("GMT", 2019, 8, 5, 12, 0)"#),
        1_565_006_400
    );
    assert_eq!(
        int_of(r#"timestamp("UTC", 2019, 8, 5, 12, 0)"#),
        1_565_006_400
    );
    assert_eq!(
        int_of(r#"timestamp("UTC-5", 2019, 8, 5, 12, 0)"#),
        1_565_024_400
    );
    assert_eq!(
        int_of(r#"timestamp("UTC+10", 2019, 8, 5, 12, 0)"#),
        1_564_970_400
    );
    assert_eq!(
        int_of(r#"timestamp("GMT+05:30", 2019, 8, 5, 12, 0)"#),
        1_564_986_600
    );
    assert_eq!(
        int_of(r#"timestamp("GMT+0530", 2019, 8, 5, 12, 0)"#),
        1_564_986_600
    );
    // same instant expressed in two zones
    assert_eq!(
        int_of(r#"timestamp("UTC-5", 2019, 8, 5, 12, 0)"#),
        int_of(r#"timestamp("UTC", 2019, 8, 5, 17, 0)"#)
    );
}

#[test]
fn timezone_form_unknown_names_fall_back_to_utc() {
    // No tz database is linked; unresolvable names resolve to UTC, mirroring
    // PYNE when zoneinfo is unavailable.
    assert_eq!(
        int_of(r#"timestamp("America/New_York", 2019, 8, 5, 12, 0)"#),
        1_565_006_400
    );
}

#[test]
fn timezone_form_syminfo_timezone() {
    // syminfo.timezone is "UTC" in this engine's default host.
    assert_eq!(
        int_of("timestamp(syminfo.timezone, 2019, 8, 5, 12, 0)"),
        1_565_006_400
    );
}

// -------------------------------------------------------------------- errors

#[test]
fn wrong_arity_errors_with_span() {
    for src in ["timestamp()", "timestamp(2021, 12)"] {
        let e = err_of(src);
        assert!(
            e.message.contains("timestamp() requires year, month, day"),
            "{src}: unexpected message {:?}",
            e.message
        );
        assert!(e.span.is_some());
    }
}

#[test]
fn bad_component_type_errors() {
    let e = err_of(r#"timestamp(2021, "nope!", 1)"#);
    assert!(e.message.contains("must be numeric"), "{:?}", e.message);
    assert!(e.span.is_some());
    // string in the hour slot of the all-numeric fast path falls back to the
    // general path and fails there instead
    let e = err_of(r#"timestamp(2021, 12, 1, "late", 0, 0)"#);
    assert!(e.message.contains("must be numeric"), "{:?}", e.message);
}

#[test]
fn named_arguments_rejected() {
    let e = err_of("timestamp(timezone=\"UTC\", year=2021, month=12, day=1)");
    assert!(
        e.message.contains("does not accept named arguments"),
        "{:?}",
        e.message
    );
    assert!(e.span.is_some());
}

// ----------------------------------------------------------- IR parity

fn both_err(src: &str) -> (EvalError, EvalError) {
    let script = parse(src).unwrap();
    let interp = eval_script(&script).expect_err("interp should fail");
    let ir = pyne::ir::eval_script_ir(&script).expect_err("ir should fail");
    (interp, ir)
}

fn both_val(src: &str) -> (Value, Value) {
    let script = parse(src).unwrap();
    let interp = eval_script(&script).unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"));
    let ir =
        pyne::ir::eval_script_ir(&script).unwrap_or_else(|e| panic!("ir failed for {src:?}: {e}"));
    (interp, ir)
}

#[test]
fn ir_parity_values() {
    for src in [
        "timestamp(2021, 12, 1)",
        "timestamp(2021, 12, 1, 23, 59, 59)",
        "timestamp(2023, 13, 40, 30, 70, 70)",
        "timestamp(2024, 2, 29)",
        "timestamp(2021, 2, 29)",
        "timestamp(\"2021-12-01\")",
        "timestamp(\"2021-12-01T23:59:59\")",
        "timestamp(\"Dec 01 2021 23:59:59\")",
        "timestamp(\"December 1, 2021\")",
        "timestamp(\"2021-12-30T00:00:00+0530\")",
        "timestamp(\"UTC-5\", 2019, 8, 5, 12, 0)",
        "timestamp(\"GMT+05:30\", 2019, 8, 5, 12, 0)",
        "timestamp(\"America/New_York\", 2019, 8, 5, 12, 0)",
        "timestamp(12345)",
        "timestamp(syminfo.timezone, 2019, 8, 5, 12, 0)",
    ] {
        let (a, b) = both_val(src);
        assert_eq!(a, b, "IR/interpreter mismatch for {src:?}");
    }
    // na is not equal to itself in this engine; assert both engines agree it is na
    let (a, b) = both_val("timestamp(2021, na, 1)");
    assert!(matches!(a, Value::Na) && matches!(b, Value::Na));
}

#[test]
fn ir_parity_errors() {
    for src in [
        "timestamp()",
        "timestamp(2021, 12)",
        "timestamp(\"garbage\")",
        "timestamp(\"2021-02-29\")",
        "timestamp(2021, \"garbage!\", 1)",
        "timestamp(\"2021-12-01T25:00:00\")",
    ] {
        let (a, b) = both_err(src);
        assert_eq!(a.message, b.message, "message mismatch for {src:?}");
        assert_eq!(a.span, b.span, "span mismatch for {src:?}");
    }
}

// ------------------------------------------------- 032-style end-to-end

/// Mirrors the 032_double_supertrend shape that failed with
/// "unknown function `timestamp`": input.time defvals built from
/// `timestamp("...")`, then a `time` comparison against them.
#[test]
fn smoke_032_style_input_time_defval() {
    let src = r#"strategy(title="Double Supertrend smoke", overlay=true, pyramiding=0)
startTime = input.time(title="Start time", defval=timestamp("Dec 01 2021 23:59:59"), group="Backtesting")
endTime = input.time(title="End time", defval=timestamp("Feb 01 2022 23:59:59"), group="Backtesting")
inDateRange = time >= startTime and time <= endTime
inDateRange ? 1 : 0
"#;
    let script = parse(src).unwrap();
    let bars = vec![
        Bar::new(10.0, 11.0, 9.0, 10.0, 1000.0, 1_638_230_400), // 2021-11-30T00:00Z, before start
        Bar::new(10.0, 11.0, 9.0, 10.0, 1000.0, 1_638_403_200), // 2021-12-02T00:00Z, inside
        Bar::new(10.0, 11.0, 9.0, 10.0, 1000.0, 1_643_759_999), // 2022-02-01T23:59:59Z, last inside bar
        Bar::new(10.0, 11.0, 9.0, 10.0, 1000.0, 1_643_760_000), // 2022-02-02T00:00:00Z, after end
    ];
    let expected = vec![Value::Int(0), Value::Int(1), Value::Int(1), Value::Int(0)];
    let interp = eval_bars(&script, &bars).expect("interpreter failed");
    let ir = pyne::ir::eval_bars_ir(&script, &bars).expect("IR failed");
    assert_eq!(interp, expected);
    assert_eq!(ir.values, expected, "IR values diverge from interpreter");
    let out = eval_bars_full(&script, &bars).expect("full eval failed");
    assert_eq!(out.values, expected);
}
